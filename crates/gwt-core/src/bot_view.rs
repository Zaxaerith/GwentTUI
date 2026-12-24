// SPDX-License-Identifier: GPL-3.0-only
//! Zero-leak public projection (`BotView`) strictly isolating hidden opponent hand,
//! deck ordering, and PRNG state from AI and external `GWI v1` engines (`ADR-008`, `P24`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::{CardCatalog, LeaderAbility};
use crate::state::{
    LeaderUnavailableReason, MatchPhase, MatchState, PendingEffect, PlayerAction, RoundRecord,
    RowSlot,
};
use crate::types::{
    CardDefId, CardInstance, CardInstanceId, CombatRow, Faction, RowSlotKind, Side, WeatherKind,
};

/// Publicly visible active weather entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleWeather {
    pub def_id: CardDefId,
    pub owner: Side,
    pub kind: WeatherKind,
}

/// Publicly visible row special slot state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleRowSlot {
    pub kind: RowSlotKind,
    pub from_leader: bool,
    pub def_id: Option<CardDefId>,
}

/// Publicly visible card standing on a combat row, with its calculated strength.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleCard {
    pub instance_id: CardInstanceId,
    pub def_id: CardDefId,
    pub base_strength: u16,
    pub effective_strength: u16,
    pub is_hero: bool,
    pub is_decoy: bool,
}

/// Publicly visible combat row state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleRow {
    pub row: CombatRow,
    pub slot: Option<VisibleRowSlot>,
    pub weathered: bool,
    pub total: u32,
    pub cards: Vec<VisibleCard>,
}

/// Publicly visible leader status.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderPublicState {
    pub def_id: CardDefId,
    pub ability: LeaderAbility,
    pub used: bool,
    pub disabled: bool,
    pub available_now: bool,
    pub unavailable_reason: Option<LeaderUnavailableReason>,
}

/// Sanitized projection of the top of `pending_stack` (never leaks private opponent state).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VisiblePendingEffect {
    ScoiaTaelFirstTurn,
    Mulligan {
        remaining: u8,
    },
    ChooseAgileRow {
        card_def_id: CardDefId,
        allowed_rows: Vec<CombatRow>,
    },
    ChooseRowSlot {
        slot_kind: RowSlotKind,
        open_rows: Vec<CombatRow>,
    },
    ChooseDecoyTarget,
    ChooseMedicTarget {
        chain_depth: u8,
    },
    ChooseGraveyardToHand {
        source_side: Side,
    },
    ChooseDiscardCards {
        remaining: u8,
        then_draw_from_deck: bool,
    },
    ChooseDeckCard {
        distinct_options: Vec<CardDefId>,
    },
    ChooseDeckWeather {
        distinct_options: Vec<CardDefId>,
    },
    AcknowledgeRevealedHand {
        revealed: Vec<CardDefId>,
    },
    /// Opponent is resolving a private/interactive step; exposes only coarse category.
    OpponentChoosing {
        stage: String,
    },
}

/// Strict zero-leak view of `MatchState` from a single player's legal perspective.
///
/// Invariants:
/// - Contains ONLY `side`'s own hand and unordered remaining deck counts (`BTreeMap`, never order).
/// - Contains ONLY opponent's hand count, deck count, and legally observed cards (`opp_known_hand`).
/// - Contains NO PRNG state, NO seed, NO opponent hidden cards, NO deck order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BotView {
    pub side: Side,
    pub phase: MatchPhase,
    pub round: u8,
    pub active_side: Side,
    pub round_starter: Side,
    pub ply: u32,
    pub gems: [u8; 2],
    pub passed: [bool; 2],
    pub factions: [Faction; 2],
    pub leaders: [LeaderPublicState; 2],
    pub weather: Vec<VisibleWeather>,
    pub rows: [[VisibleRow; 3]; 2],
    pub totals: [u32; 2],
    pub graveyards: [Vec<CardDefId>; 2],
    pub my_hand: Vec<CardInstance>,
    /// Unordered multiset of `side`'s remaining deck (card definition -> count).
    pub my_deck_counts: BTreeMap<CardDefId, u8>,
    pub my_deck_len: usize,
    pub opp_hand_count: usize,
    pub opp_deck_count: usize,
    /// Opponent hand cards legally observed (e.g., Emhyr reveal, decoyed/stolen public cards).
    pub opp_known_hand: Vec<CardDefId>,
    pub pending: Option<VisiblePendingEffect>,
    pub round_history: Vec<RoundRecord>,
    pub legal_actions: Vec<PlayerAction>,
}

#[derive(Debug, Error)]
pub enum BotViewLeakError {
    #[error("forbidden private field '{0}' detected in serialized BotView")]
    ForbiddenField(String),
    #[error("invalid BotView JSON: {0}")]
    Json(#[from] serde_json::Error),
}

const FORBIDDEN_BOT_VIEW_KEYS: &[&str] = &[
    "rng",
    "seed",
    "next_instance_id",
    "replaced_ids",
    "deck",
    "opp_hand",
    "opponent_hand",
    "players",
    "pending_stack",
];

impl BotView {
    #[must_use]
    pub fn from_match_state(state: &MatchState, side: Side, catalog: &CardCatalog) -> Self {
        let opp = side.opponent();
        let me_player = state.player(side);
        let opp_player = state.player(opp);
        let summary = state.scores(catalog);

        let leaders = [Side::P1, Side::P2].map(|s| {
            let p = state.player(s);
            let reason = state.leader_unavailable_reason(s, catalog);
            LeaderPublicState {
                def_id: p.leader,
                ability: p.leader_ability,
                used: p.leader_used,
                disabled: p.leader_disabled,
                available_now: reason.is_none(),
                unavailable_reason: reason,
            }
        });

        let weather = state
            .board
            .weather
            .iter()
            .map(|w| VisibleWeather {
                def_id: w.instance.def_id,
                owner: w.owner,
                kind: w.kind,
            })
            .collect();

        let rows = [Side::P1, Side::P2].map(|s| {
            CombatRow::ALL.map(|row| {
                let row_state = state.board.row(s, row);
                let row_sum = summary.row(s, row);
                let slot = row_state.slot.map(|sl| match sl {
                    RowSlot::LeaderHorn => VisibleRowSlot {
                        kind: RowSlotKind::Horn,
                        from_leader: true,
                        def_id: None,
                    },
                    RowSlot::Card {
                        instance,
                        slot_kind,
                    } => VisibleRowSlot {
                        kind: slot_kind,
                        from_leader: false,
                        def_id: Some(instance.def_id),
                    },
                });
                let cards = row_sum
                    .cards
                    .iter()
                    .map(|b| VisibleCard {
                        instance_id: b.instance_id,
                        def_id: b.def_id,
                        base_strength: b.base,
                        effective_strength: b.final_strength,
                        is_hero: b.is_hero,
                        is_decoy: b.is_decoy,
                    })
                    .collect();
                VisibleRow {
                    row,
                    slot,
                    weathered: row_sum.weathered,
                    total: row_sum.total,
                    cards,
                }
            })
        });

        let graveyards = [Side::P1, Side::P2].map(|s| {
            state
                .player(s)
                .graveyard
                .iter()
                .map(|c| c.def_id)
                .collect::<Vec<_>>()
        });

        // Build unordered multiset of `side`'s own remaining deck (strictly zero deck order leak)
        let mut my_deck_counts: BTreeMap<CardDefId, u8> = BTreeMap::new();
        for card in &me_player.deck {
            let entry = my_deck_counts.entry(card.def_id).or_insert(0);
            *entry = entry.saturating_add(1);
        }

        // Only expose legally observed opponent hand cards that are still actually in opponent's hand
        let opp_hand_ids: BTreeSet<CardInstanceId> = opp_player.hand.iter().map(|c| c.id).collect();
        let mut opp_known_hand: Vec<CardDefId> = me_player
            .known_opponent_hand
            .iter()
            .filter(|c| opp_hand_ids.contains(&c.id))
            .map(|c| c.def_id)
            .collect();
        opp_known_hand.sort_unstable();

        let pending = state
            .pending_stack
            .last()
            .map(|top| project_pending(top, side, state, catalog));

        let legal_actions = if state.current_actor() == side {
            state.legal_actions(catalog)
        } else {
            Vec::new()
        };

        Self {
            side,
            phase: state.phase,
            round: state.round,
            active_side: state.current_actor(),
            round_starter: state.round_starter,
            ply: state.ply,
            gems: [state.player(Side::P1).gems, state.player(Side::P2).gems],
            passed: [state.player(Side::P1).passed, state.player(Side::P2).passed],
            factions: [
                state.player(Side::P1).faction,
                state.player(Side::P2).faction,
            ],
            leaders,
            weather,
            rows,
            totals: summary.totals,
            graveyards,
            my_hand: me_player.hand.clone(),
            my_deck_counts,
            my_deck_len: me_player.deck.len(),
            opp_hand_count: opp_player.hand.len(),
            opp_deck_count: opp_player.deck.len(),
            opp_known_hand,
            pending,
            round_history: state.round_history.clone(),
            legal_actions,
        }
    }

    /// Recursively verifies that a serialized JSON payload contains no forbidden private keys.
    pub fn validate_zero_leak_json(json: &str) -> Result<(), BotViewLeakError> {
        let value: serde_json::Value = serde_json::from_str(json)?;
        check_json_value(&value)
    }
}

fn check_json_value(value: &serde_json::Value) -> Result<(), BotViewLeakError> {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if FORBIDDEN_BOT_VIEW_KEYS.contains(&k.as_str()) {
                    return Err(BotViewLeakError::ForbiddenField(k.clone()));
                }
                check_json_value(v)?;
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                check_json_value(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn project_pending(
    top: &PendingEffect,
    viewer: Side,
    state: &MatchState,
    catalog: &CardCatalog,
) -> VisiblePendingEffect {
    if top.actor() != viewer {
        let stage = match top {
            PendingEffect::ScoiaTaelFirstTurn { .. } => "scoia_tael_first_turn",
            PendingEffect::Mulligan { .. } => "mulligan",
            PendingEffect::ChooseAgileRow { .. } => "choose_agile_row",
            PendingEffect::ChooseRowSlot { .. } => "choose_row_slot",
            PendingEffect::ChooseDecoyTarget { .. } => "choose_decoy_target",
            PendingEffect::ChooseMedicTarget { .. } => "choose_medic_target",
            PendingEffect::ChooseGraveyardToHand { .. } => "choose_graveyard_to_hand",
            PendingEffect::ChooseDiscardCards { .. } => "choose_discard_cards",
            PendingEffect::ChooseDeckCard { .. } => "choose_deck_card",
            PendingEffect::ChooseDeckWeather { .. } => "choose_deck_weather",
            PendingEffect::AcknowledgeRevealedHand { .. } => "acknowledge_revealed_hand",
        };
        return VisiblePendingEffect::OpponentChoosing {
            stage: stage.to_string(),
        };
    }

    match top {
        PendingEffect::ScoiaTaelFirstTurn { .. } => VisiblePendingEffect::ScoiaTaelFirstTurn,
        PendingEffect::Mulligan { remaining, .. } => VisiblePendingEffect::Mulligan {
            remaining: *remaining,
        },
        PendingEffect::ChooseAgileRow { card, .. } => {
            let allowed_rows = catalog.get(card.def_id).map_or_else(
                || vec![CombatRow::Close, CombatRow::Ranged],
                |d| d.rows.clone(),
            );
            VisiblePendingEffect::ChooseAgileRow {
                card_def_id: card.def_id,
                allowed_rows,
            }
        }
        PendingEffect::ChooseRowSlot {
            side, slot_kind, ..
        } => {
            let open_rows = CombatRow::ALL
                .iter()
                .copied()
                .filter(|&r| state.board.row(*side, r).slot.is_none())
                .collect();
            VisiblePendingEffect::ChooseRowSlot {
                slot_kind: *slot_kind,
                open_rows,
            }
        }
        PendingEffect::ChooseDecoyTarget { .. } => VisiblePendingEffect::ChooseDecoyTarget,
        PendingEffect::ChooseMedicTarget { chain_depth, .. } => {
            VisiblePendingEffect::ChooseMedicTarget {
                chain_depth: *chain_depth,
            }
        }
        PendingEffect::ChooseGraveyardToHand { source_side, .. } => {
            VisiblePendingEffect::ChooseGraveyardToHand {
                source_side: *source_side,
            }
        }
        PendingEffect::ChooseDiscardCards {
            remaining,
            then_draw_from_deck,
            ..
        } => VisiblePendingEffect::ChooseDiscardCards {
            remaining: *remaining,
            then_draw_from_deck: *then_draw_from_deck,
        },
        PendingEffect::ChooseDeckCard { side } => {
            let distinct: BTreeSet<CardDefId> =
                state.player(*side).deck.iter().map(|c| c.def_id).collect();
            VisiblePendingEffect::ChooseDeckCard {
                distinct_options: distinct.into_iter().collect(),
            }
        }
        PendingEffect::ChooseDeckWeather { side } => {
            let distinct: BTreeSet<CardDefId> = state
                .player(*side)
                .deck
                .iter()
                .filter(|c| {
                    catalog
                        .get(c.def_id)
                        .is_some_and(|d| d.weather_kind().is_some())
                })
                .map(|c| c.def_id)
                .collect();
            VisiblePendingEffect::ChooseDeckWeather {
                distinct_options: distinct.into_iter().collect(),
            }
        }
        PendingEffect::AcknowledgeRevealedHand { revealed, .. } => {
            let mut defs: Vec<CardDefId> = revealed.iter().map(|c| c.def_id).collect();
            defs.sort_unstable();
            VisiblePendingEffect::AcknowledgeRevealedHand { revealed: defs }
        }
    }
}
