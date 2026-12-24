// SPDX-License-Identifier: GPL-3.0-only
//! Continent world catalog: 6 regions, 22 settlements, 72 NPCs, shops, dual 4-round tournaments, and map anchors.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::DeckList;
use crate::types::{CardDefId, Faction};

pub const WORLD_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NpcRole {
    TutorialMentor,
    QuestBoss,
    Merchant,
    TournamentContender,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NpcDifficulty {
    Novice,
    Adept,
    Veteran,
    Master,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RandomPoolKind {
    BaseRandom,
    SkelligeRandom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TournamentId {
    PassifloraHighStakes,
    BeauclairTournament,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UnlockRule {
    Initial,
    DefeatNpc { npc_id: String },
    RegionWins { region_id: String, min_wins: u16 },
    TotalWins { min_wins: u16 },
    CompleteTournament { tournament_id: TournamentId },
    AnyOf { rules: Vec<UnlockRule> },
    AllOf { rules: Vec<UnlockRule> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapAnchor {
    pub x: u16,
    pub y: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettlementDef {
    pub id: String,
    pub region_id: String,
    pub name_key: String,
    #[serde(default)]
    pub anchor: Option<MapAnchor>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcDef {
    pub id: String,
    pub name_key: String,
    pub region_id: String,
    pub settlement_id: String,
    pub role: NpcRole,
    pub faction: Faction,
    pub difficulty: NpcDifficulty,
    pub deck: DeckList,
    pub crown_reward: u32,
    #[serde(default)]
    pub guaranteed_drop: Option<CardDefId>,
    #[serde(default)]
    pub random_pool: Option<RandomPoolKind>,
    #[serde(default)]
    pub quest_line: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShopOffer {
    pub id: String,
    pub region_id: String,
    pub settlement_id: String,
    pub merchant_id: String,
    pub card_def_id: CardDefId,
    pub price: u32,
    pub stock: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TournamentRoundDef {
    pub round_index: u8,
    pub npc_id: String,
    #[serde(default)]
    pub reward_card: Option<CardDefId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TournamentDef {
    pub id: TournamentId,
    pub name_key: String,
    pub region_id: String,
    pub entry_fee: u32,
    #[serde(default)]
    pub forced_faction: Option<Faction>,
    pub rounds: Vec<TournamentRoundDef>,
    pub prize_crowns: u32,
    #[serde(default)]
    pub trophy_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionDef {
    pub id: String,
    pub name_key: String,
    pub unlock: UnlockRule,
    pub anchor: MapAnchor,
    pub settlements: Vec<SettlementDef>,
    pub npcs: Vec<NpcDef>,
}

#[derive(Debug, Error)]
pub enum WorldCatalogError {
    #[error("invalid world JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported world schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("duplicate region id '{0}'")]
    DuplicateRegion(String),
    #[error("duplicate npc id '{0}'")]
    DuplicateNpc(String),
    #[error("duplicate shop offer id '{0}'")]
    DuplicateShopOffer(String),
    #[error("tournament '{0:?}' references missing npc '{1}'")]
    MissingTournamentNpc(TournamentId, String),
}

/// Complete Continent world definition loaded from `assets/data/world.v1.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldCatalog {
    pub schema_version: u8,
    pub regions: Vec<RegionDef>,
    #[serde(default)]
    pub shops: Vec<ShopOffer>,
    #[serde(default)]
    pub tournaments: Vec<TournamentDef>,
    #[serde(default)]
    pub base_random_pool: Vec<CardDefId>,
    #[serde(default)]
    pub skellige_random_pool: Vec<CardDefId>,
}

impl WorldCatalog {
    pub fn from_json_str(json: &str) -> Result<Self, WorldCatalogError> {
        let world: Self = serde_json::from_str(json)?;
        if world.schema_version != WORLD_SCHEMA_VERSION {
            return Err(WorldCatalogError::UnsupportedSchemaVersion(
                world.schema_version,
            ));
        }
        world.validate()?;
        Ok(world)
    }

    pub fn validate(&self) -> Result<(), WorldCatalogError> {
        let mut region_ids = BTreeSet::new();
        let mut npc_ids = BTreeSet::new();
        for region in &self.regions {
            if !region_ids.insert(region.id.clone()) {
                return Err(WorldCatalogError::DuplicateRegion(region.id.clone()));
            }
            for npc in &region.npcs {
                if !npc_ids.insert(npc.id.clone()) {
                    return Err(WorldCatalogError::DuplicateNpc(npc.id.clone()));
                }
            }
        }
        let mut shop_ids = BTreeSet::new();
        for offer in &self.shops {
            if !shop_ids.insert(offer.id.clone()) {
                return Err(WorldCatalogError::DuplicateShopOffer(offer.id.clone()));
            }
        }
        for tournament in &self.tournaments {
            for round in &tournament.rounds {
                if !npc_ids.contains(&round.npc_id) {
                    return Err(WorldCatalogError::MissingTournamentNpc(
                        tournament.id,
                        round.npc_id.clone(),
                    ));
                }
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn region(&self, id: &str) -> Option<&RegionDef> {
        self.regions.iter().find(|r| r.id == id)
    }

    #[must_use]
    pub fn npc(&self, id: &str) -> Option<&NpcDef> {
        self.regions
            .iter()
            .flat_map(|r| &r.npcs)
            .find(|n| n.id == id)
    }

    #[must_use]
    pub fn all_npcs(&self) -> Vec<&NpcDef> {
        self.regions.iter().flat_map(|r| &r.npcs).collect()
    }

    #[must_use]
    pub fn shop_offer(&self, id: &str) -> Option<&ShopOffer> {
        self.shops.iter().find(|o| o.id == id)
    }

    #[must_use]
    pub fn shops_in_region(&self, region_id: &str) -> Vec<&ShopOffer> {
        self.shops
            .iter()
            .filter(|o| o.region_id == region_id)
            .collect()
    }

    #[must_use]
    pub fn tournament(&self, id: TournamentId) -> Option<&TournamentDef> {
        self.tournaments.iter().find(|t| t.id == id)
    }

    /// Collects the region-attributed guaranteed card drops per region ID.
    #[must_use]
    pub fn region_drop_map(&self) -> BTreeMap<String, Vec<CardDefId>> {
        let mut map: BTreeMap<String, Vec<CardDefId>> = BTreeMap::new();
        for region in &self.regions {
            let entry = map.entry(region.id.clone()).or_default();
            for npc in &region.npcs {
                if let Some(card_id) = npc.guaranteed_drop {
                    entry.push(card_id);
                }
            }
        }
        for tournament in &self.tournaments {
            let entry = map.entry(tournament.region_id.clone()).or_default();
            for round in &tournament.rounds {
                if let Some(card_id) = round.reward_card {
                    entry.push(card_id);
                }
            }
        }
        map
    }
}
