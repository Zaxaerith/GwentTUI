// SPDX-License-Identifier: GPL-3.0-only
//! Custom puzzle workshop contracts, shareable single-line codes (`gwz1:<json>`), and validation.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::CardCatalog;
use crate::puzzles::{PuzzleDef, PuzzleGoal};
use crate::state::{MatchError, MatchState, PlayerAction};
use crate::types::Side;

pub const WORKSHOP_SCHEMA_VERSION: u8 = 1;
const CODE_PREFIX: &str = "gwz1:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomPuzzle {
    pub schema_version: u8,
    pub id: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub goal: PuzzleGoal,
    pub player_side: Side,
    pub initial_state: MatchState,
    #[serde(default)]
    pub verified_solution: Option<Vec<PlayerAction>>,
}

#[derive(Debug, Error)]
pub enum WorkshopError {
    #[error("missing or unsupported workshop code prefix (expected 'gwz1:')")]
    InvalidPrefix,
    #[error("unsupported workshop schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("custom puzzle title cannot be empty")]
    EmptyTitle,
    #[error("invalid workshop JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Match(#[from] MatchError),
}

impl CustomPuzzle {
    pub fn validate(&self, catalog: &CardCatalog) -> Result<(), WorkshopError> {
        if self.schema_version != WORKSHOP_SCHEMA_VERSION {
            return Err(WorkshopError::UnsupportedSchemaVersion(self.schema_version));
        }
        if self.title.trim().is_empty() {
            return Err(WorkshopError::EmptyTitle);
        }
        self.initial_state.validate(catalog)?;
        Ok(())
    }

    pub fn export_code(&self) -> Result<String, WorkshopError> {
        let json = serde_json::to_string(self)?;
        Ok(format!("{CODE_PREFIX}{json}"))
    }

    pub fn import_code(code: &str, catalog: &CardCatalog) -> Result<Self, WorkshopError> {
        let payload = code
            .trim()
            .strip_prefix(CODE_PREFIX)
            .ok_or(WorkshopError::InvalidPrefix)?;
        let puzzle: Self = serde_json::from_str(payload)?;
        puzzle.validate(catalog)?;
        Ok(puzzle)
    }

    #[must_use]
    pub fn into_puzzle_def(self) -> PuzzleDef {
        PuzzleDef {
            id: self.id,
            title_key: self.title,
            description_key: self.description,
            hint_key: String::new(),
            difficulty: 3,
            goal: self.goal,
            player_side: self.player_side,
            initial_state: self.initial_state,
        }
    }
}
