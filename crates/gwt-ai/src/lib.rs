// SPDX-License-Identifier: GPL-3.0-only

//! `gwt-ai`: Macro-strategy IS-MCTS/PIMC AI, four-quadrant gem evaluator, deterministic
//! puzzle solver, post-match offline coach, self-play arena, and threaded `GWI v1` engine
//! for Witcher 3 Gwent TUI (`GWT`).
//!
//! Strictly zero TUI, audio, or network dependencies; all inference consumes only zero-leak
//! `BotView` projections.

pub mod arena;
pub mod belief;
pub mod coach;
pub mod eval;
pub mod gwi;
pub mod mcts;
pub mod meta_stats;
pub mod solver;

use std::sync::OnceLock;

use gwt_core::{
    ArtStyle, CardAbility, CardCatalog, CardDef, CardDefId, CardKind, CombatRow, Expansion,
    Faction, LeaderAbility, WeatherKind,
};
use serde::Deserialize;

/// Canonical engine binary name reported in `GWI v1` identification lines.
pub const ENGINE_NAME: &str = "gwt-engine";

/// Engine author string reported in `GWI v1` identification lines.
pub const ENGINE_AUTHOR: &str = "GWT";

/// Crate version reported by `--version`.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Protocol identifier implemented by `gwt-engine`.
pub const GWI_PROTOCOL_VERSION: &str = "GWI v1";

const EMBEDDED_CARDS_JSON: &str = include_str!("../../../assets/data/cards.v1.json");

static EMBEDDED_CATALOG_CACHE: OnceLock<CardCatalog> = OnceLock::new();

/// Loads the canonical 185-card catalog embedded at compile time (zero runtime file I/O).
///
/// Enables the standalone `gwt-engine` binary to run out of the box from any working directory.
/// Supports both `gwt-core`'s tagged snake_case schema and `assets/data/cards.v1.json`'s
/// externally-tagged PascalCase ability schema losslessly.
///
/// # Panics
///
/// Panics only if the compile-time embedded `assets/data/cards.v1.json` is corrupt.
#[must_use]
pub fn embedded_catalog() -> CardCatalog {
    EMBEDDED_CATALOG_CACHE
        .get_or_init(|| {
            CardCatalog::from_json_str(EMBEDDED_CARDS_JSON)
                .or_else(|_| parse_compat_catalog(EMBEDDED_CARDS_JSON))
                .expect("embedded canonical cards.v1.json must parse cleanly")
        })
        .clone()
}

#[derive(Deserialize)]
struct CompatCatalogFile {
    cards: Vec<CompatCardDef>,
}

#[derive(Deserialize)]
struct CompatCardDef {
    id: CardDefId,
    slug: String,
    faction: Faction,
    kind: CardKind,
    rows: Vec<CombatRow>,
    base_strength: u8,
    is_hero: bool,
    max_copies: u8,
    deckable: bool,
    abilities: Vec<serde_json::Value>,
    art_style: ArtStyle,
    sprite_key: String,
    expansion: Expansion,
    #[serde(default)]
    muster_target_group: Option<String>,
    #[serde(default)]
    one_way_muster: bool,
}

fn parse_compat_catalog(json: &str) -> Result<CardCatalog, String> {
    let raw: CompatCatalogFile =
        serde_json::from_str(json).map_err(|e| format!("compat cards JSON error: {e}"))?;
    let mut cards = Vec::with_capacity(raw.cards.len());

    for item in raw.cards {
        let mut abilities = Vec::with_capacity(item.abilities.len());
        for val in item.abilities {
            abilities.push(parse_compat_ability(&val)?);
        }
        cards.push(CardDef {
            id: item.id,
            slug: item.slug,
            faction: item.faction,
            kind: item.kind,
            rows: item.rows,
            base_strength: item.base_strength,
            is_hero: item.is_hero,
            max_copies: item.max_copies,
            deckable: item.deckable,
            abilities,
            art_style: item.art_style,
            sprite_key: item.sprite_key,
            expansion: item.expansion,
            muster_target_group: item.muster_target_group,
            one_way_muster: item.one_way_muster,
        });
    }

    CardCatalog::from_cards(cards).map_err(|e| format!("compat catalog error: {e}"))
}

fn parse_compat_ability(val: &serde_json::Value) -> Result<CardAbility, String> {
    if let Ok(direct) = serde_json::from_value::<CardAbility>(val.clone()) {
        return Ok(direct);
    }

    if let Some(tag) = val.as_str() {
        return match tag {
            "Agile" => Ok(CardAbility::Agile),
            "Decoy" => Ok(CardAbility::Decoy),
            "Medic" => Ok(CardAbility::Medic),
            "MoraleBoost" => Ok(CardAbility::MoraleBoost),
            "RowHorn" => Ok(CardAbility::RowHorn),
            "RowMardroeme" => Ok(CardAbility::RowMardroeme),
            "ScorchGlobal" => Ok(CardAbility::ScorchGlobal),
            "Spy" => Ok(CardAbility::Spy),
            "UnitHorn" => Ok(CardAbility::UnitHorn),
            "UnitMardroeme" => Ok(CardAbility::UnitMardroeme),
            other => Err(format!("unknown unit ability '{other}'")),
        };
    }

    let Some(map) = val.as_object() else {
        return Err(format!("invalid ability JSON: {val}"));
    };
    let Some((key, inner)) = map.iter().next() else {
        return Err("empty ability object".into());
    };

    match key.as_str() {
        "TightBond" => Ok(CardAbility::TightBond(
            inner
                .as_str()
                .ok_or_else(|| "TightBond expects string".to_string())?
                .to_string(),
        )),
        "Muster" => Ok(CardAbility::Muster(
            inner
                .as_str()
                .ok_or_else(|| "Muster expects string".to_string())?
                .to_string(),
        )),
        "Avenger" => {
            let id = inner
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| "Avenger expects u16 CardDefId".to_string())?;
            Ok(CardAbility::Avenger(CardDefId(id)))
        }
        "Berserker" => {
            let id = inner
                .as_u64()
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| "Berserker expects u16 CardDefId".to_string())?;
            Ok(CardAbility::Berserker(CardDefId(id)))
        }
        "ScorchRow" => {
            let row: CombatRow = serde_json::from_value(inner.clone())
                .map_err(|e| format!("ScorchRow row error: {e}"))?;
            Ok(CardAbility::ScorchRow(row))
        }
        "Weather" => {
            let wk: WeatherKind = serde_json::from_value(inner.clone())
                .map_err(|e| format!("Weather kind error: {e}"))?;
            Ok(CardAbility::Weather(wk))
        }
        "Leader" => {
            let name = inner
                .as_str()
                .ok_or_else(|| "Leader expects string".to_string())?;
            Ok(CardAbility::Leader(parse_compat_leader(name)?))
        }
        other => Err(format!("unknown structured ability '{other}'")),
    }
}

fn parse_compat_leader(name: &str) -> Result<LeaderAbility, String> {
    if let Ok(direct) =
        serde_json::from_value::<LeaderAbility>(serde_json::Value::String(name.to_string()))
    {
        return Ok(direct);
    }
    match name {
        "PlayFogFromDeck" => Ok(LeaderAbility::FoltestKingOfTemeria),
        "ClearWeather" => Ok(LeaderAbility::FoltestLordCommander),
        "SiegeHorn" => Ok(LeaderAbility::FoltestTheSiegemaster),
        "ScorchEnemySiege" => Ok(LeaderAbility::FoltestTheSteelForged),
        "ScorchEnemyRanged" => Ok(LeaderAbility::FoltestSonOfMedell),
        "PlayRainFromDeck" => Ok(LeaderAbility::EmhyrHisImperialMajesty),
        "RevealOpponentHand3" => Ok(LeaderAbility::EmhyrEmperorOfNilfgaard),
        "CancelOpponentLeader" => Ok(LeaderAbility::EmhyrTheWhiteFlame),
        "TakeOpponentGraveyardUnit" => Ok(LeaderAbility::EmhyrTheRelentless),
        "RandomizeAllMedics" => Ok(LeaderAbility::EmhyrInvaderOfTheNorth),
        "PlayFrostFromDeck" => Ok(LeaderAbility::FrancescaPurebloodElf),
        "RangedHorn" => Ok(LeaderAbility::FrancescaTheBeautiful),
        "DrawExtraStartingCard" => Ok(LeaderAbility::FrancescaDaisyOfTheValley),
        "ScorchEnemyClose" => Ok(LeaderAbility::FrancescaQueenOfDolBlathanna),
        "RepositionAgileUnits" => Ok(LeaderAbility::FrancescaHopeOfTheAenSeidhe),
        "CloseHorn" => Ok(LeaderAbility::EredinCommanderOfTheRedRiders),
        "TakeOwnGraveyardUnit" => Ok(LeaderAbility::EredinBringerOfDeath),
        "DiscardTwoDrawOne" => Ok(LeaderAbility::EredinDestroyerOfWorlds),
        "PlayAnyWeatherFromDeck" => Ok(LeaderAbility::EredinKingOfTheWildHunt),
        "DoubleAllSpies" => Ok(LeaderAbility::EredinTheTreacherous),
        "ShuffleBothGraveyards" => Ok(LeaderAbility::CrachAnCraite),
        "HalveWeatherPenalty" => Ok(LeaderAbility::KingBran),
        other => Err(format!("unknown leader ability '{other}'")),
    }
}

pub use coach::{
    CoachMoveFeedback, CoachRating, CoachReport, CoachTag, WhatIfBranch, build_coach_what_if_state,
    scan_decisions_coach, scan_decisions_coach_with_progress,
};
pub use eval::{MacroEvaluation, evaluate_position};
pub use gwi::{GwiSession, run_gwi_stdio, run_gwi_threaded_stdio};
pub use mcts::{
    AiDifficulty, PvCandidate, SearchConfig, SearchResult, choose_action,
    choose_action_cancellable, multi_pv,
};
pub use solver::{PuzzleSolution, verify_puzzle_solvable};

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use gwt_core::{
        CANONICAL_TOTAL_CARDS, CombatRow, Faction, GWPos, MatchPhase, MatchState, NpcDifficulty,
        PendingEffect, PlayerAction, PuzzleDef, PuzzleGoal, PuzzleSession, PuzzleStatus,
        ReplayMetadata, ReplayRecord, ReplayRecorder, Side,
    };

    use super::*;
    use crate::arena::{build_default_faction_deck, play_single_game};
    use crate::meta_stats::MetaStatsAccumulator;

    fn card_id(catalog: &CardCatalog, slug: &str) -> CardDefId {
        catalog
            .get_by_slug(slug)
            .unwrap_or_else(|| panic!("missing canonical slug '{slug}'"))
            .id
    }

    fn fast_config(difficulty: AiDifficulty, seed: u64) -> SearchConfig {
        SearchConfig {
            difficulty,
            time_budget_ms: 80,
            samples: 4,
            seed: Some(seed),
        }
    }

    #[test]
    fn embedded_catalog_loads_canonical_185() {
        let catalog = embedded_catalog();
        assert_eq!(catalog.len(), CANONICAL_TOTAL_CARDS);
        catalog
            .validate_canonical_185()
            .expect("embedded catalog must pass 185-card audit");
        assert!(catalog.get_by_slug("geralt_of_rivia").is_some());
        assert!(catalog.get_by_slug("roach").is_some());
    }

    #[test]
    fn difficulty_presets_and_npc_conversion() {
        assert_eq!(
            AiDifficulty::Novice.default_search_config().time_budget_ms,
            60
        );
        assert_eq!(AiDifficulty::Novice.default_search_config().samples, 4);
        assert_eq!(
            AiDifficulty::Adept.default_search_config().time_budget_ms,
            150
        );
        assert_eq!(AiDifficulty::Adept.default_search_config().samples, 8);
        assert_eq!(
            AiDifficulty::Veteran.default_search_config().time_budget_ms,
            300
        );
        assert_eq!(AiDifficulty::Veteran.default_search_config().samples, 16);
        assert_eq!(
            AiDifficulty::Master.default_search_config().time_budget_ms,
            500
        );
        assert_eq!(AiDifficulty::Master.default_search_config().samples, 32);
        assert_eq!(
            AiDifficulty::from(NpcDifficulty::Novice),
            AiDifficulty::Novice
        );
        assert_eq!(
            AiDifficulty::from(NpcDifficulty::Adept),
            AiDifficulty::Adept
        );
        assert_eq!(
            AiDifficulty::from(NpcDifficulty::Veteran),
            AiDifficulty::Veteran
        );
        assert_eq!(
            AiDifficulty::from(NpcDifficulty::Master),
            AiDifficulty::Master
        );
        assert_eq!(AiDifficulty::parse("MASTER"), Some(AiDifficulty::Master));
        assert_eq!(AiDifficulty::Master.as_str(), "Master");
    }

    #[test]
    fn gwi_rejects_unmasked_full_gwpos() {
        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Nilfgaard),
        ];
        let state = MatchState::new(&catalog, decks, 42).expect("valid match");
        let full_str = GWPos::from_match_state(&state).to_string();
        let masked_str = GWPos::from_bot_view(&state.bot_view(Side::P1, &catalog)).to_string();

        let mut session = GwiSession::with_catalog(catalog);
        let mut out = Vec::new();
        session
            .handle_line(&format!("position gwpos {full_str}"), &mut out)
            .expect("handle full position");
        let err_text = String::from_utf8(out).expect("utf8");
        assert!(err_text.contains("rejected position"));
        assert!(session.current_view().is_none());

        let mut out_ok = Vec::new();
        session
            .handle_line(&format!("position gwpos {masked_str}"), &mut out_ok)
            .expect("handle masked position");
        assert!(out_ok.is_empty());
        assert!(session.current_view().is_some());
    }

    #[test]
    fn r1_trailing_triggers_strategic_pass() {
        let catalog = embedded_catalog();
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let ng_leader = card_id(&catalog, "emhyr_his_imperial_majesty");
        let mut state = MatchState::new_sandbox(
            &catalog,
            [Faction::NorthernRealms, Faction::Nilfgaard],
            [nr_leader, ng_leader],
            Side::P1,
            11,
        )
        .expect("sandbox");
        state.player_mut(Side::P1).leader_used = true;
        state.player_mut(Side::P2).leader_used = true;

        // P2 is overwhelmingly ahead on board (30 vs 0) with equal cards in Round 1 (2, 2).
        let geralt = card_id(&catalog, "geralt_of_rivia");
        let catapult = card_id(&catalog, "catapult");
        let foot = card_id(&catalog, "redanian_foot_soldier");
        for _ in 0..2 {
            let inst = state.alloc_instance(geralt);
            state
                .board
                .row_mut(Side::P2, CombatRow::Close)
                .units
                .push(inst);
        }
        for _ in 0..4 {
            let p1_card = state.alloc_instance(foot);
            state.player_mut(Side::P1).hand.push(p1_card);
            let p2_card = state.alloc_instance(catapult);
            state.player_mut(Side::P2).hand.push(p2_card);
        }

        let view = state.bot_view(Side::P1, &catalog);
        let res = choose_action(&view, &catalog, fast_config(AiDifficulty::Master, 7))
            .expect("should return action");
        assert_eq!(res.best_action, PlayerAction::Pass);
    }

    #[test]
    fn r2_ahead_dry_pass_and_spy_first() {
        let catalog = embedded_catalog();
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let mo_leader = card_id(&catalog, "eredin_commander_of_the_red_riders");
        let catapult = card_id(&catalog, "catapult");
        let spy = card_id(&catalog, "sigismund_dijkstra");

        // Case A: R2 (2, 1) at 0-0 with only vanilla units -> Dry Pass!
        let mut dry_state = MatchState::new_sandbox(
            &catalog,
            [Faction::NorthernRealms, Faction::Monsters],
            [nr_leader, mo_leader],
            Side::P1,
            19,
        )
        .expect("sandbox");
        dry_state.round = 2;
        dry_state.player_mut(Side::P1).gems = 2;
        dry_state.player_mut(Side::P2).gems = 1;
        dry_state.player_mut(Side::P1).leader_used = true;
        dry_state.player_mut(Side::P2).leader_used = true;
        for _ in 0..4 {
            let c1 = dry_state.alloc_instance(catapult);
            dry_state.player_mut(Side::P1).hand.push(c1);
            let c2 = dry_state.alloc_instance(catapult);
            dry_state.player_mut(Side::P2).hand.push(c2);
        }
        let dry_view = dry_state.bot_view(Side::P1, &catalog);
        let dry_res = choose_action(&dry_view, &catalog, fast_config(AiDifficulty::Veteran, 23))
            .expect("dry pass action");
        assert_eq!(dry_res.best_action, PlayerAction::Pass);

        // Case B: R2 (2, 1) at 0-0 with a Spy in hand + cards in deck -> play Spy first!
        let mut spy_state = dry_state.clone();
        let spy_inst = spy_state.alloc_instance(spy);
        spy_state.player_mut(Side::P1).hand.push(spy_inst);
        for _ in 0..4 {
            let d = spy_state.alloc_instance(catapult);
            spy_state.player_mut(Side::P1).deck.push(d);
        }
        let spy_idx = spy_state.player(Side::P1).hand.len() - 1;
        let spy_view = spy_state.bot_view(Side::P1, &catalog);
        let spy_res = choose_action(&spy_view, &catalog, fast_config(AiDifficulty::Master, 29))
            .expect("spy action");
        assert_eq!(
            spy_res.best_action,
            PlayerAction::PlayCard {
                hand_index: spy_idx,
                row: Some(CombatRow::Close),
            }
        );
    }

    #[test]
    fn r2_survival_never_suicidal_pass() {
        let catalog = embedded_catalog();
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let ng_leader = card_id(&catalog, "emhyr_his_imperial_majesty");
        let catapult = card_id(&catalog, "catapult");

        let mut state = MatchState::new_sandbox(
            &catalog,
            [Faction::NorthernRealms, Faction::Nilfgaard],
            [nr_leader, ng_leader],
            Side::P1,
            31,
        )
        .expect("sandbox");
        state.round = 2;
        state.player_mut(Side::P1).gems = 1;
        state.player_mut(Side::P2).gems = 2;
        state.player_mut(Side::P1).leader_used = true;
        state.player_mut(Side::P2).leader_used = true;

        // P2 leads 16-0 in P1's survival round (1, 2).
        for _ in 0..2 {
            let opp_unit = state.alloc_instance(catapult);
            state
                .board
                .row_mut(Side::P2, CombatRow::Siege)
                .units
                .push(opp_unit);
        }
        for _ in 0..3 {
            let my_unit = state.alloc_instance(catapult);
            state.player_mut(Side::P1).hand.push(my_unit);
            let opp_hand_unit = state.alloc_instance(catapult);
            state.player_mut(Side::P2).hand.push(opp_hand_unit);
        }

        let view = state.bot_view(Side::P1, &catalog);
        for diff in [AiDifficulty::Novice, AiDifficulty::Master] {
            let res =
                choose_action(&view, &catalog, fast_config(diff, 37)).expect("survival action");
            assert_ne!(
                res.best_action,
                PlayerAction::Pass,
                "must never suicidal-pass in (1, 2) survival round ({diff:?})"
            );
        }
    }

    #[test]
    fn mulligan_swaps_duplicate_muster_card() {
        let catalog = embedded_catalog();
        let mo_leader = card_id(&catalog, "eredin_commander_of_the_red_riders");
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let brewess = card_id(&catalog, "crone_brewess");
        let weavess = card_id(&catalog, "crone_weavess");
        let geralt = card_id(&catalog, "geralt_of_rivia");
        let decoy = card_id(&catalog, "decoy");
        let elf_spy = card_id(&catalog, "mysterious_elf");
        let catapult = card_id(&catalog, "catapult");

        let mut state = MatchState::new_sandbox(
            &catalog,
            [Faction::Monsters, Faction::NorthernRealms],
            [mo_leader, nr_leader],
            Side::P1,
            41,
        )
        .expect("sandbox");
        state.phase = MatchPhase::Setup;
        for id in [geralt, decoy, elf_spy, brewess, weavess] {
            let inst = state.alloc_instance(id);
            state.player_mut(Side::P1).hand.push(inst);
        }
        for _ in 0..5 {
            let d = state.alloc_instance(catapult);
            state.player_mut(Side::P1).deck.push(d);
        }
        state.pending_stack.push(PendingEffect::Mulligan {
            side: Side::P1,
            remaining: 2,
            replaced_ids: Vec::new(),
        });

        let view = state.bot_view(Side::P1, &catalog);
        let res = choose_action(&view, &catalog, fast_config(AiDifficulty::Master, 43))
            .expect("mulligan action");
        assert!(
            matches!(
                res.best_action,
                PlayerAction::MulliganCard { hand_index: 3 | 4 }
            ),
            "expected duplicate Crone swap (index 3 or 4), got {:?}",
            res.best_action
        );
    }

    #[test]
    fn gwi_v1_full_command_loop_and_stop() {
        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Nilfgaard),
        ];
        let state = MatchState::new(&catalog, decks, 55).expect("valid match");
        let actor = state.current_actor();
        let view = state.bot_view(actor, &catalog);
        let gwpos = GWPos::from_bot_view(&view).to_string();

        let script = format!(
            "gwi\n\
             isready\n\
             setoption name Difficulty value Veteran\n\
             setoption name Samples value 4\n\
             setoption name Seed value 7\n\
             position gwpos {gwpos}\n\
             legal\n\
             eval\n\
             go movetime 40 samples 4 seed 7\n\
             go infinite\n\
             stop\n\
             quit\n"
        );
        let mut reader = script.as_bytes();
        let mut output = Vec::new();
        run_gwi_stdio(&mut reader, &mut output).expect("gwi loop");

        let text = String::from_utf8(output).expect("utf8");
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"id name gwt-engine"));
        assert!(lines.contains(&"gwiok"));
        assert!(lines.contains(&"readyok"));
        assert!(lines.iter().any(|l| l.starts_with("legal ")));
        assert!(lines.iter().any(|l| l.starts_with("eval wp ")));

        let bestmoves: Vec<&str> = lines
            .iter()
            .filter_map(|l| l.strip_prefix("bestmove "))
            .collect();
        assert_eq!(
            bestmoves.len(),
            2,
            "expected finite go + infinite/stop bestmoves"
        );
        for tok in bestmoves {
            let parsed = PlayerAction::from_token(tok, actor).expect("valid GWI action token");
            assert!(
                view.legal_actions.contains(&parsed),
                "bestmove token '{tok}' must be legal"
            );
        }
    }

    #[test]
    fn verify_puzzle_solvable_finds_winning_line() {
        let catalog = embedded_catalog();
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let mo_leader = card_id(&catalog, "eredin_commander_of_the_red_riders");
        let catapult = card_id(&catalog, "catapult");
        let horn = card_id(&catalog, "commanders_horn");

        let mut state = MatchState::new_sandbox(
            &catalog,
            [Faction::NorthernRealms, Faction::Monsters],
            [nr_leader, mo_leader],
            Side::P1,
            71,
        )
        .expect("sandbox");
        state.round = 3;
        state.player_mut(Side::P1).gems = 1;
        state.player_mut(Side::P2).gems = 1;
        state.player_mut(Side::P1).leader_used = true;
        state.player_mut(Side::P2).leader_used = true;
        state.player_mut(Side::P2).passed = true;

        // P2 passed at 15 (Geralt); P1 has one 8-str Catapult on Siege plus Commander's Horn
        // and a 1-str Redanian Foot Soldier in hand. Horn on Siege doubles Catapult to 16 > 15!
        let opp_geralt = state.alloc_instance(card_id(&catalog, "geralt_of_rivia"));
        state
            .board
            .row_mut(Side::P2, CombatRow::Close)
            .units
            .push(opp_geralt);
        let my_cat = state.alloc_instance(catapult);
        state
            .board
            .row_mut(Side::P1, CombatRow::Siege)
            .units
            .push(my_cat);
        let foot_inst = state.alloc_instance(card_id(&catalog, "redanian_foot_soldier"));
        let horn_inst = state.alloc_instance(horn);
        state.player_mut(Side::P1).hand.push(foot_inst);
        state.player_mut(Side::P1).hand.push(horn_inst);

        let puzzle = PuzzleDef {
            id: "test_horn_win".into(),
            title_key: "puzzle.test.title".into(),
            description_key: "puzzle.test.desc".into(),
            hint_key: "puzzle.test.hint".into(),
            difficulty: 1,
            goal: PuzzleGoal::WinMatch,
            player_side: Side::P1,
            initial_state: state,
        };

        let sol = verify_puzzle_solvable(&puzzle, &catalog, 2000);
        assert!(sol.solvable, "puzzle should be verified solvable");
        assert!(!sol.winning_line.is_empty());

        let mut session = PuzzleSession::new(puzzle, &catalog).expect("valid puzzle session");
        for action in sol.winning_line {
            session
                .apply_action(action, &catalog)
                .expect("apply solution step");
        }
        assert_eq!(session.status(&catalog), PuzzleStatus::Solved);
    }

    #[test]
    fn coach_scans_replay_and_reports_progress() {
        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Nilfgaard),
        ];
        let record = ReplayRecord::new(99, decks, ReplayMetadata::default());
        let mut recorder = ReplayRecorder::new(record, &catalog).expect("recorder");

        // Play 6 legal steps (mulligans + opening turns).
        for step_idx in 0..6u32 {
            if matches!(recorder.state().phase, MatchPhase::Finished(_)) {
                break;
            }
            let actor = recorder.state().current_actor();
            let view = recorder.state().bot_view(actor, &catalog);
            let act = if step_idx % 2 == 0 {
                view.legal_actions[0]
            } else {
                *view.legal_actions.last().expect("legal action")
            };
            recorder.apply_action(act, &catalog).expect("record step");
        }

        let finished_record = recorder.into_record();
        let cancel = AtomicBool::new(false);
        let mut progress_calls = 0usize;
        let mut last_progress = (0usize, 0usize);

        let report = scan_decisions_coach_with_progress(
            &finished_record,
            &catalog,
            fast_config(AiDifficulty::Novice, 101),
            &cancel,
            |done, total| {
                progress_calls += 1;
                last_progress = (done, total);
            },
        )
        .expect("coach scan succeeds");

        assert!(!report.moves.is_empty());
        assert_eq!(progress_calls, finished_record.steps.len());
        assert_eq!(
            last_progress,
            (finished_record.steps.len(), finished_record.steps.len())
        );
        assert!(report.p1_accuracy.is_finite() && (0.0..=100.0).contains(&report.p1_accuracy));
        assert!(report.p2_accuracy.is_finite() && (0.0..=100.0).contains(&report.p2_accuracy));
    }

    #[test]
    fn meta_stats_zero_games_no_nan_and_single_arena_game() {
        let empty = MetaStatsAccumulator::new().finalize();
        assert_eq!(empty.games_played, 0);
        assert_eq!(empty.p1_win_rate(), 0.0);
        assert_eq!(empty.p2_win_rate(), 0.0);
        assert_eq!(empty.draw_rate(), 0.0);
        assert_eq!(empty.avg_plies, 0.0);
        assert_eq!(empty.avg_final_ca_p1, 0.0);

        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Monsters),
        ];
        let cfg = SearchConfig {
            difficulty: AiDifficulty::Novice,
            time_budget_ms: 15,
            samples: 2,
            seed: Some(7),
        };
        let summary =
            play_single_game(&catalog, decks, [cfg, cfg], 123, 200).expect("single arena match");
        assert!(summary.plies > 0);
        let mut acc = MetaStatsAccumulator::new();
        acc.record(&summary);
        let report = acc.finalize();
        assert_eq!(report.games_played, 1);
        assert!(report.avg_plies.is_finite());
        assert!(report.p1_win_rate().is_finite());
    }

    // ---------------------------------------------------------------------------------------
    // W6.5-C1 AI behavior regression suite (R1 anti-tanking & per-difficulty pass pacing).
    // ---------------------------------------------------------------------------------------

    const ALL_DIFFICULTIES: [AiDifficulty; 4] = [
        AiDifficulty::Novice,
        AiDifficulty::Adept,
        AiDifficulty::Veteran,
        AiDifficulty::Master,
    ];

    const NR_HAND: [&str; 11] = [
        "redanian_foot_soldier",
        "redanian_foot_soldier",
        "poor_fucking_infantry",
        "poor_fucking_infantry",
        "poor_fucking_infantry",
        "blue_stripes_commando",
        "blue_stripes_commando",
        "catapult",
        "catapult",
        "ballista",
        "siege_tower",
    ];

    const NG_HAND: [&str; 10] = [
        "black_infantry_archer",
        "black_infantry_archer",
        "impera_brigade_guard",
        "impera_brigade_guard",
        "nausicaa_cavalry_rider",
        "nausicaa_cavalry_rider",
        "siege_engineer",
        "heavy_zerrikanian_fire_scorpion",
        "renuald_aep_matsen",
        "cynthia",
    ];

    fn push_hand(state: &mut MatchState, catalog: &CardCatalog, side: Side, slugs: &[&str]) {
        for slug in slugs {
            let inst = state.alloc_instance(card_id(catalog, slug));
            state.player_mut(side).hand.push(inst);
        }
    }

    fn push_deck(state: &mut MatchState, catalog: &CardCatalog, side: Side, slugs: &[&str]) {
        for slug in slugs {
            let inst = state.alloc_instance(card_id(catalog, slug));
            state.player_mut(side).deck.push(inst);
        }
    }

    fn push_board(
        state: &mut MatchState,
        catalog: &CardCatalog,
        side: Side,
        row: CombatRow,
        slugs: &[&str],
    ) {
        for slug in slugs {
            let inst = state.alloc_instance(card_id(catalog, slug));
            state.board.row_mut(side, row).units.push(inst);
        }
    }

    /// Northern Realms (P1) vs Nilfgaard (P2) clean R1 sandbox with filled decks.
    fn nr_vs_ng_sandbox(catalog: &CardCatalog, starter: Side, seed: u32) -> MatchState {
        let nr_leader = card_id(catalog, "foltest_lord_commander_of_the_north");
        let ng_leader = card_id(catalog, "emhyr_his_imperial_majesty");
        let mut state = MatchState::new_sandbox(
            catalog,
            [Faction::NorthernRealms, Faction::Nilfgaard],
            [nr_leader, ng_leader],
            starter,
            seed,
        )
        .expect("sandbox");
        push_deck(
            &mut state,
            catalog,
            Side::P1,
            &[
                "ballista",
                "siege_tower",
                "sabrina_glevissig",
                "sheldon_skaggs",
            ],
        );
        push_deck(
            &mut state,
            catalog,
            Side::P2,
            &["puttkammer", "albrich", "vreemde", "cynthia"],
        );
        state
    }

    fn assert_never_passes(view: &gwt_core::BotView, catalog: &CardCatalog, label: &str) {
        assert!(view.legal_actions.contains(&PlayerAction::Pass));
        for diff in ALL_DIFFICULTIES {
            for seed in [3_u64, 71] {
                let res = choose_action(view, catalog, fast_config(diff, seed)).expect("action");
                assert_ne!(
                    res.best_action,
                    PlayerAction::Pass,
                    "{label}: {diff:?} (seed {seed}) must contest R1 instead of passing"
                );
                assert!(
                    matches!(
                        res.best_action,
                        PlayerAction::PlayCard { .. } | PlayerAction::UseLeader
                    ),
                    "{label}: {diff:?} expected a card play, got {:?}",
                    res.best_action
                );
            }
        }
    }

    #[test]
    fn r1_stennis_spy_opening_never_tanks_any_difficulty() {
        // Reproduces the field report: P1 opens R1 by playing Prince Stennis (Spy) onto P2's
        // board, so P2 "leads" 5-0 with H=10 vs H=11. P2 must answer with cards at every tier.
        let catalog = embedded_catalog();
        let mut state = nr_vs_ng_sandbox(&catalog, Side::P2, 61);
        push_board(
            &mut state,
            &catalog,
            Side::P2,
            CombatRow::Close,
            &["prince_stennis"],
        );
        push_hand(&mut state, &catalog, Side::P1, &NR_HAND);
        push_hand(&mut state, &catalog, Side::P2, &NG_HAND);

        let view = state.bot_view(Side::P2, &catalog);
        assert_eq!(view.totals[Side::P2.index()], 5);
        assert_eq!(view.totals[Side::P1.index()], 0);
        assert_eq!(view.my_hand.len(), 10);
        assert_eq!(view.opp_hand_count, 11);
        assert_never_passes(&view, &catalog, "stennis opening");
    }

    #[test]
    fn r1_empty_board_opening_never_tanks_any_difficulty() {
        let catalog = embedded_catalog();
        let mut state = nr_vs_ng_sandbox(&catalog, Side::P1, 67);
        push_hand(&mut state, &catalog, Side::P1, &NR_HAND[..10]);
        push_hand(&mut state, &catalog, Side::P2, &NG_HAND);

        let view = state.bot_view(Side::P1, &catalog);
        assert_eq!(view.totals, [0, 0]);
        assert_never_passes(&view, &catalog, "0-0 opening");
    }

    #[test]
    fn r1_hopeless_deficit_triggers_strategic_pass() {
        // After 3 vs 4 plays P1 trails 13-50 (-37) with an equal-or-better hand (6 vs 5) and no
        // weather / scorch / horn comeback: Veteran and Master save cards with a strategic pass.
        let catalog = embedded_catalog();
        let mut state = nr_vs_ng_sandbox(&catalog, Side::P1, 73);
        state.player_mut(Side::P1).leader_used = true;
        state.player_mut(Side::P2).leader_used = true;
        push_board(
            &mut state,
            &catalog,
            Side::P1,
            CombatRow::Siege,
            &["ballista", "siege_tower"],
        );
        push_board(
            &mut state,
            &catalog,
            Side::P1,
            CombatRow::Close,
            &["redanian_foot_soldier"],
        );
        push_board(
            &mut state,
            &catalog,
            Side::P2,
            CombatRow::Close,
            &[
                "geralt_of_rivia",
                "cirilla_fiona_elen_riannon",
                "letho_of_gulet",
                "menno_coehoorn",
            ],
        );
        push_hand(
            &mut state,
            &catalog,
            Side::P1,
            &[
                "redanian_foot_soldier",
                "ballista",
                "siege_tower",
                "catapult",
                "sabrina_glevissig",
                "sheldon_skaggs",
            ],
        );
        push_hand(&mut state, &catalog, Side::P2, &NG_HAND[..5]);

        let view = state.bot_view(Side::P1, &catalog);
        let diff = view.totals[Side::P1.index()] as i32 - view.totals[Side::P2.index()] as i32;
        assert!(diff <= -32, "fixture must trail by >= 32 (got {diff})");
        for difficulty in [AiDifficulty::Veteran, AiDifficulty::Master] {
            let res = choose_action(&view, &catalog, fast_config(difficulty, 79)).expect("action");
            assert_eq!(
                res.best_action,
                PlayerAction::Pass,
                "{difficulty:?} should concede a hopeless R1 and keep its cards"
            );
        }
    }

    #[test]
    fn r2_dry_pass_when_ahead_and_no_suicide_when_behind() {
        let catalog = embedded_catalog();

        // (2, 1): P1 won R1, fresh 0-0 R2, vanilla units only (no spy) -> classic Dry Pass.
        let mut dry = nr_vs_ng_sandbox(&catalog, Side::P1, 83);
        dry.round = 2;
        dry.player_mut(Side::P1).gems = 2;
        dry.player_mut(Side::P2).gems = 1;
        dry.player_mut(Side::P1).leader_used = true;
        dry.player_mut(Side::P2).leader_used = true;
        push_hand(
            &mut dry,
            &catalog,
            Side::P1,
            &[
                "ballista",
                "siege_tower",
                "sabrina_glevissig",
                "sheldon_skaggs",
            ],
        );
        push_hand(&mut dry, &catalog, Side::P2, &NG_HAND[..4]);
        let dry_view = dry.bot_view(Side::P1, &catalog);
        for difficulty in [AiDifficulty::Veteran, AiDifficulty::Master] {
            let res =
                choose_action(&dry_view, &catalog, fast_config(difficulty, 89)).expect("action");
            assert_eq!(
                res.best_action,
                PlayerAction::Pass,
                "{difficulty:?} should Dry Pass R2 (2, 1) at 0-0 without a spy"
            );
        }

        // (1, 2): P1 lost R1 -> never pass at 0-0 nor while trailing.
        let mut survive = dry.clone();
        survive.player_mut(Side::P1).gems = 1;
        survive.player_mut(Side::P2).gems = 2;
        let fresh_view = survive.bot_view(Side::P1, &catalog);
        push_board(
            &mut survive,
            &catalog,
            Side::P2,
            CombatRow::Ranged,
            &["black_infantry_archer"],
        );
        let trailing_view = survive.bot_view(Side::P1, &catalog);
        for view in [&fresh_view, &trailing_view] {
            for difficulty in ALL_DIFFICULTIES {
                let res = choose_action(view, &catalog, fast_config(difficulty, 97)).expect("act");
                assert_ne!(
                    res.best_action,
                    PlayerAction::Pass,
                    "{difficulty:?} must never suicidal-pass in R2 (1, 2)"
                );
            }
        }
    }

    #[test]
    fn arena_games_contest_round_one_with_multiple_cards() {
        let catalog = embedded_catalog();
        let fast = |difficulty, seed| SearchConfig {
            difficulty,
            time_budget_ms: 15,
            samples: 2,
            seed: Some(seed),
        };
        let games = [
            (
                [Faction::NorthernRealms, Faction::Nilfgaard],
                [fast(AiDifficulty::Adept, 11), fast(AiDifficulty::Adept, 13)],
                211_u32,
            ),
            (
                [Faction::Monsters, Faction::NorthernRealms],
                [
                    fast(AiDifficulty::Novice, 17),
                    fast(AiDifficulty::Veteran, 19),
                ],
                307_u32,
            ),
        ];

        let mut totals = [0u32; 2];
        for (factions, configs, seed) in games {
            let decks = [
                build_default_faction_deck(&catalog, factions[0]),
                build_default_faction_deck(&catalog, factions[1]),
            ];
            let trace = crate::arena::play_single_game_traced(&catalog, decks, configs, seed, 260)
                .expect("arena game");
            assert!(
                trace.summary.plies < 260,
                "game must finish within the ply cap"
            );
            assert!(
                trace.summary.rounds_played >= 2,
                "a match spans >= 2 rounds"
            );
            totals[0] += trace.round1_cards_played[0];
            totals[1] += trace.round1_cards_played[1];
        }
        let games_played = games.len() as f64;
        for (idx, &total) in totals.iter().enumerate() {
            let avg = f64::from(total) / games_played;
            assert!(
                avg >= 2.0,
                "side {idx} averaged only {avg:.1} R1 card plays (no instant R1 passing allowed)"
            );
        }
    }

    // ---------------------------------------------------------------------------------------
    // W7-C1 unit tests: Coach What-If branching, Bayesian belief inference, & `--arena` CLI.
    // ---------------------------------------------------------------------------------------

    #[test]
    fn coach_what_if_branch_override_and_error_guards() {
        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Nilfgaard),
        ];
        let record = ReplayRecord::new(147, decks, ReplayMetadata::default());
        let mut recorder = ReplayRecorder::new(record, &catalog).expect("recorder");

        // Record 8 legal plies covering mulligans + early game turns.
        for _ in 0..8u32 {
            if matches!(recorder.state().phase, MatchPhase::Finished(_)) {
                break;
            }
            let actor = recorder.state().current_actor();
            let view = recorder.state().bot_view(actor, &catalog);
            let act = view.legal_actions[0];
            recorder.apply_action(act, &catalog).expect("record step");
        }
        let finished = recorder.into_record();
        assert!(finished.steps.len() >= 4);

        // Locate a ply with >= 2 legal actions so we can branch with an alternative action.
        let mut chosen_ply = None;
        let mut alt_action = None;
        for step in &finished.steps {
            let pre_branch =
                build_coach_what_if_state(&finished, step.ply, None, &catalog).expect("pre-state");
            assert_eq!(pre_branch.ply, step.ply);
            assert_eq!(pre_branch.actor, step.actor);
            assert_eq!(pre_branch.applied_action, None);
            assert_eq!(pre_branch.branch_state.ply, step.ply);
            let legal = pre_branch.branch_state.legal_actions(&catalog);
            if let Some(&other) = legal.iter().find(|&&a| a != step.action) {
                chosen_ply = Some(step.ply);
                alt_action = Some(other);
                break;
            }
        }

        let target_ply = chosen_ply.expect("replay must contain a multi-choice decision");
        let override_act = alt_action.expect("alternative legal action");

        // Apply the alternative (e.g., Coach recommended) move and verify playable continuation.
        let mut branch =
            build_coach_what_if_state(&finished, target_ply, Some(override_act), &catalog)
                .expect("override branch must succeed");
        assert_eq!(branch.ply, target_ply);
        assert_eq!(branch.actor, finished.steps[target_ply as usize].actor);
        assert_eq!(branch.applied_action, Some(override_act));
        assert_eq!(branch.branch_state.ply, target_ply + 1);
        branch
            .branch_state
            .validate(&catalog)
            .expect("branched state must be rule-valid");

        // Round-trip serde serialization check for WhatIfBranch.
        let encoded = serde_json::to_string(&branch).expect("serialize WhatIfBranch");
        let decoded: WhatIfBranch =
            serde_json::from_str(&encoded).expect("deserialize WhatIfBranch");
        assert_eq!(decoded, branch);

        // Continue playing 2 more legal actions on the branched timeline.
        for _ in 0..2 {
            if matches!(branch.branch_state.phase, MatchPhase::Finished(_)) {
                break;
            }
            let legal = branch.branch_state.legal_actions(&catalog);
            assert!(!legal.is_empty());
            branch
                .branch_state
                .apply_action(legal[0], &catalog)
                .expect("continue branched timeline");
        }

        // Illegal override action must be rejected as ReplayError::Match(_).
        let illegal = PlayerAction::PlayCard {
            hand_index: 999,
            row: Some(CombatRow::Close),
        };
        let err = build_coach_what_if_state(&finished, target_ply, Some(illegal), &catalog)
            .expect_err("illegal override action must fail");
        assert!(matches!(err, gwt_core::ReplayError::Match(_)));

        // Out-of-bounds ply must be rejected as ReplayError::PlyOutOfRange(_).
        let oob_ply = finished.steps.len() as u32;
        let oob_err = build_coach_what_if_state(&finished, oob_ply, None, &catalog)
            .expect_err("out-of-range ply must fail");
        assert!(matches!(oob_err, gwt_core::ReplayError::PlyOutOfRange(_)));
    }

    #[test]
    fn belief_bayesian_weights_respond_to_tight_bond_muster_and_tactics() {
        let catalog = embedded_catalog();
        let nr_leader = card_id(&catalog, "foltest_lord_commander_of_the_north");
        let mo_leader = card_id(&catalog, "eredin_commander_of_the_red_riders");

        // 1. TightBond + Spy tactical inference (P1 observes P2 = Northern Realms).
        let base_nr = MatchState::new_sandbox(
            &catalog,
            [Faction::Monsters, Faction::NorthernRealms],
            [mo_leader, nr_leader],
            Side::P1,
            201,
        )
        .expect("sandbox");
        let base_nr_view = base_nr.bot_view(Side::P1, &catalog);
        let base_nr_profile =
            crate::belief::OpponentBeliefProfile::from_bot_view(&base_nr_view, &catalog);

        let bsc_def = catalog
            .get(card_id(&catalog, "blue_stripes_commando"))
            .expect("bsc");
        let decoy_def = catalog.get(card_id(&catalog, "decoy")).expect("decoy");
        let medic_def = catalog
            .get(card_id(&catalog, "dun_banner_medic"))
            .expect("medic");

        let mut observed_nr = base_nr.clone();
        // P2 played one Blue Stripes Commando on board + one Spy onto P1's board.
        push_board(
            &mut observed_nr,
            &catalog,
            Side::P2,
            CombatRow::Close,
            &["blue_stripes_commando"],
        );
        push_board(
            &mut observed_nr,
            &catalog,
            Side::P1,
            CombatRow::Close,
            &["prince_stennis", "sigismund_dijkstra"],
        );
        let obs_nr_view = observed_nr.bot_view(Side::P1, &catalog);
        let obs_nr_profile =
            crate::belief::OpponentBeliefProfile::from_bot_view(&obs_nr_view, &catalog);

        assert!(
            crate::belief::card_sampling_weight(bsc_def, &obs_nr_profile)
                > crate::belief::card_sampling_weight(bsc_def, &base_nr_profile),
            "seeing one TightBond card must raise Bayesian weight of remaining copies"
        );
        assert!(
            crate::belief::card_sampling_weight(decoy_def, &obs_nr_profile)
                > crate::belief::card_sampling_weight(decoy_def, &base_nr_profile),
            "seeing opponent spies must raise Bayesian weight of Decoy"
        );
        assert!(
            crate::belief::card_sampling_weight(medic_def, &obs_nr_profile)
                > crate::belief::card_sampling_weight(medic_def, &base_nr_profile),
            "seeing opponent spies must raise Bayesian weight of Medic"
        );

        // 2. Muster + Heavy Close tactical inference (P1 observes P2 = Monsters).
        let base_mo = MatchState::new_sandbox(
            &catalog,
            [Faction::NorthernRealms, Faction::Monsters],
            [nr_leader, mo_leader],
            Side::P1,
            202,
        )
        .expect("sandbox");
        let base_mo_view = base_mo.bot_view(Side::P1, &catalog);
        let base_mo_profile =
            crate::belief::OpponentBeliefProfile::from_bot_view(&base_mo_view, &catalog);

        let weavess_def = catalog
            .get(card_id(&catalog, "crone_weavess"))
            .expect("weavess");
        let horn_def = catalog
            .get(card_id(&catalog, "commanders_horn"))
            .expect("horn");
        let clear_def = catalog
            .get(card_id(&catalog, "clear_weather"))
            .expect("clear");
        let frost_def = catalog
            .get(card_id(&catalog, "biting_frost"))
            .expect("frost");

        let mut observed_mo = base_mo.clone();
        // P2 has Crone: Brewess + heavy Close combat units (Fiend, Werewolf, Griffin).
        push_board(
            &mut observed_mo,
            &catalog,
            Side::P2,
            CombatRow::Close,
            &["crone_brewess", "fiend", "werewolf", "griffin"],
        );
        let obs_mo_view = observed_mo.bot_view(Side::P1, &catalog);
        let obs_mo_profile =
            crate::belief::OpponentBeliefProfile::from_bot_view(&obs_mo_view, &catalog);

        assert!(obs_mo_profile.heavy_close());
        assert!(
            crate::belief::card_sampling_weight(weavess_def, &obs_mo_profile)
                > crate::belief::card_sampling_weight(weavess_def, &base_mo_profile),
            "seeing Crone: Brewess must raise Bayesian weight of Crone: Weavess"
        );
        assert!(
            crate::belief::card_sampling_weight(horn_def, &obs_mo_profile)
                > crate::belief::card_sampling_weight(horn_def, &base_mo_profile),
            "heavy Close stack must raise Bayesian weight of Commander's Horn"
        );
        assert!(
            crate::belief::card_sampling_weight(clear_def, &obs_mo_profile)
                > crate::belief::card_sampling_weight(clear_def, &base_mo_profile),
            "heavy Close stack must raise Bayesian weight of Clear Weather"
        );
        assert!(
            crate::belief::card_sampling_weight(frost_def, &obs_mo_profile)
                < crate::belief::card_sampling_weight(frost_def, &base_mo_profile),
            "heavy Close stack must lower Bayesian weight of self-harming Biting Frost"
        );
    }

    #[test]
    fn belief_sampling_is_strictly_zero_leak() {
        let catalog = embedded_catalog();
        let decks = [
            build_default_faction_deck(&catalog, Faction::NorthernRealms),
            build_default_faction_deck(&catalog, Faction::Monsters),
        ];
        let state = MatchState::new(&catalog, decks, 313).expect("valid match");

        // Mutate every hidden opponent zone + authoritative RNG without touching any public zone.
        let mut mutated = state.clone();
        let alt_card = card_id(&catalog, "fiend");
        for card in &mut mutated.player_mut(Side::P2).hand {
            card.def_id = alt_card;
        }
        mutated.player_mut(Side::P2).deck.reverse();
        for _ in 0..32 {
            let _ = mutated.rng.next_u32();
        }

        let view_a = state.bot_view(Side::P1, &catalog);
        let view_b = mutated.bot_view(Side::P1, &catalog);
        assert_eq!(view_a, view_b);

        let prof_a = crate::belief::OpponentBeliefProfile::from_bot_view(&view_a, &catalog);
        let prof_b = crate::belief::OpponentBeliefProfile::from_bot_view(&view_b, &catalog);
        assert_eq!(prof_a, prof_b);

        let seed_a = crate::belief::public_view_seed(&view_a);
        let seed_b = crate::belief::public_view_seed(&view_b);
        assert_eq!(seed_a, seed_b);

        let det_a = crate::belief::sample_determinization(&view_a, &catalog, seed_a);
        let det_b = crate::belief::sample_determinization(&view_b, &catalog, seed_b);
        assert_eq!(det_a, det_b);
    }

    #[test]
    fn arena_cli_parsing_and_end_to_end_execution() {
        use crate::arena::{
            ArenaCliConfig, EngineCliCommand, execute_arena_cli, parse_engine_cli_args,
        };
        use crate::meta_stats::ArenaReport;

        // Backward-compatible flags.
        assert_eq!(
            parse_engine_cli_args(&[]).expect("empty"),
            EngineCliCommand::GwiStdio
        );
        assert_eq!(
            parse_engine_cli_args(&["-V"]).expect("-V"),
            EngineCliCommand::Version
        );
        assert_eq!(
            parse_engine_cli_args(&["--version"]).expect("--version"),
            EngineCliCommand::Version
        );
        assert_eq!(
            parse_engine_cli_args(&["-h"]).expect("-h"),
            EngineCliCommand::Help
        );
        assert_eq!(
            parse_engine_cli_args(&["--help"]).expect("--help"),
            EngineCliCommand::Help
        );
        assert_eq!(
            parse_engine_cli_args(&["--arena", "--help"]).expect("--arena --help"),
            EngineCliCommand::Help
        );

        // Arena defaults: 4 games, NR vs NG, Adept vs Adept, seed 42, table output.
        assert_eq!(
            parse_engine_cli_args(&["--arena"]).expect("defaults"),
            EngineCliCommand::Arena(ArenaCliConfig::default())
        );

        // Full custom arena arguments (both split and inline `=` forms).
        let parsed = parse_engine_cli_args(&[
            "--arena",
            "--games",
            "2",
            "--p1",
            "SK",
            "--p2=MO",
            "--diff-p1",
            "Novice",
            "--diff-p2=Veteran",
            "--seed",
            "77",
            "--json",
        ])
        .expect("custom arena args");
        assert_eq!(
            parsed,
            EngineCliCommand::Arena(ArenaCliConfig {
                games: 2,
                p1_faction: Faction::Skellige,
                p2_faction: Faction::Monsters,
                p1_difficulty: AiDifficulty::Novice,
                p2_difficulty: AiDifficulty::Veteran,
                seed: 77,
                json: true,
            })
        );

        // Invalid invocations must fail cleanly.
        assert!(parse_engine_cli_args(&["--games", "2"]).is_err());
        assert!(parse_engine_cli_args(&["--arena", "--games", "0"]).is_err());
        assert!(parse_engine_cli_args(&["--arena", "--p1", "NE"]).is_err());
        assert!(parse_engine_cli_args(&["--arena", "--diff-p2", "Grandmaster"]).is_err());
        assert!(parse_engine_cli_args(&["--arena", "--seed"]).is_err());
        assert!(parse_engine_cli_args(&["--arena", "--bogus"]).is_err());
        assert!(parse_engine_cli_args(&["--bogus"]).is_err());

        // End-to-end execution: table mode + JSON mode (deterministic 1-game Novice batch).
        let table_cfg = ArenaCliConfig {
            games: 1,
            p1_faction: Faction::NorthernRealms,
            p2_faction: Faction::Nilfgaard,
            p1_difficulty: AiDifficulty::Novice,
            p2_difficulty: AiDifficulty::Novice,
            seed: 55,
            json: false,
        };
        let table_out = execute_arena_cli(&table_cfg).expect("table arena run");
        assert!(table_out.contains("GWT Self-Play Arena"));
        assert!(table_out.contains("NR"));
        assert!(table_out.contains("NG"));
        assert!(table_out.contains("Win Rate"));
        assert!(table_out.contains("Avg CA"));
        assert!(table_out.contains("Avg Plies"));

        let json_cfg = ArenaCliConfig {
            json: true,
            ..table_cfg
        };
        let json_out_a = execute_arena_cli(&json_cfg).expect("json arena run A");
        let json_out_b = execute_arena_cli(&json_cfg).expect("json arena run B");
        assert_eq!(json_out_a, json_out_b, "arena runs must be deterministic");

        let report: ArenaReport =
            serde_json::from_str(&json_out_a).expect("valid ArenaReport JSON");
        assert_eq!(report.games_played, 1);
        assert_eq!(report.p1_wins + report.p2_wins + report.draws, 1);
        assert!(report.avg_plies.is_finite() && report.avg_plies > 0.0);
        assert!(report.avg_final_ca_p1.is_finite());
    }
}
