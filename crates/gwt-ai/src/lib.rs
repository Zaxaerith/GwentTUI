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
    CoachMoveFeedback, CoachRating, CoachReport, CoachTag, scan_decisions_coach,
    scan_decisions_coach_with_progress,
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
}
