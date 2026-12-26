// SPDX-License-Identifier: GPL-3.0-only
//! Portable `gwd1:` deck codes, named deck slots, and deck tactical analytics.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{CardCatalog, DeckList, DeckValidationError, DeckValidator};
use crate::types::{CardDefId, CardKind, CombatRow, Faction};

pub const DECK_CODE_PREFIX: &str = "gwd1:";
pub const NAMED_DECK_SLOTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedDeckSlot {
    pub name: String,
    pub deck: DeckList,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DeckCodeError {
    #[error("missing or unsupported deck code prefix (expected 'gwd1:')")]
    InvalidPrefix,
    #[error("invalid deck code format: {0}")]
    InvalidFormat(String),
    #[error("unknown playable faction code '{0}'")]
    UnknownFaction(String),
    #[error("unknown card def id {0}")]
    UnknownCard(u16),
    #[error("invalid card copy count {1} for card id {0}")]
    InvalidCount(u16, u8),
    #[error("decoded deck failed Witcher 3 deck validation: {0:?}")]
    Validation(Vec<DeckValidationError>),
}

fn parse_playable_faction_code(code: &str) -> Result<Faction, DeckCodeError> {
    match code {
        "NR" => Ok(Faction::NorthernRealms),
        "NG" => Ok(Faction::Nilfgaard),
        "ST" => Ok(Faction::ScoiaTael),
        "MO" => Ok(Faction::Monsters),
        "SK" => Ok(Faction::Skellige),
        other => Err(DeckCodeError::UnknownFaction(other.to_string())),
    }
}

fn parse_ascii_u16(input: &str, field: &str) -> Result<u16, DeckCodeError> {
    if input.is_empty() || !input.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DeckCodeError::InvalidFormat(format!(
            "invalid {field} '{input}'"
        )));
    }
    input
        .parse::<u16>()
        .map_err(|_| DeckCodeError::InvalidFormat(format!("invalid {field} '{input}'")))
}

fn parse_ascii_u8(input: &str, field: &str) -> Result<u8, DeckCodeError> {
    if input.is_empty() || !input.bytes().all(|b| b.is_ascii_digit()) {
        return Err(DeckCodeError::InvalidFormat(format!(
            "invalid {field} '{input}'"
        )));
    }
    input
        .parse::<u8>()
        .map_err(|_| DeckCodeError::InvalidFormat(format!("invalid {field} '{input}'")))
}

/// Canonical compact format: `gwd1:<NR|NG|ST|MO|SK>|<leader_id>|<card_id>x<count>,...`
/// Cards are sorted ascending by `card_id` and deduplicated; validated via
/// `DeckValidator::validate(deck, catalog, None)`.
pub fn encode_deck_code(deck: &DeckList, catalog: &CardCatalog) -> Result<String, DeckCodeError> {
    DeckValidator::validate(deck, catalog, None).map_err(DeckCodeError::Validation)?;

    let mut counts: BTreeMap<CardDefId, usize> = BTreeMap::new();
    for &card_id in &deck.cards {
        *counts.entry(card_id).or_insert(0) += 1;
    }

    let cards_part = counts
        .into_iter()
        .map(|(card_id, count)| format!("{}x{count}", card_id.0))
        .collect::<Vec<_>>()
        .join(",");

    Ok(format!(
        "{DECK_CODE_PREFIX}{}|{}|{cards_part}",
        deck.faction.code(),
        deck.leader.0
    ))
}

/// Strictly parses a `gwd1:` deck code and re-validates the resulting deck under
/// canonical Witcher 3 rules.
pub fn decode_deck_code(code: &str, catalog: &CardCatalog) -> Result<DeckList, DeckCodeError> {
    let payload = code
        .trim()
        .strip_prefix(DECK_CODE_PREFIX)
        .ok_or(DeckCodeError::InvalidPrefix)?;

    let mut sections = payload.split('|');
    let faction_str = sections
        .next()
        .ok_or_else(|| DeckCodeError::InvalidFormat("missing faction code".into()))?;
    let leader_str = sections
        .next()
        .ok_or_else(|| DeckCodeError::InvalidFormat("missing leader id".into()))?;
    let cards_str = sections
        .next()
        .ok_or_else(|| DeckCodeError::InvalidFormat("missing card list".into()))?;
    if sections.next().is_some() {
        return Err(DeckCodeError::InvalidFormat(
            "unexpected extra '|' delimiter".into(),
        ));
    }

    let faction = parse_playable_faction_code(faction_str)?;
    let leader = CardDefId(parse_ascii_u16(leader_str, "leader id")?);

    if cards_str.is_empty() {
        return Err(DeckCodeError::InvalidFormat("empty card list".into()));
    }

    let mut seen_ids = BTreeSet::new();
    let mut cards = Vec::new();

    for entry in cards_str.split(',') {
        let Some((id_str, count_str)) = entry.split_once('x') else {
            return Err(DeckCodeError::InvalidFormat(format!(
                "expected '<card_id>x<count>', found '{entry}'"
            )));
        };
        let raw_id = parse_ascii_u16(id_str, "card id")?;
        let count = parse_ascii_u8(count_str, "card count")?;
        if count == 0 {
            return Err(DeckCodeError::InvalidCount(raw_id, 0));
        }

        let card_id = CardDefId(raw_id);
        if !seen_ids.insert(card_id) {
            return Err(DeckCodeError::InvalidFormat(format!(
                "duplicate card id {raw_id}"
            )));
        }
        if catalog.get(card_id).is_none() {
            return Err(DeckCodeError::UnknownCard(raw_id));
        }

        cards.extend(std::iter::repeat_n(card_id, usize::from(count)));
    }

    let deck = DeckList {
        faction,
        leader,
        cards,
    };
    DeckValidator::validate(&deck, catalog, None).map_err(DeckCodeError::Validation)?;
    Ok(deck)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusterRisk {
    pub group: String,
    pub copies_in_deck: usize,
    pub card_ids: Vec<CardDefId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckAnalytics {
    pub total_cards: usize,
    pub unit_count: usize,
    pub special_count: usize,
    pub hero_count: usize,
    pub total_base_strength: u32,
    /// Mean unit base strength scaled by 10 (e.g. `64` == `6.4`) for deterministic `Eq`.
    pub avg_unit_strength_x10: u32,
    pub close_units: usize,
    pub ranged_units: usize,
    pub siege_units: usize,
    pub agile_units: usize,
    pub close_strength: u32,
    pub ranged_strength: u32,
    pub siege_strength: u32,
    pub spy_count: usize,
    pub medic_count: usize,
    pub decoy_count: usize,
    pub horn_count: usize,
    pub scorch_count: usize,
    pub weather_count: usize,
    pub tight_bond_count: usize,
    /// Muster groups with >= 2 mutually-pulled copies in deck (mulligan brick risk).
    pub muster_risks: Vec<MusterRisk>,
}

/// Computes deterministic tactical curve, row distribution, ability counts, and
/// mutual-Muster mulligan brick risks for `deck`.
///
/// Agile units are tallied exclusively in `agile_units` (avoiding double-counting
/// single-row unit totals, so `close_units + ranged_units + siege_units + agile_units == unit_count`),
/// while their base strength is attributed to their primary combat row (`rows[0]`) so that
/// `close_strength + ranged_strength + siege_strength == total_base_strength`.
#[must_use]
pub fn analyze_deck(deck: &DeckList, catalog: &CardCatalog) -> DeckAnalytics {
    let mut analytics = DeckAnalytics {
        total_cards: deck.cards.len(),
        ..DeckAnalytics::default()
    };

    let mut muster_groups: BTreeMap<String, (usize, BTreeSet<CardDefId>)> = BTreeMap::new();

    for &card_id in &deck.cards {
        let Some(card) = catalog.get(card_id) else {
            continue;
        };

        if card.is_unit() {
            analytics.unit_count += 1;
            if card.is_hero {
                analytics.hero_count += 1;
            }
            let strength = u32::from(card.base_strength);
            analytics.total_base_strength += strength;

            if card.is_agile() {
                analytics.agile_units += 1;
                if let Some(&primary_row) = card.rows.first() {
                    match primary_row {
                        CombatRow::Close => analytics.close_strength += strength,
                        CombatRow::Ranged => analytics.ranged_strength += strength,
                        CombatRow::Siege => analytics.siege_strength += strength,
                    }
                }
            } else if let Some(&row) = card.rows.first() {
                match row {
                    CombatRow::Close => {
                        analytics.close_units += 1;
                        analytics.close_strength += strength;
                    }
                    CombatRow::Ranged => {
                        analytics.ranged_units += 1;
                        analytics.ranged_strength += strength;
                    }
                    CombatRow::Siege => {
                        analytics.siege_units += 1;
                        analytics.siege_strength += strength;
                    }
                }
            }
        } else if card.is_special_or_weather() {
            analytics.special_count += 1;
        }

        if card.has_spy() {
            analytics.spy_count += 1;
        }
        if card.has_medic() {
            analytics.medic_count += 1;
        }
        if card.is_decoy() {
            analytics.decoy_count += 1;
        }
        if card.has_row_horn() || card.has_unit_horn() {
            analytics.horn_count += 1;
        }
        if card.has_scorch_global() || card.scorch_row().is_some() {
            analytics.scorch_count += 1;
        }
        if card.kind == CardKind::Weather || card.weather_kind().is_some() {
            analytics.weather_count += 1;
        }
        if card.tight_bond_group().is_some() {
            analytics.tight_bond_count += 1;
        }

        if !card.is_one_way_muster_caller()
            && let Some(group) = card.muster_group()
        {
            let entry = muster_groups.entry(group.to_string()).or_default();
            entry.0 += 1;
            entry.1.insert(card.id);
        }
    }

    if let Ok(units) = u32::try_from(analytics.unit_count)
        && units > 0
    {
        analytics.avg_unit_strength_x10 = analytics.total_base_strength.saturating_mul(10) / units;
    }

    analytics.muster_risks = muster_groups
        .into_iter()
        .filter(|(_, (copies, _))| *copies >= 2)
        .map(|(group, (copies_in_deck, ids))| MusterRisk {
            group,
            copies_in_deck,
            card_ids: ids.into_iter().collect(),
        })
        .collect();

    analytics
}
