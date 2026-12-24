// SPDX-License-Identifier: GPL-3.0-only

//! Deterministic self-play arena driver (`arena.rs`).
//!
//! Strictly feeds each AI side only its own zero-leak `BotView` projection.

use gwt_core::{
    CardCatalog, CardKind, DeckList, Faction, MIN_DECK_UNITS, MatchError, MatchOutcome, MatchPhase,
    MatchState, Side,
};

use crate::mcts::{SearchConfig, choose_action};
use crate::meta_stats::{ArenaGameSummary, ArenaReport, MetaStatsAccumulator};

/// Plays a single deterministic zero-leak self-play match between two `SearchConfig` bots.
///
/// # Errors
///
/// Returns `MatchError` if the decks are invalid for `MatchState::new` or an engine rule fails.
pub fn play_single_game(
    catalog: &CardCatalog,
    decks: [DeckList; 2],
    configs: [SearchConfig; 2],
    seed: u32,
    max_plies: u32,
) -> Result<ArenaGameSummary, MatchError> {
    let p1_faction = decks[0].faction;
    let p2_faction = decks[1].faction;
    let mut state = MatchState::new(catalog, decks, seed)?;

    let mut plies: u32 = 0;
    while !matches!(state.phase, MatchPhase::Finished(_)) && plies < max_plies {
        let actor = state.current_actor();
        let view = state.bot_view(actor, catalog);
        let base_cfg = configs[actor.index()];
        let step_cfg = SearchConfig {
            seed: Some(
                base_cfg
                    .seed
                    .unwrap_or_else(|| u64::from(seed))
                    .wrapping_add(u64::from(plies).wrapping_mul(31)),
            ),
            ..base_cfg
        };

        let action = choose_action(&view, catalog, step_cfg)
            .map(|r| r.best_action)
            .or_else(|| view.legal_actions.first().copied())
            .ok_or_else(|| MatchError::IllegalAction("no legal actions in arena".into()))?;

        state.apply_action(action, catalog)?;
        plies += 1;
    }

    let summary = state.scores(catalog);
    let outcome = match state.phase {
        MatchPhase::Finished(out) => out,
        _ => MatchOutcome::Draw,
    };

    let final_ca_p1 =
        state.player(Side::P1).hand.len() as i32 - state.player(Side::P2).hand.len() as i32;
    let final_score_diff_p1 =
        summary.side_total(Side::P1) as i32 - summary.side_total(Side::P2) as i32;

    Ok(ArenaGameSummary {
        seed,
        outcome,
        plies,
        rounds_played: state.round,
        p1_faction,
        p2_faction,
        final_ca_p1,
        final_score_diff_p1,
    })
}

/// Runs `num_games` self-play matches with deterministic incrementing seeds and returns an `ArenaReport`.
///
/// # Errors
///
/// Returns `MatchError` if any match fails initialization or execution.
pub fn run_arena(
    catalog: &CardCatalog,
    decks: [DeckList; 2],
    configs: [SearchConfig; 2],
    num_games: u32,
    base_seed: u32,
) -> Result<ArenaReport, MatchError> {
    let mut acc = MetaStatsAccumulator::new();
    for idx in 0..num_games {
        let seed = base_seed.wrapping_add(idx.wrapping_mul(101));
        let summary = play_single_game(catalog, decks.clone(), configs, seed, 240)?;
        acc.record(&summary);
    }
    Ok(acc.finalize())
}

/// Constructs a canonical legal starter `DeckList` for `faction` from `catalog` (useful for tests & arena).
#[must_use]
pub fn build_default_faction_deck(catalog: &CardCatalog, faction: Faction) -> DeckList {
    let leader = catalog
        .leaders_for_faction(faction)
        .first()
        .map_or(gwt_core::CardDefId(0), |l| l.id);

    let mut units: Vec<_> = catalog
        .cards()
        .iter()
        .filter(|c| {
            c.deckable
                && c.kind == CardKind::Unit
                && (c.faction == faction || c.faction == Faction::Neutral)
        })
        .collect();
    units.sort_by(|a, b| {
        let fa = u8::from(a.faction == faction);
        let fb = u8::from(b.faction == faction);
        fb.cmp(&fa)
            .then_with(|| b.base_strength.cmp(&a.base_strength))
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut cards = Vec::new();
    for card in units {
        for _ in 0..card.max_copies {
            if cards.len() >= MIN_DECK_UNITS {
                break;
            }
            cards.push(card.id);
        }
        if cards.len() >= MIN_DECK_UNITS {
            break;
        }
    }

    // Add up to 3 staple specials (Decoy, Scorch, Commander's Horn) if present in catalog.
    for card in catalog.cards() {
        if cards.len() >= MIN_DECK_UNITS + 3 {
            break;
        }
        if card.deckable
            && (card.is_decoy() || card.has_scorch_global() || card.has_row_horn())
            && (card.faction == faction || card.faction == Faction::Neutral)
        {
            cards.push(card.id);
        }
    }

    DeckList {
        faction,
        leader,
        cards,
    }
}
