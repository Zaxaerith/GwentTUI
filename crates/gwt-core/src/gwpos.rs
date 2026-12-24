// SPDX-License-Identifier: GPL-3.0-only
//! Single-line `GWPos` (`v1:<json>`) position codec for full states and zero-leak masked views.

use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_view::{BotView, BotViewLeakError};
use crate::cards::CardCatalog;
use crate::state::{MatchError, MatchState};
use crate::types::Side;

pub const GWPOS_VERSION: u8 = 1;
const PREFIX: &str = "v1:";

/// Gwent position payload: `Full` for deterministic saves/puzzles/replays,
/// `Masked` for zero-leak AI and `GWI v1` protocol interchange.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "position", rename_all = "snake_case")]
pub enum GWPos {
    Full(Box<MatchState>),
    Masked(Box<BotView>),
}

#[derive(Debug, Error)]
pub enum GWPosError {
    #[error("unsupported or missing GWPos version prefix (expected 'v1:')")]
    Version,
    #[error("invalid GWPos JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    State(#[from] MatchError),
    #[error(transparent)]
    Leak(#[from] BotViewLeakError),
    #[error("masked GWPos does not contain a complete MatchState")]
    MaskedOnly,
    #[error("unmasked Full GWPos rejected where Masked BotView is required")]
    UnmaskedRejected,
    #[error("masked GWPos belongs to the opposite side")]
    WrongSide,
}

impl GWPos {
    #[must_use]
    pub fn from_match_state(state: &MatchState) -> Self {
        Self::Full(Box::new(state.clone()))
    }

    #[must_use]
    pub fn from_bot_view(view: &BotView) -> Self {
        Self::Masked(Box::new(view.clone()))
    }

    #[must_use]
    pub const fn is_masked(&self) -> bool {
        matches!(self, Self::Masked(_))
    }

    /// Parses a `v1:<json>` string without requiring a catalog (structural JSON check).
    pub fn parse(input: &str) -> Result<Self, GWPosError> {
        let payload = input
            .trim()
            .strip_prefix(PREFIX)
            .ok_or(GWPosError::Version)?;
        let pos: Self = serde_json::from_str(payload)?;
        Ok(pos)
    }

    /// Parses and validates against `catalog` (also enforces zero-leak check if `Masked`).
    pub fn parse_validated(input: &str, catalog: &CardCatalog) -> Result<Self, GWPosError> {
        let payload = input
            .trim()
            .strip_prefix(PREFIX)
            .ok_or(GWPosError::Version)?;
        let pos: Self = serde_json::from_str(payload)?;
        match &pos {
            Self::Full(state) => state.validate(catalog)?,
            Self::Masked(_) => BotView::validate_zero_leak_json(payload)?,
        }
        Ok(pos)
    }

    /// Strictly parses a `GWI v1` masked position, rejecting any `Full` or leaking payload.
    pub fn parse_masked_strict(input: &str) -> Result<BotView, GWPosError> {
        let payload = input
            .trim()
            .strip_prefix(PREFIX)
            .ok_or(GWPosError::Version)?;
        BotView::validate_zero_leak_json(payload)?;
        let pos: Self = serde_json::from_str(payload)?;
        match pos {
            Self::Masked(view) => Ok(*view),
            Self::Full(_) => Err(GWPosError::UnmaskedRejected),
        }
    }

    pub fn into_match_state(self) -> Result<MatchState, GWPosError> {
        match self {
            Self::Full(state) => Ok(*state),
            Self::Masked(_) => Err(GWPosError::MaskedOnly),
        }
    }

    pub fn to_bot_view(&self, side: Side, catalog: &CardCatalog) -> Result<BotView, GWPosError> {
        match self {
            Self::Full(state) => Ok(state.bot_view(side, catalog)),
            Self::Masked(view) if view.side == side => Ok((**view).clone()),
            Self::Masked(_) => Err(GWPosError::WrongSide),
        }
    }
}

impl FromStr for GWPos {
    type Err = GWPosError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for GWPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let payload = serde_json::to_string(self).map_err(|_| fmt::Error)?;
        write!(f, "{PREFIX}{payload}")
    }
}
