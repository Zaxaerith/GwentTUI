// SPDX-License-Identifier: GPL-3.0-only
//! Date-seeded deterministic daily challenges using standard Witcher 3 Gwent rules.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{CardCatalog, DeckList};
use crate::replay::{
    REPLAY_SCHEMA_VERSION, ReplayError, ReplayMetadata, ReplayRecord, ReplayRecorder, ReplaySetup,
    ReplayStep,
};
use crate::rng::Mulberry32;
use crate::state::{MatchEvent, MatchOutcome, MatchPhase, MatchState, PlayerAction};
use crate::types::Side;
use crate::world::WorldCatalog;

pub const DAILY_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DailyDate {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl DailyDate {
    pub fn new(year: u16, month: u8, day: u8) -> Result<Self, DailyError> {
        let date = Self { year, month, day };
        date.validate()?;
        Ok(date)
    }

    fn validate(self) -> Result<(), DailyError> {
        let leap = self.year.is_multiple_of(4)
            && (!self.year.is_multiple_of(100) || self.year.is_multiple_of(400));
        let days = match self.month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(DailyError::InvalidDate),
        };
        if self.year == 0 || self.year > 9999 || self.day == 0 || self.day > days {
            return Err(DailyError::InvalidDate);
        }
        Ok(())
    }

    #[must_use]
    pub const fn seed(self) -> u32 {
        self.year as u32 * 10_000 + self.month as u32 * 100 + self.day as u32
    }
}

impl fmt::Display for DailyDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

impl FromStr for DailyDate {
    type Err = DailyError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let mut parts = input.split('-');
        let year = parts.next().ok_or(DailyError::InvalidDate)?;
        let month = parts.next().ok_or(DailyError::InvalidDate)?;
        let day = parts.next().ok_or(DailyError::InvalidDate)?;
        if year.len() != 4
            || month.len() != 2
            || day.len() != 2
            || !input
                .bytes()
                .all(|byte| byte == b'-' || byte.is_ascii_digit())
            || parts.next().is_some()
        {
            return Err(DailyError::InvalidDate);
        }
        Self::new(
            year.parse().map_err(|_| DailyError::InvalidDate)?,
            month.parse().map_err(|_| DailyError::InvalidDate)?,
            day.parse().map_err(|_| DailyError::InvalidDate)?,
        )
    }
}

#[derive(Debug, Error)]
pub enum DailyError {
    #[error("invalid Gregorian date")]
    InvalidDate,
    #[error("unsupported daily schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("world catalog contains no opponents")]
    NoOpponents,
    #[error(transparent)]
    Replay(#[from] ReplayError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyChallenge {
    pub schema_version: u8,
    pub date: DailyDate,
    pub opponent_id: String,
    pub setup: ReplaySetup,
}

impl DailyChallenge {
    /// Generates a deterministic daily matchup from `date`, pairing a date-seeded player deck
    /// against an opponent selected from `world`.
    pub fn generate(
        date: DailyDate,
        player_deck_override: Option<DeckList>,
        world: &WorldCatalog,
    ) -> Result<Self, DailyError> {
        date.validate()?;
        let npcs = world.all_npcs();
        if npcs.is_empty() {
            return Err(DailyError::NoOpponents);
        }
        let mut rng = Mulberry32::new(date.seed());
        let opp_idx = rng.next_usize_bound(npcs.len());
        let opponent = npcs[opp_idx];
        let p1_deck = if let Some(custom) = player_deck_override {
            custom
        } else {
            let p1_idx = rng.next_usize_bound(npcs.len());
            npcs[p1_idx].deck.clone()
        };
        let match_seed = rng.next_u32();

        Ok(Self {
            schema_version: DAILY_SCHEMA_VERSION,
            date,
            opponent_id: opponent.id.clone(),
            setup: ReplaySetup {
                seed: match_seed,
                decks: [p1_deck, opponent.deck.clone()],
            },
        })
    }

    pub fn start(&self, catalog: &CardCatalog) -> Result<DailySession, DailyError> {
        self.date.validate()?;
        if self.schema_version != DAILY_SCHEMA_VERSION {
            return Err(DailyError::UnsupportedSchemaVersion(self.schema_version));
        }
        let record = ReplayRecord {
            schema_version: REPLAY_SCHEMA_VERSION,
            metadata: ReplayMetadata {
                label: format!("Daily Challenge {}", self.date),
                mode: "daily".into(),
                opponent_id: Some(self.opponent_id.clone()),
                date: Some(self.date.to_string()),
            },
            setup: self.setup.clone(),
            steps: Vec::new(),
            final_outcome: None,
        };
        Ok(DailySession {
            recorder: ReplayRecorder::new(record, catalog)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyScore {
    pub p1_total_round_score: u32,
    pub p2_total_round_score: u32,
    pub rounds_won: u8,
    pub outcome: MatchOutcome,
}

#[derive(Clone, Debug)]
pub struct DailySession {
    recorder: ReplayRecorder,
}

impl DailySession {
    #[must_use]
    pub const fn state(&self) -> &MatchState {
        self.recorder.state()
    }

    pub fn apply_action(
        &mut self,
        action: PlayerAction,
        catalog: &CardCatalog,
    ) -> Result<(ReplayStep, Vec<MatchEvent>), DailyError> {
        Ok(self.recorder.apply_action(action, catalog)?)
    }

    #[must_use]
    pub fn score(&self) -> Option<DailyScore> {
        let MatchPhase::Finished(outcome) = self.state().phase else {
            return None;
        };
        let p1_total_round_score: u32 = self.state().round_history.iter().map(|r| r.score_p1).sum();
        let p2_total_round_score: u32 = self.state().round_history.iter().map(|r| r.score_p2).sum();
        let rounds_won = u8::try_from(
            self.state()
                .round_history
                .iter()
                .filter(|r| r.winner.side() == Some(Side::P1))
                .count(),
        )
        .unwrap_or(0);
        Some(DailyScore {
            p1_total_round_score,
            p2_total_round_score,
            rounds_won,
            outcome,
        })
    }

    #[must_use]
    pub const fn replay(&self) -> &ReplayRecord {
        self.recorder.record()
    }

    #[must_use]
    pub fn into_replay(self) -> ReplayRecord {
        self.recorder.into_record()
    }
}
