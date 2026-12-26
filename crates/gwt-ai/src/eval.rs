// SPDX-License-Identifier: GPL-3.0-only

//! Four-quadrant gem macro evaluation, card-advantage value curve, and Mulligan heuristics.
//!
//! Strictly aligns with `docs/07-ai-engine-and-gwi.md` §1:
//! - `(2, 2)` R1 parity: calibrated CA weight (~8 pts/card, `gwent-web` `CARD_VALUE` scale) plus a
//!   bounded round-stake board term so contesting R1 is never mathematically worse than an
//!   opening pass; early low-score passes are penalized (cheap R1 steal + R2 dry pass threat).
//! - `(2, 1)` R2 match point ahead: Dry Pass or spy-then-pass / low-cost bleed.
//! - `(1, 2)` R2 survival: never suicidal-pass while trailing or tied.
//! - `(1, 1)` R3 decider: CA weight = 0, pure point maximization.

use std::collections::BTreeMap;

use gwt_core::{
    BoardStrengthSummary, BotView, CardCatalog, CardDef, CardDefId, CardInstance, CombatRow,
    Faction, LeaderAbility, MatchOutcome, MatchPhase, MatchState, PendingEffect, PlayerAction,
    RowSlotKind, Side, WeatherKind,
};

/// R1 `(2, 2)` value of one card in hand (aligned with `gwent-web` `CARD_VALUE` ~ 6.4-8.5 scale).
const R1_CARD_VALUE: f64 = 8.0;
/// R1 `(2, 2)` macro stake of winning / losing the first round (in card-value points).
const R1_ROUND_STAKE: f64 = 13.0;
/// Average intrinsic value of an unknown hand card (matches `estimate_opponent_hand_value`).
const AVG_HAND_CARD_VALUE: f64 = 7.5;
/// Own board total below which an R1 pass with a near-full hand is considered a giveaway.
const R1_EARLY_PASS_SCORE: i32 = 12;
/// Hand size at or above which an R1 pass is considered "early".
const R1_EARLY_PASS_HAND: usize = 7;

/// Average board points one card from a hand of `len` cards worth `value` can convert.
fn avg_card_threat(value: f64, len: usize) -> f64 {
    if len == 0 || !value.is_finite() {
        7.0
    } else {
        (value / len as f64).clamp(4.5, 11.0)
    }
}
use serde::{Deserialize, Serialize};

/// Public macro evaluation summary (`docs/05 §3.2`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MacroEvaluation {
    pub win_prob: f64,
    pub score_diff: i32,
    pub card_advantage: i32,
    pub macro_value: f64,
}

/// Evaluates a zero-leak `BotView` from `view.side`'s macro perspective.
#[must_use]
pub fn evaluate_position(view: &BotView, catalog: &CardCatalog) -> MacroEvaluation {
    let me = view.side;
    let opp = me.opponent();
    let my_total = view.totals[me.index()] as i32;
    let opp_total = view.totals[opp.index()] as i32;
    let score_diff = my_total - opp_total;
    let card_advantage = view.my_hand.len() as i32 - view.opp_hand_count as i32;

    if let MatchPhase::Finished(outcome) = view.phase {
        return terminal_evaluation(outcome, me, score_diff, card_advantage);
    }

    let is_final_round = view.gems[me.index()] == 1 && view.gems[opp.index()] == 1;
    let my_hand_value = estimate_known_hand_value(
        &view.my_hand,
        &view.graveyards[me.index()],
        is_final_round,
        catalog,
    );
    let opp_hand_value = estimate_opponent_hand_value(
        view.opp_hand_count,
        &view.opp_known_hand,
        &view.graveyards[opp.index()],
        is_final_round,
        catalog,
    );

    let my_leader_bonus = leader_reserve_value(
        view.leaders[me.index()].ability,
        view.leaders[me.index()].used,
        view.leaders[me.index()].disabled,
    );
    let opp_leader_bonus = leader_reserve_value(
        view.leaders[opp.index()].ability,
        view.leaders[opp.index()].used,
        view.leaders[opp.index()].disabled,
    );

    let my_carryover = estimate_view_carryover(view, me, catalog);
    let opp_carryover = estimate_view_carryover(view, opp, catalog);

    let ctx = QuadrantContext {
        gems_me: view.gems[me.index()],
        gems_opp: view.gems[opp.index()],
        round: view.round,
        faction_me: view.factions[me.index()],
        faction_opp: view.factions[opp.index()],
        passed_me: view.passed[me.index()],
        passed_opp: view.passed[opp.index()],
        my_total,
        opp_total,
        my_hand_len: view.my_hand.len(),
        opp_hand_len: view.opp_hand_count,
        my_hand_value,
        opp_hand_value,
        my_leader_bonus,
        opp_leader_bonus,
        my_carryover,
        opp_carryover,
    };

    compute_quadrant_eval(&ctx)
}

/// Fast macro evaluation directly on a determinized `MatchState` (used inside IS-MCTS rollouts).
#[must_use]
pub fn evaluate_match_state(
    state: &MatchState,
    side: Side,
    catalog: &CardCatalog,
) -> MacroEvaluation {
    let opp = side.opponent();
    let summary = state.scores(catalog);
    let my_total = summary.side_total(side) as i32;
    let opp_total = summary.side_total(opp) as i32;
    let score_diff = my_total - opp_total;

    let me_p = state.player(side);
    let opp_p = state.player(opp);
    let card_advantage = me_p.hand.len() as i32 - opp_p.hand.len() as i32;

    if let MatchPhase::Finished(outcome) = state.phase {
        return terminal_evaluation(outcome, side, score_diff, card_advantage);
    }

    let my_grave_defs: Vec<CardDefId> = me_p.graveyard.iter().map(|c| c.def_id).collect();
    let opp_grave_defs: Vec<CardDefId> = opp_p.graveyard.iter().map(|c| c.def_id).collect();

    let is_final_round = me_p.gems == 1 && opp_p.gems == 1;
    let my_hand_value =
        estimate_known_hand_value(&me_p.hand, &my_grave_defs, is_final_round, catalog);
    let opp_hand_value =
        estimate_known_hand_value(&opp_p.hand, &opp_grave_defs, is_final_round, catalog);

    let my_leader_bonus =
        leader_reserve_value(me_p.leader_ability, me_p.leader_used, me_p.leader_disabled);
    let opp_leader_bonus = leader_reserve_value(
        opp_p.leader_ability,
        opp_p.leader_used,
        opp_p.leader_disabled,
    );

    let my_carryover = estimate_state_carryover(state, side, catalog);
    let opp_carryover = estimate_state_carryover(state, opp, catalog);

    let ctx = QuadrantContext {
        gems_me: me_p.gems,
        gems_opp: opp_p.gems,
        round: state.round,
        faction_me: me_p.faction,
        faction_opp: opp_p.faction,
        passed_me: me_p.passed,
        passed_opp: opp_p.passed,
        my_total,
        opp_total,
        my_hand_len: me_p.hand.len(),
        opp_hand_len: opp_p.hand.len(),
        my_hand_value,
        opp_hand_value,
        my_leader_bonus,
        opp_leader_bonus,
        my_carryover,
        opp_carryover,
    };

    compute_quadrant_eval(&ctx)
}

struct QuadrantContext {
    gems_me: u8,
    gems_opp: u8,
    round: u8,
    faction_me: Faction,
    faction_opp: Faction,
    passed_me: bool,
    passed_opp: bool,
    my_total: i32,
    opp_total: i32,
    my_hand_len: usize,
    opp_hand_len: usize,
    my_hand_value: f64,
    opp_hand_value: f64,
    my_leader_bonus: f64,
    opp_leader_bonus: f64,
    my_carryover: f64,
    opp_carryover: f64,
}

fn terminal_evaluation(
    outcome: MatchOutcome,
    side: Side,
    score_diff: i32,
    card_advantage: i32,
) -> MacroEvaluation {
    let (win_prob, macro_value) = match outcome {
        MatchOutcome::Winner(w) if w == side => (1.0, 1000.0),
        MatchOutcome::Winner(_) => (0.0, -1000.0),
        MatchOutcome::Draw => (0.5, 0.0),
    };
    MacroEvaluation {
        win_prob,
        score_diff,
        card_advantage,
        macro_value,
    }
}

/// True if `me` wins the current round were both sides to stop at `(my_total, opp_total)`.
#[must_use]
pub fn wins_current_round_score(
    my_total: i32,
    opp_total: i32,
    faction_me: Faction,
    faction_opp: Faction,
) -> bool {
    if my_total > opp_total {
        true
    } else if my_total == opp_total {
        faction_me == Faction::Nilfgaard && faction_opp != Faction::Nilfgaard
    } else {
        false
    }
}

/// True if `opp` wins the current round were both sides to stop at `(my_total, opp_total)`.
#[must_use]
pub fn opp_wins_current_round_score(
    my_total: i32,
    opp_total: i32,
    faction_me: Faction,
    faction_opp: Faction,
) -> bool {
    wins_current_round_score(opp_total, my_total, faction_opp, faction_me)
}

fn compute_quadrant_eval(ctx: &QuadrantContext) -> MacroEvaluation {
    let score_diff = ctx.my_total - ctx.opp_total;
    let card_advantage = ctx.my_hand_len as i32 - ctx.opp_hand_len as i32;
    let me_wins_now =
        wins_current_round_score(ctx.my_total, ctx.opp_total, ctx.faction_me, ctx.faction_opp);
    let opp_wins_now =
        opp_wins_current_round_score(ctx.my_total, ctx.opp_total, ctx.faction_me, ctx.faction_opp);

    let hand_quality_diff = (ctx.my_hand_value - ctx.opp_hand_value) * 0.35;
    let leader_diff = ctx.my_leader_bonus - ctx.opp_leader_bonus;
    let carryover_diff = if ctx.round < 3 {
        ctx.my_carryover - ctx.opp_carryover
    } else {
        0.0
    };
    let nr_win_bonus = if ctx.faction_me == Faction::NorthernRealms && ctx.round < 3 {
        8.5
    } else {
        0.0
    };
    let opp_nr_win_penalty = if ctx.faction_opp == Faction::NorthernRealms && ctx.round < 3 {
        8.5
    } else {
        0.0
    };

    let (macro_value, scale) = match (ctx.gems_me, ctx.gems_opp) {
        // Quadrant (2, 2): Round 1 parity — calibrated CA (~8 pts/card) + bounded round stake.
        (2, 2) => {
            let w_ca = R1_CARD_VALUE;
            // Count-normalized hand quality so card count is not double-weighted by `w_ca`.
            let my_quality = ctx.my_hand_value - ctx.my_hand_len as f64 * AVG_HAND_CARD_VALUE;
            let opp_quality = ctx.opp_hand_value - ctx.opp_hand_len as f64 * AVG_HAND_CARD_VALUE;
            let quality_diff = (my_quality - opp_quality) * 0.45;
            let ca_term = f64::from(card_advantage) * w_ca + quality_diff + leader_diff;

            let my_avg = avg_card_threat(ctx.my_hand_value, ctx.my_hand_len);
            let opp_avg = avg_card_threat(ctx.opp_hand_value, ctx.opp_hand_len);
            let win_val = R1_ROUND_STAKE + nr_win_bonus;
            let lose_val = -R1_ROUND_STAKE - opp_nr_win_penalty;

            let board_term = match (ctx.passed_me, ctx.passed_opp) {
                (true, true) => {
                    if me_wins_now {
                        win_val
                    } else if opp_wins_now {
                        lose_val
                    } else {
                        0.0
                    }
                }
                (false, true) => {
                    if me_wins_now {
                        // Already won R1 cleanly without spending another card.
                        win_val
                    } else {
                        let deficit = f64::from((ctx.opp_total - ctx.my_total + 1).max(0));
                        let cards_needed = (deficit / my_avg).ceil().max(1.0);
                        if cards_needed <= ctx.my_hand_len as f64 {
                            (win_val - cards_needed * w_ca).max(lose_val)
                        } else {
                            lose_val
                        }
                    }
                }
                (true, false) => {
                    let base = if opp_wins_now {
                        // Opponent already beat our passed board for 0 more cards.
                        lose_val
                    } else {
                        // Opponent must spend cards to catch our passed total or concede R1.
                        let lead = f64::from((ctx.my_total - ctx.opp_total + 1).max(1));
                        let opp_cards_needed = (lead / opp_avg).ceil().max(1.0);
                        if opp_cards_needed > ctx.opp_hand_len as f64 {
                            win_val
                        } else {
                            (lose_val + opp_cards_needed * w_ca).min(win_val)
                        }
                    };
                    // An early low-score pass with a near-full hand lets the opponent steal R1
                    // for ~1 card and then Dry Pass R2 (Northern Realms even draws a card).
                    let early_penalty = if ctx.my_total < R1_EARLY_PASS_SCORE
                        && ctx.my_hand_len >= R1_EARLY_PASS_HAND
                    {
                        8.0 + opp_nr_win_penalty * 0.5
                    } else {
                        0.0
                    };
                    base - early_penalty
                }
                (false, false) => {
                    // Neither passed: a live, unbanked lead converges to the round stake
                    // (diminishing returns stop blind over-commitment) plus mild linear pressure.
                    let diff = f64::from(score_diff.clamp(-60, 60));
                    R1_ROUND_STAKE * (diff / 12.0).tanh() + 0.2 * diff.clamp(-30.0, 30.0)
                }
            };

            (ca_term + board_term + carryover_diff, 24.0)
        }

        // Quadrant (2, 1): Round 2 Match Point Ahead — Dry Pass or Spy-then-Pass / safe bleed.
        (2, 1) => {
            let w_ca = 17.0;
            let mut val = 18.0
                + f64::from(card_advantage) * w_ca
                + hand_quality_diff
                + leader_diff
                + carryover_diff;

            if ctx.passed_opp && !ctx.passed_me {
                if me_wins_now {
                    // Instant 2-0 match victory!
                    return MacroEvaluation {
                        win_prob: 0.995,
                        score_diff,
                        card_advantage,
                        macro_value: 400.0,
                    };
                }
                let deficit = f64::from((ctx.opp_total - ctx.my_total + 1).max(0));
                if deficit <= ctx.my_hand_value * 0.85 && ctx.my_hand_len > 0 {
                    // Can potentially 2-0 right now!
                    val += (22.0 - deficit * 0.4).max(0.0);
                }
            } else if ctx.passed_me && !ctx.passed_opp {
                if !opp_wins_now {
                    // Opponent MUST play at least 1 card (even at 0-0 draw we win the match!).
                    let lead = f64::from((ctx.my_total - ctx.opp_total).max(0));
                    let opp_cards_needed = if lead <= 0.0 {
                        1.0
                    } else {
                        ((lead + 1.0) / 9.5).ceil().max(1.0)
                    };
                    if opp_cards_needed > ctx.opp_hand_len as f64 {
                        // Opponent cannot even beat our board -> 2-0 win!
                        return MacroEvaluation {
                            win_prob: 0.995,
                            score_diff,
                            card_advantage,
                            macro_value: 400.0,
                        };
                    }
                    val += opp_cards_needed * w_ca * 0.95;
                }
            } else {
                // In (2, 1), putting raw non-spy points on board usually loses CA unless bleeding.
                val += f64::from(score_diff.clamp(-25, 25)) * 0.28;
            }

            (val, 26.0)
        }

        // Quadrant (1, 2): Round 2 Survival — MUST win R2; suicidal pass is catastrophic.
        (1, 2) => {
            let w_ca = 15.0;
            if ctx.passed_me && !me_wins_now {
                // Passed while trailing or drawing (non-Nilfgaard) -> opponent just passes and wins!
                return MacroEvaluation {
                    win_prob: 0.005,
                    score_diff,
                    card_advantage,
                    macro_value: -450.0,
                };
            }

            let mut val = -16.0
                + f64::from(card_advantage) * w_ca
                + hand_quality_diff
                + leader_diff
                + carryover_diff;

            if ctx.passed_opp && !ctx.passed_me {
                if me_wins_now {
                    val += 20.0 + nr_win_bonus;
                } else {
                    let deficit = f64::from((ctx.opp_total - ctx.my_total + 1).max(0));
                    let cards_needed = (deficit / 9.5).ceil();
                    if cards_needed > ctx.my_hand_len as f64 {
                        return MacroEvaluation {
                            win_prob: 0.01,
                            score_diff,
                            card_advantage,
                            macro_value: -380.0,
                        };
                    }
                    val += 14.0 + nr_win_bonus - cards_needed * w_ca;
                }
            } else if ctx.passed_me && me_wins_now {
                let lead = f64::from((ctx.my_total - ctx.opp_total).max(0));
                if lead < 12.0 && ctx.opp_hand_len > 0 {
                    // Dangerous early pass in survival round: opponent can overtake and 2-0 us.
                    val -= 25.0;
                } else {
                    val += lead * 0.6;
                }
            } else {
                val += f64::from(score_diff.clamp(-35, 35)) * 0.65;
            }

            (val, 26.0)
        }

        // Quadrant (1, 1): Round 3 Decider — CA weight is 0; pure total expected strength.
        _ => {
            if ctx.passed_me && ctx.passed_opp {
                if me_wins_now {
                    return MacroEvaluation {
                        win_prob: 0.999,
                        score_diff,
                        card_advantage,
                        macro_value: 500.0,
                    };
                }
                if opp_wins_now {
                    return MacroEvaluation {
                        win_prob: 0.001,
                        score_diff,
                        card_advantage,
                        macro_value: -500.0,
                    };
                }
                return MacroEvaluation {
                    win_prob: 0.5,
                    score_diff,
                    card_advantage,
                    macro_value: 0.0,
                };
            }

            if ctx.passed_me && !me_wins_now {
                return MacroEvaluation {
                    win_prob: 0.005,
                    score_diff,
                    card_advantage,
                    macro_value: -420.0,
                };
            }

            if ctx.passed_opp && me_wins_now {
                return MacroEvaluation {
                    win_prob: 0.995,
                    score_diff,
                    card_advantage,
                    macro_value: 420.0,
                };
            }

            let my_future = if ctx.passed_me {
                0.0
            } else {
                ctx.my_hand_value + ctx.my_leader_bonus
            };
            let opp_future = if ctx.passed_opp {
                0.0
            } else {
                ctx.opp_hand_value + ctx.opp_leader_bonus
            };
            let nilfgaard_tie = if ctx.faction_me == Faction::Nilfgaard
                && ctx.faction_opp != Faction::Nilfgaard
            {
                0.5
            } else if ctx.faction_opp == Faction::Nilfgaard && ctx.faction_me != Faction::Nilfgaard
            {
                -0.5
            } else {
                0.0
            };

            let val = f64::from(score_diff) + (my_future - opp_future) + nilfgaard_tie;
            (val, 18.0)
        }
    };

    let win_prob = logistic_win_prob(macro_value, scale);
    MacroEvaluation {
        win_prob,
        score_diff,
        card_advantage,
        macro_value,
    }
}

/// Maps a macro score differential to a bounded `[0.001, 0.999]` win probability (never NaN).
#[must_use]
pub fn logistic_win_prob(macro_value: f64, scale: f64) -> f64 {
    if !macro_value.is_finite() || !scale.is_finite() || scale <= 0.0 {
        return 0.5;
    }
    let x = (-macro_value / scale).clamp(-20.0, 20.0);
    let p = 1.0 / (1.0 + x.exp());
    if p.is_finite() {
        p.clamp(0.001, 0.999)
    } else {
        0.5
    }
}

/// Estimates total playable point value of a known hand.
#[must_use]
pub fn estimate_known_hand_value(
    hand: &[CardInstance],
    my_graveyard: &[CardDefId],
    is_final_round: bool,
    catalog: &CardCatalog,
) -> f64 {
    let has_medic_target = my_graveyard
        .iter()
        .any(|&id| catalog.get(id).is_some_and(CardDef::is_medic_candidate));

    let mut bond_counts: BTreeMap<&str, u32> = BTreeMap::new();
    for inst in hand {
        if let Some(def) = catalog.get(inst.def_id)
            && let Some(group) = def.tight_bond_group()
        {
            *bond_counts.entry(group).or_insert(0) += 1;
        }
    }

    let mut total = 0.0;
    for inst in hand {
        let Some(def) = catalog.get(inst.def_id) else {
            total += 4.0;
            continue;
        };
        total += card_intrinsic_value(def, has_medic_target, is_final_round, &bond_counts);
    }
    total
}

fn estimate_opponent_hand_value(
    opp_hand_count: usize,
    opp_known_hand: &[CardDefId],
    opp_graveyard: &[CardDefId],
    is_final_round: bool,
    catalog: &CardCatalog,
) -> f64 {
    let has_medic_target = opp_graveyard
        .iter()
        .any(|&id| catalog.get(id).is_some_and(CardDef::is_medic_candidate));
    let empty_bonds = BTreeMap::new();

    let known_n = opp_known_hand.len().min(opp_hand_count);
    let mut total = 0.0;
    for &def_id in opp_known_hand.iter().take(known_n) {
        if let Some(def) = catalog.get(def_id) {
            total += card_intrinsic_value(def, has_medic_target, is_final_round, &empty_bonds);
        } else {
            total += 7.5;
        }
    }
    let unknown_n = opp_hand_count.saturating_sub(known_n);
    total += (unknown_n as f64) * 7.5;
    total
}

fn card_intrinsic_value(
    def: &CardDef,
    has_medic_target: bool,
    is_final_round: bool,
    bond_counts: &BTreeMap<&str, u32>,
) -> f64 {
    if def.has_spy() {
        // In R1/R2, spy body is often given away in a conceded round; in R3 it directly aids opponent.
        return if is_final_round {
            11.0 - f64::from(def.base_strength)
        } else {
            19.0 - f64::from(def.base_strength) * 0.55
        };
    }
    if def.is_decoy() {
        return 9.5;
    }
    if def.has_scorch_global() {
        return 8.5;
    }
    if def.has_row_horn() {
        return 9.0;
    }
    if def.has_row_mardroeme() {
        return 6.0;
    }
    if def.weather_kind().is_some() {
        return 5.5;
    }

    let mut val = f64::from(def.base_strength);
    if def.is_hero {
        val *= 1.15;
    }
    if def.has_medic() {
        val += if has_medic_target { 8.0 } else { 4.5 };
    }
    if let Some(group) = def.tight_bond_group() {
        let copies = bond_counts.get(group).copied().unwrap_or(1);
        if copies >= 2 {
            val *= 1.5;
        } else {
            val += 1.5;
        }
    }
    if def.has_morale_boost() {
        val += 3.0;
    }
    if def.has_unit_horn() {
        val += 6.0;
    }
    if def.scorch_row().is_some() {
        val += 5.5;
    }
    if def.muster_group().is_some() {
        val += 4.5;
    }
    if def.avenger_token().is_some() {
        val += 8.0;
    }
    val
}

fn leader_reserve_value(ability: LeaderAbility, used: bool, disabled: bool) -> f64 {
    if used || disabled || ability.is_passive() {
        return 0.0;
    }
    if ability.horn_row().is_some() || ability.scorch_row().is_some() {
        return 9.5;
    }
    match ability {
        LeaderAbility::EmhyrTheRelentless
        | LeaderAbility::EredinBringerOfDeath
        | LeaderAbility::EredinDestroyerOfWorlds => 9.0,
        LeaderAbility::FoltestLordCommander
        | LeaderAbility::EredinKingOfTheWildHunt
        | LeaderAbility::FrancescaHopeOfTheAenSeidhe => 6.5,
        _ => 5.5,
    }
}

fn estimate_view_carryover(view: &BotView, side: Side, catalog: &CardCatalog) -> f64 {
    let mut bonus = 0.0;
    let faction = view.factions[side.index()];

    if faction == Faction::Monsters {
        let mut best_keep = 0u16;
        for row in CombatRow::ALL {
            for vc in &view.rows[side.index()][row.index()].cards {
                if !vc.is_hero && !vc.is_decoy {
                    best_keep = best_keep.max(vc.base_strength);
                }
            }
        }
        bonus += f64::from(best_keep) * 0.75;
    }

    if faction == Faction::Skellige {
        let revivable = view.graveyards[side.index()]
            .iter()
            .filter(|&&id| {
                catalog
                    .get(id)
                    .is_some_and(CardDef::is_skellige_r3_candidate)
            })
            .count()
            .min(2);
        bonus += (revivable as f64) * 5.0;
    }

    // Avenger units currently standing on board (Cow / Kambi) spawn next round on round-end cleanup.
    for row in CombatRow::ALL {
        for vc in &view.rows[side.index()][row.index()].cards {
            if let Some(def) = catalog.get(vc.def_id)
                && let Some(token_id) = def.avenger_token()
            {
                let token_str = catalog.get(token_id).map_or(8, |t| t.base_strength);
                bonus += f64::from(token_str);
            }
        }
    }

    bonus
}

fn estimate_state_carryover(state: &MatchState, side: Side, catalog: &CardCatalog) -> f64 {
    let mut bonus = 0.0;
    let player = state.player(side);

    if player.faction == Faction::Monsters {
        let mut best_keep = 0u8;
        for row in CombatRow::ALL {
            for inst in &state.board.row(side, row).units {
                if let Some(def) = catalog.get(inst.def_id)
                    && def.is_monsters_keep_candidate()
                {
                    best_keep = best_keep.max(def.base_strength);
                }
            }
        }
        bonus += f64::from(best_keep) * 0.75;
    }

    if player.faction == Faction::Skellige {
        let revivable = player
            .graveyard
            .iter()
            .filter(|inst| {
                catalog
                    .get(inst.def_id)
                    .is_some_and(CardDef::is_skellige_r3_candidate)
            })
            .count()
            .min(2);
        bonus += (revivable as f64) * 5.0;
    }

    for row in CombatRow::ALL {
        for inst in &state.board.row(side, row).units {
            if let Some(def) = catalog.get(inst.def_id)
                && let Some(token_id) = def.avenger_token()
            {
                let token_str = catalog.get(token_id).map_or(8, |t| t.base_strength);
                bonus += f64::from(token_str);
            }
        }
    }

    for &token_id in &player.pending_next_round_spawns {
        let token_str = catalog.get(token_id).map_or(8, |t| t.base_strength);
        bonus += f64::from(token_str);
    }

    bonus
}

/// Scores how desirable it is to mulligan (swap away) each card index in `hand`.
///
/// Positive score => should swap out; negative score => should keep.
/// Priority order (`docs/07 §1`):
/// 1. Duplicate Muster cards / targets pulled by one-way callers (`Roach`, `Shield Maiden`,
///    `Darkness`, `Arachas`, duplicate Crones/Vampires/Nekkers/Ghouls) -> highest swap score.
/// 2. Redundant Weather cards -> medium-high swap score.
/// 3. Weak vanilla units -> mild swap score.
/// 4. Spies, Decoys, Heroes, Medics, Avengers -> strongly negative (never swap).
#[must_use]
pub fn mulligan_swap_scores(
    hand: &[CardInstance],
    deck_counts: Option<&BTreeMap<CardDefId, u8>>,
    catalog: &CardCatalog,
) -> Vec<f64> {
    let defs: Vec<Option<&CardDef>> = hand.iter().map(|c| catalog.get(c.def_id)).collect();

    // Count cards per bidirectional muster group in hand, and track the strongest copy to keep.
    let mut muster_members: BTreeMap<&str, Vec<(usize, u8)>> = BTreeMap::new();
    let mut weather_counts: BTreeMap<WeatherKind, usize> = BTreeMap::new();
    let mut total_weather = 0usize;

    for (idx, def_opt) in defs.iter().enumerate() {
        let Some(def) = def_opt else {
            continue;
        };
        if let Some(group) = def.muster_group()
            && !def.is_one_way_muster_caller()
        {
            muster_members
                .entry(group)
                .or_default()
                .push((idx, def.base_strength));
        }
        if let Some(wk) = def.weather_kind() {
            *weather_counts.entry(wk).or_insert(0) += 1;
            total_weather += 1;
        }
    }

    // Identify one-way muster callers present in hand or known remaining deck.
    let mut active_one_way_groups: Vec<&str> = Vec::new();
    for def in defs.iter().flatten() {
        if def.is_one_way_muster_caller()
            && let Some(group) = def.muster_group()
        {
            active_one_way_groups.push(group);
        }
    }
    if let Some(deck) = deck_counts {
        for (&def_id, &count) in deck {
            if count > 0
                && let Some(def) = catalog.get(def_id)
                && def.is_one_way_muster_caller()
                && let Some(group) = def.muster_group()
            {
                active_one_way_groups.push(group);
            }
        }
    }

    // Determine which index in each multi-copy muster group is the single copy we keep.
    let mut keep_muster_idx: BTreeMap<&str, usize> = BTreeMap::new();
    for (&group, members) in &muster_members {
        if let Some(&(best_idx, _)) = members.iter().max_by_key(|&&(_, str_val)| str_val) {
            keep_muster_idx.insert(group, best_idx);
        }
    }

    let mut scores = vec![0.0; hand.len()];

    for (idx, def_opt) in defs.iter().enumerate() {
        let Some(def) = def_opt else {
            continue;
        };

        // 1. Absolute keep cards: Spies, Decoys, Heroes, Medics, Avengers.
        if def.has_spy() {
            scores[idx] = -100.0;
            continue;
        }
        if def.is_decoy() {
            scores[idx] = -85.0;
            continue;
        }
        if def.is_hero {
            scores[idx] = -80.0;
            continue;
        }
        if def.has_medic() {
            scores[idx] = -70.0;
            continue;
        }
        if def.avenger_token().is_some() {
            scores[idx] = -60.0;
            continue;
        }

        // 2. Pulled target of a one-way muster caller (e.g., Roach w/ Geralt/Ciri, Shield Maiden w/ Cerys).
        let is_pulled_by_one_way = active_one_way_groups.iter().any(|&group| {
            def.muster_target_group.as_deref() == Some(group)
                || def.muster_group() == Some(group)
                || matches!(
                    (group, def.slug.as_str()),
                    ("roach", "roach")
                        | (
                            "shield_maiden" | "clan_drummond_shield_maiden",
                            "clan_drummond_shield_maiden"
                        )
                )
        });
        if is_pulled_by_one_way && !def.is_one_way_muster_caller() {
            scores[idx] = 95.0;
            continue;
        }

        // 3. Duplicate bidirectional Muster cards in hand (swap all extras, keep 1).
        if let Some(group) = def.muster_group()
            && !def.is_one_way_muster_caller()
        {
            let count = muster_members.get(group).map_or(0, Vec::len);
            if count > 1 && keep_muster_idx.get(group) != Some(&idx) {
                scores[idx] = 90.0 - f64::from(def.base_strength) * 0.2;
                continue;
            }
            // Keep the single representative muster card!
            scores[idx] = -35.0;
            continue;
        }

        // 4. Weather cards: swap duplicates or excess (>2 total weather in hand).
        if let Some(wk) = def.weather_kind() {
            let same_count = weather_counts.get(&wk).copied().unwrap_or(0);
            if same_count > 1 {
                scores[idx] = 52.0;
            } else if total_weather >= 3 {
                scores[idx] = 36.0;
            } else if wk == WeatherKind::Clear {
                scores[idx] = 12.0;
            } else {
                scores[idx] = -5.0;
            }
            continue;
        }

        // 5. High-value specials & synergy units: keep.
        if def.has_scorch_global()
            || def.has_row_horn()
            || def.has_unit_horn()
            || def.scorch_row().is_some()
        {
            scores[idx] = -45.0;
            continue;
        }
        if def.tight_bond_group().is_some() || def.has_morale_boost() {
            scores[idx] = -30.0;
            continue;
        }
        if def.has_row_mardroeme() {
            scores[idx] = -10.0;
            continue;
        }

        // 6. Plain units: swap very weak vanilla cards (<= 4 strength), keep strong (>= 6).
        if def.base_strength <= 2 {
            scores[idx] = 28.0;
        } else if def.base_strength <= 4 {
            scores[idx] = 16.0 - f64::from(def.base_strength);
        } else {
            scores[idx] = -f64::from(def.base_strength) * 3.0;
        }
    }

    scores
}

/// Fast domain prior score for an action in `state` (used for PUCT priors & rollout guidance).
#[must_use]
pub fn action_heuristic_score(
    state: &MatchState,
    side: Side,
    action: PlayerAction,
    catalog: &CardCatalog,
) -> f64 {
    let summary = state.scores(catalog);
    action_heuristic_score_with_summary(state, side, action, catalog, &summary)
}

/// Counts cards `side` has committed to the current round: own non-spy units on its rows plus
/// its spies standing on the opponent's rows.
#[must_use]
pub fn round_cards_committed_state(state: &MatchState, side: Side, catalog: &CardCatalog) -> usize {
    let mut count = 0usize;
    for row in CombatRow::ALL {
        count += state
            .board
            .row(side, row)
            .units
            .iter()
            .filter(|u| catalog.get(u.def_id).is_none_or(|d| !d.has_spy()))
            .count();
        count += state
            .board
            .row(side.opponent(), row)
            .units
            .iter()
            .filter(|u| catalog.get(u.def_id).is_some_and(CardDef::has_spy))
            .count();
    }
    count
}

/// Same as [`action_heuristic_score`] but reuses a precomputed board strength `summary`
/// (rollouts compute it once per ply instead of once per candidate action).
#[must_use]
pub fn action_heuristic_score_with_summary(
    state: &MatchState,
    side: Side,
    action: PlayerAction,
    catalog: &CardCatalog,
    summary: &BoardStrengthSummary,
) -> f64 {
    let opp = side.opponent();
    let me_p = state.player(side);
    let opp_p = state.player(opp);
    let my_total = summary.side_total(side) as i32;
    let opp_total = summary.side_total(opp) as i32;
    let score_diff = my_total - opp_total;
    let me_wins_now = wins_current_round_score(my_total, opp_total, me_p.faction, opp_p.faction);

    // Handle pending choices directly.
    if let Some(pending) = state.pending_stack.last() {
        return score_pending_action(state, side, pending, action, catalog);
    }

    let has_spy_in_hand = me_p
        .hand
        .iter()
        .any(|c| catalog.get(c.def_id).is_some_and(CardDef::has_spy));
    let has_board_spy_for_decoy = CombatRow::ALL.iter().any(|&row| {
        state.board.row(side, row).units.iter().any(|inst| {
            catalog
                .get(inst.def_id)
                .is_some_and(|d| d.is_decoy_target() && d.has_spy())
        })
    });
    let has_decoy_in_hand = me_p
        .hand
        .iter()
        .any(|c| catalog.get(c.def_id).is_some_and(CardDef::is_decoy));

    match action {
        PlayerAction::Pass => {
            match (me_p.gems, opp_p.gems) {
                // R1 (2, 2): mirror `gwent-legacy` Normal pacing — contest the round with units,
                // pass only from a safe lead, a hopeless deficit, or when saving the last units.
                (2, 2) => {
                    if opp_p.passed {
                        if me_wins_now {
                            return 120.0;
                        }
                        let deficit = opp_total - my_total;
                        let potential: i32 = me_p
                            .hand
                            .iter()
                            .filter_map(|c| catalog.get(c.def_id))
                            .filter(|d| d.is_unit() && !d.has_spy())
                            .map(|d| i32::from(d.base_strength))
                            .sum();
                        if deficit >= potential {
                            return 60.0;
                        }
                        if deficit >= 16 {
                            return 40.0;
                        }
                        return -15.0;
                    }
                    if has_spy_in_hand || (has_decoy_in_hand && has_board_spy_for_decoy) {
                        return -30.0;
                    }
                    let my_len = me_p.hand.len();
                    let units_in_hand = me_p
                        .hand
                        .iter()
                        .filter(|c| catalog.get(c.def_id).is_some_and(CardDef::is_unit))
                        .count();
                    let committed = round_cards_committed_state(state, side, catalog);
                    if score_diff >= 26 && my_len <= opp_p.hand.len() {
                        return 60.0;
                    }
                    if score_diff <= -28 {
                        return 65.0;
                    }
                    if units_in_hand <= 3 && committed >= 2 {
                        return 45.0;
                    }
                    if my_len >= R1_EARLY_PASS_HAND || committed < 2 {
                        return -60.0;
                    }
                    -35.0
                }
                // R2 (2, 1): Dry Pass is gold unless we have a Spy / Decoy-Spy to play first
                // or opponent already passed and we can win 2-0!
                (2, 1) => {
                    if opp_p.passed && me_wins_now {
                        return 150.0;
                    }
                    if opp_p.passed && !me_wins_now {
                        // Opponent passed ahead of us: dry pass goes to R3 with our CA, unless 1 card wins 2-0.
                        return 45.0;
                    }
                    if has_spy_in_hand || (has_decoy_in_hand && has_board_spy_for_decoy) {
                        return 10.0;
                    }
                    if my_total == 0 && opp_total == 0 {
                        // Classic Dry Pass in R2 (2, 1)!
                        return 90.0;
                    }
                    if score_diff >= 0 || me_p.hand.len() >= opp_p.hand.len() {
                        return 65.0;
                    }
                    40.0
                }
                // R2 (1, 2): NEVER suicidal-pass while trailing or tied!
                (1, 2) => {
                    if opp_p.passed && me_wins_now {
                        return 150.0;
                    }
                    if !me_wins_now {
                        return -500.0;
                    }
                    if !opp_p.passed && score_diff < 18 && !opp_p.hand.is_empty() {
                        return -120.0;
                    }
                    -20.0
                }
                // R3 (1, 1): Pass only if opponent passed and we win, or hand has no positive play.
                _ => {
                    if opp_p.passed && me_wins_now {
                        return 150.0;
                    }
                    if !me_wins_now {
                        return -400.0;
                    }
                    -80.0
                }
            }
        }

        PlayerAction::PlayCard { hand_index, row } => {
            let Some(inst) = me_p.hand.get(hand_index) else {
                return -100.0;
            };
            let Some(def) = catalog.get(inst.def_id) else {
                return 0.0;
            };

            // If opponent already passed and we are ALREADY winning, don't waste cards!
            if opp_p.passed && me_wins_now {
                return -80.0;
            }

            // 1. Spies: huge macro value in R1 & R2; poor in R3 unless deck empty or huge synergy.
            if def.has_spy() {
                if me_p.gems == 1 && opp_p.gems == 1 {
                    return if me_p.deck.is_empty() {
                        -25.0
                    } else {
                        18.0 - f64::from(def.base_strength)
                    };
                }
                return 110.0 - f64::from(def.base_strength) * 1.5;
            }

            // 2. Decoy: amazing on enemy Spy sitting on our board or on a Medic!
            if def.is_decoy() {
                if has_board_spy_for_decoy {
                    return 105.0;
                }
                let has_board_medic = CombatRow::ALL.iter().any(|&r| {
                    state.board.row(side, r).units.iter().any(|u| {
                        catalog
                            .get(u.def_id)
                            .is_some_and(|d| d.is_decoy_target() && d.has_medic())
                    })
                });
                if has_board_medic && !state.medic_candidate_indices(side, catalog).is_empty() {
                    return 45.0;
                }
                if me_p.gems == 2 && opp_p.gems == 1 {
                    return -25.0;
                }
                return 5.0;
            }

            // 3. Global Scorch: compute exact net swing (destroyed opp - destroyed mine).
            if def.has_scorch_global() {
                let swing = estimate_global_scorch_swing(state, side, catalog);
                if swing <= 0 {
                    return -90.0;
                }
                return f64::from(swing) * 2.2 - 8.0;
            }

            // 4. Weather: compute net swing on current board; strongly penalize WeatherBackfire.
            if let Some(wk) = def.weather_kind() {
                let swing = estimate_weather_swing(state, side, wk, catalog);
                if swing <= 0 {
                    return -75.0 + f64::from(swing);
                }
                return f64::from(swing) * 1.8 - 6.0;
            }

            // 5. Row Horn / Row Mardroeme: avoid premature horn on empty/weak row!
            if def.has_row_horn() {
                let target_row = row.unwrap_or(CombatRow::Close);
                let row_sum = summary.row(side, target_row);
                let non_hero_str: u32 = row_sum
                    .cards
                    .iter()
                    .filter(|c| !c.is_hero && !c.is_decoy)
                    .map(|c| u32::from(c.final_strength))
                    .sum();
                if non_hero_str < 6 {
                    return -45.0;
                }
                return f64::from(non_hero_str) * 1.3;
            }

            if def.has_row_mardroeme() {
                let target_row = row.unwrap_or(CombatRow::Close);
                let berserkers = state
                    .board
                    .row(side, target_row)
                    .units
                    .iter()
                    .filter(|u| {
                        catalog
                            .get(u.def_id)
                            .is_some_and(|d| d.berserker_token().is_some())
                    })
                    .count();
                if berserkers == 0 {
                    return -50.0;
                }
                return (berserkers as f64) * 18.0;
            }

            // 6. Standard Unit plays: evaluate immediate board value + tactical synergies.
            let target_row = row
                .or_else(|| def.rows.first().copied())
                .unwrap_or(CombatRow::Close);
            let mut val = f64::from(def.base_strength);

            // Weather avoidance for non-hero agile / normal units.
            if !def.is_hero && state.board.is_row_weathered(target_row) && def.base_strength > 1 {
                if state.is_king_bran_active(side) {
                    val = f64::from((def.base_strength / 2).max(1));
                } else {
                    val = 1.0;
                }
            }

            // Row horn bonus on target row.
            if !def.is_hero
                && state
                    .board
                    .row(side, target_row)
                    .slot
                    .as_ref()
                    .is_some_and(|s| s.kind() == RowSlotKind::Horn)
            {
                val *= 2.0;
            }

            // Avenger (Cow/Kambi): awesome in R1 & R2 for carryover, weak in R3.
            if def.avenger_token().is_some() {
                if state.round < 3 {
                    val += 24.0;
                } else {
                    val -= 4.0;
                }
            }

            // Medic: value best revivable card in graveyard.
            if def.has_medic() {
                let best_revive = state
                    .medic_candidate_indices(side, catalog)
                    .into_iter()
                    .filter_map(|idx| me_p.graveyard.get(idx))
                    .filter_map(|inst| catalog.get(inst.def_id))
                    .map(|d| {
                        if d.has_spy() {
                            22.0
                        } else {
                            f64::from(d.base_strength) + if d.has_medic() { 6.0 } else { 0.0 }
                        }
                    })
                    .fold(0.0_f64, f64::max);
                if best_revive == 0.0 {
                    // Save medic if graveyard is empty!
                    val -= 10.0;
                } else {
                    val += best_revive * 1.3;
                }
            }

            // Row scorch unit (Villentretenmerth / Toad / Schirru).
            if let Some(srow) = def.scorch_row() {
                let opp_row = summary.row(opp, srow);
                if opp_row.total >= 10 {
                    let max_target = opp_row
                        .cards
                        .iter()
                        .filter(|c| !c.is_hero && !c.is_decoy)
                        .map(|c| c.final_strength)
                        .max()
                        .unwrap_or(0);
                    let count = opp_row
                        .cards
                        .iter()
                        .filter(|c| !c.is_hero && !c.is_decoy && c.final_strength == max_target)
                        .count();
                    val += f64::from(max_target) * (count as f64) * 1.6;
                } else {
                    // Prefer holding row-scorch until threshold is reached.
                    val -= 6.0;
                }
            }

            // Tight bond bonus when partner already stands on row.
            if let Some(group) = def.tight_bond_group() {
                let partners = state
                    .board
                    .row(side, target_row)
                    .units
                    .iter()
                    .filter(|u| {
                        catalog
                            .get(u.def_id)
                            .is_some_and(|d| d.tight_bond_group() == Some(group))
                    })
                    .count();
                if partners > 0 {
                    val += f64::from(def.base_strength) * (partners as f64) * 1.8;
                }
            }

            // Muster bonus (pulls copies from deck!).
            if def.muster_group().is_some() {
                let deck_pulls = me_p
                    .deck
                    .iter()
                    .filter(|c| {
                        catalog
                            .get(c.def_id)
                            .is_some_and(|d| d.is_muster_pulled_by(def))
                    })
                    .count();
                val += (deck_pulls as f64) * 7.5;
            }

            // In R2 (2, 1) without spies, penalize spending high-value cards when Dry Pass is better.
            if me_p.gems == 2 && opp_p.gems == 1 && !opp_p.passed {
                val -= 30.0;
                if def.is_hero {
                    val -= 15.0;
                }
            }

            // In R1 (2, 2), prefer saving massive heroes for later unless needed.
            if me_p.gems == 2 && opp_p.gems == 2 && def.is_hero && score_diff > -8 {
                val -= 6.0;
            }

            val
        }

        PlayerAction::UseLeader => {
            if opp_p.passed && me_wins_now {
                return -80.0;
            }
            if me_p.gems == 2 && opp_p.gems == 1 && !opp_p.passed {
                // Save leader for R3 unless stealing a spy from opponent graveyard.
                if me_p.leader_ability == LeaderAbility::EmhyrTheRelentless {
                    let opp_has_spy_grave = opp_p
                        .graveyard
                        .iter()
                        .any(|c| catalog.get(c.def_id).is_some_and(CardDef::has_spy));
                    if opp_has_spy_grave {
                        return 95.0;
                    }
                }
                return -35.0;
            }
            if let Some(srow) = me_p.leader_ability.scorch_row() {
                let opp_row = summary.row(opp, srow);
                let max_s = opp_row
                    .cards
                    .iter()
                    .filter(|c| !c.is_hero && !c.is_decoy)
                    .map(|c| c.final_strength)
                    .max()
                    .unwrap_or(0);
                f64::from(max_s) * 1.8
            } else if let Some(hrow) = me_p.leader_ability.horn_row() {
                let my_row = summary.row(side, hrow);
                let non_hero: u32 = my_row
                    .cards
                    .iter()
                    .filter(|c| !c.is_hero && !c.is_decoy)
                    .map(|c| u32::from(c.final_strength))
                    .sum();
                if non_hero < 8 {
                    -30.0
                } else {
                    f64::from(non_hero) * 1.3
                }
            } else if let Some(wk) = me_p.leader_ability.fixed_deck_weather() {
                let swing = estimate_weather_swing(state, side, wk, catalog);
                if swing <= 4 {
                    -40.0
                } else {
                    f64::from(swing) * 1.7
                }
            } else if me_p.leader_ability == LeaderAbility::FoltestLordCommander {
                let swing = estimate_weather_swing(state, side, WeatherKind::Clear, catalog);
                if swing <= 2 {
                    -35.0
                } else {
                    f64::from(swing) * 1.7
                }
            } else {
                12.0
            }
        }

        _ => 0.0,
    }
}

fn score_pending_action(
    state: &MatchState,
    side: Side,
    pending: &PendingEffect,
    action: PlayerAction,
    catalog: &CardCatalog,
) -> f64 {
    match (pending, action) {
        (PendingEffect::ScoiaTaelFirstTurn { .. }, PlayerAction::ChooseFirstTurn { starter }) => {
            // Going second grants reactive last-say and superior pass control.
            if starter == side.opponent() {
                50.0
            } else {
                -10.0
            }
        }
        (PendingEffect::Mulligan { .. }, PlayerAction::MulliganCard { hand_index }) => {
            let me_p = state.player(side);
            let mut deck_counts: BTreeMap<CardDefId, u8> = BTreeMap::new();
            for c in &me_p.deck {
                let entry = deck_counts.entry(c.def_id).or_insert(0);
                *entry = entry.saturating_add(1);
            }
            let scores = mulligan_swap_scores(&me_p.hand, Some(&deck_counts), catalog);
            scores.get(hand_index).copied().unwrap_or(-10.0)
        }
        (PendingEffect::Mulligan { .. }, PlayerAction::FinishMulligan) => 0.0,
        (
            PendingEffect::ChooseDecoyTarget { .. },
            PlayerAction::PickBoardTarget { owner, row, slot },
        ) => {
            let Some(inst) = state.board.row(owner, row).units.get(slot) else {
                return -50.0;
            };
            let Some(def) = catalog.get(inst.def_id) else {
                return 0.0;
            };
            if def.has_spy() {
                return 120.0;
            }
            if def.has_medic() {
                return 60.0;
            }
            if def.scorch_row().is_some() {
                return 45.0;
            }
            15.0 - f64::from(def.base_strength)
        }
        (
            PendingEffect::ChooseMedicTarget { .. } | PendingEffect::ChooseGraveyardToHand { .. },
            PlayerAction::PickGraveyard { index },
        ) => {
            let source_side = match pending {
                PendingEffect::ChooseGraveyardToHand { source_side, .. } => *source_side,
                _ => side,
            };
            let Some(inst) = state.player(source_side).graveyard.get(index) else {
                return -50.0;
            };
            let Some(def) = catalog.get(inst.def_id) else {
                return 0.0;
            };
            let mut score = f64::from(def.base_strength);
            if def.has_spy() {
                score += 60.0;
            }
            if def.has_medic() {
                score += 20.0;
            }
            if def.tight_bond_group().is_some() || def.has_morale_boost() || def.has_unit_horn() {
                score += 10.0;
            }
            score
        }
        (PendingEffect::ChooseDiscardCards { .. }, PlayerAction::PickDiscard { hand_index }) => {
            let Some(inst) = state.player(side).hand.get(hand_index) else {
                return -50.0;
            };
            let Some(def) = catalog.get(inst.def_id) else {
                return 0.0;
            };
            // Discarding Cow/Kambi triggers Avenger next round!
            if def.avenger_token().is_some() && state.round < 3 {
                return 80.0;
            }
            if def.has_spy() || def.is_hero || def.is_decoy() {
                return -80.0;
            }
            20.0 - f64::from(def.base_strength)
        }
        (PendingEffect::ChooseDeckCard { .. }, PlayerAction::PickDeck { def_id }) => {
            let Some(def) = catalog.get(def_id) else {
                return 0.0;
            };
            let empty_bonds = BTreeMap::new();
            let is_final_round =
                state.player(side).gems == 1 && state.player(side.opponent()).gems == 1;
            card_intrinsic_value(
                def,
                !state.medic_candidate_indices(side, catalog).is_empty(),
                is_final_round,
                &empty_bonds,
            )
        }
        (PendingEffect::ChooseDeckWeather { .. }, PlayerAction::PickDeck { def_id }) => {
            let Some(def) = catalog.get(def_id) else {
                return 0.0;
            };
            if let Some(wk) = def.weather_kind() {
                f64::from(estimate_weather_swing(state, side, wk, catalog))
            } else {
                0.0
            }
        }
        (PendingEffect::ChooseAgileRow { card, .. }, PlayerAction::PickRow { row }) => {
            let mut score = 0.0;
            let is_hero = catalog.get(card.def_id).is_some_and(|d| d.is_hero);
            if !is_hero && state.board.is_row_weathered(row) {
                score -= 20.0;
            }
            if state
                .board
                .row(side, row)
                .slot
                .as_ref()
                .is_some_and(|s| s.kind() == RowSlotKind::Horn)
            {
                score += 15.0;
            }
            score
        }
        (PendingEffect::ChooseRowSlot { slot_kind, .. }, PlayerAction::PickRow { row }) => {
            let summary = state.scores(catalog);
            match slot_kind {
                RowSlotKind::Horn => {
                    let non_hero: u32 = summary
                        .row(side, row)
                        .cards
                        .iter()
                        .filter(|c| !c.is_hero && !c.is_decoy)
                        .map(|c| u32::from(c.final_strength))
                        .sum();
                    f64::from(non_hero)
                }
                RowSlotKind::Mardroeme => {
                    let count = state
                        .board
                        .row(side, row)
                        .units
                        .iter()
                        .filter(|u| {
                            catalog
                                .get(u.def_id)
                                .is_some_and(|d| d.berserker_token().is_some())
                        })
                        .count();
                    (count as f64) * 15.0
                }
            }
        }
        (PendingEffect::AcknowledgeRevealedHand { .. }, PlayerAction::Acknowledge) => 10.0,
        _ => 0.0,
    }
}

/// Estimates net board strength swing (`opp_loss - my_loss`) of applying a global `Scorch`.
#[must_use]
pub fn estimate_global_scorch_swing(state: &MatchState, side: Side, catalog: &CardCatalog) -> i32 {
    let summary = state.scores(catalog);
    let mut max_str: u16 = 0;
    for s in Side::ALL {
        for row in CombatRow::ALL {
            for card in &summary.row(s, row).cards {
                if !card.is_hero && !card.is_decoy && card.final_strength > max_str {
                    max_str = card.final_strength;
                }
            }
        }
    }
    if max_str == 0 {
        return 0;
    }

    let mut opp_loss: i32 = 0;
    let mut my_loss: i32 = 0;
    for s in Side::ALL {
        for row in CombatRow::ALL {
            for card in &summary.row(s, row).cards {
                if !card.is_hero && !card.is_decoy && card.final_strength == max_str {
                    if s == side {
                        my_loss += i32::from(card.final_strength);
                    } else {
                        opp_loss += i32::from(card.final_strength);
                    }
                }
            }
        }
    }
    opp_loss - my_loss
}

/// Estimates net board strength swing (`(my_after - opp_after) - (my_before - opp_before)`)
/// of playing `weather_kind`.
#[must_use]
pub fn estimate_weather_swing(
    state: &MatchState,
    side: Side,
    weather_kind: WeatherKind,
    catalog: &CardCatalog,
) -> i32 {
    let before = state.scores(catalog);
    let opp = side.opponent();
    let before_diff = before.side_total(side) as i32 - before.side_total(opp) as i32;

    let mut probe = state.clone();
    if weather_kind == WeatherKind::Clear {
        probe.board.weather.clear();
    } else if !probe.board.weather.iter().any(|w| w.kind == weather_kind) {
        let def_id = catalog
            .find_weather(weather_kind)
            .map_or(CardDefId(0), |d| d.id);
        let inst = probe.alloc_instance(def_id);
        probe.board.weather.push(gwt_core::WeatherCard {
            instance: inst,
            owner: side,
            kind: weather_kind,
        });
    }

    let after = probe.scores(catalog);
    let after_diff = after.side_total(side) as i32 - after.side_total(opp) as i32;
    after_diff - before_diff
}
