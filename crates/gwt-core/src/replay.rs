// SPDX-License-Identifier: GPL-3.0-only
//! Deterministic match replay recording, playback, and tamper-detection checksums.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{CardCatalog, DeckList};
use crate::state::{MatchError, MatchEvent, MatchOutcome, MatchPhase, MatchState, PlayerAction};
use crate::types::{CombatRow, Side};

pub const REPLAY_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayMetadata {
    pub label: String,
    pub mode: String,
    pub opponent_id: Option<String>,
    pub date: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaySetup {
    pub seed: u32,
    pub decks: [DeckList; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayStep {
    pub ply: u32,
    pub actor: Side,
    pub action: PlayerAction,
    pub state_checksum: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayRecord {
    pub schema_version: u8,
    pub metadata: ReplayMetadata,
    pub setup: ReplaySetup,
    pub steps: Vec<ReplayStep>,
    pub final_outcome: Option<MatchOutcome>,
}

#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("unsupported replay schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("replay JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Match(#[from] MatchError),
    #[error("replay tampered at ply {ply}: expected actor {expected:?}, got {actual:?}")]
    ActorMismatch {
        ply: u32,
        expected: Side,
        actual: Side,
    },
    #[error(
        "replay tampered at ply {ply}: checksum mismatch (expected {expected:#018x}, got {actual:#018x})"
    )]
    ChecksumMismatch {
        ply: u32,
        expected: u64,
        actual: u64,
    },
    #[error("replay ply {0} out of range")]
    PlyOutOfRange(usize),
}

/// Computes a deterministic FNV-1a 64-bit checksum over the authoritative match state
/// for replay tamper detection.
#[must_use]
pub fn state_checksum(state: &MatchState) -> u64 {
    fn mix_u8(hash: &mut u64, byte: u8) {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }

    fn mix_u32(hash: &mut u64, v: u32) {
        for b in v.to_le_bytes() {
            mix_u8(hash, b);
        }
    }

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    mix_u8(&mut hash, state.round);
    mix_u8(&mut hash, state.active_side.index() as u8);
    mix_u8(&mut hash, state.round_starter.index() as u8);
    mix_u32(&mut hash, state.ply);
    mix_u32(&mut hash, state.rng.state());
    mix_u32(&mut hash, state.pending_stack.len() as u32);

    for side in Side::ALL {
        let p = state.player(side);
        mix_u8(&mut hash, p.gems);
        mix_u8(&mut hash, u8::from(p.passed));
        mix_u8(&mut hash, u8::from(p.leader_used));
        mix_u8(&mut hash, u8::from(p.leader_disabled));
        mix_u32(&mut hash, p.hand.len() as u32);
        for c in &p.hand {
            mix_u32(&mut hash, c.id.0);
            mix_u32(&mut hash, u32::from(c.def_id.0));
        }
        mix_u32(&mut hash, p.deck.len() as u32);
        for c in &p.deck {
            mix_u32(&mut hash, c.id.0);
            mix_u32(&mut hash, u32::from(c.def_id.0));
        }
        mix_u32(&mut hash, p.graveyard.len() as u32);
        for c in &p.graveyard {
            mix_u32(&mut hash, c.id.0);
            mix_u32(&mut hash, u32::from(c.def_id.0));
        }
        for row in CombatRow::ALL {
            let rs = state.board.row(side, row);
            mix_u32(&mut hash, rs.units.len() as u32);
            for c in &rs.units {
                mix_u32(&mut hash, c.id.0);
                mix_u32(&mut hash, u32::from(c.def_id.0));
            }
        }
    }
    mix_u32(&mut hash, state.board.weather.len() as u32);
    for w in &state.board.weather {
        mix_u32(&mut hash, w.instance.id.0);
        mix_u8(&mut hash, w.owner.index() as u8);
    }

    hash
}

impl ReplayRecord {
    #[must_use]
    pub fn new(seed: u32, decks: [DeckList; 2], metadata: ReplayMetadata) -> Self {
        Self {
            schema_version: REPLAY_SCHEMA_VERSION,
            metadata,
            setup: ReplaySetup { seed, decks },
            steps: Vec::new(),
            final_outcome: None,
        }
    }

    pub fn from_json_str(json: &str) -> Result<Self, ReplayError> {
        let record: Self = serde_json::from_str(json)?;
        if record.schema_version != REPLAY_SCHEMA_VERSION {
            return Err(ReplayError::UnsupportedSchemaVersion(record.schema_version));
        }
        Ok(record)
    }

    pub fn to_json_pretty(&self) -> Result<String, ReplayError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Replays and verifies every step from start to end, returning the final `MatchState`.
    pub fn verify(&self, catalog: &CardCatalog) -> Result<MatchState, ReplayError> {
        let mut player = ReplayPlayer::new(self.clone(), catalog)?;
        player.seek(self.steps.len(), catalog)?;
        Ok(player.state().clone())
    }
}

/// Live match wrapper that records every applied action with anti-tamper checksums.
#[derive(Clone, Debug)]
pub struct ReplayRecorder {
    record: ReplayRecord,
    state: MatchState,
}

impl ReplayRecorder {
    pub fn new(record: ReplayRecord, catalog: &CardCatalog) -> Result<Self, ReplayError> {
        if record.schema_version != REPLAY_SCHEMA_VERSION {
            return Err(ReplayError::UnsupportedSchemaVersion(record.schema_version));
        }
        let mut state = MatchState::new(catalog, record.setup.decks.clone(), record.setup.seed)?;
        for step in &record.steps {
            let actor = state.current_actor();
            if actor != step.actor {
                return Err(ReplayError::ActorMismatch {
                    ply: step.ply,
                    expected: step.actor,
                    actual: actor,
                });
            }
            state.apply_action(step.action, catalog)?;
            let actual = state_checksum(&state);
            if actual != step.state_checksum {
                return Err(ReplayError::ChecksumMismatch {
                    ply: step.ply,
                    expected: step.state_checksum,
                    actual,
                });
            }
        }
        Ok(Self { record, state })
    }

    #[must_use]
    pub const fn state(&self) -> &MatchState {
        &self.state
    }

    #[must_use]
    pub const fn record(&self) -> &ReplayRecord {
        &self.record
    }

    #[must_use]
    pub fn into_record(self) -> ReplayRecord {
        self.record
    }

    pub fn apply_action(
        &mut self,
        action: PlayerAction,
        catalog: &CardCatalog,
    ) -> Result<(ReplayStep, Vec<MatchEvent>), ReplayError> {
        let actor = self.state.current_actor();
        let ply = self.state.ply;
        let events = self.state.apply_action(action, catalog)?;
        let step = ReplayStep {
            ply,
            actor,
            action,
            state_checksum: state_checksum(&self.state),
        };
        self.record.steps.push(step);
        if let MatchPhase::Finished(outcome) = self.state.phase {
            self.record.final_outcome = Some(outcome);
        }
        Ok((step, events))
    }
}

/// Random-access verified replay player for post-match Coach analysis and TUI scrubbing.
#[derive(Clone, Debug)]
pub struct ReplayPlayer {
    record: ReplayRecord,
    state: MatchState,
    cursor: usize,
}

impl ReplayPlayer {
    pub fn new(record: ReplayRecord, catalog: &CardCatalog) -> Result<Self, ReplayError> {
        if record.schema_version != REPLAY_SCHEMA_VERSION {
            return Err(ReplayError::UnsupportedSchemaVersion(record.schema_version));
        }
        let state = MatchState::new(catalog, record.setup.decks.clone(), record.setup.seed)?;
        Ok(Self {
            record,
            state,
            cursor: 0,
        })
    }

    #[must_use]
    pub const fn state(&self) -> &MatchState {
        &self.state
    }

    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    #[must_use]
    pub fn total_steps(&self) -> usize {
        self.record.steps.len()
    }

    #[must_use]
    pub const fn record(&self) -> &ReplayRecord {
        &self.record
    }

    pub fn step_forward(
        &mut self,
        catalog: &CardCatalog,
    ) -> Result<Option<(ReplayStep, Vec<MatchEvent>)>, ReplayError> {
        let Some(&step) = self.record.steps.get(self.cursor) else {
            return Ok(None);
        };
        let actor = self.state.current_actor();
        if actor != step.actor {
            return Err(ReplayError::ActorMismatch {
                ply: step.ply,
                expected: step.actor,
                actual: actor,
            });
        }
        let events = self.state.apply_action(step.action, catalog)?;
        let actual = state_checksum(&self.state);
        if actual != step.state_checksum {
            return Err(ReplayError::ChecksumMismatch {
                ply: step.ply,
                expected: step.state_checksum,
                actual,
            });
        }
        self.cursor += 1;
        Ok(Some((step, events)))
    }

    pub fn seek(&mut self, target_cursor: usize, catalog: &CardCatalog) -> Result<(), ReplayError> {
        if target_cursor > self.record.steps.len() {
            return Err(ReplayError::PlyOutOfRange(target_cursor));
        }
        if target_cursor < self.cursor {
            self.state = MatchState::new(
                catalog,
                self.record.setup.decks.clone(),
                self.record.setup.seed,
            )?;
            self.cursor = 0;
        }
        while self.cursor < target_cursor {
            self.step_forward(catalog)?;
        }
        Ok(())
    }
}
