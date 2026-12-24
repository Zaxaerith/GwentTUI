// SPDX-License-Identifier: GPL-3.0-only

//! Deterministic tactical puzzle solver and verifier (`solver.rs`).
//!
//! Performs exact AND-OR tree search with transposition pruning and heuristic move ordering
//! to verify that official and workshop Gwent puzzles have a guaranteed winning line.

use std::collections::{BTreeSet, HashSet};

use gwt_core::{
    CardCatalog, CardDefId, CombatRow, MatchState, PlayerAction, PuzzleDef, PuzzleSession,
    PuzzleStatus, Side, state_checksum,
};
use serde::{Deserialize, Serialize};

use crate::eval::action_heuristic_score;

/// Deterministic puzzle verification result (`docs/05 §3.2`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PuzzleSolution {
    pub solvable: bool,
    pub winning_line: Vec<PlayerAction>,
    pub nodes_explored: u64,
}

/// Verifies whether `puzzle` has a deterministic winning line for `puzzle.player_side`
/// within `max_nodes` expanded search states.
#[must_use]
pub fn verify_puzzle_solvable(
    puzzle: &PuzzleDef,
    catalog: &CardCatalog,
    max_nodes: u64,
) -> PuzzleSolution {
    let Ok(session) = PuzzleSession::new(puzzle.clone(), catalog) else {
        return PuzzleSolution {
            solvable: false,
            winning_line: Vec::new(),
            nodes_explored: 0,
        };
    };

    if session.status(catalog) == PuzzleStatus::Solved {
        return PuzzleSolution {
            solvable: true,
            winning_line: Vec::new(),
            nodes_explored: 1,
        };
    }

    let mut nodes: u64 = 0;
    let mut failed_cache: HashSet<(u64, u16)> = HashSet::new();
    let max_depth = 64u16;

    if let Some(line) = dfs_solve(
        &session,
        puzzle.player_side,
        catalog,
        max_nodes.max(1),
        max_depth,
        &mut nodes,
        &mut failed_cache,
    ) {
        PuzzleSolution {
            solvable: true,
            winning_line: line,
            nodes_explored: nodes.max(1),
        }
    } else {
        PuzzleSolution {
            solvable: false,
            winning_line: Vec::new(),
            nodes_explored: nodes,
        }
    }
}

fn dfs_solve(
    session: &PuzzleSession,
    player_side: Side,
    catalog: &CardCatalog,
    max_nodes: u64,
    remaining_depth: u16,
    nodes: &mut u64,
    failed_cache: &mut HashSet<(u64, u16)>,
) -> Option<Vec<PlayerAction>> {
    match session.status(catalog) {
        PuzzleStatus::Solved => return Some(Vec::new()),
        PuzzleStatus::Failed => return None,
        PuzzleStatus::InProgress => {}
    }

    if *nodes >= max_nodes || remaining_depth == 0 {
        return None;
    }

    let key = (state_checksum(session.state()), session.plies_taken());
    if failed_cache.contains(&key) {
        return None;
    }

    let state = session.state();
    let actor = state.current_actor();
    let actions = ordered_folded_actions(state, actor, catalog);
    if actions.is_empty() {
        failed_cache.insert(key);
        return None;
    }

    if actor == player_side {
        // OR node: any legal player action leading to a guaranteed win solves the puzzle.
        for action in actions {
            if *nodes >= max_nodes {
                break;
            }
            *nodes += 1;
            let mut next = session.clone();
            if next.apply_action(action, catalog).is_err() {
                continue;
            }
            if let Some(mut tail) = dfs_solve(
                &next,
                player_side,
                catalog,
                max_nodes,
                remaining_depth - 1,
                nodes,
                failed_cache,
            ) {
                let mut line = Vec::with_capacity(tail.len() + 1);
                line.push(action);
                line.append(&mut tail);
                return Some(line);
            }
        }
        failed_cache.insert(key);
        None
    } else {
        // AND node: player must still win against EVERY legal opponent defense.
        let mut representative_line: Option<Vec<PlayerAction>> = None;
        for action in actions {
            if *nodes >= max_nodes {
                return None;
            }
            *nodes += 1;
            let mut next = session.clone();
            if next.apply_action(action, catalog).is_err() {
                continue;
            }
            let Some(mut tail) = dfs_solve(
                &next,
                player_side,
                catalog,
                max_nodes,
                remaining_depth - 1,
                nodes,
                failed_cache,
            ) else {
                failed_cache.insert(key);
                return None;
            };
            if representative_line.is_none() {
                let mut line = Vec::with_capacity(tail.len() + 1);
                line.push(action);
                line.append(&mut tail);
                representative_line = Some(line);
            }
        }
        representative_line
    }
}

fn ordered_folded_actions(
    state: &MatchState,
    actor: Side,
    catalog: &CardCatalog,
) -> Vec<PlayerAction> {
    let legal = state.legal_actions(catalog);
    let hand = &state.player(actor).hand;
    let mut seen_play: BTreeSet<(CardDefId, Option<CombatRow>)> = BTreeSet::new();
    let mut seen_discard: BTreeSet<CardDefId> = BTreeSet::new();
    let mut seen_mulligan: BTreeSet<CardDefId> = BTreeSet::new();

    let mut scored: Vec<(PlayerAction, f64)> = Vec::with_capacity(legal.len());
    for action in legal {
        let keep = match action {
            PlayerAction::PlayCard { hand_index, row } => hand
                .get(hand_index)
                .is_none_or(|inst| seen_play.insert((inst.def_id, row))),
            PlayerAction::PickDiscard { hand_index } => hand
                .get(hand_index)
                .is_none_or(|inst| seen_discard.insert(inst.def_id)),
            PlayerAction::MulliganCard { hand_index } => hand
                .get(hand_index)
                .is_none_or(|inst| seen_mulligan.insert(inst.def_id)),
            _ => true,
        };
        if keep {
            let score = action_heuristic_score(state, actor, action, catalog);
            scored.push((action, score));
        }
    }

    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.into_iter().map(|(a, _)| a).collect()
}
