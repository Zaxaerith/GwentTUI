// SPDX-License-Identifier: GPL-3.0-only
//! Comprehensive `gwt-tui` unit test suite covering:
//! - Full CLI parsing (`--lang`, `--theme`, `--engine-p2`, `--assets-dir`, `--save-dir`,
//!   `--original-art-only`, `--preview`, `-V/--version`, `-h/--help`)
//! - Embedded 185-card / 22-leader / 72-NPC / 10-preset / 24-puzzle / 5-lesson 16-drill data
//! - Every official puzzle verified solvable via `gwt_ai::verify_puzzle_solvable(..., 50_000)`
//! - Every official tutorial drill validated and executed end-to-end via `expected_actions`
//! - `CustomPuzzle` `gwz1:` export/import round-trip, OSC 52 formatting, and Daily Challenge
//! - Three-track atomic storage & automatic `.corrupt.<ts>.json` backup recovery in `temp_dir()`
//! - All 7 Witcher themes & L0-L3 responsive battlefield layout breakpoints
//! - Pass 600ms hold + `[P]` modal anti-misclick state machine & GWI command line parser
//! - Wave 6: 8 named free slots, `gwd1:` deck codes, DeckAnalytics, Tavern Draft & Endless Gauntlet
//! - Headless zero-panic & zero-banned-symbol render smoke across all 17 screens & match modes

use super::*;
use crate::app::career::{CareerTab, CareerUiState, compute_map_layout, compute_map_pin_and_tag};
use crate::app::deck_collection::{DeckTextInput, PoolFilterMode, PoolSortMode};
use crate::app::match_play::MatchSubModal;
use crate::app::modes::{WorkshopState, civil_from_days};
use crate::app::replays::ActiveReplayView;
use crate::app::screens::QuickDeckChoice;
use crate::data::{Data, Locale};
use crate::gwi_client::parse_command_line;
use crate::input::PassConfirmMode;
use crate::parse_cli_args;
use crate::presenter::{AnimCue, FeedbackState, PASS_HOLD_TARGET_MS, PassHoldState, Presenter};
use crate::renderer::halfblock::{GraphicsMode, SpriteBackdrop, render_sprite_halfblock};
use crate::renderer::px3::Sprite;
use crate::renderer::sprite_loader::Sprites;
use crate::storage::{SettingsRecord, Storage, timestamp};
use crate::theme::ThemeId;
use crate::widgets::battlefield::{HudHoverTarget, InspectedCard, LayoutTier};
use crate::widgets::{format_osc52_clipboard, is_safe_ui_char, render_panel};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use gwt_core::{
    CardInstance, CardInstanceId, CustomPuzzle, DECK_CODE_PREFIX, DRAFT_TOTAL_PICKS,
    DailyChallenge, DailyDate, MatchEvent, MatchState, NAMED_DECK_SLOTS, NpcDifficulty,
    PendingEffect, ReplayMetadata, ReplayPlayer, ReplayRecord, ReplayRecorder, RoundRecord,
    RoundWinner, RowSlotKind, Side, TutorialSession, WeatherKind, analyze_deck, decode_deck_code,
};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, layout::Rect, style::Color};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

struct TestDir(PathBuf);

impl TestDir {
    fn new(prefix: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), timestamp()));
        fs::create_dir(&path).expect("create temporary test directory");
        Self(path)
    }

    fn storage(&self) -> Storage {
        Storage::new(self.0.clone())
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cli_parses_all_wave2_flags() {
    let opts = parse_cli_args([
        "--lang",
        "ja",
        "--theme=nilfgaard-gold",
        "--engine-p2",
        "gwt-engine",
        "--assets-dir",
        "custom_assets",
        "--save-dir=custom_save",
        "--original-art-only",
        "--preview",
    ])
    .expect("parse full CLI");
    assert_eq!(opts.lang, Some(Locale::Ja));
    assert_eq!(opts.theme, Some(ThemeId::NilfgaardGold));
    assert_eq!(opts.engine_p2.as_deref(), Some("gwt-engine"));
    assert_eq!(opts.assets_dir, Some(PathBuf::from("custom_assets")));
    assert_eq!(opts.save_dir, Some(PathBuf::from("custom_save")));
    assert!(opts.original_art_only);
    assert!(opts.start_preview);

    let help = parse_cli_args(["-h"]).expect("parse -h");
    assert!(help.show_help);
    let ver = parse_cli_args(["--version"]).expect("parse --version");
    assert!(ver.show_version);
    assert!(parse_cli_args(["--unknown-flag"]).is_err());
}

#[test]
fn embedded_data_loads_185_cards_10_presets_72_npcs_puzzles_and_tutorials() {
    let data = Data::load(None).expect("load embedded data");
    data.catalog
        .validate_canonical_185()
        .expect("canonical 185-card catalog");
    assert_eq!(data.presets.len(), 10);
    assert_eq!(data.world.all_npcs().len(), 72);
    assert_eq!(data.puzzles.len(), 24);
    assert_eq!(data.tutorial_chapters.len(), 5);
    assert_eq!(data.tutorials.len(), 16);
    assert!(data.i18n.get_locale(Locale::ZhCn, "ui.app.title").is_some());
    assert!(data.i18n.get_locale(Locale::En, "ui.app.title").is_some());
}

#[test]
fn all_official_puzzles_are_verified_solvable_by_solver() {
    let data = Data::load(None).expect("load embedded data");
    assert!(
        !data.puzzles.is_empty(),
        "official puzzles must not be empty"
    );
    for puzzle in &data.puzzles {
        puzzle
            .initial_state
            .validate(&data.catalog)
            .unwrap_or_else(|e| panic!("puzzle '{}' failed validate: {e}", puzzle.id));
        let sol = gwt_ai::verify_puzzle_solvable(puzzle, &data.catalog, 50_000);
        assert!(
            sol.solvable,
            "official puzzle '{}' was NOT verified solvable within 50_000 nodes (explored {})",
            puzzle.id, sol.nodes_explored
        );
    }
}

#[test]
fn all_official_tutorials_build_valid_sessions_and_run_expected_actions() {
    let data = Data::load(None).expect("load embedded data");
    assert!(
        !data.tutorials.is_empty(),
        "official tutorials must not be empty"
    );
    for lesson in &data.tutorials {
        let mut session = TutorialSession::new(lesson.clone(), &data.catalog)
            .unwrap_or_else(|e| panic!("tutorial '{}' failed init: {e}", lesson.id));
        for (step_idx, step) in lesson.steps.iter().enumerate() {
            let action = step
                .expected_actions
                .first()
                .copied()
                .or_else(|| {
                    session
                        .state()
                        .legal_actions(&data.catalog)
                        .into_iter()
                        .next()
                })
                .unwrap_or_else(|| {
                    panic!(
                        "tutorial '{}' step {step_idx} had no expected or legal action",
                        lesson.id
                    )
                });
            session
                .apply_action(action, &data.catalog)
                .unwrap_or_else(|e| {
                    panic!(
                        "tutorial '{}' step {step_idx} failed applying {action:?}: {e}",
                        lesson.id
                    )
                });
        }
        assert!(
            session.is_completed(),
            "tutorial '{}' did not reach completed state after all steps",
            lesson.id
        );
    }
}

#[test]
fn workshop_gwz1_roundtrip_osc52_and_daily_challenge() {
    let data = Data::load(None).expect("load embedded data");
    let workshop = WorkshopState::new();
    let custom = workshop
        .build_custom_puzzle(&data)
        .expect("build default workshop puzzle");

    // Verify default workshop puzzle is genuinely solvable
    let sol =
        gwt_ai::verify_puzzle_solvable(&custom.clone().into_puzzle_def(), &data.catalog, 50_000);
    assert!(sol.solvable, "default workshop puzzle must be solvable");

    // gwz1: export/import lossless round-trip
    let code = custom.export_code().expect("export gwz1 code");
    assert!(code.starts_with("gwz1:"));
    let imported = CustomPuzzle::import_code(&code, &data.catalog).expect("import gwz1 code");
    assert_eq!(imported.title, custom.title);
    assert_eq!(imported.goal, custom.goal);
    assert_eq!(imported.initial_state, custom.initial_state);

    // OSC 52 clipboard sequence framing
    let osc = format_osc52_clipboard(&code);
    assert!(osc.starts_with("\x1b]52;c;"));
    assert!(osc.ends_with('\x07'));

    // Pure-stdlib Gregorian civil date conversion & deterministic Daily Challenge
    assert_eq!(
        civil_from_days(0),
        DailyDate::new(1970, 1, 1).expect("epoch")
    );
    let date = DailyDate::new(2026, 12, 21).expect("valid date");
    let daily = DailyChallenge::generate(date, None, &data.world).expect("generate daily");
    let session = daily.start(&data.catalog).expect("start daily session");
    session
        .state()
        .validate(&data.catalog)
        .expect("valid daily initial state");
}

#[test]
fn all_seven_witcher_themes_roundtrip_and_cycle() {
    assert_eq!(ThemeId::ALL.len(), 7);
    let mut cur = ThemeId::TavernOak;
    for expected in ThemeId::ALL {
        assert_eq!(cur, expected);
        assert_eq!(ThemeId::from_code(cur.code()), Some(cur));
        let _pal = cur.palette();
        cur = cur.next();
    }
    assert_eq!(cur, ThemeId::TavernOak);
    assert!(ThemeId::Monochrome.palette().high_contrast);
}

#[test]
fn layout_tiers_match_docs_06_breakpoints() {
    assert_eq!(LayoutTier::classify(79, 24), LayoutTier::TooSmall);
    assert_eq!(LayoutTier::classify(80, 23), LayoutTier::TooSmall);
    assert_eq!(LayoutTier::classify(80, 24), LayoutTier::L0);
    assert_eq!(LayoutTier::classify(96, 28), LayoutTier::L1);
    assert_eq!(LayoutTier::classify(116, 36), LayoutTier::L2);
    assert_eq!(LayoutTier::classify(152, 44), LayoutTier::L3);
    assert_eq!(LayoutTier::L0.hand_height(), 3);
    assert_eq!(LayoutTier::L1.hand_height(), 5);
    assert_eq!(LayoutTier::L2.hand_height(), 7);
    assert_eq!(LayoutTier::L3.hand_height(), 8);
}

#[test]
fn battlefield_card_rows_render_pixel_portraits_and_text_fallback_stays_clean() {
    let dir = TestDir::new("gwt_test_battlefield_cards");
    let mut app = test_app(&dir);
    let mut puzzle = app.data.puzzles[0].clone();
    let side = puzzle.player_side;
    let hand_card = fixture_card(
        &mut puzzle.initial_state,
        &app.data,
        "blue_stripes_commando",
    );
    puzzle.initial_state.player_mut(side).hand.push(hand_card);
    let board_card = fixture_card(
        &mut puzzle.initial_state,
        &app.data,
        "blue_stripes_commando",
    );
    let row = app.data.catalog.get(board_card.def_id).unwrap().rows[0];
    puzzle
        .initial_state
        .board
        .row_mut(side, row)
        .units
        .push(board_card);

    app.launch_puzzle(puzzle.clone(), false, Screen::PuzzlesLobby);
    let hand_cursor = app
        .active_match
        .as_ref()
        .expect("puzzle session")
        .state()
        .player(side)
        .hand
        .iter()
        .position(|card| card.id == hand_card.id)
        .expect("inserted hand card");
    app.active_match
        .as_mut()
        .expect("puzzle session")
        .hand_cursor = hand_cursor;

    // Both L3 (160x48) and L2 (120x40) render Halfblock pixel portraits inside hand & board cards
    for (w, h, label) in [
        (160, 48, "L3 battlefield card portraits"),
        (120, 40, "L2 battlefield card portraits"),
    ] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        render_checked(&mut terminal, &mut app, label);
        let session = app.active_match.as_ref().expect("puzzle session");
        let hand_rect = session
            .field_hits
            .hand_slots
            .iter()
            .find(|(_, index)| session.state().player(side).hand[*index].id == hand_card.id)
            .expect("hand card hit rect")
            .0;
        let unit_rect = session
            .field_hits
            .unit_rects
            .iter()
            .find(|(_, owner, combat_row, slot)| {
                *owner == side
                    && *combat_row == row
                    && session.state().board.row(side, row).units[*slot].id == board_card.id
            })
            .expect("board unit hit rect")
            .0;
        let buffer = terminal.backend().buffer();
        for rect in [hand_rect, unit_rect] {
            assert!(
                (rect.y..rect.bottom()).any(|y| {
                    (rect.x..rect.right()).any(|x| {
                        let cell = &buffer[(x, y)];
                        cell.symbol() == "▀"
                            && matches!(cell.fg, Color::Rgb(..))
                            && matches!(cell.bg, Color::Rgb(..))
                    })
                }),
                "card portrait missing from its battlefield rect in {label}"
            );
        }
    }

    // Empty hand (H:0) with ready leader shows actionable guidance instead of bare "empty"
    let mut empty_hand_puzzle = puzzle.clone();
    empty_hand_puzzle
        .initial_state
        .player_mut(side)
        .hand
        .clear();
    empty_hand_puzzle.initial_state.player_mut(side).leader_used = false;
    empty_hand_puzzle
        .initial_state
        .player_mut(side)
        .leader_disabled = false;
    app.launch_puzzle(empty_hand_puzzle, false, Screen::PuzzlesLobby);
    app.settings.locale = Locale::ZhCn;
    let mut l2_term = Terminal::new(TestBackend::new(120, 40)).expect("L2 empty hand terminal");
    let rendered = render_checked(&mut l2_term, &mut app, "Empty hand actionable prompt");
    assert!(
        rendered.contains("[X]") || rendered.contains("[P]"),
        "empty hand prompt should guide player to leader/pass actions"
    );

    // Crowded combat row (9 units) renders cleanly across L3/L2/L1/L0 with zero panic/overflow
    let mut crowded = puzzle.clone();
    for _ in 0..8 {
        let extra = fixture_card(
            &mut crowded.initial_state,
            &app.data,
            "blue_stripes_commando",
        );
        crowded
            .initial_state
            .board
            .row_mut(side, row)
            .units
            .push(extra);
    }
    app.launch_puzzle(crowded, false, Screen::PuzzlesLobby);
    for (w, h) in [(160, 48), (120, 40), (96, 28), (80, 24)] {
        let mut t = Terminal::new(TestBackend::new(w, h)).expect("crowded row terminal");
        render_checked(&mut t, &mut app, &format!("Crowded 9-unit row {w}x{h}"));
    }

    // L0 (80x24) auto-degrades to pure TextOnly with strictly zero Halfblock cells even when
    // user prefers Halfblock!
    app.settings.graphics_mode = GraphicsMode::Halfblock;
    app.launch_puzzle(puzzle, false, Screen::PuzzlesLobby);
    let mut compact = Terminal::new(TestBackend::new(80, 24)).expect("L0 terminal");
    render_checked(&mut compact, &mut app, "L0 text-only battlefield");
    assert!(
        !compact
            .backend()
            .buffer()
            .content()
            .iter()
            .any(|cell| cell.symbol() == "▀")
    );
}

#[test]
fn presenter_orders_and_deduplicates_match_feedback() {
    let data = Data::load(None).expect("match data");
    let state = data.puzzles[0].initial_state.clone();
    let scores = state.scores(&data.catalog);
    let weather_card = data
        .catalog
        .get_by_slug("biting_frost")
        .expect("biting_frost")
        .id;
    let spy_card = data.presets[1].deck.cards[0];
    let events = [
        MatchEvent::CardPlayed {
            side: Side::P1,
            card: weather_card,
            row: None,
        },
        MatchEvent::WeatherApplied {
            side: Side::P1,
            kind: WeatherKind::Frost,
        },
        MatchEvent::LeaderActivated {
            side: Side::P2,
            ability: state.player(Side::P2).leader_ability,
        },
        MatchEvent::SpyDeployed {
            actor: Side::P2,
            card: spy_card,
            target_side: Side::P1,
            row: gwt_core::CombatRow::Close,
            drawn: 2,
        },
        MatchEvent::RowSlotPlaced {
            side: Side::P1,
            row: gwt_core::CombatRow::Close,
            slot_kind: RowSlotKind::Horn,
            from_leader: true,
        },
        MatchEvent::Passed { side: Side::P2 },
        MatchEvent::RoundEnded {
            record: RoundRecord {
                round: 1,
                score_p1: 27,
                score_p2: 18,
                winner: RoundWinner::P1,
            },
        },
        MatchEvent::NorthernRealmsDraw { side: Side::P1 },
    ];
    let mut presenter = Presenter::default();
    let log = presenter.enqueue_events(
        &events,
        crate::input::AnimSpeed::Normal,
        &data,
        Locale::En,
        FeedbackState {
            state: &state,
            scores: &scores,
            viewer: Side::P1,
            landing: None,
            gems_before: [2, 2],
            agile_play: None,
        },
    );
    let weather_name = data.weather_name(Locale::En, WeatherKind::Frost);
    assert_eq!(
        log.iter()
            .filter(|line| line.contains(&weather_name))
            .count(),
        1,
        "weather play must emit exactly one deduplicated battle log line"
    );
    assert!(matches!(
        presenter.active.as_ref().map(|anim| &anim.cue),
        Some(AnimCue::CardPlay { .. })
    ));

    // Advance through CardPlay (650) -> WeatherTint (750) -> LeaderActivated (850) -> SpyDrawn (750)
    presenter.tick(Duration::from_millis(650));
    assert_eq!(presenter.weather_tint(), Some(Some(WeatherKind::Frost)));
    presenter.tick(Duration::from_millis(750));
    assert!(matches!(
        presenter.active.as_ref().map(|anim| &anim.cue),
        Some(AnimCue::LeaderActivated)
    ));
    presenter.tick(Duration::from_millis(850));
    assert!(matches!(
        presenter.active.as_ref().map(|anim| &anim.cue),
        Some(AnimCue::SpyDrawn)
    ));
    presenter.tick(Duration::from_millis(750));
    assert!(
        presenter
            .row_slot_sweep(Side::P1, gwt_core::CombatRow::Close, 40)
            .is_some()
    );
    presenter.tick(Duration::from_millis(700));
    assert!(matches!(
        presenter.active.as_ref().map(|anim| &anim.cue),
        Some(AnimCue::OpponentPassed)
    ));
    presenter.tick(Duration::from_millis(950));
    assert!(presenter.showing_round());
    assert!(presenter.skip_round());
    assert!(!presenter.is_busy());
}

#[test]
fn pass_hold_and_modal_anti_misclick_state_machine() {
    let mut guard = PassHoldState::default();

    // Hold mode requires full 600ms charge; releasing early cancels cleanly
    guard.on_hold_key_pulse(PassConfirmMode::Both);
    assert!(!guard.tick(Duration::from_millis(200), false, PassConfirmMode::Both));
    let ratio = guard.held_ms as f32 / PASS_HOLD_TARGET_MS as f32;
    assert!(ratio > 0.25 && ratio < 0.5);
    guard.on_hold_key_release();
    assert_eq!(guard.held_ms, 0);

    // Sustained gamepad hold reaches 600ms and fires exactly once
    assert!(!guard.tick(Duration::from_millis(300), true, PassConfirmMode::HoldOnly));
    assert!(guard.tick(
        Duration::from_millis(PASS_HOLD_TARGET_MS),
        true,
        PassConfirmMode::HoldOnly
    ));
    assert!(!guard.tick(Duration::from_millis(100), true, PassConfirmMode::HoldOnly));

    // ConfirmModal blocks hold and opens modal on [P]
    guard.reset();
    guard.on_hold_key_pulse(PassConfirmMode::ConfirmModal);
    assert!(!guard.tick(
        Duration::from_millis(800),
        true,
        PassConfirmMode::ConfirmModal
    ));
    assert!(guard.on_pass_button(PassConfirmMode::ConfirmModal));
    assert!(guard.modal_open);
    assert!(!guard.on_pass_button(PassConfirmMode::HoldOnly));
}

#[test]
fn three_track_atomic_storage_and_corrupt_backup_recovery() {
    let dir = TestDir::new("gwt_test_storage");
    let root = &dir.0;
    fs::create_dir(root.join("replays")).expect("create test replay directory");
    let storage = dir.storage();

    let corrupt_files = [
        ("settings.json", "{ invalid"),
        ("career.v1.json", "not json"),
        ("progress.v1.json", "[broken"),
        ("replays/bad.json", "{ bad"),
    ];
    for (name, content) in corrupt_files {
        fs::write(root.join(name), content).expect("write corrupt fixture");
    }

    // Save one healthy replay alongside the corrupt replay
    let data = Data::load(None).expect("data");
    let decks = [data.presets[0].deck.clone(), data.presets[2].deck.clone()];
    let rec = ReplayRecord::new(
        42,
        decks,
        ReplayMetadata {
            label: "HealthyMatch".into(),
            mode: "quick".into(),
            opponent_id: None,
            date: Some("2026-12-20".into()),
        },
    );
    let saved = storage.save_replay(&rec).expect("save healthy replay");

    let (settings, swarn) = storage.load_settings();
    assert!(swarn.is_some());
    assert_eq!(settings.theme, ThemeId::TavernOak);
    assert_eq!(settings.pass_confirm_mode, PassConfirmMode::Both);

    let (career, cwarn) = storage.load_career();
    assert!(cwarn.is_some());
    assert!(career.is_none());

    let (progress, pwarn) = storage.load_progress();
    assert!(pwarn.is_some());
    assert!(progress.solved_puzzles.is_empty());

    let replays = storage.load_all_replays();
    assert_eq!(replays.len(), 1);
    assert_eq!(replays[0].0, saved);

    for (name, content) in corrupt_files {
        let original = root.join(name);
        assert!(!original.exists(), "corrupt file was not moved: {name}");
        let stem = original.file_stem().expect("file stem").to_string_lossy();
        let prefix = format!("{stem}.corrupt.");
        let backups: Vec<_> = fs::read_dir(original.parent().expect("parent directory"))
            .expect("read backup directory")
            .map(|entry| entry.expect("read directory entry"))
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .strip_prefix(&prefix)
                    .and_then(|suffix| suffix.strip_suffix(".json"))
                    .is_some_and(|stamp| stamp.parse::<u128>().is_ok())
            })
            .collect();
        assert_eq!(backups.len(), 1, "backup count for {name}");
        assert_eq!(
            fs::read_to_string(backups[0].path()).expect("read backup"),
            content
        );
    }

    // Atomic round-trip write & read back
    let updated = SettingsRecord {
        theme: ThemeId::ToussaintWine,
        pass_confirm_mode: PassConfirmMode::ConfirmModal,
        ..SettingsRecord::default()
    };
    storage.save_settings(&updated).expect("save settings");
    let (reloaded, warn2) = storage.load_settings();
    assert!(warn2.is_none());
    assert_eq!(reloaded.theme, ThemeId::ToussaintWine);
    assert_eq!(reloaded.pass_confirm_mode, PassConfirmMode::ConfirmModal);
}

#[test]
fn gwi_command_line_parser_handles_quoted_paths() {
    let (prog, args) =
        parse_command_line(r#""C:\Program Files\gwt-engine.exe" --flag 'hello world'"#)
            .expect("parse command");
    assert_eq!(prog, r"C:\Program Files\gwt-engine.exe");
    assert_eq!(args, vec!["--flag", "hello world"]);
    assert!(parse_command_line("   ").is_err());
    assert!(parse_command_line("\"unterminated").is_err());
}

const VIEWPORTS: [(u16, u16); 5] = [(160, 48), (120, 40), (96, 28), (80, 24), (60, 18)];

fn render_checked(terminal: &mut Terminal<TestBackend>, app: &mut App, label: &str) -> String {
    terminal
        .draw(|frame| app.render(frame))
        .unwrap_or_else(|err| panic!("render {label}: {err}"));
    let buf = terminal.backend().buffer();
    let (w, h) = (buf.area.width, buf.area.height);
    let context = format!(
        "{label}, {} / {} at {w}x{h}",
        app.settings.locale.code(),
        app.settings.theme.code()
    );
    let mut text = String::new();
    for row in buf.content().chunks(usize::from(w)) {
        let mut skip_cols = 0usize;
        for (x, cell) in row.iter().enumerate() {
            let symbol = cell.symbol();
            assert!(
                symbol.chars().all(is_safe_ui_char),
                "unsafe {symbol:?} in {context}"
            );
            let sym_w = symbol.width();
            assert!(
                sym_w <= usize::from(w) - x,
                "cell overflows row in {context}"
            );
            if symbol == "▀" {
                assert!(
                    w >= 96 && h >= 28,
                    "pixel drawn in compact layout in {context}"
                );
                assert!(
                    matches!(cell.fg, Color::Rgb(..)) && matches!(cell.bg, Color::Rgb(..)),
                    "halfblock has an unpainted pixel in {context}"
                );
            }
            if skip_cols > 0 {
                skip_cols -= 1;
            } else {
                text.push_str(symbol);
                if sym_w > 1 {
                    skip_cols = sym_w - 1;
                }
            }
        }
        text.push('\n');
    }
    for pattern in ["ui.", "{:#?}"] {
        assert!(!text.contains(pattern), "raw {pattern:?} in {context}");
    }
    for token in text.split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '.')) {
        assert!(
            !["card.", "npc.", "region.", "puzzle.", "tutorial."]
                .iter()
                .any(|prefix| {
                    token
                        .strip_prefix(*prefix)
                        .is_some_and(|rest| !rest.is_empty())
                }),
            "raw localization key {token:?} in {context}"
        );
    }
    if LayoutTier::classify(w, h) == LayoutTier::TooSmall {
        assert!(
            text.contains(&format!("{w}x{h}")),
            "missing size notice in {context}"
        );
    }
    assert!(!text.trim().is_empty(), "empty frame in {context}");
    text
}

#[test]
fn headless_matrix_renders_every_screen_in_every_locale_and_both_contrasts() {
    let dir = TestDir::new("gwt_test_matrix");
    let data = Data::load(None).expect("load data");
    let record = ReplayRecord::new(
        42,
        [data.presets[0].deck.clone(), data.presets[2].deck.clone()],
        ReplayMetadata {
            label: "Matrix replay".into(),
            mode: "quick".into(),
            opponent_id: None,
            date: None,
        },
    );
    let mut recorder = ReplayRecorder::new(record, &data.catalog).expect("start replay fixture");
    let actor = recorder.state().current_actor();
    let action = recorder.state().legal_actions(&data.catalog)[0];
    let (step, _) = recorder
        .apply_action(action, &data.catalog)
        .expect("record fixture move");
    let record = recorder.into_record();
    let storage = dir.storage();
    let file_rel = storage.save_replay(&record).expect("save replay fixture");
    let mut app = App::new(
        data,
        Sprites::load(None, true).expect("original sprites"),
        storage,
        SettingsRecord::default(),
        None,
        false,
    );
    app.replays_ui.refresh(&app.storage);
    let coach = gwt_ai::CoachReport {
        moves: vec![gwt_ai::CoachMoveFeedback {
            ply: step.ply,
            side: actor,
            round: 1,
            played_action: action,
            recommended_action: action,
            played_win_prob: 0.5,
            best_win_prob: 0.5,
            wp_loss: 0.0,
            ca_loss: 0.0,
            rating: gwt_ai::CoachRating::Best,
            tags: Vec::new(),
            top_candidates: Vec::new(),
        }],
        p1_accuracy: 100.0,
        p2_accuracy: 100.0,
    };
    let screens = [
        Screen::Title,
        Screen::PlayHub,
        Screen::QuickSetup,
        Screen::Settings,
        Screen::Preview,
        Screen::Career,
        Screen::DeckBuilder,
        Screen::Collection,
        Screen::PuzzlesLobby,
        Screen::TutorialsLobby,
        Screen::DailyLobby,
        Screen::Draft,
        Screen::Gauntlet,
        Screen::Workshop,
        Screen::Achievements,
        Screen::ReplaysCoach,
        Screen::Match,
    ];
    app.launch_quick_match();
    assert_eq!(app.screen, Screen::Match);
    for (w, h) in VIEWPORTS {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        for locale in Locale::ALL {
            app.settings.locale = locale;
            for theme in [ThemeId::TavernOak, ThemeId::Monochrome] {
                app.settings.theme = theme;
                for screen in screens {
                    app.screen = screen;
                    match screen {
                        Screen::Career => {
                            for (idx, tab) in CareerTab::ALL.into_iter().enumerate() {
                                app.career_ui.tab_idx = idx;
                                render_checked(&mut terminal, &mut app, &format!("Career {tab:?}"));
                            }
                            app.career_ui.confirm_reset_open = true;
                            render_checked(&mut terminal, &mut app, "Career reset confirmation");
                            app.career_ui.confirm_reset_open = false;
                        }
                        Screen::PlayHub => {
                            for category in 0..3 {
                                app.play_hub.category = category;
                                render_checked(
                                    &mut terminal,
                                    &mut app,
                                    &format!("Play Hub {category}"),
                                );
                            }
                        }
                        Screen::ReplaysCoach => {
                            render_checked(&mut terminal, &mut app, "Replay library");
                            app.replays_ui.active = Some(ActiveReplayView {
                                file_rel: file_rel.clone(),
                                player: ReplayPlayer::new(record.clone(), &app.data.catalog)
                                    .expect("open replay fixture"),
                                scan_job: None,
                                report: Some(coach.clone()),
                                scan_error: None,
                            });
                            render_checked(
                                &mut terminal,
                                &mut app,
                                "Replay timeline and Coach report",
                            );
                            app.replays_ui.active = None;
                        }
                        Screen::Settings => {
                            render_checked(&mut terminal, &mut app, "Settings");
                            app.settings_ui.confirm_reset_open = true;
                            render_checked(&mut terminal, &mut app, "Settings reset confirmation");
                            app.settings_ui.confirm_reset_open = false;
                        }
                        _ => {
                            render_checked(&mut terminal, &mut app, &format!("{screen:?}"));
                        }
                    }
                }
            }
        }
    }
    assert_eq!(app.settings.graphics_mode, GraphicsMode::Halfblock);
}

fn test_app(dir: &TestDir) -> App {
    App::new(
        Data::load(None).expect("load data"),
        Sprites::load(None, true).expect("load original sprites"),
        dir.storage(),
        SettingsRecord {
            locale: Locale::En,
            ..SettingsRecord::default()
        },
        None,
        false,
    )
}

fn fixture_card(state: &mut MatchState, data: &Data, slug: &str) -> CardInstance {
    let def_id = data.catalog.get_by_slug(slug).expect("fixture card").id;
    let id = CardInstanceId(state.next_instance_id);
    state.next_instance_id += 1;
    CardInstance { id, def_id }
}

#[test]
fn match_variants_and_all_pending_effects_render_at_every_breakpoint() {
    let dir = TestDir::new("gwt_test_match_matrix");
    let mut app = test_app(&dir);
    let puzzle = app.data.puzzles[0].clone();
    let mut pending_fixture = puzzle.clone();
    let state = &mut pending_fixture.initial_state;
    let side = pending_fixture.player_side;
    let opponent = side.opponent();
    let unit = fixture_card(state, &app.data, "blue_stripes_commando");
    state.player_mut(side).graveyard.push(unit);
    let weather = fixture_card(state, &app.data, "biting_frost");
    state.player_mut(side).deck.push(weather);
    let observed = fixture_card(state, &app.data, "blue_stripes_commando");
    state.player_mut(opponent).hand.push(observed);
    let agile = fixture_card(state, &app.data, "dol_blathanna_scout");
    let horn = fixture_card(state, &app.data, "commanders_horn");
    let decoy = fixture_card(state, &app.data, "decoy");
    let cases = [
        (
            "Choose First Turn",
            PendingEffect::ScoiaTaelFirstTurn { chooser: side },
        ),
        (
            "Opening Mulligan",
            PendingEffect::Mulligan {
                side,
                remaining: 2,
                replaced_ids: Vec::new(),
            },
        ),
        (
            "Agile Deploy",
            PendingEffect::ChooseAgileRow {
                side,
                card: agile,
                trigger_abilities: true,
                end_turn_on_complete: true,
            },
        ),
        (
            "Pick open row slot",
            PendingEffect::ChooseRowSlot {
                side,
                card: horn,
                slot_kind: RowSlotKind::Horn,
            },
        ),
        (
            "Decoy Target",
            PendingEffect::ChooseDecoyTarget {
                side,
                decoy_card: decoy,
            },
        ),
        (
            "Medic Chain",
            PendingEffect::ChooseMedicTarget {
                side,
                chain_depth: 2,
            },
        ),
        (
            "Return Own Graveyard",
            PendingEffect::ChooseGraveyardToHand {
                side,
                source_side: side,
            },
        ),
        (
            "Discard from hand",
            PendingEffect::ChooseDiscardCards {
                side,
                remaining: 2,
                then_draw_from_deck: true,
            },
        ),
        (
            "Choose 1 Card from Deck",
            PendingEffect::ChooseDeckCard { side },
        ),
        (
            "Play 1 Weather Card",
            PendingEffect::ChooseDeckWeather { side },
        ),
        (
            "Observed Opponent Hand",
            PendingEffect::AcknowledgeRevealedHand {
                side,
                revealed: vec![observed],
            },
        ),
    ];

    let daily = DailyChallenge::generate(
        DailyDate::new(2026, 12, 21).expect("date"),
        None,
        &app.data.world,
    )
    .expect("daily");
    for (w, h) in VIEWPORTS {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        app.launch_puzzle(puzzle.clone(), false, Screen::PuzzlesLobby);
        app.active_match
            .as_mut()
            .expect("puzzle match")
            .toggle_puzzle_hint();
        render_checked(&mut terminal, &mut app, "Puzzle with hint");
        app.launch_tutorial(app.data.tutorials[0].clone());
        assert!(matches!(
            app.active_match.as_ref().map(|session| &session.context),
            Some(MatchContext::Tutorial { .. })
        ));
        render_checked(&mut terminal, &mut app, "Tutorial match");
        app.launch_daily_challenge(&daily);
        assert!(matches!(
            app.active_match.as_ref().map(|session| &session.context),
            Some(MatchContext::Daily { .. })
        ));
        render_checked(&mut terminal, &mut app, "Daily match");

        for (title, effect) in &cases {
            pending_fixture.initial_state.pending_stack = vec![effect.clone()];
            assert!(
                !pending_fixture
                    .initial_state
                    .legal_actions(&app.data.catalog)
                    .is_empty(),
                "fixture for {title} has no legal action"
            );
            app.launch_puzzle(pending_fixture.clone(), false, Screen::PuzzlesLobby);
            assert_eq!(
                app.active_match
                    .as_ref()
                    .expect("pending effect match")
                    .state()
                    .pending_stack
                    .last(),
                Some(effect)
            );
            let text = render_checked(&mut terminal, &mut app, title);
            if w >= 80 {
                assert!(text.contains(title), "{title} never rendered at {w}x{h}");
            }
        }

        app.launch_puzzle(puzzle.clone(), false, Screen::PuzzlesLobby);
        for (label, modal) in [
            ("Pause menu", MatchSubModal::Pause),
            ("Graveyard", MatchSubModal::Graveyard(side)),
            ("Card inspector", MatchSubModal::InspectCard(unit.def_id)),
        ] {
            app.active_match.as_mut().expect("puzzle match").sub_modal = modal;
            render_checked(&mut terminal, &mut app, label);
        }
        let session = app.active_match.as_mut().expect("puzzle match");
        session.sub_modal = MatchSubModal::None;
        session.pass_hold.modal_open = true;
        render_checked(&mut terminal, &mut app, "Pass confirmation");
        let session = app.active_match.as_mut().expect("puzzle match");
        session.pass_hold.modal_open = false;
        session.hotseat_curtain_for = Some(side);
        render_checked(&mut terminal, &mut app, "Local 2P privacy curtain");
    }
}

#[test]
fn prompts_follow_the_input_device_and_the_small_viewport_ignores_stale_hits() {
    let dir = TestDir::new("gwt_test_prompts");
    let mut app = test_app(&dir);
    app.title.focus_buttons = true;
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    for (device, style, confirm) in [
        (
            ActiveInputDevice::KeyboardMouse,
            GamepadPromptStyle::Auto,
            "[Enter]",
        ),
        (ActiveInputDevice::Gamepad, GamepadPromptStyle::Xbox, "[A]"),
        (
            ActiveInputDevice::Gamepad,
            GamepadPromptStyle::PlayStation,
            "[×]",
        ),
        (
            ActiveInputDevice::Gamepad,
            GamepadPromptStyle::Switch,
            "[B]",
        ),
    ] {
        app.active_device = device;
        app.detected_pad_style = style;
        for locale in Locale::ALL {
            app.settings.locale = locale;
            let text = render_checked(&mut terminal, &mut app, "Title input prompt");
            assert!(
                text.contains(confirm),
                "missing {confirm} for {style:?} in {locale:?}"
            );
        }
    }

    let target = app.screen_hits.list_rects[2].0;
    app.settings.locale = Locale::En;
    terminal.backend_mut().resize(60, 18);
    let text = render_checked(&mut terminal, &mut app, "Title after shrinking");
    assert!(text.contains("Terminal Too Small"));
    app.handle_mouse(mouse_at(MouseEventKind::Moved, target));
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), target));
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Title);
    assert_eq!(app.title.cursor, 0);
    assert!(app.title.focus_buttons);

    terminal.backend_mut().resize(80, 24);
    render_checked(&mut terminal, &mut app, "Title after growing");
    let target = app.screen_hits.list_rects[2].0;
    app.handle_mouse(mouse_at(MouseEventKind::Moved, target));
    assert_eq!(app.title.cursor, 2);
    assert!(!app.title.focus_buttons);

    terminal.backend_mut().resize(60, 18);
    render_checked(&mut terminal, &mut app, "Title quit notice");
    app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.should_quit);
}

const PIXEL_FIXTURE: &str =
    "format: px3\nsource: original-gwt\n---palette---\nA=#0A1B2C\nB=#3D4E5F\n---1x2---\nA\nB\n";

#[test]
fn original_art_only_keeps_original_sprites_and_filters_non_original_overrides() {
    let dir = TestDir::new("gwt_test_original_art");
    let original = "w4-original-fixture.px";
    let non_original = "w4-non-original-fixture.px";
    fs::write(dir.0.join(original), PIXEL_FIXTURE).expect("write original sprite fixture");
    fs::write(
        dir.0.join(non_original),
        PIXEL_FIXTURE.replace("original-gwt", "test-non-original"),
    )
    .expect("write non-original sprite fixture");

    let unrestricted = Sprites::load(Some(&dir.0), false).expect("load unfiltered assets");
    assert!(unrestricted.get(non_original).is_some());
    let originals = Sprites::load(Some(&dir.0), true).expect("load original-only assets");
    assert!(
        originals
            .get(original)
            .expect("original override")
            .is_original()
    );
    assert!(originals.get(non_original).is_none());
    assert!(
        originals
            .continent_map()
            .expect("embedded map")
            .is_original()
    );
    assert!(
        originals
            .keys()
            .iter()
            .all(|key| originals.get(key).is_some_and(Sprite::is_original))
    );
}

#[test]
fn halfblock_padding_and_panel_titles_stay_inside_their_regions() {
    let theme = ThemeId::Monochrome.palette();
    let sprite = Sprite::parse(PIXEL_FIXTURE).expect("parse pixel fixture");
    let area = Rect::new(0, 0, 9, 3);
    let mut buf = Buffer::empty(area);
    let backdrop = SpriteBackdrop::Faction(Faction::NorthernRealms);
    render_sprite_halfblock(&mut buf, area, &sprite, backdrop, &theme, false);
    let total_px_h = usize::from(area.height) * 2;
    for y in 0..area.height {
        let top = backdrop.sample_color(usize::from(y) * 2, total_px_h, &theme);
        let bot = backdrop.sample_color(usize::from(y) * 2 + 1, total_px_h, &theme);
        for x in [0, area.width - 1] {
            let cell = &buf[(x, y)];
            assert_eq!((cell.symbol(), cell.fg, cell.bg), ("▀", top, bot));
        }
    }
    let center = &buf[(area.width / 2, area.height / 2)];
    assert_eq!(
        (center.symbol(), center.fg, center.bg),
        ("▀", Color::Rgb(10, 27, 44), Color::Rgb(61, 78, 95))
    );

    let mut buf = Buffer::empty(Rect::new(0, 0, 16, 3));
    let panel = Rect::new(2, 0, 11, 3);
    render_panel(&mut buf, panel, Some("♦😀高对比标题测试"), true, &theme);
    assert_eq!(buf[(panel.right() - 1, panel.y)].symbol(), "╗");
    assert_eq!(buf[(panel.right(), panel.y)].symbol(), " ");
    assert_eq!(crate::widgets::truncate_ellipsis("♦♠♥♣❖✦😀☕字", 20), "字");
}

fn mouse_at(kind: MouseEventKind, target: Rect) -> MouseEvent {
    MouseEvent {
        kind,
        column: target.x + target.width / 2,
        row: target.y + target.height / 2,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn mouse_hover_moves_list_cursor_and_button_bar_focus_across_screens() {
    let data = Data::load(None).expect("load data");
    let sprites = Sprites::load(None, false).expect("load sprites");
    let tmp_save = TestDir::new("gwt_test_hover");
    let storage = tmp_save.storage();
    let settings = SettingsRecord::default();
    let mut app = App::new(data, sprites, storage, settings, None, false);

    let backend = TestBackend::new(124, 42);
    let mut terminal = Terminal::new(backend).expect("terminal");

    terminal.draw(|f| app.render(f)).expect("render title");
    let theme_button = app.screen_hits.button_rects[1];
    app.handle_mouse(mouse_at(MouseEventKind::Moved, theme_button));
    assert!(app.title.focus_buttons);
    assert_eq!(app.title.button_cursor, 1);

    let hub_row = app.screen_hits.list_rects[2].0;
    app.handle_mouse(mouse_at(MouseEventKind::Moved, hub_row));
    assert_eq!(app.screen, Screen::Title);
    assert_eq!(app.title.cursor, 2);
    assert!(!app.title.focus_buttons);

    let click = MouseEventKind::Down(MouseButton::Left);
    app.handle_mouse(mouse_at(click, hub_row));
    assert_eq!(app.screen, Screen::PlayHub);
    terminal.draw(|f| app.render(f)).expect("render hub");
    let archive_tab = app.screen_hits.tab_rects[2].0;
    app.handle_mouse(mouse_at(MouseEventKind::Moved, archive_tab));
    assert_eq!(app.play_hub.hovered_tab, Some(2));
    assert_eq!(app.play_hub.category, 0);
    app.handle_mouse(mouse_at(click, archive_tab));
    assert_eq!(app.play_hub.category, 2);

    app.screen = Screen::Career;
    terminal.draw(|f| app.render(f)).expect("render career");
    let (map_pin, region_idx) = app
        .career_ui
        .hits
        .map_pin_rects
        .iter()
        .find(|&&(_, idx)| idx != app.career_ui.region_idx)
        .copied()
        .expect("alternate region map pin");
    app.handle_mouse(mouse_at(MouseEventKind::Moved, map_pin));
    assert_eq!(app.career_ui.hovered_map_pin, Some(region_idx));
    assert_eq!(app.career_ui.region_idx, region_idx);
    assert!(!app.career_ui.focus_buttons);

    let deck_builder_button = app.career_ui.hits.button_rects[1];
    app.handle_mouse(mouse_at(MouseEventKind::Moved, deck_builder_button));
    assert!(app.career_ui.focus_buttons);
    assert_eq!(app.career_ui.button_cursor, 1);

    let first_puzzle = app.data.puzzles[0].clone();
    app.launch_puzzle(first_puzzle, false, Screen::PuzzlesLobby);
    terminal
        .draw(|f| app.render(f))
        .expect("render puzzle match");
    let (state_before, hand_slot, board_unit, leader) = {
        let session = app.active_match.as_ref().expect("active match");
        (
            session.state().clone(),
            session.field_hits.hand_slots[1].0,
            session.field_hits.unit_rects[0],
            session.field_hits.leader_btn.expect("leader hit rect"),
        )
    };
    app.handle_mouse(mouse_at(MouseEventKind::Moved, hand_slot));
    let session = app.active_match.as_ref().expect("active match");
    assert_eq!(session.hand_cursor, 1);
    assert_eq!(session.inspected, Some(InspectedCard::HandIndex(1)));

    let (unit_rect, side, row, slot) = board_unit;
    app.handle_mouse(mouse_at(MouseEventKind::Moved, unit_rect));
    let session = app.active_match.as_ref().expect("active match");
    assert_eq!(
        session.inspected,
        Some(InspectedCard::BoardUnit { side, row, slot })
    );

    app.handle_mouse(mouse_at(MouseEventKind::Moved, leader));
    let session = app.active_match.as_ref().expect("active match");
    assert_eq!(session.hud_hover, Some(HudHoverTarget::Leader));
    assert_eq!(session.inspected, Some(InspectedCard::Leader(Side::P1)));
    assert_eq!(session.state(), &state_before);
}

#[test]
fn unfocused_list_item_first_click_focuses_and_second_click_activates() {
    let data = Data::load(None).expect("load data");
    let sprites = Sprites::load(None, false).expect("load sprites");
    let tmp_save = TestDir::new("gwt_test_click_guard");
    let storage = tmp_save.storage();
    let settings = SettingsRecord::default();
    let mut app = App::new(data, sprites, storage, settings, None, false);

    let backend = TestBackend::new(124, 38);
    let mut terminal = Terminal::new(backend).expect("terminal");

    let click = MouseEventKind::Down(MouseButton::Left);
    app.title.cursor = 1;
    app.title.focus_buttons = true;
    terminal.draw(|f| app.render(f)).expect("render title");
    let quick_rect = app.screen_hits.list_rects[1].0;
    app.handle_mouse(mouse_at(click, quick_rect));
    assert_eq!(app.screen, Screen::Title);
    assert_eq!(app.title.cursor, 1);
    assert!(!app.title.focus_buttons);

    app.handle_mouse(mouse_at(click, quick_rect));
    assert_eq!(app.screen, Screen::QuickSetup);

    app.screen = Screen::Title;
    terminal.draw(|f| app.render(f)).expect("render title");
    let theme_before = app.settings.theme;
    let theme_btn = app.screen_hits.button_rects[1];
    app.handle_mouse(mouse_at(click, theme_btn));
    assert_ne!(app.settings.theme, theme_before);

    app.screen = Screen::PlayHub;
    app.play_hub.category = 1;
    terminal.draw(|f| app.render(f)).expect("render hub");
    let puzzle_row = app.screen_hits.list_rects[2].0;
    app.handle_mouse(mouse_at(click, puzzle_row));
    assert_eq!(app.screen, Screen::PlayHub);
    assert_eq!(app.play_hub.cursor, 2);

    app.handle_mouse(mouse_at(click, puzzle_row));
    assert_eq!(app.screen, Screen::PuzzlesLobby);

    terminal
        .draw(|f| app.render(f))
        .expect("render puzzles lobby");
    let p1_row = app.puzzles_lobby.hits.list_rows[1].0;
    app.handle_mouse(mouse_at(click, p1_row));
    assert_eq!(app.screen, Screen::PuzzlesLobby);
    assert_eq!(app.puzzles_lobby.cursor, 1);

    app.handle_mouse(mouse_at(click, p1_row));
    assert_eq!(app.screen, Screen::Match);
}

#[test]
fn halfblock_edge_clamp_extends_border_pixels_without_solid_blue_bars() {
    const WEST_SEA_EAST_LAND: &str = "format: px3\nsource: original-gwt\n---palette---\nA=#1B3244\nB=#C8B280\n---2x2---\nAB\nAB\n";
    let theme = ThemeId::TavernOak.palette();
    let sprite = Sprite::parse(WEST_SEA_EAST_LAND).expect("parse west-sea east-land fixture");
    let area = Rect::new(0, 0, 6, 5);
    let mut buf = Buffer::empty(area);
    render_sprite_halfblock(
        &mut buf,
        area,
        &sprite,
        SpriteBackdrop::EdgeClamp(theme.board_mat),
        &theme,
        false,
    );
    let sea = Color::Rgb(0x1B, 0x32, 0x44);
    let land = Color::Rgb(0xC8, 0xB2, 0x80);
    for y in [0u16, 4u16] {
        let west = &buf[(0, y)];
        assert_eq!((west.symbol(), west.fg, west.bg), ("▀", sea, sea));
        let east = &buf[(5, y)];
        assert_eq!((east.symbol(), east.fg, east.bg), ("▀", land, land));
    }
}

#[test]
fn continent_map_layout_and_region_anchors_stay_inside_frame_across_locales() {
    let data = Data::load(None).expect("load data");
    let sprites = Sprites::load(None, false).expect("load sprites");
    let map_sp = sprites.continent_map();
    assert!(map_sp.is_some(), "continent_map.px must be embedded");

    let cases = [
        (Rect::new(1, 4, 71, 40), GraphicsMode::Halfblock),
        (Rect::new(1, 4, 53, 32), GraphicsMode::Halfblock),
        (Rect::new(1, 4, 42, 20), GraphicsMode::Halfblock),
        (Rect::new(1, 4, 80, 20), GraphicsMode::Halfblock),
        (Rect::new(1, 4, 34, 16), GraphicsMode::TextOnly),
    ];

    for (inner, mode) in cases {
        let (frame_rect, drawn_rect, bottom_rect) = compute_map_layout(inner, map_sp, mode);
        assert!(frame_rect.x >= inner.x);
        assert!(frame_rect.right() <= inner.right());
        assert_eq!(frame_rect.y, inner.y);
        assert!(frame_rect.bottom() <= inner.bottom());
        assert_eq!(drawn_rect.x, frame_rect.x + 1);
        assert_eq!(drawn_rect.y, frame_rect.y + 1);
        assert_eq!(drawn_rect.right() + 1, frame_rect.right());
        assert_eq!(drawn_rect.bottom() + 1, frame_rect.bottom());
        assert_eq!(bottom_rect.y, frame_rect.bottom());
        assert!(bottom_rect.height >= 7);

        for locale in Locale::ALL {
            for reg in &data.world.regions {
                let tag = format!(" {} ", data.tr(locale, &reg.name_key));
                let (ax, ay, tag_rect) =
                    compute_map_pin_and_tag(drawn_rect, reg.anchor.x, reg.anchor.y, &tag);
                assert!(
                    ax >= drawn_rect.x && ax < drawn_rect.right(),
                    "pin x={ax} outside {drawn_rect:?} for {}",
                    reg.id
                );
                assert!(
                    ay >= drawn_rect.y && ay < drawn_rect.bottom(),
                    "pin y={ay} outside {drawn_rect:?} for {}",
                    reg.id
                );
                let tr = tag_rect.expect("region tag rect");
                assert!(
                    tr.x >= drawn_rect.x && tr.right() <= drawn_rect.right(),
                    "tag {tr:?} overflows horizontally for {} ({locale:?}) in {drawn_rect:?}",
                    reg.id
                );
                assert!(
                    tr.y >= drawn_rect.y && tr.bottom() <= drawn_rect.bottom(),
                    "tag {tr:?} overflows vertically for {} ({locale:?}) in {drawn_rect:?}",
                    reg.id
                );
                if tag.width() <= usize::from(drawn_rect.width) {
                    assert_eq!(
                        usize::from(tr.width),
                        tag.width(),
                        "tag width truncated for {} ({locale:?})",
                        reg.id
                    );
                }
            }
        }
    }

    let dir = TestDir::new("gwt_test_toussaint_pin");
    let mut app = test_app(&dir);
    app.screen = Screen::Career;
    app.career_ui.region_idx = data
        .world
        .regions
        .iter()
        .position(|r| r.id == "toussaint")
        .expect("toussaint region");
    let mut terminal = Terminal::new(TestBackend::new(160, 48)).expect("terminal");
    for locale in Locale::ALL {
        app.settings.locale = locale;
        let text = render_checked(&mut terminal, &mut app, "Career Toussaint focus");
        let expected = data.tr(locale, "region.toussaint.name");
        assert!(
            text.contains(expected),
            "Toussaint label {expected:?} clipped in {locale:?}"
        );
        let tag_rect = app
            .career_ui
            .hits
            .map_pin_rects
            .iter()
            .rev()
            .find(|&&(_, idx)| idx == app.career_ui.region_idx)
            .map(|&(r, _)| r)
            .expect("toussaint floating tag hit rect");
        let buf = terminal.backend().buffer();
        let mut tag_rendered = String::new();
        let mut x = tag_rect.x;
        while x < tag_rect.right() {
            let sym = buf[(x, tag_rect.y)].symbol();
            tag_rendered.push_str(sym);
            x += (sym.width() as u16).max(1);
        }
        assert_eq!(
            tag_rendered.trim(),
            expected,
            "Toussaint map tag {tag_rendered:?} clipped in {locale:?}"
        );
    }
}

#[test]
fn settings_all_ten_rows_visible_and_clickable_at_80x24() {
    let dir = TestDir::new("gwt_test_settings_l0");
    let mut app = test_app(&dir);
    app.screen = Screen::Settings;
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
    render_checked(&mut terminal, &mut app, "Settings L0 80x24");
    assert_eq!(
        app.screen_hits.list_rects.len(),
        crate::app::screens::SettingsState::ROW_COUNT
    );
    let free_row = app.screen_hits.list_rects[7].0;
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), free_row));
    assert!(app.settings.free_mode);
    let reset_row = app.screen_hits.list_rects[crate::app::screens::SettingsState::ROW_COUNT - 1].0;
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), reset_row));
    assert!(app.settings_ui.confirm_reset_open);
}

#[test]
fn match_pending_esc_opens_pause_pass_hold_resets_and_workshop_import_blocks_clicks() {
    let dir = TestDir::new("gwt_test_input_safety");
    let mut app = test_app(&dir);

    let mut puzzle = app.data.puzzles[0].clone();
    let side = puzzle.player_side;
    let agile = fixture_card(&mut puzzle.initial_state, &app.data, "dol_blathanna_scout");
    puzzle.initial_state.pending_stack = vec![PendingEffect::ChooseAgileRow {
        side,
        card: agile,
        trigger_abilities: true,
        end_turn_on_complete: true,
    }];
    app.launch_puzzle(puzzle, false, Screen::PuzzlesLobby);
    app.handle_action(InputAction::Cancel);
    assert_eq!(
        app.active_match.as_ref().expect("match").sub_modal,
        MatchSubModal::Pause
    );

    app.launch_puzzle(app.data.puzzles[0].clone(), false, Screen::PuzzlesLobby);
    app.handle_key_event(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    app.tick(Duration::from_millis(200), false);
    assert!(app.active_match.as_ref().expect("match").pass_hold.held_ms > 0);
    app.on_focus_lost();
    assert_eq!(
        app.active_match.as_ref().expect("match").pass_hold.held_ms,
        0
    );

    app.screen = Screen::Workshop;
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    render_checked(&mut terminal, &mut app, "Workshop normal");
    let title_before = app.workshop.title.clone();
    let first_row = app.workshop.hits.param_rows[0].0;
    app.workshop.import_mode = true;
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), first_row));
    assert_eq!(app.workshop.title, title_before);
    assert!(app.workshop.import_mode);
    app.handle_action(InputAction::Cancel);
    assert!(!app.workshop.import_mode);
}

#[test]
fn free_mode_persistence_and_legacy_save_backward_compatibility() {
    let dir = TestDir::new("gwt_test_free_legacy");
    // Legacy v1.0.0 settings.json without `free_mode` & progress.v1.json without `free_decks`
    fs::write(
        dir.0.join("settings.json"),
        r#"{"locale":"en","theme":"tavern-oak","graphics_mode":"halfblock","anim_speed":"normal","pass_confirm_mode":"both"}"#,
    )
    .expect("write legacy settings");
    fs::write(
        dir.0.join("progress.v1.json"),
        r#"{"schema_version":1,"solved_puzzles":[],"completed_tutorials":[],"daily_scores":{},"workshop_puzzles":[]}"#,
    )
    .expect("write legacy progress");

    let storage = dir.storage();
    let (settings, swarn) = storage.load_settings();
    assert!(swarn.is_none(), "legacy settings must load without warning");
    assert!(!settings.free_mode);
    let (progress, pwarn) = storage.load_progress();
    assert!(pwarn.is_none(), "legacy progress must load without warning");
    assert!(progress.free_decks.is_empty());

    let mut app = App::new(
        Data::load(None).expect("load data"),
        Sprites::load(None, true).expect("load sprites"),
        storage,
        settings,
        None,
        false,
    );
    app.screen = Screen::PlayHub;
    app.handle_action(InputAction::ToggleFilter);
    assert!(app.settings.free_mode);
    assert!(app.storage.load_settings().0.free_mode);

    let mut terminal = Terminal::new(TestBackend::new(124, 40)).expect("terminal");
    render_checked(&mut terminal, &mut app, "PlayHub Free Mode pill");
    let pill = app.screen_hits.mode_pill.expect("clickable mode pill");
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), pill));
    assert!(!app.settings.free_mode);
    assert!(!app.storage.load_settings().0.free_mode);
}

#[test]
fn free_mode_deck_builder_opens_all_185_cards_and_22_leaders_without_polluting_career() {
    let dir = TestDir::new("gwt_test_free_builder");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;
    app.deck_builder = DeckBuilderState::open(&app.career, &app.progress, true, &app.data);
    app.screen = Screen::DeckBuilder;

    let mut total_reachable_leaders = 0usize;
    for (idx, &fac) in Faction::PLAYABLE.iter().enumerate() {
        app.deck_builder.faction_idx = idx;
        app.deck_builder
            .sync_for_mode(&app.career, &app.progress, true, &app.data);
        let expected_leader_count = app.data.catalog.leaders_for_faction(fac).len();
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..expected_leader_count {
            seen.insert(app.deck_builder.draft.leader);
            app.handle_action(InputAction::UseLeader);
        }
        assert_eq!(
            seen.len(),
            expected_leader_count,
            "all leaders for {fac:?} must be selectable in Free Mode"
        );
        total_reachable_leaders += seen.len();

        // Every deckable card of this faction + Neutral must be available up to max_copies
        let pool = app
            .deck_builder
            .available_pool(&app.career, true, &app.data, Locale::En);
        let mut counts = std::collections::BTreeMap::<gwt_core::CardDefId, usize>::new();
        for &cid in &app.deck_builder.draft.cards {
            *counts.entry(cid).or_insert(0) += 1;
        }
        for &(cid, avail, _) in &pool {
            *counts.entry(cid).or_insert(0) += avail;
        }
        for def in app.data.catalog.cards() {
            if def.deckable
                && !def.is_leader()
                && !def.is_token()
                && (def.faction == fac || def.faction == Faction::Neutral)
            {
                assert_eq!(
                    counts.get(&def.id).copied().unwrap_or(0),
                    usize::from(def.max_copies),
                    "Free Mode pool must grant full max_copies for {}",
                    def.slug
                );
            }
        }
    }
    assert_eq!(total_reachable_leaders, 22);

    // Save a Skellige free deck (starter career owns zero Skellige cards!)
    let sk_idx = Faction::PLAYABLE
        .iter()
        .position(|&f| f == Faction::Skellige)
        .expect("skellige index");
    app.deck_builder.faction_idx = sk_idx;
    app.deck_builder
        .sync_for_mode(&app.career, &app.progress, true, &app.data);
    app.deck_builder.focus_buttons = true;
    app.deck_builder.button_cursor = 0;
    app.handle_action(InputAction::Confirm);

    assert!(app.progress.free_decks.contains_key(&Faction::Skellige));
    assert!(
        app.storage
            .load_progress()
            .0
            .free_decks
            .contains_key(&Faction::Skellige)
    );
    assert!(!app.career.saved_decks.contains_key(&Faction::Skellige));
    assert!(
        !app.storage.has_career_save(),
        "saving a free deck must never touch career.v1.json"
    );
}

#[test]
fn free_mode_quick_setup_custom_decks_and_all_72_classic_npcs() {
    let dir = TestDir::new("gwt_test_quick_free_npc");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;

    // Register a custom Free Skellige deck
    let sk_preset_idx = app.data.presets_for_faction(Faction::Skellige)[0];
    let mut custom_sk = app.data.presets[sk_preset_idx].deck.clone();
    let sk_leaders = app.data.catalog.leaders_for_faction(Faction::Skellige);
    custom_sk.leader = sk_leaders.last().expect("skellige leader").id;
    app.progress
        .free_decks
        .insert(Faction::Skellige, custom_sk.clone());

    let sk_fac_idx = Faction::PLAYABLE
        .iter()
        .position(|&f| f == Faction::Skellige)
        .expect("skellige faction idx");
    app.quick_setup.p1_faction_idx = sk_fac_idx;
    let opts = app
        .quick_setup
        .deck_options(true, &app.data, &app.career, &app.progress);
    let free_pos = opts
        .iter()
        .position(|&c| c == QuickDeckChoice::FreeDeck)
        .expect("FreeDeck option present");
    app.quick_setup.p1_preset_idx = free_pos;
    if let Some(lidx) = app.quick_setup.selected_deck_default_leader_idx(
        true,
        &app.data,
        &app.career,
        &app.progress,
    ) {
        app.quick_setup.p1_leader_idx = lidx;
    }
    let built = app
        .quick_setup
        .build_deck(true, &app.data, &app.career, &app.progress);
    assert_eq!(built.leader, custom_sk.leader);
    assert_eq!(built.cards, custom_sk.cards);

    // Classic NPC sparring dynamically traverses all 72 NPCs with zero hardcoded IDs
    let all_npcs = app.data.world.all_npcs();
    assert_eq!(all_npcs.len(), 72);
    app.quick_setup.opponent = OpponentKind::ClassicNpc;
    for (i, npc) in all_npcs.iter().enumerate() {
        app.quick_setup.npc_idx = i;
        assert_eq!(
            app.quick_setup.selected_npc(&app.data).map(|n| &n.id),
            Some(&npc.id)
        );
    }
    app.quick_setup.npc_idx = 0;
    app.quick_setup.step_npc_region(&app.data, true);
    assert!(app.quick_setup.npc_idx > 0);

    let chosen_npc_leader = app
        .quick_setup
        .selected_npc(&app.data)
        .expect("npc")
        .deck
        .leader;
    app.launch_quick_match();
    assert_eq!(app.screen, Screen::Match);
    assert_eq!(
        app.active_match
            .as_ref()
            .expect("match")
            .state()
            .player(Side::P2)
            .leader,
        chosen_npc_leader
    );
}

#[test]
fn free_mode_career_unlocks_all_regions_and_win_never_pollutes_career_save() {
    let dir = TestDir::new("gwt_test_free_career_purity");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;
    app.career.crowns = 0;

    let career_before = app.career.clone();
    let achievements_before = app.progress.achievements.clone();

    // Last region is locked in fresh starter career, yet directly playable in Free Mode
    let last_reg_idx = app.data.world.regions.len() - 1;
    let last_reg_id = app.data.world.regions[last_reg_idx].id.clone();
    assert!(!app.career.is_region_unlocked(&last_reg_id, &app.data.world));

    app.screen = Screen::Career;
    app.career_ui.tab_idx = 0;
    app.career_ui.region_idx = last_reg_idx;
    app.career_ui.list_cursor = 0;
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Match);
    assert!(matches!(
        app.active_match.as_ref().map(|s| &s.context),
        Some(MatchContext::FreeSparring { .. })
    ));

    // Drive Free Sparring match to completion (pass/finish pending) and settle
    for _ in 0..40 {
        let done = app.active_match.as_ref().is_none_or(|s| s.is_finished());
        if done {
            break;
        }
        let next_action = {
            let session = app.active_match.as_ref().expect("active match");
            let legal = session.state().legal_actions(&app.data.catalog);
            legal
                .iter()
                .copied()
                .find(|a| {
                    matches!(
                        a,
                        gwt_core::PlayerAction::FinishMulligan
                            | gwt_core::PlayerAction::Pass
                            | gwt_core::PlayerAction::ChooseFirstTurn { .. }
                            | gwt_core::PlayerAction::Acknowledge
                    )
                })
                .unwrap_or(legal[0])
        };
        if let Some(session) = &mut app.active_match {
            session.submit_action(
                next_action,
                crate::input::AnimSpeed::Instant,
                &app.data,
                Locale::En,
            );
        }
    }
    assert!(app.active_match.as_ref().expect("match").is_finished());
    app.tick(Duration::from_millis(33), false);

    assert_eq!(app.career, career_before);
    assert_eq!(app.progress.achievements, achievements_before);
    assert!(!app.storage.has_career_save());
    assert!(
        app.active_match
            .as_ref()
            .and_then(|s| s.settlement_banner.as_deref())
            .is_some_and(|b| b.contains("Free Sparring"))
    );

    // Beauclair Skellige-only tournament launches freely with 0 crowns & 0 career Skellige cards
    app.screen = Screen::Career;
    app.career_ui.tab_idx = 3;
    app.career_ui.tournament_idx = app
        .data
        .world
        .tournaments
        .iter()
        .position(|t| t.forced_faction == Some(Faction::Skellige))
        .expect("Skellige-restricted tournament");
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Match);
    assert_eq!(
        app.active_match
            .as_ref()
            .expect("beauclair free match")
            .state()
            .player(Side::P1)
            .faction,
        Faction::Skellige
    );
    assert_eq!(app.career, career_before);
    assert!(!app.storage.has_career_save());
}

#[test]
fn free_mode_headless_render_matrix_zero_panics_and_zero_banned_symbols() {
    let dir = TestDir::new("gwt_test_free_render");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;
    app.deck_builder = DeckBuilderState::open(&app.career, &app.progress, true, &app.data);

    let first_npc = app.data.world.all_npcs()[0].id.clone();
    app.launch_free_npc_match(&first_npc, None);
    assert_eq!(app.screen, Screen::Match);

    for (w, h) in [(160, 48), (120, 40), (96, 28), (80, 24)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        for locale in Locale::ALL {
            app.settings.locale = locale;
            app.screen = Screen::PlayHub;
            render_checked(&mut terminal, &mut app, "Free PlayHub");

            app.screen = Screen::QuickSetup;
            app.quick_setup.opponent = OpponentKind::ClassicNpc;
            app.quick_setup.cursor = 4;
            render_checked(&mut terminal, &mut app, "Free QuickSetup ClassicNpc");

            app.screen = Screen::Settings;
            render_checked(&mut terminal, &mut app, "Free Settings");

            app.screen = Screen::Career;
            for idx in 0..CareerTab::ALL.len() {
                app.career_ui.tab_idx = idx;
                render_checked(&mut terminal, &mut app, &format!("Free Career tab {idx}"));
            }

            app.screen = Screen::DeckBuilder;
            render_checked(&mut terminal, &mut app, "Free DeckBuilder");

            app.screen = Screen::Collection;
            render_checked(&mut terminal, &mut app, "Free Collection");

            app.screen = Screen::Match;
            render_checked(&mut terminal, &mut app, "Free Sparring Match");
        }
    }
}

fn drive_active_match_to_completion(app: &mut App) {
    for _ in 0..80 {
        let done = app.active_match.as_ref().is_none_or(|s| s.is_finished());
        if done {
            break;
        }
        let next_action = {
            let session = app.active_match.as_ref().expect("active match");
            let legal = session.state().legal_actions(&app.data.catalog);
            legal
                .iter()
                .copied()
                .find(|a| {
                    matches!(
                        a,
                        gwt_core::PlayerAction::FinishMulligan
                            | gwt_core::PlayerAction::Pass
                            | gwt_core::PlayerAction::ChooseFirstTurn { .. }
                            | gwt_core::PlayerAction::Acknowledge
                    )
                })
                .unwrap_or(legal[0])
        };
        if let Some(session) = &mut app.active_match {
            session.submit_action(
                next_action,
                crate::input::AnimSpeed::Instant,
                &app.data,
                Locale::En,
            );
        }
    }
    assert!(
        app.active_match.as_ref().is_some_and(|s| s.is_finished()),
        "match should reach Finished state"
    );
    app.tick(Duration::from_millis(33), false);
}

#[test]
fn wave6_legacy_progress_backward_compat_deserialization() {
    let dir = TestDir::new("gwt_test_w6_legacy_progress");
    // Legacy v1.1.0 progress.v1.json missing named_decks, active_draft, draft_stats,
    // active_gauntlet, and gauntlet_stats
    fs::write(
        dir.0.join("progress.v1.json"),
        r#"{"schema_version":1,"solved_puzzles":["p01"],"completed_tutorials":[],"daily_scores":{},"workshop_puzzles":[],"free_decks":{}}"#,
    )
    .expect("write legacy v1.1.0 progress");

    let storage = dir.storage();
    let (progress, warn) = storage.load_progress();
    assert!(warn.is_none(), "legacy v1.1.0 progress must load cleanly");
    assert!(progress.solved_puzzles.contains("p01"));
    assert_eq!(progress.named_decks.len(), NAMED_DECK_SLOTS);
    assert!(progress.named_decks.iter().all(Option::is_none));
    assert!(progress.active_draft.is_none());
    assert!(progress.active_gauntlet.is_none());
    assert_eq!(progress.draft_stats.runs_started, 0);
    assert_eq!(progress.gauntlet_stats.best_streak, 0);
}

#[test]
fn wave6_named_slots_gwd1_roundtrip_sort_filter_and_analytics() {
    let dir = TestDir::new("gwt_test_w6_builder_ecosystem");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;
    app.deck_builder = DeckBuilderState::open(&app.career, &app.progress, true, &app.data);
    app.screen = Screen::DeckBuilder;

    // Select named slot #2 (index 1), switch to Monsters (has Crones muster risk in presets),
    // clone official preset, rename, and save
    let mo_idx = Faction::PLAYABLE
        .iter()
        .position(|&f| f == Faction::Monsters)
        .expect("Monsters index");
    app.handle_action(InputAction::SelectSlot(1));
    assert_eq!(app.deck_builder.slot_idx, 1);
    app.deck_builder.faction_idx = mo_idx;
    app.deck_builder
        .sync_for_mode(&app.career, &app.progress, true, &app.data);
    app.handle_action(InputAction::QuickStart); // clone preset

    let analytics = analyze_deck(&app.deck_builder.draft, &app.data.catalog);
    assert!(analytics.unit_count >= 22);
    assert!(analytics.total_base_strength > 0);
    assert!(analytics.avg_unit_strength_x10 > 0);
    assert!(
        !analytics.muster_risks.is_empty(),
        "Monsters preset should surface muster mulligan brick risks"
    );

    // Rename slot via button 5 + raw key input
    app.deck_builder.focus_buttons = true;
    app.deck_builder.button_cursor = 5;
    app.handle_action(InputAction::Confirm);
    assert!(matches!(
        app.deck_builder.text_input,
        DeckTextInput::RenameSlot(_)
    ));
    // Clear existing text with Backspace and type custom name
    for _ in 0..24 {
        app.handle_key_event(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
    }
    for ch in "Eredin Swarm".chars() {
        app.handle_key_event(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.deck_builder.is_text_input_active());
    assert_eq!(app.deck_builder.slot_name, "Eredin Swarm");
    assert_eq!(
        app.progress.named_decks[1]
            .as_ref()
            .map(|s| s.name.as_str()),
        Some("Eredin Swarm")
    );
    assert!(app.progress.free_decks.contains_key(&Faction::Monsters));
    assert!(
        !app.storage.has_career_save(),
        "named free slot save must never touch career.v1.json"
    );

    // QuickSetup exposes the saved named slot for Monsters
    app.quick_setup.p1_faction_idx = mo_idx;
    let quick_opts = app
        .quick_setup
        .deck_options(true, &app.data, &app.career, &app.progress);
    let named_pos = quick_opts
        .iter()
        .position(|&c| c == QuickDeckChoice::NamedSlot(1))
        .expect("NamedSlot(1) exposed in QuickSetup");
    app.quick_setup.p1_preset_idx = named_pos;
    assert!(
        app.quick_setup
            .preset_name(true, &app.data, &app.career, &app.progress, Locale::En)
            .contains("Eredin Swarm")
    );

    // Smart Sort (StrengthDesc, Name) & Filter (Hero, Spy, SpecialWeather)
    app.deck_builder.sort_mode = PoolSortMode::StrengthDesc;
    let pool_str = app
        .deck_builder
        .available_pool(&app.career, true, &app.data, Locale::En);
    for pair in pool_str.windows(2) {
        let sa = app
            .data
            .catalog
            .get(pair[0].0)
            .map_or(0, |d| d.base_strength);
        let sb = app
            .data
            .catalog
            .get(pair[1].0)
            .map_or(0, |d| d.base_strength);
        assert!(sa >= sb, "StrengthDesc must sort descending");
    }

    app.deck_builder.filter_mode = PoolFilterMode::Hero;
    let hero_pool = app
        .deck_builder
        .available_pool(&app.career, true, &app.data, Locale::En);
    assert!(
        hero_pool
            .iter()
            .all(|&(cid, _, _)| app.data.catalog.get(cid).is_some_and(|d| d.is_hero))
    );

    app.deck_builder.filter_mode = PoolFilterMode::SpecialWeather;
    let sp_pool = app
        .deck_builder
        .available_pool(&app.career, true, &app.data, Locale::En);
    assert!(sp_pool.iter().all(|&(cid, _, _)| {
        app.data
            .catalog
            .get(cid)
            .is_some_and(|d| d.is_special_or_weather())
    }));
    app.deck_builder.filter_mode = PoolFilterMode::All;

    // Export gwd1: code (button 3) & OSC 52 check
    app.deck_builder.focus_buttons = true;
    app.deck_builder.button_cursor = 3;
    app.handle_action(InputAction::Confirm);
    let exported = app
        .deck_builder
        .last_export_code
        .clone()
        .expect("gwd1 export code populated");
    assert!(exported.starts_with(DECK_CODE_PREFIX));
    assert!(format_osc52_clipboard(&exported).starts_with("\x1b]52;c;"));
    let decoded = decode_deck_code(&exported, &app.data.catalog).expect("valid gwd1 roundtrip");
    assert_eq!(decoded.faction, Faction::Monsters);

    // Import gwd1: code (button 4) while blocking stray clicks during text input
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("terminal");
    render_checked(&mut terminal, &mut app, "DeckBuilder before import");
    let first_tab = app.deck_builder.hits.faction_tabs[0].0;
    app.deck_builder.focus_buttons = true;
    app.deck_builder.button_cursor = 4;
    app.handle_action(InputAction::Confirm);
    assert!(matches!(
        app.deck_builder.text_input,
        DeckTextInput::ImportCode(_)
    ));
    // Click on faction tab while in text input must be ignored
    app.handle_mouse(mouse_at(MouseEventKind::Down(MouseButton::Left), first_tab));
    assert!(app.deck_builder.is_text_input_active());
    assert_eq!(app.deck_builder.faction(), Faction::Monsters);

    for ch in exported.chars() {
        app.handle_key_event(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.deck_builder.is_text_input_active());
    assert_eq!(app.deck_builder.draft.faction, decoded.faction);
    assert_eq!(app.deck_builder.draft.leader, decoded.leader);

    // Delete named slot #2 via Undo key in Free Mode
    app.handle_action(InputAction::Undo);
    assert!(app.progress.named_decks[1].is_none());
    assert!(!app.storage.has_career_save());
}

#[test]
fn wave6_tavern_draft_full_flow_match_settlement_and_resume() {
    let dir = TestDir::new("gwt_test_w6_tavern_draft");
    let mut app = test_app(&dir);
    let career_before = app.career.clone();

    // Enter Screen::Draft from PlayHub Battle tab item 3
    app.screen = Screen::PlayHub;
    app.play_hub.category = 0;
    app.play_hub.cursor = 3;
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Draft);

    // Start new Draft run from Lobby
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.progress.draft_stats.runs_started, 1);
    assert_eq!(
        app.progress.active_draft.as_ref().map(|d| d.phase),
        Some(DraftPhase::PickFaction)
    );

    // Pick Faction -> Pick Leader -> 26 Card Picks
    app.handle_action(InputAction::Confirm);
    assert_eq!(
        app.progress.active_draft.as_ref().map(|d| d.phase),
        Some(DraftPhase::PickLeader)
    );
    app.handle_action(InputAction::Confirm);
    assert_eq!(
        app.progress.active_draft.as_ref().map(|d| d.phase),
        Some(DraftPhase::PickCard)
    );
    for _ in 0..DRAFT_TOTAL_PICKS {
        app.handle_action(InputAction::Confirm);
    }

    let draft_after_picks = app
        .progress
        .active_draft
        .as_ref()
        .expect("active draft after 26 picks");
    assert!(matches!(
        draft_after_picks.phase,
        DraftPhase::ReadyForMatch | DraftPhase::InMatch
    ));
    let draft_deck = draft_after_picks.deck().expect("completed draft deck");
    assert!(DeckValidator::validate(&draft_deck, &app.data.catalog, None).is_ok());
    assert!(draft_after_picks.current_opponent_id.is_some());

    // Breakpoint resume: persisted progress.v1.json reloads identical DraftSession
    let (reloaded, warn) = app.storage.load_progress();
    assert!(warn.is_none());
    assert_eq!(reloaded.active_draft, app.progress.active_draft);

    // Launch Draft match & settle without touching career.v1.json
    app.draft_ui.focus_buttons = true;
    app.draft_ui.button_cursor = 0;
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Match);
    assert!(matches!(
        app.active_match.as_ref().map(|m| &m.context),
        Some(MatchContext::DraftMatch)
    ));

    drive_active_match_to_completion(&mut app);
    assert_eq!(
        app.progress.draft_stats.total_wins + app.progress.draft_stats.total_losses,
        1
    );
    assert_eq!(app.career, career_before);
    assert!(
        !app.storage.has_career_save(),
        "Tavern Draft must never pollute career.v1.json"
    );
}

#[test]
fn wave6_tavern_gauntlet_streak_escalation_and_loss_termination() {
    let dir = TestDir::new("gwt_test_w6_tavern_gauntlet");
    let mut app = test_app(&dir);
    let career_before = app.career.clone();

    // Enter Screen::Gauntlet from PlayHub Battle tab item 4
    app.screen = Screen::PlayHub;
    app.play_hub.category = 0;
    app.play_hub.cursor = 4;
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Gauntlet);

    // Pick first available legal deck & start Gauntlet
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.progress.gauntlet_stats.runs_started, 1);
    let active_g = app
        .progress
        .active_gauntlet
        .as_ref()
        .expect("active gauntlet");
    assert!(active_g.active);
    assert_eq!(active_g.current_tier(), NpcDifficulty::Novice);
    assert!(active_g.current_opponent_id.is_some());

    // Launch match & settle
    app.handle_action(InputAction::Confirm);
    assert_eq!(app.screen, Screen::Match);
    assert!(matches!(
        app.active_match.as_ref().map(|m| &m.context),
        Some(MatchContext::GauntletMatch)
    ));
    drive_active_match_to_completion(&mut app);
    assert_eq!(app.career, career_before);
    assert!(
        !app.storage.has_career_save(),
        "Tavern Gauntlet must never pollute career.v1.json"
    );

    // Deterministic escalation + loss termination check via GauntletSession
    let deck = app.data.presets[0].deck.clone();
    let mut g = GauntletSession::start(999, deck, &app.data.catalog).expect("start gauntlet");
    assert_eq!(g.current_tier(), NpcDifficulty::Novice);
    assert!(g.next_opponent(&app.data.world).is_some());
    assert!(g.record_match_result(true));
    assert!(g.next_opponent(&app.data.world).is_some());
    assert!(g.record_match_result(true));
    assert_eq!(g.streak, 2);
    assert_eq!(g.current_tier(), NpcDifficulty::Adept);
    assert!(g.next_opponent(&app.data.world).is_some());
    assert!(!g.record_match_result(false));
    assert!(!g.active);
}

#[test]
fn wave6_draft_and_gauntlet_headless_render_all_five_breakpoints() {
    let dir = TestDir::new("gwt_test_w6_render_breakpoints");
    let mut app = test_app(&dir);
    app.settings.free_mode = true;
    app.deck_builder = DeckBuilderState::open(&app.career, &app.progress, true, &app.data);

    // Pre-build Draft fixtures for every phase
    let draft_pick_faction = DraftSession::new(101);
    let mut draft_pick_leader = DraftSession::new(101);
    draft_pick_leader
        .choose_faction(0, &app.data.catalog)
        .expect("faction");
    let mut draft_pick_card = draft_pick_leader.clone();
    draft_pick_card
        .choose_leader(0, &app.data.catalog)
        .expect("leader");
    let mut draft_ready = draft_pick_card.clone();
    for _ in 0..DRAFT_TOTAL_PICKS {
        draft_ready.choose_card(0, &app.data.catalog).expect("pick");
    }
    let _ = draft_ready.next_opponent(&app.data.world);
    let mut draft_completed = draft_ready.clone();
    for _ in 0..3 {
        let _ = draft_completed.record_match_result(false);
    }
    assert_eq!(draft_completed.phase, DraftPhase::Completed);

    let mut active_gauntlet =
        GauntletSession::start(202, app.data.presets[0].deck.clone(), &app.data.catalog)
            .expect("gauntlet");
    let _ = active_gauntlet.next_opponent(&app.data.world);

    for (w, h) in VIEWPORTS {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("terminal");
        for locale in [Locale::ZhCn, Locale::En] {
            app.settings.locale = locale;

            // Screen::Draft across every phase + abandon modal
            app.screen = Screen::Draft;
            app.progress.active_draft = None;
            render_checked(&mut terminal, &mut app, "Draft Lobby");

            app.progress.active_draft = Some(draft_pick_faction.clone());
            render_checked(&mut terminal, &mut app, "Draft PickFaction");

            app.progress.active_draft = Some(draft_pick_leader.clone());
            render_checked(&mut terminal, &mut app, "Draft PickLeader");

            app.progress.active_draft = Some(draft_pick_card.clone());
            render_checked(&mut terminal, &mut app, "Draft PickCard");

            app.progress.active_draft = Some(draft_ready.clone());
            render_checked(&mut terminal, &mut app, "Draft ReadyForMatch");

            app.draft_ui.confirm_abandon_open = true;
            render_checked(&mut terminal, &mut app, "Draft Abandon Modal");
            app.draft_ui.confirm_abandon_open = false;

            app.progress.active_draft = Some(draft_completed.clone());
            render_checked(&mut terminal, &mut app, "Draft Completed");

            // Screen::Gauntlet lobby + active + abandon modal
            app.screen = Screen::Gauntlet;
            app.progress.active_gauntlet = None;
            render_checked(&mut terminal, &mut app, "Gauntlet Lobby");

            app.progress.active_gauntlet = Some(active_gauntlet.clone());
            render_checked(&mut terminal, &mut app, "Gauntlet Active");

            app.gauntlet_ui.confirm_abandon_open = true;
            render_checked(&mut terminal, &mut app, "Gauntlet Abandon Modal");
            app.gauntlet_ui.confirm_abandon_open = false;

            // Screen::DeckBuilder Wave 6 states (Analytics, Rename, Import)
            app.screen = Screen::DeckBuilder;
            app.deck_builder.text_input = DeckTextInput::None;
            render_checked(&mut terminal, &mut app, "DeckBuilder W6 Analytics");

            app.deck_builder.text_input = DeckTextInput::RenameSlot("Northern Siege".into());
            render_checked(&mut terminal, &mut app, "DeckBuilder W6 Rename");

            app.deck_builder.text_input = DeckTextInput::ImportCode("gwd1:NR|1|10x3".into());
            render_checked(&mut terminal, &mut app, "DeckBuilder W6 Import");
            app.deck_builder.text_input = DeckTextInput::None;
        }
    }
}

#[test]
fn wave7_mulligan_click_modal_and_bottom_hand_swaps_and_syncs_inspector() {
    let dir = TestDir::new("gwt_test_w7_mulligan_clicks");
    let mut app = test_app(&dir);
    app.settings.locale = Locale::ZhCn;

    // Find a deterministic seed where P1 starts in Opening Mulligan (remaining == 2)
    let mut found = false;
    for seed in 1u32..64 {
        app.quick_setup.seed = seed;
        app.launch_quick_match();
        if let Some(session) = &app.active_match
            && matches!(
                session.state().pending_stack.last(),
                Some(PendingEffect::Mulligan {
                    side: Side::P1,
                    remaining: 2,
                    ..
                })
            )
        {
            found = true;
            break;
        }
    }
    assert!(found, "expected a seed where P1 enters opening Mulligan");

    let mut terminal = Terminal::new(TestBackend::new(124, 40)).expect("L2 Mulligan terminal");
    let frame_text = render_checked(&mut terminal, &mut app, "W7 Mulligan Portrait Modal");
    assert!(
        !frame_text.contains("不可打"),
        "Mulligan hand bar must never display misleading red unplayable tag"
    );

    // Verify Mulligan modal cards render real Halfblock pixel portraits at L2
    let (modal_item_1, hand_slot_0) = {
        let session = app.active_match.as_ref().expect("match");
        assert!(session.overlay_hits.modal_items.len() >= 2);
        assert!(!session.field_hits.hand_slots.is_empty());
        let first_modal_rect = session.overlay_hits.modal_items[0].0;
        let buf = terminal.backend().buffer();
        assert!(
            (first_modal_rect.y..first_modal_rect.bottom()).any(|y| {
                (first_modal_rect.x..first_modal_rect.right()).any(|x| {
                    let cell = &buf[(x, y)];
                    cell.symbol() == "▀"
                        && matches!(cell.fg, Color::Rgb(..))
                        && matches!(cell.bg, Color::Rgb(..))
                })
            }),
            "Mulligan modal candidate card should render Halfblock portrait at L2"
        );
        (
            session.overlay_hits.modal_items[1].0,
            session.field_hits.hand_slots[0].0,
        )
    };

    // Hover modal card #1 -> syncs modal_cursor & right inspector, then click swaps immediately!
    app.handle_mouse(mouse_at(MouseEventKind::Moved, modal_item_1));
    {
        let session = app.active_match.as_ref().expect("match");
        assert_eq!(session.modal_cursor, 1);
        assert_eq!(session.inspected, Some(InspectedCard::HandIndex(1)));
    }
    app.handle_mouse(mouse_at(
        MouseEventKind::Down(MouseButton::Left),
        modal_item_1,
    ));
    {
        let session = app.active_match.as_ref().expect("match");
        assert!(
            matches!(
                session.state().pending_stack.last(),
                Some(PendingEffect::Mulligan {
                    side: Side::P1,
                    remaining: 1,
                    ..
                })
            ),
            "clicking highlighted Mulligan modal card must immediately redraw (remaining 2 -> 1)"
        );
    }

    // Re-render and click directly on bottom hand bar slot #0 to consume second Mulligan!
    render_checked(&mut terminal, &mut app, "W7 Mulligan After First Swap");
    app.handle_mouse(mouse_at(MouseEventKind::Moved, hand_slot_0));
    assert_eq!(
        app.active_match.as_ref().expect("match").inspected,
        Some(InspectedCard::HandIndex(0))
    );
    app.handle_mouse(mouse_at(
        MouseEventKind::Down(MouseButton::Left),
        hand_slot_0,
    ));
    let still_p1_mulligan = matches!(
        app.active_match
            .as_ref()
            .expect("match")
            .state()
            .pending_stack
            .last(),
        Some(PendingEffect::Mulligan { side: Side::P1, .. })
    );
    assert!(
        !still_p1_mulligan,
        "clicking highlighted bottom hand card must consume the 2nd Mulligan and finish P1 Mulligan"
    );
}

#[test]
fn wave7_banter_catalog_loads_all_entries_valid_in_four_locales() {
    let dir = TestDir::new("gwt_test_w7_banter");
    let mut app = test_app(&dir);
    assert!(
        app.data.banter.len() >= 24,
        "banter.v1.json must cover at least 24 named NPCs, found {}",
        app.data.banter.len()
    );

    for (npc_id, entry) in &app.data.banter {
        assert!(
            app.data.world.npc(npc_id).is_some(),
            "banter npc_id '{npc_id}' missing from world.v1.json"
        );
        for locale in Locale::ALL {
            for key in [&entry.opening_key, &entry.win_key, &entry.lose_key] {
                let text = app
                    .data
                    .i18n
                    .get_locale(locale, key)
                    .unwrap_or_else(|| panic!("missing banter i18n key '{key}' in {locale:?}"));
                assert!(!text.trim().is_empty(), "empty banter text for '{key}'");
                assert!(
                    text.chars().all(is_safe_ui_char),
                    "unsafe UI char in banter '{key}': {text:?}"
                );
            }
            assert!(app.data.npc_banter(locale, npc_id).is_some());
        }
    }

    // Launching a match against a banter NPC injects opening quote cleanly
    let sample_npc_id = app
        .data
        .banter
        .keys()
        .next()
        .expect("at least one banter NPC")
        .clone();
    app.settings.free_mode = true;
    app.launch_free_npc_match(&sample_npc_id, None);
    let session = app.active_match.as_ref().expect("banter match");
    assert!(!session.battle_log.is_empty());
    assert!(session.status_hint.is_some());
}

#[test]
fn wave7_coach_what_if_branch_launches_practice_match_without_polluting_career() {
    let dir = TestDir::new("gwt_test_w7_what_if");
    let mut app = test_app(&dir);
    let career_before = app.career.clone();

    let record = ReplayRecord::new(
        1337,
        [
            app.data.presets[0].deck.clone(),
            app.data.presets[2].deck.clone(),
        ],
        ReplayMetadata {
            label: "What-If test".into(),
            mode: "quick".into(),
            opponent_id: None,
            date: None,
        },
    );
    let mut recorder = ReplayRecorder::new(record, &app.data.catalog).expect("replay");
    let mut first_alt_action = None;
    let mut first_ply = 0u32;
    let mut first_actor = Side::P1;
    for step_idx in 0..3 {
        let actor = recorder.state().current_actor();
        let legal = recorder.state().legal_actions(&app.data.catalog);
        if step_idx == 0 {
            first_actor = actor;
            first_alt_action = Some(*legal.last().unwrap_or(&legal[0]));
        }
        let (step, _) = recorder
            .apply_action(legal[0], &app.data.catalog)
            .expect("apply replay move");
        if step_idx == 0 {
            first_ply = step.ply;
        }
    }
    let rec = recorder.into_record();
    let file_rel = app.storage.save_replay(&rec).expect("save replay");
    app.replays_ui.refresh(&app.storage);
    app.replays_ui.active = Some(ActiveReplayView {
        file_rel,
        player: ReplayPlayer::new(rec.clone(), &app.data.catalog).expect("open replay"),
        scan_job: None,
        report: Some(gwt_ai::CoachReport {
            moves: vec![gwt_ai::CoachMoveFeedback {
                ply: first_ply,
                side: first_actor,
                round: 1,
                played_action: rec.steps[0].action,
                recommended_action: first_alt_action.expect("alt action"),
                played_win_prob: 0.45,
                best_win_prob: 0.55,
                wp_loss: 0.10,
                ca_loss: 0.0,
                rating: gwt_ai::CoachRating::Mistake,
                tags: Vec::new(),
                top_candidates: Vec::new(),
            }],
            p1_accuracy: 90.0,
            p2_accuracy: 95.0,
        }),
        scan_error: None,
    });
    app.screen = Screen::ReplaysCoach;

    // Press [W] to launch Coach What-If practice branch directly
    app.handle_key_event(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE));
    assert_eq!(app.screen, Screen::Match);
    assert_eq!(app.match_return_screen, Screen::ReplaysCoach);
    let session = app.active_match.as_ref().expect("what-if match");
    assert!(matches!(
        session.context,
        MatchContext::WhatIfPractice { ply, .. } if ply == first_ply
    ));
    assert!(session.state().validate(&app.data.catalog).is_ok());

    let mut terminal = Terminal::new(TestBackend::new(124, 40)).expect("what-if terminal");
    render_checked(&mut terminal, &mut app, "W7 Coach What-If Practice");
    assert_eq!(app.career, career_before);
    assert!(!app.storage.has_career_save());
}

#[test]
fn wave7_ai_spectate_controls_pause_step_speed_view_and_headless_render() {
    let dir = TestDir::new("gwt_test_w7_spectate");
    let mut app = test_app(&dir);
    app.quick_setup.opponent = OpponentKind::AiSpectate;
    app.quick_setup.cycle_spectate_diffs(true);
    app.launch_quick_match();
    assert_eq!(app.screen, Screen::Match);

    {
        let session = app.active_match.as_ref().expect("spectate match");
        assert!(session.is_spectate());
        assert!(!session.is_human_side(Side::P1));
        assert!(!session.is_human_side(Side::P2));
        assert!(!session.spectate_paused);
        assert_eq!(session.viewer, Side::P1);
    }

    // [Space] pauses spectate, [N] budgets 1 step, [S] cycles AnimSpeed, [V] flips P1 <-> P2 view
    app.handle_key_event(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
    assert!(app.active_match.as_ref().expect("match").spectate_paused);

    app.handle_key_event(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
    assert_eq!(
        app.active_match
            .as_ref()
            .expect("match")
            .spectate_step_budget,
        1
    );

    let speed_before = app.settings.anim_speed;
    app.handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    assert_ne!(app.settings.anim_speed, speed_before);

    app.handle_key_event(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
    assert_eq!(app.active_match.as_ref().expect("match").viewer, Side::P2);

    // Headless zero-panic render across all 5 breakpoints
    for (w, h) in VIEWPORTS {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("spectate terminal");
        render_checked(&mut terminal, &mut app, "W7 AI Spectate");
    }
}

#[test]
fn wave7_career_guide_jump_tournament_bracket_and_settlements_toggle_all_five_breakpoints() {
    let dir = TestDir::new("gwt_test_w7_career_polish");
    let mut app = test_app(&dir);
    app.screen = Screen::Career;

    // 1. Toggle 22-settlement dots via [V]
    assert!(!app.career_ui.show_settlements);
    app.handle_key_event(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
    assert!(app.career_ui.show_settlements);

    // 2. Miraculous Guide missing-card jump-to-source locates exact NPC or Shop row
    app.career_ui.tab_idx = 2; // MiraculousGuide
    app.career_ui.region_idx = 0; // White Orchard
    let sources =
        CareerUiState::missing_sources_for_region(0, &app.career, &app.data, Locale::ZhCn);
    assert!(
        !sources.is_empty(),
        "starter career must have missing collectible sources in White Orchard"
    );
    app.career_ui.guide_source_cursor = 0;
    app.handle_action(InputAction::Confirm);
    assert!(
        matches!(app.career_ui.tab(), CareerTab::WorldNpcs | CareerTab::Shop),
        "Confirm on Miraculous Guide source must jump directly to NPC or Shop tab"
    );

    // 3. Render WorldNpcs (with 22 settlements), MiraculousGuide, and visual 4-Round Bracket Tree
    // across all 5 breakpoints with zero panics / zero banned symbols / zero raw keys
    for (w, h) in VIEWPORTS {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).expect("career terminal");
        for locale in [Locale::ZhCn, Locale::En] {
            app.settings.locale = locale;
            app.career_ui.show_settlements = true;
            for (idx, tab) in CareerTab::ALL.into_iter().enumerate() {
                app.career_ui.tab_idx = idx;
                render_checked(
                    &mut terminal,
                    &mut app,
                    &format!("W7 Career {tab:?} (22 settlements ON)"),
                );
            }
        }
    }
}
