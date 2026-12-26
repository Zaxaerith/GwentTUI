// SPDX-License-Identifier: GPL-3.0-only

//! Deterministic self-play arena driver (`arena.rs`).
//!
//! Strictly feeds each AI side only its own zero-leak `BotView` projection.

use std::fmt::Write as _;

use gwt_core::{
    CardCatalog, CardKind, DeckList, Faction, MIN_DECK_UNITS, MatchError, MatchOutcome, MatchPhase,
    MatchState, PlayerAction, Side,
};

use crate::mcts::{AiDifficulty, SearchConfig, choose_action};
use crate::meta_stats::{ArenaGameSummary, ArenaReport, MetaStatsAccumulator};

/// Per-game behavioral trace collected alongside an `ArenaGameSummary` (AI regression checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaGameTrace {
    pub summary: ArenaGameSummary,
    /// Top-level `PlayCard` actions submitted by each side (`[P1, P2]`) during Round 1.
    pub round1_cards_played: [u32; 2],
}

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
    play_single_game_traced(catalog, decks, configs, seed, max_plies).map(|t| t.summary)
}

/// Same as [`play_single_game`] but also returns an `ArenaGameTrace` of Round 1 pacing.
///
/// # Errors
///
/// Returns `MatchError` if the decks are invalid for `MatchState::new` or an engine rule fails.
pub fn play_single_game_traced(
    catalog: &CardCatalog,
    decks: [DeckList; 2],
    configs: [SearchConfig; 2],
    seed: u32,
    max_plies: u32,
) -> Result<ArenaGameTrace, MatchError> {
    let p1_faction = decks[0].faction;
    let p2_faction = decks[1].faction;
    let mut state = MatchState::new(catalog, decks, seed)?;
    let mut round1_cards_played = [0u32; 2];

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

        if state.round == 1
            && state.phase == MatchPhase::Playing
            && state.pending_stack.is_empty()
            && matches!(action, PlayerAction::PlayCard { .. })
        {
            round1_cards_played[actor.index()] += 1;
        }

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

    Ok(ArenaGameTrace {
        summary: ArenaGameSummary {
            seed,
            outcome,
            plies,
            rounds_played: state.round,
            p1_faction,
            p2_faction,
            final_ca_p1,
            final_score_diff_p1,
        },
        round1_cards_played,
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

/// Configuration for `gwt-engine --arena` deterministic self-play benchmarks (`docs/05 §7.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaCliConfig {
    pub games: u32,
    pub p1_faction: Faction,
    pub p2_faction: Faction,
    pub p1_difficulty: AiDifficulty,
    pub p2_difficulty: AiDifficulty,
    pub seed: u32,
    pub json: bool,
}

impl Default for ArenaCliConfig {
    fn default() -> Self {
        Self {
            games: 4,
            p1_faction: Faction::NorthernRealms,
            p2_faction: Faction::Nilfgaard,
            p1_difficulty: AiDifficulty::Adept,
            p2_difficulty: AiDifficulty::Adept,
            seed: 42,
            json: false,
        }
    }
}

/// Top-level command parsed from `gwt-engine` CLI arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineCliCommand {
    GwiStdio,
    Version,
    Help,
    Arena(ArenaCliConfig),
}

/// Parses a playable Witcher 3 faction token (`NR`, `NG`, `ST`, `MO`, `SK`, or full faction name).
#[must_use]
pub fn parse_playable_faction(value: &str) -> Option<Faction> {
    match value.trim().to_ascii_uppercase().as_str() {
        "NR" | "NORTHERN_REALMS" | "NORTHERNREALMS" => Some(Faction::NorthernRealms),
        "NG" | "NILFGAARD" => Some(Faction::Nilfgaard),
        "ST" | "SCOIA_TAEL" | "SCOIATAEL" => Some(Faction::ScoiaTael),
        "MO" | "MONSTERS" => Some(Faction::Monsters),
        "SK" | "SKELLIGE" => Some(Faction::Skellige),
        _ => None,
    }
}

fn next_cli_value<'a>(
    args: &[&'a str],
    idx: &mut usize,
    inline_value: Option<&'a str>,
    flag_name: &str,
) -> Result<&'a str, String> {
    if let Some(v) = inline_value {
        *idx += 1;
        Ok(v)
    } else {
        let Some(&v) = args.get(*idx + 1) else {
            return Err(format!("missing value for `{flag_name}`"));
        };
        *idx += 2;
        Ok(v)
    }
}

/// Parses `gwt-engine` CLI arguments while keeping default `GWI v1`, `-V/--version`, and
/// `-h/--help` 100% backward compatible.
///
/// # Errors
///
/// Returns a concise human-readable error message when flags or values are invalid.
pub fn parse_engine_cli_args(args: &[&str]) -> Result<EngineCliCommand, String> {
    match args {
        [] => return Ok(EngineCliCommand::GwiStdio),
        ["-V" | "--version"] => return Ok(EngineCliCommand::Version),
        ["-h" | "--help"] => return Ok(EngineCliCommand::Help),
        _ => {}
    }

    if !args.contains(&"--arena") {
        return Err("invalid arguments".to_string());
    }

    let mut config = ArenaCliConfig::default();
    let mut idx = 0usize;
    while idx < args.len() {
        let raw = args[idx];
        if raw == "--arena" {
            idx += 1;
            continue;
        }
        if raw == "-h" || raw == "--help" {
            return Ok(EngineCliCommand::Help);
        }
        if raw == "--json" {
            config.json = true;
            idx += 1;
            continue;
        }

        let (flag, inline_value) = match raw.split_once('=') {
            Some((f, v)) => (f, Some(v)),
            None => (raw, None),
        };

        match flag {
            "--games" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--games")?;
                let parsed: u32 = val
                    .parse()
                    .map_err(|_| format!("invalid `--games` value `{val}`"))?;
                if parsed == 0 {
                    return Err("`--games` must be at least 1".to_string());
                }
                config.games = parsed;
            }
            "--p1" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--p1")?;
                config.p1_faction = parse_playable_faction(val).ok_or_else(|| {
                    format!("invalid `--p1` faction `{val}` (expected NR|NG|ST|MO|SK)")
                })?;
            }
            "--p2" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--p2")?;
                config.p2_faction = parse_playable_faction(val).ok_or_else(|| {
                    format!("invalid `--p2` faction `{val}` (expected NR|NG|ST|MO|SK)")
                })?;
            }
            "--diff-p1" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--diff-p1")?;
                config.p1_difficulty = AiDifficulty::parse(val).ok_or_else(|| {
                    format!(
                        "invalid `--diff-p1` difficulty `{val}` (expected Novice|Adept|Veteran|Master)"
                    )
                })?;
            }
            "--diff-p2" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--diff-p2")?;
                config.p2_difficulty = AiDifficulty::parse(val).ok_or_else(|| {
                    format!(
                        "invalid `--diff-p2` difficulty `{val}` (expected Novice|Adept|Veteran|Master)"
                    )
                })?;
            }
            "--seed" => {
                let val = next_cli_value(args, &mut idx, inline_value, "--seed")?;
                config.seed = val
                    .parse()
                    .map_err(|_| format!("invalid `--seed` value `{val}`"))?;
            }
            other => {
                return Err(format!("unknown argument `{other}`"));
            }
        }
    }

    Ok(EngineCliCommand::Arena(config))
}

/// Runs a deterministic self-play arena batch using the compile-time embedded catalog and
/// default faction starter decks.
///
/// # Errors
///
/// Returns `MatchError` if any match fails initialization or execution.
pub fn run_arena_cli(config: &ArenaCliConfig) -> Result<ArenaReport, MatchError> {
    let catalog = crate::embedded_catalog();
    let decks = [
        build_default_faction_deck(&catalog, config.p1_faction),
        build_default_faction_deck(&catalog, config.p2_faction),
    ];
    let p1_cfg = SearchConfig {
        seed: Some(u64::from(config.seed)),
        ..config.p1_difficulty.default_search_config()
    };
    let p2_cfg = SearchConfig {
        seed: Some(u64::from(config.seed).wrapping_add(1)),
        ..config.p2_difficulty.default_search_config()
    };
    run_arena(&catalog, decks, [p1_cfg, p2_cfg], config.games, config.seed)
}

/// Formats an `ArenaReport` as a compact ASCII summary table (wins/losses/draws, win rate,
/// average card advantage, and average plies).
#[must_use]
pub fn format_arena_report_table(config: &ArenaCliConfig, report: &ArenaReport) -> String {
    let p1_wr = report.p1_win_rate() * 100.0;
    let p2_wr = report.p2_win_rate() * 100.0;
    let draw_wr = report.draw_rate() * 100.0;
    let p1_ca = report.avg_final_ca_p1;
    let p2_ca = -report.avg_final_ca_p1;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "GWT Self-Play Arena (games={}, seed={})",
        report.games_played, config.seed
    );
    let _ = writeln!(
        out,
        "Matchup: P1 {} ({}) vs P2 {} ({})",
        config.p1_faction.code(),
        config.p1_difficulty.as_str(),
        config.p2_faction.code(),
        config.p2_difficulty.as_str()
    );
    let _ = writeln!(
        out,
        "+------+---------+-----+-----+------+----------+--------+-----------+"
    );
    let _ = writeln!(
        out,
        "| Side | Faction | Win | Los | Draw | Win Rate | Avg CA | Avg Plies |"
    );
    let _ = writeln!(
        out,
        "+------+---------+-----+-----+------+----------+--------+-----------+"
    );
    let _ = writeln!(
        out,
        "| P1   | {:<7} | {:>3} | {:>3} | {:>4} | {:>7.1}% | {:>+6.2} | {:>9.1} |",
        config.p1_faction.code(),
        report.p1_wins,
        report.p2_wins,
        report.draws,
        p1_wr,
        p1_ca,
        report.avg_plies
    );
    let _ = writeln!(
        out,
        "| P2   | {:<7} | {:>3} | {:>3} | {:>4} | {:>7.1}% | {:>+6.2} | {:>9.1} |",
        config.p2_faction.code(),
        report.p2_wins,
        report.p1_wins,
        report.draws,
        p2_wr,
        p2_ca,
        report.avg_plies
    );
    let _ = writeln!(
        out,
        "+------+---------+-----+-----+------+----------+--------+-----------+"
    );
    let _ = write!(
        out,
        "Totals: P1={} ({:.1}%) | P2={} ({:.1}%) | Draws={} ({:.1}%) | Avg CA(P1)={:+.2} | Avg Plies={:.1}",
        report.p1_wins,
        p1_wr,
        report.p2_wins,
        p2_wr,
        report.draws,
        draw_wr,
        p1_ca,
        report.avg_plies
    );
    out
}

/// Serializes an `ArenaReport` to pretty-printed JSON.
///
/// # Errors
///
/// Returns `serde_json::Error` if serialization fails.
pub fn format_arena_report_json(report: &ArenaReport) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(report)
}

/// Runs `gwt-engine --arena` end-to-end and returns either a human-readable table or JSON report.
///
/// # Errors
///
/// Returns a concise error string if arena execution or JSON formatting fails.
pub fn execute_arena_cli(config: &ArenaCliConfig) -> Result<String, String> {
    let report = run_arena_cli(config).map_err(|err| err.to_string())?;
    if config.json {
        format_arena_report_json(&report).map_err(|err| err.to_string())
    } else {
        Ok(format_arena_report_table(config, &report))
    }
}
