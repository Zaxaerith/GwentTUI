// SPDX-License-Identifier: GPL-3.0-only
//! Deterministic Tavern Draft Arena (`PickFaction -> PickLeader -> 26x PickCard -> 5W/3L`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{
    CardCatalog, DeckList, DeckValidationError, DeckValidator, MAX_DECK_SPECIALS, MIN_DECK_UNITS,
};
use crate::rng::Mulberry32;
use crate::types::{CardDefId, CardKind, Faction};
use crate::world::{NpcDef, NpcDifficulty, WorldCatalog};

pub const DRAFT_SCHEMA_VERSION: u8 = 1;
pub const DRAFT_MAX_WINS: u8 = 5;
pub const DRAFT_MAX_LOSSES: u8 = 3;
pub const DRAFT_TOTAL_PICKS: u8 = 26;

const DRAFT_CHOICES_PER_STEP: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftPhase {
    PickFaction,
    PickLeader,
    PickCard,
    ReadyForMatch,
    InMatch,
    Completed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftMedal {
    None,
    Bronze,
    Silver,
    Gold,
    Grandmaster,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftStats {
    pub runs_started: u32,
    pub runs_cleared: u32,
    pub best_wins: u8,
    pub total_wins: u32,
    pub total_losses: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DraftError {
    #[error("draft action not allowed in current phase")]
    InvalidPhase,
    #[error("choice index {0} out of bounds")]
    InvalidChoice(usize),
    #[error("catalog has insufficient legal candidates for draft")]
    CatalogEmpty,
    #[error("completed draft deck failed validation: {0:?}")]
    InvalidDeck(Vec<DeckValidationError>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSession {
    pub schema_version: u8,
    pub seed: u32,
    pub phase: DraftPhase,
    pub faction_choices: Vec<Faction>,
    pub chosen_faction: Option<Faction>,
    pub leader_choices: Vec<CardDefId>,
    pub chosen_leader: Option<CardDefId>,
    pub pick_round: u8,
    pub total_picks: u8,
    pub card_choices: Vec<CardDefId>,
    pub picked_cards: Vec<CardDefId>,
    pub wins: u8,
    pub losses: u8,
    pub max_wins: u8,
    pub max_losses: u8,
    pub current_opponent_id: Option<String>,
    pub defeated_opponents: Vec<String>,
}

const fn faction_salt(faction: Faction) -> u32 {
    match faction {
        Faction::NorthernRealms => 1,
        Faction::Nilfgaard => 2,
        Faction::ScoiaTael => 3,
        Faction::Monsters => 4,
        Faction::Skellige => 5,
        Faction::Neutral => 6,
    }
}

impl DraftSession {
    #[must_use]
    pub fn new(seed: u32) -> Self {
        let mut factions = Faction::PLAYABLE.to_vec();
        let mut rng = Mulberry32::new(seed ^ 0x4452_4146);
        rng.shuffle(&mut factions);
        factions.truncate(DRAFT_CHOICES_PER_STEP);

        Self {
            schema_version: DRAFT_SCHEMA_VERSION,
            seed,
            phase: DraftPhase::PickFaction,
            faction_choices: factions,
            chosen_faction: None,
            leader_choices: Vec::new(),
            chosen_leader: None,
            pick_round: 0,
            total_picks: DRAFT_TOTAL_PICKS,
            card_choices: Vec::new(),
            picked_cards: Vec::new(),
            wins: 0,
            losses: 0,
            max_wins: DRAFT_MAX_WINS,
            max_losses: DRAFT_MAX_LOSSES,
            current_opponent_id: None,
            defeated_opponents: Vec::new(),
        }
    }

    pub fn choose_faction(
        &mut self,
        index: usize,
        catalog: &CardCatalog,
    ) -> Result<(), DraftError> {
        if self.phase != DraftPhase::PickFaction {
            return Err(DraftError::InvalidPhase);
        }
        let Some(&faction) = self.faction_choices.get(index) else {
            return Err(DraftError::InvalidChoice(index));
        };

        let mut leaders: Vec<CardDefId> = catalog
            .leaders_for_faction(faction)
            .into_iter()
            .map(|c| c.id)
            .collect();
        leaders.sort_unstable();
        if leaders.is_empty() {
            return Err(DraftError::CatalogEmpty);
        }

        let leader_seed = self
            .seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(faction_salt(faction).wrapping_mul(0x85EB_CA6B))
            ^ 0x4C45_4144;
        let mut rng = Mulberry32::new(leader_seed);
        rng.shuffle(&mut leaders);
        leaders.truncate(DRAFT_CHOICES_PER_STEP);

        self.chosen_faction = Some(faction);
        self.leader_choices = leaders;
        self.phase = DraftPhase::PickLeader;
        Ok(())
    }

    pub fn choose_leader(&mut self, index: usize, catalog: &CardCatalog) -> Result<(), DraftError> {
        if self.phase != DraftPhase::PickLeader {
            return Err(DraftError::InvalidPhase);
        }
        let Some(&leader_id) = self.leader_choices.get(index) else {
            return Err(DraftError::InvalidChoice(index));
        };
        let Some(faction) = self.chosen_faction else {
            return Err(DraftError::InvalidPhase);
        };

        let choices = Self::generate_card_choices(
            self.seed,
            faction,
            0,
            self.total_picks,
            &self.picked_cards,
            catalog,
        );
        if choices.is_empty() {
            return Err(DraftError::CatalogEmpty);
        }

        self.chosen_leader = Some(leader_id);
        self.pick_round = 0;
        self.card_choices = choices;
        self.phase = DraftPhase::PickCard;
        Ok(())
    }

    pub fn choose_card(&mut self, index: usize, catalog: &CardCatalog) -> Result<(), DraftError> {
        if self.phase != DraftPhase::PickCard {
            return Err(DraftError::InvalidPhase);
        }
        let Some(&card_id) = self.card_choices.get(index) else {
            return Err(DraftError::InvalidChoice(index));
        };
        let Some(faction) = self.chosen_faction else {
            return Err(DraftError::InvalidPhase);
        };
        let Some(leader) = self.chosen_leader else {
            return Err(DraftError::InvalidPhase);
        };

        let mut next_picked = self.picked_cards.clone();
        next_picked.push(card_id);

        if next_picked.len() >= usize::from(self.total_picks) {
            let deck = DeckList {
                faction,
                leader,
                cards: next_picked.clone(),
            };
            DeckValidator::validate(&deck, catalog, None).map_err(DraftError::InvalidDeck)?;
            self.picked_cards = next_picked;
            self.pick_round = self.total_picks;
            self.card_choices.clear();
            self.phase = DraftPhase::ReadyForMatch;
            return Ok(());
        }

        let next_round = u8::try_from(next_picked.len()).unwrap_or(self.total_picks);
        let next_choices = Self::generate_card_choices(
            self.seed,
            faction,
            next_round,
            self.total_picks,
            &next_picked,
            catalog,
        );
        if next_choices.is_empty() {
            return Err(DraftError::CatalogEmpty);
        }

        self.picked_cards = next_picked;
        self.pick_round = next_round;
        self.card_choices = next_choices;
        Ok(())
    }

    fn generate_card_choices(
        seed: u32,
        faction: Faction,
        round: u8,
        total_picks: u8,
        picked_cards: &[CardDefId],
        catalog: &CardCatalog,
    ) -> Vec<CardDefId> {
        let mut counts: BTreeMap<CardDefId, usize> = BTreeMap::new();
        let mut current_units = 0usize;
        let mut current_specials = 0usize;

        for &id in picked_cards {
            *counts.entry(id).or_insert(0) += 1;
            if let Some(card) = catalog.get(id) {
                match card.kind {
                    CardKind::Unit => current_units += 1,
                    CardKind::Special | CardKind::Weather => current_specials += 1,
                    CardKind::Leader | CardKind::Token => {}
                }
            }
        }

        let remaining_picks = usize::from(total_picks).saturating_sub(picked_cards.len());
        let units_needed = MIN_DECK_UNITS.saturating_sub(current_units);
        let must_be_unit = remaining_picks <= units_needed;
        let allow_special = !must_be_unit && current_specials < MAX_DECK_SPECIALS;

        let mut eligible: Vec<CardDefId> = catalog
            .cards()
            .iter()
            .filter(|card| {
                if !card.deckable || card.is_leader() || card.is_token() {
                    return false;
                }
                if card.faction != faction && card.faction != Faction::Neutral {
                    return false;
                }
                let taken = counts.get(&card.id).copied().unwrap_or(0);
                if taken >= usize::from(card.max_copies) {
                    return false;
                }
                match card.kind {
                    CardKind::Unit => true,
                    CardKind::Special | CardKind::Weather => allow_special,
                    CardKind::Leader | CardKind::Token => false,
                }
            })
            .map(|card| card.id)
            .collect();

        eligible.sort_unstable();
        if eligible.is_empty() {
            return eligible;
        }

        let pick_seed = seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(u32::from(round).wrapping_mul(0x85EB_CA6B))
            .wrapping_add(faction_salt(faction).wrapping_mul(0xC2B2_AE35))
            ^ 0x4341_5244;
        let mut rng = Mulberry32::new(pick_seed);
        rng.shuffle(&mut eligible);
        eligible.truncate(DRAFT_CHOICES_PER_STEP);
        eligible
    }

    #[must_use]
    pub fn deck(&self) -> Option<DeckList> {
        if !matches!(
            self.phase,
            DraftPhase::ReadyForMatch | DraftPhase::InMatch | DraftPhase::Completed
        ) {
            return None;
        }
        Some(DeckList {
            faction: self.chosen_faction?,
            leader: self.chosen_leader?,
            cards: self.picked_cards.clone(),
        })
    }

    pub fn next_opponent<'a>(&mut self, world: &'a WorldCatalog) -> Option<&'a NpcDef> {
        match self.phase {
            DraftPhase::InMatch => {
                if let Some(current_id) = self.current_opponent_id.as_deref()
                    && let Some(npc) = world.npc(current_id)
                {
                    return Some(npc);
                }
            }
            DraftPhase::ReadyForMatch => {
                if let Some(current_id) = self.current_opponent_id.as_deref()
                    && let Some(npc) = world.npc(current_id)
                {
                    self.phase = DraftPhase::InMatch;
                    return Some(npc);
                }
            }
            DraftPhase::PickFaction
            | DraftPhase::PickLeader
            | DraftPhase::PickCard
            | DraftPhase::Completed => return None,
        }

        let all_npcs = world.all_npcs();
        if all_npcs.is_empty() {
            return None;
        }

        let target_difficulty = match self.wins {
            0 => NpcDifficulty::Novice,
            1 => NpcDifficulty::Adept,
            2 | 3 => NpcDifficulty::Veteran,
            _ => NpcDifficulty::Master,
        };

        let is_unfought = |npc: &&NpcDef| !self.defeated_opponents.contains(&npc.id);

        let mut candidates: Vec<&NpcDef> = all_npcs
            .iter()
            .copied()
            .filter(|npc| is_unfought(npc) && npc.difficulty == target_difficulty)
            .collect();

        if candidates.is_empty() {
            candidates = all_npcs
                .iter()
                .copied()
                .filter(|npc| is_unfought(npc) && npc.difficulty >= target_difficulty)
                .collect();
        }
        if candidates.is_empty() {
            candidates = all_npcs.iter().copied().filter(is_unfought).collect();
        }
        if candidates.is_empty() {
            candidates = all_npcs
                .iter()
                .copied()
                .filter(|npc| npc.difficulty == target_difficulty)
                .collect();
        }
        if candidates.is_empty() {
            candidates = all_npcs;
        }

        candidates.sort_by(|a, b| a.id.cmp(&b.id));

        let match_index = u32::from(self.wins) + u32::from(self.losses);
        let opp_seed = self
            .seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(match_index.wrapping_mul(0xC2B2_AE35))
            .wrapping_add(u32::from(self.wins).wrapping_mul(0x27D4_EB2D))
            ^ 0x4F50_504F;
        let mut rng = Mulberry32::new(opp_seed);
        let chosen = candidates[rng.next_usize_bound(candidates.len())];

        self.current_opponent_id = Some(chosen.id.clone());
        self.phase = DraftPhase::InMatch;
        Some(chosen)
    }

    pub fn record_match_result(&mut self, won: bool) -> DraftPhase {
        if !matches!(self.phase, DraftPhase::InMatch | DraftPhase::ReadyForMatch) {
            return self.phase;
        }

        let opponent_id = self.current_opponent_id.take();
        if won {
            self.wins = self.wins.saturating_add(1);
            if let Some(id) = opponent_id
                && !self.defeated_opponents.contains(&id)
            {
                self.defeated_opponents.push(id);
            }
        } else {
            self.losses = self.losses.saturating_add(1);
        }

        if self.wins >= self.max_wins || self.losses >= self.max_losses {
            self.phase = DraftPhase::Completed;
        } else {
            self.phase = DraftPhase::ReadyForMatch;
        }
        self.phase
    }

    #[must_use]
    pub const fn medal(&self) -> DraftMedal {
        match self.wins {
            0 | 1 => DraftMedal::None,
            2 => DraftMedal::Bronze,
            3 => DraftMedal::Silver,
            4 => DraftMedal::Gold,
            _ => DraftMedal::Grandmaster,
        }
    }
}
