// SPDX-License-Identifier: GPL-3.0-only

//! Post-match offline macro coach (`coach.rs`).
//!
//! Replays a verified `ReplayRecord` step-by-step using strictly zero-leak `BotView`
//! projections, computes `ΔWP`, `ΔCA`, `CoachRating`, and diagnoses the 6 canonical
//! Witcher 3 Gwent macro blunders (`docs/07 §3`).

use std::sync::atomic::{AtomicBool, Ordering};

use gwt_core::{
    BotView, CardCatalog, CardDef, CombatRow, MatchState, PendingEffect, PlayerAction, ReplayError,
    ReplayPlayer, ReplayRecord, Side,
};
use serde::{Deserialize, Serialize};

use crate::eval::{
    estimate_global_scorch_swing, estimate_weather_swing, evaluate_match_state,
    mulligan_swap_scores, wins_current_round_score,
};
use crate::mcts::{PvCandidate, SearchConfig, choose_action_cancellable};

/// Six Gwent-specific macro blunder diagnosis tags (`docs/05 §3.2`, `docs/07 §3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CoachTag {
    LatePassCardBleed,
    PrematureScorchOrHorn,
    MissedSpyDecoyChain,
    MusterMulliganTrap,
    OvercommitRoundOne,
    WeatherBackfire,
}

/// Five-tier move quality rating (`docs/05 §3.2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CoachRating {
    Best,
    Good,
    Inaccuracy,
    Mistake,
    Blunder,
}

/// Per-decision offline analysis entry (`docs/05 §3.2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachMoveFeedback {
    pub ply: u32,
    pub side: Side,
    pub round: u8,
    pub played_action: PlayerAction,
    pub recommended_action: PlayerAction,
    pub played_win_prob: f64,
    pub best_win_prob: f64,
    pub wp_loss: f64,
    pub ca_loss: f64,
    pub rating: CoachRating,
    pub tags: Vec<CoachTag>,
    pub top_candidates: Vec<PvCandidate>,
}

/// Aggregated post-match coach report (`docs/05 §3.2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachReport {
    pub moves: Vec<CoachMoveFeedback>,
    pub p1_accuracy: f64,
    pub p2_accuracy: f64,
}

/// Alternate-timeline match state branched from a verified replay at a single ply (`docs/05 §7.1`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WhatIfBranch {
    pub ply: u32,
    pub actor: Side,
    pub applied_action: Option<PlayerAction>,
    pub branch_state: MatchState,
}

/// Replays `record` to the exact pre-state at `target_ply` (0-based ply index matching
/// `CoachMoveFeedback::ply`). When `override_action` is `Some(act)`, validates and applies
/// that action (e.g., Coach's recommended move) so the TUI can seamlessly hand control to the
/// player to play out the alternate timeline from `branch_state`.
///
/// # Errors
///
/// Returns `ReplayError` if `record` fails schema/setup/checksum verification, if `target_ply`
/// is out of range for `record`, or if `override_action` is illegal in the reconstructed state.
pub fn build_coach_what_if_state(
    record: &ReplayRecord,
    target_ply: u32,
    override_action: Option<PlayerAction>,
    catalog: &CardCatalog,
) -> Result<WhatIfBranch, ReplayError> {
    let mut player = ReplayPlayer::new(record.clone(), catalog)?;
    let target_cursor = player
        .record()
        .steps
        .iter()
        .position(|step| step.ply == target_ply)
        .ok_or(ReplayError::PlyOutOfRange(target_ply as usize))?;

    player.seek(target_cursor, catalog)?;

    let mut branch_state = player.state().clone();
    let actor = branch_state.current_actor();
    if let Some(action) = override_action {
        branch_state.apply_action(action, catalog)?;
    }

    Ok(WhatIfBranch {
        ply: target_ply,
        actor,
        applied_action: override_action,
        branch_state,
    })
}

/// Scans a verified replay offline without progress reporting.
///
/// # Errors
///
/// Returns `ReplayError` if the replay fails schema, actor, rule, or checksum verification.
pub fn scan_decisions_coach(
    record: &ReplayRecord,
    catalog: &CardCatalog,
    config: SearchConfig,
    cancel: &AtomicBool,
) -> Result<CoachReport, ReplayError> {
    scan_decisions_coach_with_progress(record, catalog, config, cancel, |_, _| {})
}

/// Scans a verified replay offline, invoking `on_progress(completed_steps, total_steps)` after each step.
///
/// # Errors
///
/// Returns `ReplayError` if the replay fails schema, actor, rule, or checksum verification.
pub fn scan_decisions_coach_with_progress<F: FnMut(usize, usize)>(
    record: &ReplayRecord,
    catalog: &CardCatalog,
    config: SearchConfig,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<CoachReport, ReplayError> {
    let mut player = ReplayPlayer::new(record.clone(), catalog)?;
    let total_steps = player.total_steps();
    let mut moves = Vec::new();
    let mut p1_acc_sum = 0.0_f64;
    let mut p1_count = 0usize;
    let mut p2_acc_sum = 0.0_f64;
    let mut p2_count = 0usize;

    for step_idx in 0..total_steps {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let pre_state = player.state().clone();
        let Some((step, _events)) = player.step_forward(catalog)? else {
            break;
        };
        let post_state = player.state();

        let view = pre_state.bot_view(step.actor, catalog);
        if view.legal_actions.len() > 1 {
            let step_cfg = SearchConfig {
                seed: config.seed.map(|s| s.wrapping_add(u64::from(step.ply))),
                ..config
            };
            if let Some(search) = choose_action_cancellable(&view, catalog, step_cfg, cancel) {
                let feedback = build_move_feedback(
                    &pre_state,
                    post_state,
                    &view,
                    step.ply,
                    step.actor,
                    step.action,
                    &search.top_candidates,
                    catalog,
                );
                let move_acc = (1.0 - (feedback.wp_loss * 2.5).min(1.0)) * 100.0;
                match step.actor {
                    Side::P1 => {
                        p1_acc_sum += move_acc;
                        p1_count += 1;
                    }
                    Side::P2 => {
                        p2_acc_sum += move_acc;
                        p2_count += 1;
                    }
                }
                moves.push(feedback);
            }
        }

        on_progress(step_idx + 1, total_steps);
    }

    let p1_accuracy = if p1_count == 0 {
        100.0
    } else {
        (p1_acc_sum / p1_count as f64).clamp(0.0, 100.0)
    };
    let p2_accuracy = if p2_count == 0 {
        100.0
    } else {
        (p2_acc_sum / p2_count as f64).clamp(0.0, 100.0)
    };

    Ok(CoachReport {
        moves,
        p1_accuracy,
        p2_accuracy,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_move_feedback(
    pre_state: &MatchState,
    post_state: &MatchState,
    view: &BotView,
    ply: u32,
    side: Side,
    played_action: PlayerAction,
    candidates: &[PvCandidate],
    catalog: &CardCatalog,
) -> CoachMoveFeedback {
    let best = candidates.first().cloned().unwrap_or_else(|| PvCandidate {
        action: played_action,
        win_prob: 0.5,
        expected_ca: 0.0,
        visits: 1,
        pv: vec![played_action],
    });

    let matched_played = candidates
        .iter()
        .find(|c| actions_isomorphic(view, c.action, played_action));

    let (played_win_prob, played_ca) = if let Some(found) = matched_played {
        (found.win_prob, found.expected_ca)
    } else {
        let post_eval = evaluate_match_state(post_state, side, catalog);
        (post_eval.win_prob, f64::from(post_eval.card_advantage))
    };

    let best_win_prob = best.win_prob.max(played_win_prob);
    let wp_loss = (best_win_prob - played_win_prob).max(0.0);
    let ca_loss = (best.expected_ca - played_ca).max(0.0);

    let same_as_best = actions_isomorphic(view, played_action, best.action);
    let rating = if same_as_best || wp_loss < 0.015 {
        CoachRating::Best
    } else if wp_loss < 0.045 {
        CoachRating::Good
    } else if wp_loss < 0.095 {
        CoachRating::Inaccuracy
    } else if wp_loss < 0.175 {
        CoachRating::Mistake
    } else {
        CoachRating::Blunder
    };

    let tags = diagnose_coach_tags(
        pre_state,
        view,
        side,
        played_action,
        best.action,
        wp_loss,
        ca_loss,
        catalog,
    );

    CoachMoveFeedback {
        ply,
        side,
        round: pre_state.round,
        played_action,
        recommended_action: best.action,
        played_win_prob,
        best_win_prob,
        wp_loss,
        ca_loss,
        rating,
        tags,
        top_candidates: candidates.iter().take(4).cloned().collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn diagnose_coach_tags(
    pre_state: &MatchState,
    view: &BotView,
    side: Side,
    played: PlayerAction,
    recommended: PlayerAction,
    wp_loss: f64,
    ca_loss: f64,
    catalog: &CardCatalog,
) -> Vec<CoachTag> {
    let mut tags = Vec::new();
    let opp = side.opponent();
    let me_p = pre_state.player(side);
    let opp_p = pre_state.player(opp);
    let summary = pre_state.scores(catalog);
    let my_total = summary.side_total(side) as i32;
    let opp_total = summary.side_total(opp) as i32;
    let score_diff = my_total - opp_total;

    // 1. LatePassCardBleed: failed to Pass when Pass was recommended and bled card advantage.
    if recommended == PlayerAction::Pass
        && played != PlayerAction::Pass
        && (ca_loss >= 0.5 || (pre_state.round <= 2 && wp_loss >= 0.045))
    {
        tags.push(CoachTag::LatePassCardBleed);
    }

    // 2. PrematureScorchOrHorn: scorched with <= 0 net swing or horned a near-empty row.
    if let PlayerAction::PlayCard { hand_index, row } = played
        && let Some(inst) = me_p.hand.get(hand_index)
        && let Some(def) = catalog.get(inst.def_id)
    {
        if def.has_scorch_global() && estimate_global_scorch_swing(pre_state, side, catalog) <= 0 {
            tags.push(CoachTag::PrematureScorchOrHorn);
        } else if def.has_row_horn() {
            let target_row = row.unwrap_or(CombatRow::Close);
            let non_hero: u32 = summary
                .row(side, target_row)
                .cards
                .iter()
                .filter(|c| !c.is_hero && !c.is_decoy)
                .map(|c| u32::from(c.final_strength))
                .sum();
            if non_hero < 6 {
                tags.push(CoachTag::PrematureScorchOrHorn);
            }
        }
    } else if played == PlayerAction::UseLeader
        && let Some(hrow) = me_p.leader_ability.horn_row()
    {
        let non_hero: u32 = summary
            .row(side, hrow)
            .cards
            .iter()
            .filter(|c| !c.is_hero && !c.is_decoy)
            .map(|c| u32::from(c.final_strength))
            .sum();
        if non_hero < 6 {
            tags.push(CoachTag::PrematureScorchOrHorn);
        }
    }

    // 3. MissedSpyDecoyChain: missed a recommended Spy, Spy-Decoy, or Spy-Medic play.
    if !actions_isomorphic(view, played, recommended)
        && is_spy_decoy_chain_action(pre_state, side, recommended, catalog)
        && !is_spy_decoy_chain_action(pre_state, side, played, catalog)
        && (wp_loss >= 0.025 || ca_loss >= 0.4)
    {
        tags.push(CoachTag::MissedSpyDecoyChain);
    }

    // 4. MusterMulliganTrap: skipped swapping duplicate muster card or swapped a staple instead.
    if matches!(
        pre_state.pending_stack.last(),
        Some(PendingEffect::Mulligan { .. })
    ) {
        let scores = mulligan_swap_scores(&view.my_hand, Some(&view.my_deck_counts), catalog);
        let has_muster_brick = scores.iter().any(|&s| s >= 80.0);
        if has_muster_brick {
            match played {
                PlayerAction::FinishMulligan => {
                    tags.push(CoachTag::MusterMulliganTrap);
                }
                PlayerAction::MulliganCard { hand_index } => {
                    let chosen_score = scores.get(hand_index).copied().unwrap_or(0.0);
                    if chosen_score < 60.0 {
                        tags.push(CoachTag::MusterMulliganTrap);
                    }
                }
                _ => {}
            }
        }
    }

    // 5. OvercommitRoundOne: kept spending cards in R1 (2, 2) despite winning vs passed opp or huge gap.
    if pre_state.round == 1 && me_p.gems == 2 && opp_p.gems == 2 && played != PlayerAction::Pass {
        let me_wins = wins_current_round_score(my_total, opp_total, me_p.faction, opp_p.faction);
        let already_won_passed = opp_p.passed && me_wins;
        let hopeless_or_excessive =
            (score_diff <= -20 || score_diff >= 22) && me_p.hand.len() <= opp_p.hand.len();
        if (already_won_passed || (hopeless_or_excessive && wp_loss >= 0.045))
            && !is_spy_decoy_chain_action(pre_state, side, played, catalog)
        {
            tags.push(CoachTag::OvercommitRoundOne);
        }
    }

    // 6. WeatherBackfire: applied weather that hurt our own board more than opponent's.
    if let PlayerAction::PlayCard { hand_index, .. } = played
        && let Some(inst) = me_p.hand.get(hand_index)
        && let Some(def) = catalog.get(inst.def_id)
        && let Some(wk) = def.weather_kind()
        && estimate_weather_swing(pre_state, side, wk, catalog) < 0
    {
        tags.push(CoachTag::WeatherBackfire);
    } else if played == PlayerAction::UseLeader
        && let Some(wk) = me_p.leader_ability.fixed_deck_weather()
        && estimate_weather_swing(pre_state, side, wk, catalog) < 0
    {
        tags.push(CoachTag::WeatherBackfire);
    }

    tags
}

fn is_spy_decoy_chain_action(
    state: &MatchState,
    side: Side,
    action: PlayerAction,
    catalog: &CardCatalog,
) -> bool {
    let me_p = state.player(side);
    match action {
        PlayerAction::PlayCard { hand_index, .. } => {
            let Some(inst) = me_p.hand.get(hand_index) else {
                return false;
            };
            let Some(def) = catalog.get(inst.def_id) else {
                return false;
            };
            if def.has_spy() {
                return true;
            }
            if def.is_decoy() {
                return CombatRow::ALL.iter().any(|&row| {
                    state.board.row(side, row).units.iter().any(|u| {
                        catalog
                            .get(u.def_id)
                            .is_some_and(|d| d.is_decoy_target() && d.has_spy())
                    })
                });
            }
            if def.has_medic() {
                return state
                    .medic_candidate_indices(side, catalog)
                    .into_iter()
                    .any(|idx| {
                        me_p.graveyard
                            .get(idx)
                            .and_then(|c| catalog.get(c.def_id))
                            .is_some_and(CardDef::has_spy)
                    });
            }
            false
        }
        PlayerAction::PickBoardTarget { owner, row, slot } => state
            .board
            .row(owner, row)
            .units
            .get(slot)
            .and_then(|c| catalog.get(c.def_id))
            .is_some_and(CardDef::has_spy),
        PlayerAction::PickGraveyard { index } => me_p
            .graveyard
            .get(index)
            .and_then(|c| catalog.get(c.def_id))
            .is_some_and(CardDef::has_spy),
        _ => false,
    }
}

fn actions_isomorphic(view: &BotView, a: PlayerAction, b: PlayerAction) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (
            PlayerAction::PlayCard {
                hand_index: ia,
                row: ra,
            },
            PlayerAction::PlayCard {
                hand_index: ib,
                row: rb,
            },
        ) => {
            ra == rb
                && view
                    .my_hand
                    .get(ia)
                    .zip(view.my_hand.get(ib))
                    .is_some_and(|(ca, cb)| ca.def_id == cb.def_id)
        }
        (
            PlayerAction::MulliganCard { hand_index: ia },
            PlayerAction::MulliganCard { hand_index: ib },
        )
        | (
            PlayerAction::PickDiscard { hand_index: ia },
            PlayerAction::PickDiscard { hand_index: ib },
        ) => view
            .my_hand
            .get(ia)
            .zip(view.my_hand.get(ib))
            .is_some_and(|(ca, cb)| ca.def_id == cb.def_id),
        _ => false,
    }
}
