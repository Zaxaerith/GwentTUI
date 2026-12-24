// SPDX-License-Identifier: GPL-3.0-only
//! Tactical Gwent puzzle catalog and interactive undoable puzzle session.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::CardCatalog;
use crate::state::{MatchError, MatchEvent, MatchOutcome, MatchPhase, MatchState, PlayerAction};
use crate::types::Side;

pub const PUZZLE_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PuzzleGoal {
    WinMatch,
    WinCurrentRound,
    ReachScoreAtLeast { target: u32 },
    WinWithinPlies { max_plies: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PuzzleStatus {
    InProgress,
    Solved,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleDef {
    pub id: String,
    pub title_key: String,
    pub description_key: String,
    pub hint_key: String,
    pub difficulty: u8,
    pub goal: PuzzleGoal,
    pub player_side: Side,
    pub initial_state: MatchState,
}

#[derive(Debug, Error)]
pub enum PuzzleError {
    #[error("invalid puzzles JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported puzzle schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("puzzle '{0}' not found")]
    NotFound(String),
    #[error(transparent)]
    Match(#[from] MatchError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleCatalog {
    pub schema_version: u8,
    pub puzzles: Vec<PuzzleDef>,
}

impl PuzzleCatalog {
    pub fn from_json_str(json: &str) -> Result<Self, PuzzleError> {
        let catalog: Self = serde_json::from_str(json)?;
        if catalog.schema_version != PUZZLE_SCHEMA_VERSION {
            return Err(PuzzleError::UnsupportedSchemaVersion(
                catalog.schema_version,
            ));
        }
        Ok(catalog)
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PuzzleDef> {
        self.puzzles.iter().find(|p| p.id == id)
    }
}

#[derive(Clone, Debug)]
pub struct PuzzleSession {
    def: PuzzleDef,
    state: MatchState,
    initial_round: u8,
    plies_taken: u16,
    history: Vec<MatchState>,
}

impl PuzzleSession {
    pub fn new(def: PuzzleDef, catalog: &CardCatalog) -> Result<Self, PuzzleError> {
        def.initial_state.validate(catalog)?;
        let initial_round = def.initial_state.round;
        let state = def.initial_state.clone();
        Ok(Self {
            def,
            state,
            initial_round,
            plies_taken: 0,
            history: Vec::new(),
        })
    }

    #[must_use]
    pub const fn def(&self) -> &PuzzleDef {
        &self.def
    }

    #[must_use]
    pub const fn state(&self) -> &MatchState {
        &self.state
    }

    #[must_use]
    pub const fn plies_taken(&self) -> u16 {
        self.plies_taken
    }

    pub fn reset(&mut self) {
        self.state = self.def.initial_state.clone();
        self.plies_taken = 0;
        self.history.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(prev) = self.history.pop() {
            self.state = prev;
            self.plies_taken = self.plies_taken.saturating_sub(1);
            true
        } else {
            false
        }
    }

    pub fn apply_action(
        &mut self,
        action: PlayerAction,
        catalog: &CardCatalog,
    ) -> Result<Vec<MatchEvent>, PuzzleError> {
        self.history.push(self.state.clone());
        match self.state.apply_action(action, catalog) {
            Ok(events) => {
                self.plies_taken = self.plies_taken.saturating_add(1);
                Ok(events)
            }
            Err(err) => {
                self.history.pop();
                Err(PuzzleError::Match(err))
            }
        }
    }

    #[must_use]
    pub fn status(&self, catalog: &CardCatalog) -> PuzzleStatus {
        let side = self.def.player_side;
        match self.def.goal {
            PuzzleGoal::WinMatch => match self.state.phase {
                MatchPhase::Finished(MatchOutcome::Winner(w)) if w == side => PuzzleStatus::Solved,
                MatchPhase::Finished(_) => PuzzleStatus::Failed,
                _ => PuzzleStatus::InProgress,
            },
            PuzzleGoal::WinCurrentRound => {
                if let Some(rec) = self
                    .state
                    .round_history
                    .iter()
                    .find(|r| r.round == self.initial_round)
                {
                    if rec.winner.side() == Some(side) {
                        PuzzleStatus::Solved
                    } else {
                        PuzzleStatus::Failed
                    }
                } else {
                    PuzzleStatus::InProgress
                }
            }
            PuzzleGoal::ReachScoreAtLeast { target } => {
                if self.state.scores(catalog).side_total(side) >= target {
                    PuzzleStatus::Solved
                } else if matches!(self.state.phase, MatchPhase::Finished(_))
                    || self.state.round > self.initial_round
                {
                    PuzzleStatus::Failed
                } else {
                    PuzzleStatus::InProgress
                }
            }
            PuzzleGoal::WinWithinPlies { max_plies } => match self.state.phase {
                MatchPhase::Finished(MatchOutcome::Winner(w))
                    if w == side && self.plies_taken <= max_plies =>
                {
                    PuzzleStatus::Solved
                }
                MatchPhase::Finished(_) => PuzzleStatus::Failed,
                _ if self.plies_taken >= max_plies => PuzzleStatus::Failed,
                _ => PuzzleStatus::InProgress,
            },
        }
    }
}
