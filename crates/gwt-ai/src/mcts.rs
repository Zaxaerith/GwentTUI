// SPDX-License-Identifier: GPL-3.0-only

//! Determinized IS-MCTS (PIMC) macro search engine (`mcts.rs`).
//!
//! Features:
//! - Strictly isolated behind `&BotView` via `belief::sample_determinization`.
//! - Isomorphic action folding (identical card copies in hand / board / graveyard share one branch).
//! - Explicit `Pass` nodes evaluated alongside card plays in the same cross-round value scale.
//! - PUCT selection with domain priors + heuristic macro rollouts that always finish the round.
//! - Per-difficulty `Pass` verdict guard aligned with `gwent-legacy` Easy / Normal pacing
//!   (R1 anti-tanking, spy-first, Dry Pass, hopeless-deficit concession).
//! - Real-time `AtomicBool` cancellation + 4 difficulty budgets (`Novice` -> `Master`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use gwt_core::{
    BotView, CardCatalog, CardDef, CardDefId, CombatRow, Faction, MatchPhase, MatchState,
    Mulberry32, NpcDifficulty, PlayerAction, Side, VisiblePendingEffect, WeatherKind,
};
use serde::{Deserialize, Serialize};

use crate::belief::{fold_seed_u32, public_view_seed, sample_determinization};
use crate::eval::{
    action_heuristic_score, action_heuristic_score_with_summary, evaluate_match_state,
    evaluate_position, mulligan_swap_scores, wins_current_round_score,
};

/// Four AI difficulty tiers aligned with the 72 Continent NPCs (`docs/07 §1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AiDifficulty {
    Novice,
    #[default]
    Adept,
    Veteran,
    Master,
}

impl AiDifficulty {
    /// Canonical GWI option string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Novice => "Novice",
            Self::Adept => "Adept",
            Self::Veteran => "Veteran",
            Self::Master => "Master",
        }
    }

    /// Parses a difficulty name case-insensitively.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "novice" => Some(Self::Novice),
            "adept" => Some(Self::Adept),
            "veteran" => Some(Self::Veteran),
            "master" => Some(Self::Master),
            _ => None,
        }
    }

    /// Returns the default search budget (`time_budget_ms`, `samples`) for this tier.
    #[must_use]
    pub const fn default_search_config(self) -> SearchConfig {
        let (time_budget_ms, samples) = match self {
            Self::Novice => (60, 4),
            Self::Adept => (150, 8),
            Self::Veteran => (300, 16),
            Self::Master => (500, 32),
        };
        SearchConfig {
            difficulty: self,
            time_budget_ms,
            samples,
            seed: None,
        }
    }

    /// Maximum rollout plies. Every rollout additionally stops as soon as the current round
    /// resolves, so Veteran / Master budgets are long enough to always play the current round
    /// to completion (no half-round truncated leaf values).
    const fn rollout_plies(self) -> usize {
        match self {
            Self::Novice => 6,
            Self::Adept => 12,
            Self::Veteran => 32,
            Self::Master => 72,
        }
    }

    const fn iters_per_sample(self) -> u32 {
        match self {
            Self::Novice => 16,
            Self::Adept => 32,
            Self::Veteran => 48,
            Self::Master => 72,
        }
    }
}

impl From<NpcDifficulty> for AiDifficulty {
    fn from(value: NpcDifficulty) -> Self {
        match value {
            NpcDifficulty::Novice => Self::Novice,
            NpcDifficulty::Adept => Self::Adept,
            NpcDifficulty::Veteran => Self::Veteran,
            NpcDifficulty::Master => Self::Master,
        }
    }
}

/// Configuration parameters for `gwt-ai` search and `GWI v1` sessions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchConfig {
    pub difficulty: AiDifficulty,
    pub time_budget_ms: u64,
    pub samples: u32,
    pub seed: Option<u64>,
}

impl Default for SearchConfig {
    fn default() -> Self {
        AiDifficulty::default().default_search_config()
    }
}

/// Ranked principal-variation candidate returned by `choose_action` and `multi_pv` (`docs/05 §3.2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PvCandidate {
    pub action: PlayerAction,
    pub win_prob: f64,
    pub expected_ca: f64,
    pub visits: u32,
    pub pv: Vec<PlayerAction>,
}

/// Complete search outcome returned by `choose_action` / `choose_action_cancellable` (`docs/05 §3.2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub best_action: PlayerAction,
    pub win_prob: f64,
    pub expected_ca: f64,
    pub samples_evaluated: u32,
    pub nodes: u64,
    pub elapsed_ms: u64,
    pub pv: Vec<PlayerAction>,
    pub top_candidates: Vec<PvCandidate>,
}

#[derive(Debug, Clone)]
struct RootStat {
    action: PlayerAction,
    prior: f64,
    visits: u32,
    wp_sum: f64,
    ca_sum: f64,
    best_line: Vec<PlayerAction>,
}

impl RootStat {
    fn mean_wp(&self) -> f64 {
        if self.visits == 0 {
            0.5
        } else {
            (self.wp_sum / f64::from(self.visits)).clamp(0.0, 1.0)
        }
    }

    fn mean_ca(&self) -> f64 {
        if self.visits == 0 {
            0.0
        } else {
            self.ca_sum / f64::from(self.visits)
        }
    }
}

/// Chooses the best legal action for `view.side` without external cancellation.
#[must_use]
pub fn choose_action(
    view: &BotView,
    catalog: &CardCatalog,
    config: SearchConfig,
) -> Option<SearchResult> {
    let cancel = AtomicBool::new(false);
    choose_action_cancellable(view, catalog, config, &cancel)
}

/// Chooses the best legal action for `view.side`, polling `cancel` for real-time interruption.
#[must_use]
pub fn choose_action_cancellable(
    view: &BotView,
    catalog: &CardCatalog,
    config: SearchConfig,
    cancel: &AtomicBool,
) -> Option<SearchResult> {
    if view.side != view.active_side
        || view.legal_actions.is_empty()
        || matches!(view.phase, MatchPhase::Finished(_))
    {
        return None;
    }

    let start = Instant::now();

    // Fast path: forced single legal action (e.g., Acknowledge or only 1 row/target).
    if view.legal_actions.len() == 1 {
        let action = view.legal_actions[0];
        let eval = evaluate_position(view, catalog);
        let candidate = PvCandidate {
            action,
            win_prob: eval.win_prob,
            expected_ca: f64::from(eval.card_advantage),
            visits: 1,
            pv: vec![action],
        };
        return Some(SearchResult {
            best_action: action,
            win_prob: eval.win_prob,
            expected_ca: f64::from(eval.card_advantage),
            samples_evaluated: 1,
            nodes: 1,
            elapsed_ms: start.elapsed().as_millis() as u64,
            pv: vec![action],
            top_candidates: vec![candidate],
        });
    }

    // Specialized Mulligan decision path: combines exact Mulligan heuristic with PIMC rollouts.
    if matches!(view.pending, Some(VisiblePendingEffect::Mulligan { .. })) {
        return Some(choose_mulligan_action(view, catalog, config, start));
    }

    // Specialized Scoia'tael first-turn choice: always prefer going second (reactive last-say).
    if matches!(view.pending, Some(VisiblePendingEffect::ScoiaTaelFirstTurn)) {
        return Some(choose_scoia_first_turn(view, catalog, start));
    }

    // Fold isomorphic root actions (duplicate card copies in hand).
    let folded_actions = fold_isomorphic_root_actions(view);
    let base_seed = config.seed.unwrap_or_else(|| public_view_seed(view));

    // Seed initial root stats using heuristic priors from sample 0.
    let init_world = sample_determinization(view, catalog, base_seed);
    let raw_priors: Vec<f64> = folded_actions
        .iter()
        .map(|&act| action_heuristic_score(&init_world, view.side, act, catalog))
        .collect();
    let probs = softmax_priors(&raw_priors, 18.0);

    let mut stats: Vec<RootStat> = folded_actions
        .iter()
        .zip(probs.iter())
        .map(|(&action, &prior)| RootStat {
            action,
            prior,
            visits: 0,
            wp_sum: 0.0,
            ca_sum: 0.0,
            best_line: vec![action],
        })
        .collect();

    let target_samples = config.samples.max(1);
    let time_budget = config.time_budget_ms;
    let iters_per_sample = config.difficulty.iters_per_sample();
    let rollout_plies = config.difficulty.rollout_plies();
    let c_puct = 1.15;

    let mut total_visits: u32 = 0;
    let mut total_nodes: u64 = 0;
    let mut samples_evaluated: u32 = 0;

    for sample_idx in 0..target_samples {
        if sample_idx > 0
            && (cancel.load(Ordering::Relaxed)
                || (time_budget > 0 && start.elapsed().as_millis() as u64 >= time_budget))
        {
            break;
        }

        let world_seed = base_seed.wrapping_add(u64::from(sample_idx).wrapping_mul(0x9E37_79B9));
        let world = if sample_idx == 0 {
            init_world.clone()
        } else {
            sample_determinization(view, catalog, world_seed)
        };
        let mut rollout_rng = Mulberry32::new(fold_seed_u32(world_seed ^ 0xA5A5_5A5A));
        samples_evaluated += 1;

        // First guarantee every folded root action gets at least 1 evaluation on sample 0.
        let sample_budget = if sample_idx == 0 {
            iters_per_sample.max(stats.len() as u32)
        } else {
            iters_per_sample
        };

        for iter in 0..sample_budget {
            if samples_evaluated > 1
                && iter > 0
                && iter % 8 == 0
                && (cancel.load(Ordering::Relaxed)
                    || (time_budget > 0 && start.elapsed().as_millis() as u64 >= time_budget))
            {
                break;
            }

            let chosen_idx = select_root_puct(&stats, total_visits, c_puct);
            let root_action = stats[chosen_idx].action;

            let mut sim = world.clone();
            let mut pv_line = vec![root_action];
            let mut nodes_in_iter: u64 = 1;

            if sim.apply_action(root_action, catalog).is_ok() {
                // Tactical 1-step check + heuristic macro rollout.
                let (wp, ca, extra_nodes, tail) = run_macro_rollout(
                    &mut sim,
                    view.side,
                    catalog,
                    rollout_plies,
                    &mut rollout_rng,
                );
                nodes_in_iter += extra_nodes;
                pv_line.extend(tail.into_iter().take(5));

                // Blend slight prior anchoring for low visit counts to stabilize noisy rollouts.
                let prior_anchor = (stats[chosen_idx].prior - (1.0 / stats.len() as f64)) * 0.12;
                let adjusted_wp = (wp + prior_anchor).clamp(0.0, 1.0);

                let stat = &mut stats[chosen_idx];
                stat.visits += 1;
                stat.wp_sum += adjusted_wp;
                stat.ca_sum += ca;
                if stat.visits == 1 || adjusted_wp >= stat.mean_wp() {
                    stat.best_line = pv_line;
                }
            } else {
                // Should not happen with consistent belief state; mark low value so never chosen.
                let stat = &mut stats[chosen_idx];
                stat.visits += 1;
                stat.wp_sum += 0.001;
            }

            total_visits += 1;
            total_nodes += nodes_in_iter;
        }
    }

    // Apply hard survival / macro sanity guards plus the per-difficulty Pass verdict
    // (R1 anti-tanking, spy-first, Dry Pass, hopeless-deficit concession).
    apply_macro_guards(view, catalog, config.difficulty, &mut stats);

    // Rank candidates by descending (win_prob, visits, expected_ca).
    let mut candidates: Vec<PvCandidate> = stats
        .into_iter()
        .map(|s| PvCandidate {
            action: s.action,
            win_prob: s.mean_wp(),
            expected_ca: s.mean_ca(),
            visits: s.visits.max(1),
            pv: s.best_line,
        })
        .collect();

    candidates.sort_by(|a, b| {
        b.win_prob
            .total_cmp(&a.win_prob)
            // On exact ties a real play always ranks ahead of `Pass`.
            .then_with(|| (a.action == PlayerAction::Pass).cmp(&(b.action == PlayerAction::Pass)))
            .then_with(|| b.visits.cmp(&a.visits))
            .then_with(|| b.expected_ca.total_cmp(&a.expected_ca))
    });

    // Novice difficulty adds slight deterministic temperature sampling among reasonable top moves
    // (never randomly drawing `Pass`; see `pick_novice_candidate`).
    let selected = if config.difficulty == AiDifficulty::Novice && candidates.len() > 1 {
        pick_novice_candidate(&candidates, base_seed)
    } else {
        candidates[0].clone()
    };

    Some(SearchResult {
        best_action: selected.action,
        win_prob: selected.win_prob,
        expected_ca: selected.expected_ca,
        samples_evaluated: samples_evaluated.max(1),
        nodes: total_nodes.max(1),
        elapsed_ms: start.elapsed().as_millis() as u64,
        pv: selected.pv,
        top_candidates: candidates,
    })
}

/// Returns top `k` ranked `PvCandidate`s for `view.side`.
#[must_use]
pub fn multi_pv(
    view: &BotView,
    catalog: &CardCatalog,
    config: SearchConfig,
    k: usize,
) -> Vec<PvCandidate> {
    if k == 0 {
        return Vec::new();
    }
    let Some(res) = choose_action(view, catalog, config) else {
        return Vec::new();
    };
    res.top_candidates.into_iter().take(k).collect()
}

fn choose_mulligan_action(
    view: &BotView,
    catalog: &CardCatalog,
    config: SearchConfig,
    start: Instant,
) -> SearchResult {
    let swap_scores = mulligan_swap_scores(&view.my_hand, Some(&view.my_deck_counts), catalog);
    let base_eval = evaluate_position(view, catalog);
    let folded = fold_isomorphic_root_actions(view);

    let mut candidates = Vec::with_capacity(folded.len());
    for action in folded {
        let raw_score = match action {
            PlayerAction::MulliganCard { hand_index } => {
                swap_scores.get(hand_index).copied().unwrap_or(-50.0)
            }
            PlayerAction::FinishMulligan => 0.0,
            _ => -100.0,
        };
        let wp = (base_eval.win_prob + (raw_score / 250.0)).clamp(0.01, 0.99);
        candidates.push(PvCandidate {
            action,
            win_prob: wp,
            expected_ca: f64::from(base_eval.card_advantage),
            visits: config.samples.max(1),
            pv: vec![action],
        });
    }

    candidates.sort_by(|a, b| b.win_prob.total_cmp(&a.win_prob));
    let best = candidates[0].clone();

    SearchResult {
        best_action: best.action,
        win_prob: best.win_prob,
        expected_ca: best.expected_ca,
        samples_evaluated: config.samples.max(1),
        nodes: candidates.len() as u64,
        elapsed_ms: start.elapsed().as_millis() as u64,
        pv: best.pv,
        top_candidates: candidates,
    }
}

fn choose_scoia_first_turn(view: &BotView, catalog: &CardCatalog, start: Instant) -> SearchResult {
    let eval = evaluate_position(view, catalog);
    let opp = view.side.opponent();
    let best_action = PlayerAction::ChooseFirstTurn { starter: opp };
    let alt_action = PlayerAction::ChooseFirstTurn { starter: view.side };
    let candidates = vec![
        PvCandidate {
            action: best_action,
            win_prob: (eval.win_prob + 0.05).clamp(0.01, 0.99),
            expected_ca: 0.5,
            visits: 1,
            pv: vec![best_action],
        },
        PvCandidate {
            action: alt_action,
            win_prob: (eval.win_prob - 0.03).clamp(0.01, 0.99),
            expected_ca: -0.5,
            visits: 1,
            pv: vec![alt_action],
        },
    ];
    SearchResult {
        best_action,
        win_prob: candidates[0].win_prob,
        expected_ca: candidates[0].expected_ca,
        samples_evaluated: 1,
        nodes: 2,
        elapsed_ms: start.elapsed().as_millis() as u64,
        pv: vec![best_action],
        top_candidates: candidates,
    }
}

/// Folds isomorphic legal actions from `BotView` so identical copies share one search branch.
fn fold_isomorphic_root_actions(view: &BotView) -> Vec<PlayerAction> {
    let mut seen_play: BTreeSet<(CardDefId, Option<CombatRow>)> = BTreeSet::new();
    let mut seen_mulligan: BTreeSet<CardDefId> = BTreeSet::new();
    let mut seen_discard: BTreeSet<CardDefId> = BTreeSet::new();
    let mut seen_grave: BTreeSet<CardDefId> = BTreeSet::new();
    let mut seen_board: BTreeSet<(Side, CombatRow, CardDefId)> = BTreeSet::new();

    let mut folded = Vec::with_capacity(view.legal_actions.len());
    for &action in &view.legal_actions {
        let keep = match action {
            PlayerAction::PlayCard { hand_index, row } => view
                .my_hand
                .get(hand_index)
                .is_none_or(|inst| seen_play.insert((inst.def_id, row))),
            PlayerAction::MulliganCard { hand_index } => view
                .my_hand
                .get(hand_index)
                .is_none_or(|inst| seen_mulligan.insert(inst.def_id)),
            PlayerAction::PickDiscard { hand_index } => view
                .my_hand
                .get(hand_index)
                .is_none_or(|inst| seen_discard.insert(inst.def_id)),
            PlayerAction::PickGraveyard { index } => {
                let source_side = match view.pending {
                    Some(VisiblePendingEffect::ChooseGraveyardToHand { source_side }) => {
                        source_side
                    }
                    _ => view.side,
                };
                view.graveyards[source_side.index()]
                    .get(index)
                    .copied()
                    .is_none_or(|def_id| seen_grave.insert(def_id))
            }
            PlayerAction::PickBoardTarget { owner, row, slot } => view.rows[owner.index()]
                [row.index()]
            .cards
            .get(slot)
            .is_none_or(|vc| seen_board.insert((owner, row, vc.def_id))),
            _ => true,
        };
        if keep {
            folded.push(action);
        }
    }
    folded
}

fn select_root_puct(stats: &[RootStat], total_visits: u32, c_puct: f64) -> usize {
    // Visit unvisited actions first so every folded branch gets sampled.
    if let Some(unvisited) = stats.iter().position(|s| s.visits == 0) {
        return unvisited;
    }
    let sqrt_total = f64::from(total_visits.max(1)).sqrt();
    let mut best_idx = 0usize;
    let mut best_score = f64::NEG_INFINITY;
    for (idx, stat) in stats.iter().enumerate() {
        let q = stat.mean_wp();
        let u = c_puct * stat.prior * (sqrt_total / (1.0 + f64::from(stat.visits)));
        let score = q + u;
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    best_idx
}

fn run_macro_rollout(
    state: &mut MatchState,
    root_side: Side,
    catalog: &CardCatalog,
    max_plies: usize,
    rng: &mut Mulberry32,
) -> (f64, f64, u64, Vec<PlayerAction>) {
    let mut nodes: u64 = 0;
    let mut line = Vec::new();
    let start_round = state.round;

    for _ in 0..max_plies {
        if matches!(state.phase, MatchPhase::Finished(_)) {
            break;
        }
        // Stop exactly once the current round has resolved: the leaf is then evaluated on the
        // settled gem state of the next round instead of a distorted half-played round.
        if state.round > start_round && state.pending_stack.is_empty() {
            break;
        }

        let actor = state.current_actor();
        let legal = state.legal_actions(catalog);
        if legal.is_empty() {
            break;
        }

        let action = pick_rollout_action(state, actor, &legal, catalog, rng);
        if state.apply_action(action, catalog).is_err() {
            break;
        }
        nodes += 1;
        if line.len() < 6 {
            line.push(action);
        }
    }

    let eval = evaluate_match_state(state, root_side, catalog);
    (eval.win_prob, f64::from(eval.card_advantage), nodes, line)
}

fn pick_rollout_action(
    state: &MatchState,
    actor: Side,
    legal: &[PlayerAction],
    catalog: &CardCatalog,
    rng: &mut Mulberry32,
) -> PlayerAction {
    if legal.len() == 1 {
        return legal[0];
    }

    // Fold duplicate card copies inside rollout for speed.
    let mut seen_defs: BTreeMap<(CardDefId, Option<CombatRow>), bool> = BTreeMap::new();
    let mut best_action = legal[0];
    let mut best_score = f64::NEG_INFINITY;
    let mut second_action = legal[0];
    let mut second_score = f64::NEG_INFINITY;

    let me_hand = &state.player(actor).hand;
    let summary = state.scores(catalog);
    for &action in legal {
        if let PlayerAction::PlayCard { hand_index, row } = action
            && let Some(inst) = me_hand.get(hand_index)
            && seen_defs.insert((inst.def_id, row), true).is_some()
        {
            continue;
        }

        let mut score =
            action_heuristic_score_with_summary(state, actor, action, catalog, &summary);
        // Tiny deterministic jitter breaks exact ties cleanly without ruining policy quality.
        let jitter = f64::from(rng.next_u32_bound(100)) * 0.015;
        score += jitter;

        if score > best_score {
            second_score = best_score;
            second_action = best_action;
            best_score = score;
            best_action = action;
        } else if score > second_score {
            second_score = score;
            second_action = action;
        }
    }

    // 12% exploration to second-best when scores are close and non-suicidal.
    if second_score > -50.0 && (best_score - second_score) < 6.0 && rng.next_u32_bound(100) < 12 {
        second_action
    } else {
        best_action
    }
}

/// Per-difficulty rule verdict on the root `Pass` candidate (`gwent-legacy` Easy / Normal pacing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassVerdict {
    /// Passing now is a strategic blunder (R1 tanking, unplayed spy, cheap catch-up skipped).
    Forbidden,
    /// No hard rule applies; the search value decides.
    Neutral,
    /// Passing now is the textbook move (locked win, Dry Pass, hopeless deficit, saving units).
    Recommended,
}

/// Public, zero-leak facts about the current decision distilled from `BotView`.
struct PassFacts {
    gems_me: u8,
    gems_opp: u8,
    opp_passed: bool,
    my_total: i32,
    opp_total: i32,
    score_diff: i32,
    me_wins_now: bool,
    /// Points needed on top of `score_diff` to win the round (0 for a Nilfgaard tie-break).
    needed: i32,
    my_hand_len: usize,
    opp_hand_len: usize,
    units_in_hand: usize,
    committed: usize,
    has_spy_play: bool,
    has_decoy_spy: bool,
    has_avenger: bool,
    has_comeback: bool,
    has_unit_play: bool,
    has_non_pass: bool,
    /// Greedy board points per playable hand card, sorted descending (catch-up estimate).
    potentials: Vec<i32>,
}

impl PassFacts {
    fn from_view(view: &BotView, catalog: &CardCatalog) -> Self {
        let me = view.side;
        let opp = me.opponent();
        let my_total = view.totals[me.index()] as i32;
        let opp_total = view.totals[opp.index()] as i32;
        let faction_me = view.factions[me.index()];
        let faction_opp = view.factions[opp.index()];
        let me_wins_now = wins_current_round_score(my_total, opp_total, faction_me, faction_opp);
        let needed = if faction_me == Faction::Nilfgaard && faction_opp != Faction::Nilfgaard {
            0
        } else {
            1
        };

        let hand_defs: Vec<&CardDef> = view
            .my_hand
            .iter()
            .filter_map(|c| catalog.get(c.def_id))
            .collect();
        let units_in_hand = hand_defs.iter().filter(|d| d.is_unit()).count();
        let has_avenger = hand_defs.iter().any(|d| d.avenger_token().is_some());
        let has_decoy = hand_defs.iter().any(|d| d.is_decoy());

        let leader = &view.leaders[me.index()];
        let leader_comeback = leader.available_now
            && (leader.ability.horn_row().is_some()
                || leader.ability.scorch_row().is_some()
                || leader.ability.fixed_deck_weather().is_some());
        let has_comeback = leader_comeback
            || hand_defs.iter().any(|d| {
                d.has_scorch_global()
                    || d.scorch_row().is_some()
                    || d.has_row_horn()
                    || d.has_unit_horn()
                    || d.weather_kind().is_some_and(|wk| wk != WeatherKind::Clear)
            });

        // Cards committed this round: own non-spy units + own spies on the opponent's rows.
        let mut committed = 0usize;
        let mut has_decoy_target_spy = false;
        for row in &view.rows[me.index()] {
            for vc in &row.cards {
                let is_spy = catalog.get(vc.def_id).is_some_and(CardDef::has_spy);
                if is_spy {
                    if catalog.get(vc.def_id).is_some_and(CardDef::is_decoy_target) {
                        has_decoy_target_spy = true;
                    }
                } else {
                    committed += 1;
                }
            }
        }
        for row in &view.rows[opp.index()] {
            committed += row
                .cards
                .iter()
                .filter(|vc| catalog.get(vc.def_id).is_some_and(CardDef::has_spy))
                .count();
        }

        let mut has_spy_play = false;
        let mut has_unit_play = false;
        let mut has_non_pass = false;
        for action in &view.legal_actions {
            match *action {
                PlayerAction::Pass => {}
                PlayerAction::PlayCard { hand_index, .. } => {
                    has_non_pass = true;
                    if let Some(def) = view
                        .my_hand
                        .get(hand_index)
                        .and_then(|c| catalog.get(c.def_id))
                        && def.is_unit()
                    {
                        has_unit_play = true;
                        if def.has_spy() && view.my_deck_len > 0 {
                            has_spy_play = true;
                        }
                    }
                }
                _ => has_non_pass = true,
            }
        }

        // Catch-up potential per card (horn = best own non-hero row, weathered rows = 1).
        let best_horn_row: i32 = view.rows[me.index()]
            .iter()
            .filter(|r| r.slot.is_none())
            .map(|r| {
                r.cards
                    .iter()
                    .filter(|c| !c.is_hero && !c.is_decoy)
                    .map(|c| i32::from(c.effective_strength))
                    .sum::<i32>()
            })
            .max()
            .unwrap_or(0);
        let mut potentials: Vec<i32> = hand_defs
            .iter()
            .filter_map(|d| {
                if d.has_row_horn() {
                    return Some(best_horn_row);
                }
                if !d.is_unit() || d.has_spy() {
                    return None;
                }
                let all_weathered = !d.is_hero
                    && !d.rows.is_empty()
                    && d.rows
                        .iter()
                        .all(|r| view.rows[me.index()][r.index()].weathered);
                let mut val = if all_weathered {
                    1
                } else {
                    i32::from(d.base_strength)
                };
                if d.muster_group().is_some() {
                    for (&def_id, &count) in &view.my_deck_counts {
                        if let Some(pulled) = catalog.get(def_id)
                            && pulled.is_muster_pulled_by(d)
                        {
                            val += i32::from(pulled.base_strength) * i32::from(count);
                        }
                    }
                }
                Some(val)
            })
            .filter(|&v| v > 0)
            .collect();
        potentials.sort_unstable_by(|a, b| b.cmp(a));

        Self {
            gems_me: view.gems[me.index()],
            gems_opp: view.gems[opp.index()],
            opp_passed: view.passed[opp.index()],
            my_total,
            opp_total,
            score_diff: my_total - opp_total,
            me_wins_now,
            needed,
            my_hand_len: view.my_hand.len(),
            opp_hand_len: view.opp_hand_count,
            units_in_hand,
            committed,
            has_spy_play,
            has_decoy_spy: has_decoy && has_decoy_target_spy,
            has_avenger,
            has_comeback,
            has_unit_play,
            has_non_pass,
            potentials,
        }
    }

    /// Minimum number of hand cards (greedy, strongest first) needed to win the round.
    fn cards_needed_to_win(&self) -> Option<usize> {
        let mut diff = self.score_diff;
        if diff >= self.needed {
            return Some(0);
        }
        for (idx, &p) in self.potentials.iter().enumerate() {
            diff += p;
            if diff >= self.needed {
                return Some(idx + 1);
            }
        }
        None
    }

    fn total_potential(&self) -> i32 {
        self.potentials.iter().sum()
    }
}

/// Rule verdict on `Pass` for `difficulty` (only meaningful when no pending choice is open).
fn pass_verdict(view: &BotView, catalog: &CardCatalog, difficulty: AiDifficulty) -> PassVerdict {
    if view.pending.is_some() || !view.legal_actions.contains(&PlayerAction::Pass) {
        return PassVerdict::Neutral;
    }
    let f = PassFacts::from_view(view, catalog);
    if !f.has_non_pass {
        return PassVerdict::Neutral;
    }
    match difficulty {
        AiDifficulty::Novice => novice_pass_verdict(&f),
        AiDifficulty::Adept | AiDifficulty::Veteran | AiDifficulty::Master => {
            normal_pass_verdict(&f)
        }
    }
}

/// `gwent-legacy` Easy: fights every round with units; stops only once ahead after the opponent
/// passed, when it can no longer catch up (and still has a life to spare), or when only
/// specials remain while already ahead.
fn novice_pass_verdict(f: &PassFacts) -> PassVerdict {
    if f.opp_passed {
        if f.me_wins_now {
            return PassVerdict::Recommended;
        }
        if f.gems_me > 1 && f.score_diff + f.total_potential() < f.needed {
            return PassVerdict::Recommended;
        }
        return PassVerdict::Forbidden;
    }
    if f.units_in_hand == 0 || !f.has_unit_play {
        return if f.score_diff > 0 && f.gems_me > 1 {
            PassVerdict::Recommended
        } else {
            PassVerdict::Neutral
        };
    }
    PassVerdict::Forbidden
}

/// `gwent-legacy` Normal pacing for Adept / Veteran / Master.
fn normal_pass_verdict(f: &PassFacts) -> PassVerdict {
    if f.opp_passed {
        if f.me_wins_now {
            return PassVerdict::Recommended;
        }
        if f.gems_me == 1 {
            return PassVerdict::Forbidden;
        }
        let need = f.cards_needed_to_win();
        return match (f.gems_me, f.gems_opp, need) {
            // R2 match point: any affordable catch-up wins the match 2-0 outright.
            (2, 1, Some(_)) => PassVerdict::Forbidden,
            (_, _, Some(k)) if k <= 2 || (k <= 3 && f.my_hand_len >= k + 4) => {
                PassVerdict::Forbidden
            }
            // Too expensive or impossible: keep the cards for the next rounds.
            _ => PassVerdict::Recommended,
        };
    }

    match (f.gems_me, f.gems_opp) {
        (2, 2) => r1_open_pass_verdict(f),
        (2, 1) => {
            if f.has_spy_play || f.has_decoy_spy {
                // Cash the spy (or recycle the enemy spy) before passing.
                return PassVerdict::Forbidden;
            }
            if f.my_total == 0 && f.opp_total == 0 {
                if f.has_avenger && f.has_unit_play {
                    // Cow / Kambi first: its avenger token arrives for the decider.
                    return PassVerdict::Forbidden;
                }
                // Classic Dry Pass: opponent must spend cards or concede the match.
                return PassVerdict::Recommended;
            }
            PassVerdict::Neutral
        }
        // Survival rounds are guarded separately (never pass while not winning).
        _ => PassVerdict::Neutral,
    }
}

/// R1 `(2, 2)` with the opponent still playing.
fn r1_open_pass_verdict(f: &PassFacts) -> PassVerdict {
    if f.has_spy_play || f.has_decoy_spy {
        return PassVerdict::Forbidden;
    }
    // Clear strategic passes.
    if f.score_diff >= 26 && f.my_hand_len <= f.opp_hand_len {
        return PassVerdict::Recommended;
    }
    if f.score_diff <= -28 && !f.has_comeback {
        return PassVerdict::Recommended;
    }
    if f.units_in_hand <= 3 && f.committed >= 2 {
        return PassVerdict::Recommended;
    }
    if !f.has_unit_play {
        return PassVerdict::Neutral;
    }
    // Contest the round: enough units in a reachable score window, or not yet committed.
    let engage = (f.units_in_hand >= 5 && (-28..=24).contains(&f.score_diff))
        || f.committed < 2
        || f.my_total < 14;
    // Anti-tanking guard: near-full hand without a decisive lead or hopeless deficit.
    let anti_tank = f.my_hand_len >= 7 && f.score_diff < 22 && f.score_diff > -28;
    if engage || anti_tank {
        PassVerdict::Forbidden
    } else {
        PassVerdict::Neutral
    }
}

fn set_mean_wp(stat: &mut RootStat, wp: f64) {
    stat.visits = stat.visits.max(1);
    stat.wp_sum = wp.clamp(0.0, 1.0) * f64::from(stat.visits);
}

fn apply_macro_guards(
    view: &BotView,
    catalog: &CardCatalog,
    difficulty: AiDifficulty,
    stats: &mut [RootStat],
) {
    let me = view.side;
    let opp = me.opponent();
    let gems_me = view.gems[me.index()];
    let my_total = view.totals[me.index()] as i32;
    let opp_total = view.totals[opp.index()] as i32;
    let me_wins_now = wins_current_round_score(
        my_total,
        opp_total,
        view.factions[me.index()],
        view.factions[opp.index()],
    );

    let has_non_pass = stats.iter().any(|s| s.action != PlayerAction::Pass);
    let has_pass = stats.iter().any(|s| s.action == PlayerAction::Pass);
    if !has_non_pass || !has_pass {
        return;
    }

    // Guard 1: In survival round (gems_me == 1), passing while NOT winning is strictly suicidal.
    if gems_me == 1 && !me_wins_now {
        for stat in stats.iter_mut() {
            if stat.action == PlayerAction::Pass {
                set_mean_wp(stat, 0.001);
            }
        }
    }

    // Guard 2: If opponent already passed and we are ALREADY winning, Pass is strictly optimal!
    if view.passed[opp.index()] && me_wins_now {
        for stat in stats.iter_mut() {
            if stat.action == PlayerAction::Pass {
                let wp = stat.mean_wp().max(0.92);
                set_mean_wp(stat, wp);
            } else {
                let wp = stat.mean_wp() * 0.72;
                set_mean_wp(stat, wp);
            }
        }
    }

    // Guard 3: per-difficulty Pass verdict (R1 anti-tanking, spy-first, Dry Pass, concession).
    let best_other = stats
        .iter()
        .filter(|s| s.action != PlayerAction::Pass)
        .map(RootStat::mean_wp)
        .fold(0.0_f64, f64::max);
    match pass_verdict(view, catalog, difficulty) {
        PassVerdict::Forbidden => {
            for stat in stats.iter_mut() {
                if stat.action == PlayerAction::Pass {
                    let wp = stat.mean_wp().min(best_other - 0.08).max(0.0);
                    set_mean_wp(stat, wp);
                }
            }
        }
        PassVerdict::Recommended => {
            for stat in stats.iter_mut() {
                if stat.action == PlayerAction::Pass {
                    let wp = stat.mean_wp().max((best_other + 0.04).min(0.999));
                    set_mean_wp(stat, wp);
                }
            }
        }
        PassVerdict::Neutral => {}
    }
}

/// Novice temperature sampling among reasonable top moves. Never randomly draws `Pass`:
/// `Pass` is only returned when the guarded ranking already put it first (a legal,
/// rule-approved pass); otherwise it is excluded from the random pool.
fn pick_novice_candidate(candidates: &[PvCandidate], seed: u64) -> PvCandidate {
    if candidates[0].action == PlayerAction::Pass {
        return candidates[0].clone();
    }
    let best_wp = candidates[0].win_prob;
    let pool: Vec<&PvCandidate> = candidates
        .iter()
        .filter(|c| c.action != PlayerAction::Pass)
        .take(3)
        .filter(|c| c.win_prob >= (best_wp - 0.16).max(0.05))
        .collect();
    if pool.len() <= 1 {
        return candidates[0].clone();
    }
    let mut rng = Mulberry32::new(fold_seed_u32(seed ^ 0x5151_1515));
    let roll = rng.next_u32_bound(100);
    if roll < 65 {
        pool[0].clone()
    } else if roll < 90 || pool.len() == 2 {
        pool[1].clone()
    } else {
        pool[2].clone()
    }
}

fn softmax_priors(scores: &[f64], temperature: f64) -> Vec<f64> {
    if scores.is_empty() {
        return Vec::new();
    }
    let max_s = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let temp = temperature.max(1.0);
    let exps: Vec<f64> = scores
        .iter()
        .map(|&s| ((s - max_s) / temp).clamp(-30.0, 0.0).exp())
        .collect();
    let sum: f64 = exps.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return vec![1.0 / scores.len() as f64; scores.len()];
    }
    exps.into_iter().map(|e| e / sum).collect()
}
