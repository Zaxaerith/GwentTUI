// SPDX-License-Identifier: GPL-3.0-only
//! Pure deterministic 6-step Witcher 3 strength recalculation pipeline (`SPEC_CORE §2`).

use serde::{Deserialize, Serialize};

use crate::cards::CardCatalog;
use crate::state::MatchState;
use crate::types::{CardDefId, CardInstance, CardInstanceId, CombatRow, RowSlotKind, Side};

/// Step-by-step strength breakdown for a single card on a combat row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardStrengthBreakdown {
    pub instance_id: CardInstanceId,
    pub def_id: CardDefId,
    pub base: u16,
    pub after_weather: u16,
    pub after_spy_double: u16,
    pub after_tight_bond: u16,
    pub after_morale: u16,
    pub final_strength: u16,
    pub is_hero: bool,
    pub is_decoy: bool,
    pub weathered: bool,
    pub king_bran_halved: bool,
    pub spy_doubled: bool,
    pub bond_multiplier: u16,
    pub morale_bonus: u16,
    pub horn_doubled: bool,
}

/// Strength summary for one combat row of one side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowStrengthSummary {
    pub row: CombatRow,
    pub weathered: bool,
    pub has_row_horn: bool,
    pub has_mardroeme: bool,
    pub total: u32,
    pub cards: Vec<CardStrengthBreakdown>,
}

/// Full board strength calculation result for both players.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardStrengthSummary {
    pub sides: [[RowStrengthSummary; 3]; 2],
    pub totals: [u32; 2],
}

impl BoardStrengthSummary {
    #[must_use]
    pub fn row(&self, side: Side, row: CombatRow) -> &RowStrengthSummary {
        &self.sides[side.index()][row.index()]
    }

    #[must_use]
    pub const fn side_total(&self, side: Side) -> u32 {
        self.totals[side.index()]
    }

    #[must_use]
    pub fn card_strength(&self, side: Side, row: CombatRow, slot: usize) -> Option<u16> {
        self.row(side, row)
            .cards
            .get(slot)
            .map(|entry| entry.final_strength)
    }

    #[must_use]
    pub fn instance_strength(
        &self,
        side: Side,
        row: CombatRow,
        instance_id: CardInstanceId,
    ) -> Option<u16> {
        self.row(side, row)
            .cards
            .iter()
            .find(|entry| entry.instance_id == instance_id)
            .map(|entry| entry.final_strength)
    }
}

/// Computes exact modified strengths for a single combat row following `SPEC_CORE §2`:
///
/// 1. Decoy placeholder short-circuit -> 0
/// 2. Hero absolute immunity short-circuit -> `base_strength`
/// 3. Weather (`King Bran`: `max(1, floor(base / 2))`, otherwise `1`; `0` stays `0`)
/// 4. `Eredin: The Treacherous` (all non-hero spies x2)
/// 5. Tight Bond (`x k` for `k` matching non-hero bonded units in row)
/// 6. Morale Boost (`+1` per other morale booster in row, including morale heroes)
/// 7. Commander's Horn (row horn doubles all non-hero units without stacking with unit horns;
///    otherwise unit horns double all other non-hero units, and double each other only if >= 2)
#[must_use]
pub fn compute_row_strengths(
    cards: &[CardInstance],
    catalog: &CardCatalog,
    weathered: bool,
    has_row_horn: bool,
    double_spies: bool,
    half_weather: bool,
) -> Vec<CardStrengthBreakdown> {
    let mut results = Vec::with_capacity(cards.len());

    // Pre-count Morale Boost providers (including heroes like Isengrim / Milva; excluding decoys)
    let morale_count: usize = cards
        .iter()
        .filter(|inst| {
            catalog
                .get(inst.def_id)
                .is_some_and(|def| !def.is_decoy() && def.has_morale_boost())
        })
        .count();

    // Pre-count Unit Horn providers (Dandelion, Draig Bon-Dhu)
    let unit_horn_count: usize = cards
        .iter()
        .filter(|inst| {
            catalog
                .get(inst.def_id)
                .is_some_and(|def| !def.is_decoy() && def.has_unit_horn())
        })
        .count();

    for inst in cards {
        let Some(def) = catalog.get(inst.def_id) else {
            results.push(CardStrengthBreakdown {
                instance_id: inst.id,
                def_id: inst.def_id,
                base: 0,
                after_weather: 0,
                after_spy_double: 0,
                after_tight_bond: 0,
                after_morale: 0,
                final_strength: 0,
                is_hero: false,
                is_decoy: true,
                weathered,
                king_bran_halved: false,
                spy_doubled: false,
                bond_multiplier: 1,
                morale_bonus: 0,
                horn_doubled: false,
            });
            continue;
        };

        // Step 0a: Decoy / non-unit placeholder short-circuit
        if def.is_decoy() || !def.is_unit() {
            results.push(CardStrengthBreakdown {
                instance_id: inst.id,
                def_id: inst.def_id,
                base: 0,
                after_weather: 0,
                after_spy_double: 0,
                after_tight_bond: 0,
                after_morale: 0,
                final_strength: 0,
                is_hero: false,
                is_decoy: true,
                weathered,
                king_bran_halved: false,
                spy_doubled: false,
                bond_multiplier: 1,
                morale_bonus: 0,
                horn_doubled: false,
            });
            continue;
        }

        let base = u16::from(def.base_strength);

        // Step 0b: Hero absolute immunity short-circuit
        if def.is_hero {
            results.push(CardStrengthBreakdown {
                instance_id: inst.id,
                def_id: inst.def_id,
                base,
                after_weather: base,
                after_spy_double: base,
                after_tight_bond: base,
                after_morale: base,
                final_strength: base,
                is_hero: true,
                is_decoy: false,
                weathered,
                king_bran_halved: false,
                spy_doubled: false,
                bond_multiplier: 1,
                morale_bonus: 0,
                horn_doubled: false,
            });
            continue;
        }

        // Step 1: Weather degradation
        let mut king_bran_halved = false;
        let after_weather = if weathered && base > 1 {
            if half_weather {
                king_bran_halved = true;
                (base / 2).max(1)
            } else {
                1
            }
        } else {
            base
        };

        // Step 2: Eredin: The Treacherous (spy x2)
        let spy_doubled = double_spies && def.has_spy();
        let after_spy_double = if spy_doubled {
            after_weather.saturating_mul(2)
        } else {
            after_weather
        };

        // Step 3: Tight Bond (linear x k)
        let bond_multiplier: u16 = if let Some(group) = def.tight_bond_group() {
            let count = cards
                .iter()
                .filter(|other| {
                    catalog.get(other.def_id).is_some_and(|other_def| {
                        other_def.is_unit()
                            && !other_def.is_hero
                            && !other_def.is_decoy()
                            && other_def.tight_bond_group() == Some(group)
                    })
                })
                .count();
            u16::try_from(count.max(1)).unwrap_or(u16::MAX)
        } else {
            1
        };
        let after_tight_bond = after_spy_double.saturating_mul(bond_multiplier);

        // Step 4: Morale Boost (+1 per other morale booster in row)
        let other_morale = if def.has_morale_boost() {
            morale_count.saturating_sub(1)
        } else {
            morale_count
        };
        let morale_bonus = u16::try_from(other_morale).unwrap_or(u16::MAX);
        let after_morale = after_tight_bond.saturating_add(morale_bonus);

        // Step 5: Commander's Horn (row horn or unit horn, non-stacking x2)
        let horn_doubled = if has_row_horn {
            true
        } else if unit_horn_count > 0 {
            if def.has_unit_horn() {
                unit_horn_count > 1
            } else {
                true
            }
        } else {
            false
        };
        let final_strength = if horn_doubled {
            after_morale.saturating_mul(2)
        } else {
            after_morale
        };

        results.push(CardStrengthBreakdown {
            instance_id: inst.id,
            def_id: inst.def_id,
            base,
            after_weather,
            after_spy_double,
            after_tight_bond,
            after_morale,
            final_strength,
            is_hero: false,
            is_decoy: false,
            weathered,
            king_bran_halved,
            spy_doubled,
            bond_multiplier,
            morale_bonus,
            horn_doubled,
        });
    }

    results
}

/// Pure board strength recalculation across all 6 combat rows for both sides.
#[must_use]
pub fn recalculate_board(state: &MatchState, catalog: &CardCatalog) -> BoardStrengthSummary {
    let double_spies = state.is_treacherous_active();

    let compute_side = |side: Side| -> ([RowStrengthSummary; 3], u32) {
        let half_weather = state.is_king_bran_active(side);
        let rows: [RowStrengthSummary; 3] = CombatRow::ALL.map(|row| {
            let row_state = state.board.row(side, row);
            let weathered = state.board.is_row_weathered(row);
            let has_row_horn = row_state
                .slot
                .as_ref()
                .is_some_and(|slot| slot.kind() == RowSlotKind::Horn);
            let has_mardroeme = state.board.has_mardroeme(side, row, catalog);
            let cards = compute_row_strengths(
                &row_state.units,
                catalog,
                weathered,
                has_row_horn,
                double_spies,
                half_weather,
            );
            let total: u32 = cards.iter().map(|c| u32::from(c.final_strength)).sum();
            RowStrengthSummary {
                row,
                weathered,
                has_row_horn,
                has_mardroeme,
                total,
                cards,
            }
        });
        let total: u32 = rows.iter().map(|r| r.total).sum();
        (rows, total)
    };

    let (p1_rows, p1_total) = compute_side(Side::P1);
    let (p2_rows, p2_total) = compute_side(Side::P2);

    BoardStrengthSummary {
        sides: [p1_rows, p2_rows],
        totals: [p1_total, p2_total],
    }
}
