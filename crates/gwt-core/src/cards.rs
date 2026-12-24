// SPDX-License-Identifier: GPL-3.0-only
//! Canonical 185-card catalog, structured abilities, and strict Witcher 3 deck validation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::career::Inventory;
use crate::types::{ArtStyle, CardDefId, CardKind, CombatRow, Expansion, Faction, WeatherKind};

pub const CARD_SCHEMA_VERSION: u8 = 1;
pub const CANONICAL_TOTAL_CARDS: usize = 185;
pub const CANONICAL_LEADERS: usize = 22;
pub const CANONICAL_COLLECTIBLE_UNITS: usize = 150;
pub const CANONICAL_SPECIAL_AND_WEATHER: usize = 9;
pub const CANONICAL_TOKENS: usize = 4;
pub const MIN_DECK_UNITS: usize = 22;
pub const MAX_DECK_SPECIALS: usize = 10;

/// Exact 22 original Witcher 3 (Complete Edition) leader abilities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderAbility {
    // Northern Realms (5)
    FoltestKingOfTemeria,
    FoltestLordCommander,
    FoltestTheSiegemaster,
    FoltestTheSteelForged,
    FoltestSonOfMedell,
    // Nilfgaard (5)
    EmhyrHisImperialMajesty,
    EmhyrEmperorOfNilfgaard,
    EmhyrTheWhiteFlame,
    EmhyrTheRelentless,
    EmhyrInvaderOfTheNorth,
    // Scoia'tael (5)
    FrancescaPurebloodElf,
    FrancescaTheBeautiful,
    FrancescaDaisyOfTheValley,
    FrancescaQueenOfDolBlathanna,
    FrancescaHopeOfTheAenSeidhe,
    // Monsters (5)
    EredinCommanderOfTheRedRiders,
    EredinBringerOfDeath,
    EredinDestroyerOfWorlds,
    EredinKingOfTheWildHunt,
    EredinTheTreacherous,
    // Skellige (2)
    CrachAnCraite,
    KingBran,
}

impl LeaderAbility {
    /// Returns `true` for the 5 passive leaders that apply automatically and cannot be activated.
    #[must_use]
    pub const fn is_passive(self) -> bool {
        matches!(
            self,
            Self::EmhyrTheWhiteFlame
                | Self::EmhyrInvaderOfTheNorth
                | Self::FrancescaDaisyOfTheValley
                | Self::EredinTheTreacherous
                | Self::KingBran
        )
    }

    /// Returns the row if this leader places a leader Commander's Horn.
    #[must_use]
    pub const fn horn_row(self) -> Option<CombatRow> {
        match self {
            Self::EredinCommanderOfTheRedRiders => Some(CombatRow::Close),
            Self::FrancescaTheBeautiful => Some(CombatRow::Ranged),
            Self::FoltestTheSiegemaster => Some(CombatRow::Siege),
            _ => None,
        }
    }

    /// Returns the enemy row if this leader scorches a >=10 enemy row.
    #[must_use]
    pub const fn scorch_row(self) -> Option<CombatRow> {
        match self {
            Self::FrancescaQueenOfDolBlathanna => Some(CombatRow::Close),
            Self::FoltestSonOfMedell => Some(CombatRow::Ranged),
            Self::FoltestTheSteelForged => Some(CombatRow::Siege),
            _ => None,
        }
    }

    /// Returns the specific weather kind if this leader plays a fixed weather from deck.
    #[must_use]
    pub const fn fixed_deck_weather(self) -> Option<WeatherKind> {
        match self {
            Self::FrancescaPurebloodElf => Some(WeatherKind::Frost),
            Self::FoltestKingOfTemeria => Some(WeatherKind::Fog),
            Self::EmhyrHisImperialMajesty => Some(WeatherKind::Rain),
            _ => None,
        }
    }
}

/// Structured card ability enum matching `docs/03 §1.1`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum CardAbility {
    TightBond(String),
    MoraleBoost,
    Medic,
    Spy,
    Muster(String),
    Agile,
    UnitHorn,
    UnitMardroeme,
    ScorchGlobal,
    ScorchRow(CombatRow),
    Avenger(CardDefId),
    Berserker(CardDefId),
    Decoy,
    RowHorn,
    RowMardroeme,
    Weather(WeatherKind),
    Leader(LeaderAbility),
}

/// Canonical card definition record (`assets/data/cards.v1.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDef {
    pub id: CardDefId,
    pub slug: String,
    pub faction: Faction,
    pub kind: CardKind,
    pub rows: Vec<CombatRow>,
    pub base_strength: u8,
    pub is_hero: bool,
    pub max_copies: u8,
    pub deckable: bool,
    pub abilities: Vec<CardAbility>,
    pub art_style: ArtStyle,
    pub sprite_key: String,
    pub expansion: Expansion,
    /// Optional explicit muster group tag for non-mustering cards pulled by a one-way caller
    /// (e.g., `roach`, `shield_maiden`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muster_target_group: Option<String>,
    /// Marks one-way muster callers that pull others but are never pulled themselves
    /// (`arachas_behemoth`, `gaunter_odimm`, `cerys`, `geralt_of_rivia`, `cirilla`).
    #[serde(default)]
    pub one_way_muster: bool,
}

impl CardDef {
    #[must_use]
    pub fn is_unit(&self) -> bool {
        matches!(self.kind, CardKind::Unit | CardKind::Token)
    }

    #[must_use]
    pub fn is_token(&self) -> bool {
        self.kind == CardKind::Token
    }

    #[must_use]
    pub fn is_leader(&self) -> bool {
        self.kind == CardKind::Leader
    }

    #[must_use]
    pub fn is_special_or_weather(&self) -> bool {
        matches!(self.kind, CardKind::Special | CardKind::Weather)
    }

    #[must_use]
    pub fn is_decoy(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::Decoy))
    }

    #[must_use]
    pub fn is_agile(&self) -> bool {
        self.rows.len() > 1
            || self
                .abilities
                .iter()
                .any(|a| matches!(a, CardAbility::Agile))
    }

    #[must_use]
    pub fn has_spy(&self) -> bool {
        self.abilities.iter().any(|a| matches!(a, CardAbility::Spy))
    }

    #[must_use]
    pub fn has_medic(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::Medic))
    }

    #[must_use]
    pub fn has_morale_boost(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::MoraleBoost))
    }

    #[must_use]
    pub fn has_unit_horn(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::UnitHorn))
    }

    #[must_use]
    pub fn has_unit_mardroeme(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::UnitMardroeme))
    }

    #[must_use]
    pub fn has_row_horn(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::RowHorn))
    }

    #[must_use]
    pub fn has_row_mardroeme(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::RowMardroeme))
    }

    #[must_use]
    pub fn has_scorch_global(&self) -> bool {
        self.abilities
            .iter()
            .any(|a| matches!(a, CardAbility::ScorchGlobal))
    }

    #[must_use]
    pub fn scorch_row(&self) -> Option<CombatRow> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::ScorchRow(row) => Some(*row),
            _ => None,
        })
    }

    #[must_use]
    pub fn tight_bond_group(&self) -> Option<&str> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::TightBond(group) => Some(group.as_str()),
            _ => None,
        })
    }

    #[must_use]
    pub fn muster_group(&self) -> Option<&str> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::Muster(group) => Some(group.as_str()),
            _ => None,
        })
    }

    #[must_use]
    pub fn avenger_token(&self) -> Option<CardDefId> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::Avenger(id) => Some(*id),
            _ => None,
        })
    }

    #[must_use]
    pub fn berserker_token(&self) -> Option<CardDefId> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::Berserker(id) => Some(*id),
            _ => None,
        })
    }

    #[must_use]
    pub fn weather_kind(&self) -> Option<WeatherKind> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::Weather(kind) => Some(*kind),
            _ => None,
        })
    }

    #[must_use]
    pub fn leader_ability(&self) -> Option<LeaderAbility> {
        self.abilities.iter().find_map(|a| match a {
            CardAbility::Leader(ability) => Some(*ability),
            _ => None,
        })
    }

    /// True if this card is a valid target for `Decoy` on the battlefield
    /// (unit, non-hero, non-token, non-decoy).
    #[must_use]
    pub fn is_decoy_target(&self) -> bool {
        self.kind == CardKind::Unit && !self.is_hero && !self.is_decoy()
    }

    /// True if this card is a valid target for Medic / Emhyr: Relentless / Eredin: Bringer of Death
    /// (non-hero, non-special, non-weather, non-token unit).
    #[must_use]
    pub fn is_medic_candidate(&self) -> bool {
        self.kind == CardKind::Unit && !self.is_hero
    }

    /// True if this card is a valid candidate for Skellige's Round 3 graveyard revival
    /// (non-hero, non-special, non-spy, non-token unit).
    #[must_use]
    pub fn is_skellige_r3_candidate(&self) -> bool {
        self.is_medic_candidate() && !self.has_spy()
    }

    /// True if this card is eligible to be kept by the Monsters faction passive
    /// (non-hero, non-decoy unit — includes tokens like Bovine Defense Force and non-hero spies).
    #[must_use]
    pub fn is_monsters_keep_candidate(&self) -> bool {
        self.is_unit() && !self.is_hero && !self.is_decoy()
    }

    /// True if this card is one of the 4 canonical one-way muster callers that cannot be pulled back.
    #[must_use]
    pub fn is_one_way_muster_caller(&self) -> bool {
        self.one_way_muster
            || matches!(
                self.slug.as_str(),
                "arachas_behemoth"
                    | "gaunter_odimm"
                    | "cerys"
                    | "geralt_of_rivia"
                    | "cirilla_fiona_elen_riannon"
                    | "ciri"
            )
    }

    /// Determines whether `self` (in deck or hand) is pulled when `caller` is played via Muster.
    ///
    /// Enforces exact Witcher 3 bidirectional and one-way muster groups:
    /// - One-way: `Arachas Behemoth -> Arachas`, `Gaunter O'Dimm -> Darkness`,
    ///   `Cerys -> Clan Drummond Shield Maiden`, `Geralt / Ciri -> Roach`.
    /// - Bidirectional: Crones, Vampires, same-group Muster units (Nekker, Ghoul, Arachas, etc.).
    #[must_use]
    pub fn is_muster_pulled_by(&self, caller: &CardDef) -> bool {
        let Some(caller_group) = caller.muster_group() else {
            return false;
        };
        if self.is_one_way_muster_caller() {
            return false;
        }
        if let Some(target_group) = self.muster_target_group.as_deref() {
            return target_group == caller_group;
        }
        // Canonical fallback for non-mustering targets of one-way callers if target tag omitted
        if matches!(
            (caller_group, self.slug.as_str()),
            ("roach", "roach")
                | (
                    "shield_maiden" | "clan_drummond_shield_maiden",
                    "clan_drummond_shield_maiden"
                )
        ) {
            return true;
        }
        if let Some(my_group) = self.muster_group() {
            return my_group == caller_group;
        }
        false
    }
}

#[derive(Debug, Error)]
pub enum CardCatalogError {
    #[error("invalid cards JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported card catalog schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("duplicate card id {0}")]
    DuplicateId(CardDefId),
    #[error("duplicate card slug '{0}'")]
    DuplicateSlug(String),
    #[error("card {card_id} references missing token {token_id}")]
    MissingTokenReference {
        card_id: CardDefId,
        token_id: CardDefId,
    },
    #[error("canonical 185-card count mismatch: expected {expected}, found {actual} ({category})")]
    CanonicalCountMismatch {
        category: &'static str,
        expected: usize,
        actual: usize,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RawCardCatalog {
    schema_version: u8,
    cards: Vec<CardDef>,
}

/// Read-only in-memory catalog of card definitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardCatalog {
    schema_version: u8,
    cards: Vec<CardDef>,
    by_id: BTreeMap<CardDefId, usize>,
    by_slug: BTreeMap<String, CardDefId>,
}

impl CardCatalog {
    pub fn from_json_str(json: &str) -> Result<Self, CardCatalogError> {
        let raw: RawCardCatalog = serde_json::from_str(json)?;
        if raw.schema_version != CARD_SCHEMA_VERSION {
            return Err(CardCatalogError::UnsupportedSchemaVersion(
                raw.schema_version,
            ));
        }
        Self::from_cards(raw.cards)
    }

    pub fn from_cards(cards: Vec<CardDef>) -> Result<Self, CardCatalogError> {
        let mut by_id = BTreeMap::new();
        let mut by_slug = BTreeMap::new();
        for (idx, card) in cards.iter().enumerate() {
            if by_id.insert(card.id, idx).is_some() {
                return Err(CardCatalogError::DuplicateId(card.id));
            }
            if by_slug.insert(card.slug.clone(), card.id).is_some() {
                return Err(CardCatalogError::DuplicateSlug(card.slug.clone()));
            }
        }
        for card in &cards {
            if let Some(token_id) = card.avenger_token()
                && !by_id.contains_key(&token_id)
            {
                return Err(CardCatalogError::MissingTokenReference {
                    card_id: card.id,
                    token_id,
                });
            }
            if let Some(token_id) = card.berserker_token()
                && !by_id.contains_key(&token_id)
            {
                return Err(CardCatalogError::MissingTokenReference {
                    card_id: card.id,
                    token_id,
                });
            }
        }
        Ok(Self {
            schema_version: CARD_SCHEMA_VERSION,
            cards,
            by_id,
            by_slug,
        })
    }

    /// Strict audit verifying the full 185-card Witcher 3 Complete Edition breakdown.
    pub fn validate_canonical_185(&self) -> Result<(), CardCatalogError> {
        let check = |category: &'static str, expected: usize, actual: usize| {
            if actual != expected {
                Err(CardCatalogError::CanonicalCountMismatch {
                    category,
                    expected,
                    actual,
                })
            } else {
                Ok(())
            }
        };
        check("total", CANONICAL_TOTAL_CARDS, self.cards.len())?;
        let leaders = self.cards.iter().filter(|c| c.is_leader()).count();
        let units = self
            .cards
            .iter()
            .filter(|c| c.kind == CardKind::Unit)
            .count();
        let specials = self
            .cards
            .iter()
            .filter(|c| c.is_special_or_weather())
            .count();
        let tokens = self.cards.iter().filter(|c| c.is_token()).count();
        check("leaders", CANONICAL_LEADERS, leaders)?;
        check("collectible_units", CANONICAL_COLLECTIBLE_UNITS, units)?;
        check(
            "special_and_weather",
            CANONICAL_SPECIAL_AND_WEATHER,
            specials,
        )?;
        check("tokens", CANONICAL_TOKENS, tokens)?;
        Ok(())
    }

    #[must_use]
    pub const fn schema_version(&self) -> u8 {
        self.schema_version
    }

    #[must_use]
    pub fn cards(&self) -> &[CardDef] {
        &self.cards
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.cards.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    #[must_use]
    pub fn get(&self, id: CardDefId) -> Option<&CardDef> {
        self.by_id.get(&id).map(|&idx| &self.cards[idx])
    }

    #[must_use]
    pub fn get_by_slug(&self, slug: &str) -> Option<&CardDef> {
        let id = self.by_slug.get(slug)?;
        self.get(*id)
    }

    #[must_use]
    pub fn leaders_for_faction(&self, faction: Faction) -> Vec<&CardDef> {
        self.cards
            .iter()
            .filter(|c| c.is_leader() && c.faction == faction)
            .collect()
    }

    #[must_use]
    pub fn find_leader(&self, ability: LeaderAbility) -> Option<&CardDef> {
        self.cards
            .iter()
            .find(|c| c.leader_ability() == Some(ability))
    }

    #[must_use]
    pub fn find_weather(&self, kind: WeatherKind) -> Option<&CardDef> {
        self.cards.iter().find(|c| c.weather_kind() == Some(kind))
    }

    /// All collectible card IDs (excluding summoned tokens).
    #[must_use]
    pub fn collectible_ids(&self) -> BTreeSet<CardDefId> {
        self.cards
            .iter()
            .filter(|c| !c.is_token() && c.max_copies > 0)
            .map(|c| c.id)
            .collect()
    }
}

/// A constructed deck for one faction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckList {
    pub faction: Faction,
    pub leader: CardDefId,
    pub cards: Vec<CardDefId>,
}

/// Summary statistics for a validated deck.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckSummary {
    pub total_cards: usize,
    pub unit_cards: usize,
    pub hero_cards: usize,
    pub special_cards: usize,
    pub total_unit_strength: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum DeckValidationError {
    #[error("deck faction {0} is not a playable faction")]
    UnplayableFaction(Faction),
    #[error("leader card {0} does not exist in catalog")]
    UnknownLeader(CardDefId),
    #[error("card {0} is not a leader")]
    CardIsNotLeader(CardDefId),
    #[error("leader {leader} belongs to {leader_faction}, expected {deck_faction}")]
    LeaderFactionMismatch {
        leader: CardDefId,
        leader_faction: Faction,
        deck_faction: Faction,
    },
    #[error("card {0} does not exist in catalog")]
    UnknownCard(CardDefId),
    #[error("card {0} cannot be included in a deck")]
    CardNotDeckable(CardDefId),
    #[error("card {card} belongs to {card_faction}, not allowed in {deck_faction} deck")]
    CardFactionMismatch {
        card: CardDefId,
        card_faction: Faction,
        deck_faction: Faction,
    },
    #[error("card {card} exceeds max copies ({found} > {max_copies})")]
    ExceedsMaxCopies {
        card: CardDefId,
        found: usize,
        max_copies: u8,
    },
    #[error("deck has {found} unit cards, minimum is {MIN_DECK_UNITS}")]
    TooFewUnits { found: usize },
    #[error("deck has {found} special/weather cards, maximum is {MAX_DECK_SPECIALS}")]
    TooManySpecials { found: usize },
    #[error("leader {0} is not owned in career inventory")]
    LeaderNotOwned(CardDefId),
    #[error("card {card} requires {required} copies, only {owned} owned")]
    InsufficientInventory {
        card: CardDefId,
        required: usize,
        owned: u8,
    },
}

/// Strict Witcher 3 deck validator (`SPEC_CORE §1.2`).
pub struct DeckValidator;

impl DeckValidator {
    pub fn validate(
        deck: &DeckList,
        catalog: &CardCatalog,
        inventory: Option<&Inventory>,
    ) -> Result<DeckSummary, Vec<DeckValidationError>> {
        let mut errors = Vec::new();

        if !deck.faction.is_playable() {
            errors.push(DeckValidationError::UnplayableFaction(deck.faction));
        }

        match catalog.get(deck.leader) {
            None => errors.push(DeckValidationError::UnknownLeader(deck.leader)),
            Some(leader) => {
                if !leader.is_leader() {
                    errors.push(DeckValidationError::CardIsNotLeader(deck.leader));
                } else if leader.faction != deck.faction {
                    errors.push(DeckValidationError::LeaderFactionMismatch {
                        leader: deck.leader,
                        leader_faction: leader.faction,
                        deck_faction: deck.faction,
                    });
                }
            }
        }

        if let Some(inv) = inventory
            && inv.count(deck.leader) == 0
        {
            errors.push(DeckValidationError::LeaderNotOwned(deck.leader));
        }

        let mut counts: BTreeMap<CardDefId, usize> = BTreeMap::new();
        let mut unit_cards = 0usize;
        let mut hero_cards = 0usize;
        let mut special_cards = 0usize;
        let mut total_unit_strength = 0u32;

        for &card_id in &deck.cards {
            *counts.entry(card_id).or_insert(0) += 1;
            match catalog.get(card_id) {
                None => errors.push(DeckValidationError::UnknownCard(card_id)),
                Some(card) => {
                    if !card.deckable || card.is_leader() || card.is_token() {
                        errors.push(DeckValidationError::CardNotDeckable(card_id));
                        continue;
                    }
                    if card.faction != deck.faction && card.faction != Faction::Neutral {
                        errors.push(DeckValidationError::CardFactionMismatch {
                            card: card_id,
                            card_faction: card.faction,
                            deck_faction: deck.faction,
                        });
                    }
                    match card.kind {
                        CardKind::Unit => {
                            unit_cards += 1;
                            if card.is_hero {
                                hero_cards += 1;
                            }
                            total_unit_strength += u32::from(card.base_strength);
                        }
                        CardKind::Special | CardKind::Weather => {
                            special_cards += 1;
                        }
                        CardKind::Leader | CardKind::Token => {}
                    }
                }
            }
        }

        for (card_id, found) in counts {
            if let Some(card) = catalog.get(card_id)
                && found > usize::from(card.max_copies)
            {
                errors.push(DeckValidationError::ExceedsMaxCopies {
                    card: card_id,
                    found,
                    max_copies: card.max_copies,
                });
            }
            if let Some(inv) = inventory {
                let owned = inv.count(card_id);
                if found > usize::from(owned) {
                    errors.push(DeckValidationError::InsufficientInventory {
                        card: card_id,
                        required: found,
                        owned,
                    });
                }
            }
        }

        if unit_cards < MIN_DECK_UNITS {
            errors.push(DeckValidationError::TooFewUnits { found: unit_cards });
        }
        if special_cards > MAX_DECK_SPECIALS {
            errors.push(DeckValidationError::TooManySpecials {
                found: special_cards,
            });
        }

        if errors.is_empty() {
            Ok(DeckSummary {
                total_cards: deck.cards.len(),
                unit_cards,
                hero_cards,
                special_cards,
                total_unit_strength,
            })
        } else {
            Err(errors)
        }
    }
}
