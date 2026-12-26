// SPDX-License-Identifier: GPL-3.0-only
//! Endless Tavern Gauntlet streak challenge with escalating difficulty tiers.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cards::{CardCatalog, DeckList, DeckValidationError, DeckValidator};
use crate::rng::Mulberry32;
use crate::types::Faction;
use crate::world::{NpcDef, NpcDifficulty, WorldCatalog};

pub const GAUNTLET_SCHEMA_VERSION: u8 = 1;

const RECENT_OPPONENT_WINDOW: usize = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GauntletStats {
    pub runs_started: u32,
    pub best_streak: u16,
    pub total_wins: u32,
    pub best_by_faction: BTreeMap<Faction, u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GauntletSession {
    pub schema_version: u8,
    pub seed: u32,
    pub player_deck: DeckList,
    pub streak: u16,
    pub active: bool,
    pub current_opponent_id: Option<String>,
    pub recent_opponents: Vec<String>,
}

impl GauntletSession {
    pub fn start(
        seed: u32,
        player_deck: DeckList,
        catalog: &CardCatalog,
    ) -> Result<Self, Vec<DeckValidationError>> {
        DeckValidator::validate(&player_deck, catalog, None)?;
        Ok(Self {
            schema_version: GAUNTLET_SCHEMA_VERSION,
            seed,
            player_deck,
            streak: 0,
            active: true,
            current_opponent_id: None,
            recent_opponents: Vec::new(),
        })
    }

    #[must_use]
    pub const fn current_tier(&self) -> NpcDifficulty {
        match self.streak {
            0..=1 => NpcDifficulty::Novice,
            2..=3 => NpcDifficulty::Adept,
            4..=6 => NpcDifficulty::Veteran,
            _ => NpcDifficulty::Master,
        }
    }

    pub fn next_opponent<'a>(&mut self, world: &'a WorldCatalog) -> Option<&'a NpcDef> {
        if !self.active {
            return None;
        }
        if let Some(current_id) = self.current_opponent_id.as_deref()
            && let Some(npc) = world.npc(current_id)
        {
            return Some(npc);
        }

        let all_npcs = world.all_npcs();
        if all_npcs.is_empty() {
            return None;
        }

        let tier = self.current_tier();
        let recent_start = self
            .recent_opponents
            .len()
            .saturating_sub(RECENT_OPPONENT_WINDOW);
        let recent_slice = &self.recent_opponents[recent_start..];
        let not_recent = |npc: &&NpcDef| !recent_slice.contains(&npc.id);

        let mut candidates: Vec<&NpcDef> = all_npcs
            .iter()
            .copied()
            .filter(|npc| not_recent(npc) && npc.difficulty == tier)
            .collect();

        if candidates.is_empty() {
            candidates = all_npcs
                .iter()
                .copied()
                .filter(|npc| not_recent(npc) && npc.difficulty >= tier)
                .collect();
        }
        if candidates.is_empty() {
            let non_recent: Vec<&NpcDef> = all_npcs.iter().copied().filter(not_recent).collect();
            if let Some(best_diff) = non_recent.iter().map(|npc| npc.difficulty).max() {
                candidates = non_recent
                    .into_iter()
                    .filter(|npc| npc.difficulty == best_diff)
                    .collect();
            }
        }
        if candidates.is_empty() {
            candidates = all_npcs
                .iter()
                .copied()
                .filter(|npc| npc.difficulty >= tier)
                .collect();
        }
        if candidates.is_empty() {
            candidates = all_npcs;
        }

        candidates.sort_by(|a, b| a.id.cmp(&b.id));

        let opp_seed = self
            .seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(u32::from(self.streak).wrapping_mul(0x85EB_CA6B))
            ^ 0x4741_554E;
        let mut rng = Mulberry32::new(opp_seed);
        let chosen = candidates[rng.next_usize_bound(candidates.len())];

        self.current_opponent_id = Some(chosen.id.clone());
        Some(chosen)
    }

    pub fn record_match_result(&mut self, won: bool) -> bool {
        if !self.active {
            return false;
        }

        let opponent_id = self.current_opponent_id.take();
        if won {
            self.streak = self.streak.saturating_add(1);
            if let Some(id) = opponent_id {
                self.recent_opponents.retain(|seen| *seen != id);
                self.recent_opponents.push(id);
                if self.recent_opponents.len() > RECENT_OPPONENT_WINDOW {
                    let excess = self.recent_opponents.len() - RECENT_OPPONENT_WINDOW;
                    self.recent_opponents.drain(0..excess);
                }
            }
            true
        } else {
            self.active = false;
            false
        }
    }
}
