// SPDX-License-Identifier: GPL-3.0-only
//! Integration tests covering DeckValidator, GWI v1 tokens, Replay tamper detection,
//! Continent Career + Miraculous Guide + dual 4-round tournament streak reset,
//! Puzzles, Tutorials, Daily, Workshop, Achievements, and I18n sync.

use std::collections::{BTreeMap, BTreeSet};

use gwt_core::{
    AchievementId, AchievementTracker, ArtStyle, CardAbility, CardCatalog, CardDef, CardDefId,
    CardKind, CareerError, CareerState, CombatRow, CustomPuzzle, DECK_CODE_PREFIX,
    DRAFT_MAX_LOSSES, DRAFT_MAX_WINS, DRAFT_SCHEMA_VERSION, DRAFT_TOTAL_PICKS, DailyChallenge,
    DailyDate, DeckAnalytics, DeckCodeError, DeckList, DeckValidationError, DeckValidator,
    DraftError, DraftMedal, DraftPhase, DraftSession, DraftStats, Expansion, Faction,
    GAUNTLET_SCHEMA_VERSION, GauntletSession, GauntletStats, I18nCatalog, Inventory, LeaderAbility,
    Locale, MapAnchor, MatchPhase, MatchState, MusterRisk, NAMED_DECK_SLOTS, NamedDeckSlot, NpcDef,
    NpcDifficulty, NpcRole, PlayerAction, PuzzleGoal, PuzzleSession, PuzzleStatus, RandomPoolKind,
    RegionDef, ReplayError, ReplayMetadata, ReplayPlayer, ReplayRecord, ReplayRecorder,
    SettlementDef, ShopOffer, Side, TournamentDef, TournamentId, TournamentRoundDef,
    TournamentRoundOutcome, TutorialLessonDef, TutorialSession, TutorialStepDef, UnlockRule,
    WeatherKind, WorldCatalog, analyze_deck, decode_deck_code, encode_deck_code,
};

const L_NR: CardDefId = CardDefId(1);
const L_SK: CardDefId = CardDefId(2);
const U_NR_UNIT: CardDefId = CardDefId(10);
const U_SK_UNIT: CardDefId = CardDefId(11);
const U_NEUTRAL_HERO: CardDefId = CardDefId(12);
const S_MARDROEME: CardDefId = CardDefId(20);
const W_STORM: CardDefId = CardDefId(21);
const S_DECOY: CardDefId = CardDefId(22);
const T_TOKEN: CardDefId = CardDefId(30);

fn mini_catalog() -> CardCatalog {
    CardCatalog::from_cards(vec![
        CardDef {
            id: L_NR,
            slug: "foltest_lord".into(),
            faction: Faction::NorthernRealms,
            kind: CardKind::Leader,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 1,
            deckable: false,
            abilities: vec![CardAbility::Leader(LeaderAbility::FoltestLordCommander)],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: "leaders/foltest_lord.px".into(),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: L_SK,
            slug: "crach".into(),
            faction: Faction::Skellige,
            kind: CardKind::Leader,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 1,
            deckable: false,
            abilities: vec![CardAbility::Leader(LeaderAbility::CrachAnCraite)],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: "leaders/crach.px".into(),
            expansion: Expansion::BloodAndWine,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: U_NR_UNIT,
            slug: "nr_soldier".into(),
            faction: Faction::NorthernRealms,
            kind: CardKind::Unit,
            rows: vec![CombatRow::Close],
            base_strength: 5,
            is_hero: false,
            max_copies: 30,
            deckable: true,
            abilities: vec![],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: "cards/010_nr_soldier.px".into(),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: U_SK_UNIT,
            slug: "sk_warrior".into(),
            faction: Faction::Skellige,
            kind: CardKind::Unit,
            rows: vec![CombatRow::Close],
            base_strength: 6,
            is_hero: false,
            max_copies: 30,
            deckable: true,
            abilities: vec![],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: "cards/011_sk_warrior.px".into(),
            expansion: Expansion::BloodAndWine,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: U_NEUTRAL_HERO,
            slug: "geralt".into(),
            faction: Faction::Neutral,
            kind: CardKind::Unit,
            rows: vec![CombatRow::Close],
            base_strength: 15,
            is_hero: true,
            max_copies: 1,
            deckable: true,
            abilities: vec![],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: "cards/012_geralt.px".into(),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: S_MARDROEME,
            slug: "mardroeme".into(),
            faction: Faction::Skellige,
            kind: CardKind::Special,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 3,
            deckable: true,
            abilities: vec![CardAbility::RowMardroeme],
            art_style: ArtStyle::HeraldicEmblem,
            sprite_key: "cards/020_mardroeme.px".into(),
            expansion: Expansion::BloodAndWine,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: W_STORM,
            slug: "skellige_storm".into(),
            faction: Faction::Neutral,
            kind: CardKind::Weather,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 3,
            deckable: true,
            abilities: vec![CardAbility::Weather(WeatherKind::SkelligeStorm)],
            art_style: ArtStyle::HeraldicEmblem,
            sprite_key: "cards/021_skellige_storm.px".into(),
            expansion: Expansion::BloodAndWine,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: S_DECOY,
            slug: "decoy".into(),
            faction: Faction::Neutral,
            kind: CardKind::Special,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 3,
            deckable: true,
            abilities: vec![CardAbility::Decoy],
            art_style: ArtStyle::HeraldicEmblem,
            sprite_key: "cards/022_decoy.px".into(),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster: false,
        },
        CardDef {
            id: T_TOKEN,
            slug: "bdf".into(),
            faction: Faction::Neutral,
            kind: CardKind::Token,
            rows: vec![CombatRow::Close],
            base_strength: 8,
            is_hero: false,
            max_copies: 0,
            deckable: false,
            abilities: vec![],
            art_style: ArtStyle::PixelMonster,
            sprite_key: "cards/030_bdf.px".into(),
            expansion: Expansion::HeartsOfStone,
            muster_target_group: None,
            one_way_muster: false,
        },
    ])
    .unwrap()
}

fn mini_world() -> WorldCatalog {
    let nr_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: vec![U_NR_UNIT; 22],
    };
    let sk_deck = DeckList {
        faction: Faction::Skellige,
        leader: L_SK,
        cards: vec![U_SK_UNIT; 22],
    };
    let make_npc = |id: &str,
                    region: &str,
                    role: NpcRole,
                    deck: DeckList,
                    drop: Option<CardDefId>,
                    pool: Option<RandomPoolKind>| NpcDef {
        id: id.into(),
        name_key: format!("npc.{id}"),
        region_id: region.into(),
        settlement_id: format!("{region}_hub"),
        role,
        faction: deck.faction,
        difficulty: NpcDifficulty::Adept,
        deck,
        crown_reward: 50,
        guaranteed_drop: drop,
        random_pool: pool,
        quest_line: None,
    };

    WorldCatalog {
        schema_version: 1,
        regions: vec![
            RegionDef {
                id: "white_orchard".into(),
                name_key: "region.white_orchard".into(),
                unlock: UnlockRule::Initial,
                anchor: MapAnchor { x: 20, y: 20 },
                settlements: vec![SettlementDef {
                    id: "white_orchard_hub".into(),
                    region_id: "white_orchard".into(),
                    name_key: "settlement.wo".into(),
                    anchor: None,
                }],
                npcs: vec![
                    make_npc(
                        "scholar",
                        "white_orchard",
                        NpcRole::TutorialMentor,
                        nr_deck.clone(),
                        Some(U_NEUTRAL_HERO),
                        None,
                    ),
                    make_npc(
                        "merchant_wo",
                        "white_orchard",
                        NpcRole::Merchant,
                        nr_deck.clone(),
                        None,
                        Some(RandomPoolKind::BaseRandom),
                    ),
                ],
            },
            RegionDef {
                id: "novigrad".into(),
                name_key: "region.novigrad".into(),
                unlock: UnlockRule::DefeatNpc {
                    npc_id: "scholar".into(),
                },
                anchor: MapAnchor { x: 50, y: 30 },
                settlements: vec![],
                npcs: vec![
                    make_npc(
                        "pass_r1",
                        "novigrad",
                        NpcRole::TournamentContender,
                        nr_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "pass_r2",
                        "novigrad",
                        NpcRole::TournamentContender,
                        nr_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "pass_r3",
                        "novigrad",
                        NpcRole::TournamentContender,
                        nr_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "pass_r4",
                        "novigrad",
                        NpcRole::TournamentContender,
                        nr_deck.clone(),
                        None,
                        None,
                    ),
                ],
            },
            RegionDef {
                id: "toussaint".into(),
                name_key: "region.toussaint".into(),
                unlock: UnlockRule::CompleteTournament {
                    tournament_id: TournamentId::PassifloraHighStakes,
                },
                anchor: MapAnchor { x: 80, y: 70 },
                settlements: vec![],
                npcs: vec![
                    make_npc(
                        "beau_r1",
                        "toussaint",
                        NpcRole::TournamentContender,
                        sk_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "beau_r2",
                        "toussaint",
                        NpcRole::TournamentContender,
                        sk_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "beau_r3",
                        "toussaint",
                        NpcRole::TournamentContender,
                        sk_deck.clone(),
                        None,
                        None,
                    ),
                    make_npc(
                        "beau_r4",
                        "toussaint",
                        NpcRole::TournamentContender,
                        sk_deck.clone(),
                        None,
                        None,
                    ),
                ],
            },
        ],
        shops: vec![ShopOffer {
            id: "shop_wo_decoy".into(),
            region_id: "white_orchard".into(),
            settlement_id: "white_orchard_hub".into(),
            merchant_id: "elsa".into(),
            card_def_id: S_DECOY,
            price: 30,
            stock: 2,
        }],
        tournaments: vec![
            TournamentDef {
                id: TournamentId::PassifloraHighStakes,
                name_key: "tourney.passiflora".into(),
                region_id: "novigrad".into(),
                entry_fee: 100,
                forced_faction: None,
                rounds: vec![
                    TournamentRoundDef {
                        round_index: 0,
                        npc_id: "pass_r1".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 1,
                        npc_id: "pass_r2".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 2,
                        npc_id: "pass_r3".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 3,
                        npc_id: "pass_r4".into(),
                        reward_card: None,
                    },
                ],
                prize_crowns: 500,
                trophy_key: Some("trophy.passiflora".into()),
            },
            TournamentDef {
                id: TournamentId::BeauclairTournament,
                name_key: "tourney.beauclair".into(),
                region_id: "toussaint".into(),
                entry_fee: 100,
                forced_faction: Some(Faction::Skellige),
                rounds: vec![
                    TournamentRoundDef {
                        round_index: 0,
                        npc_id: "beau_r1".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 1,
                        npc_id: "beau_r2".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 2,
                        npc_id: "beau_r3".into(),
                        reward_card: None,
                    },
                    TournamentRoundDef {
                        round_index: 3,
                        npc_id: "beau_r4".into(),
                        reward_card: None,
                    },
                ],
                prize_crowns: 600,
                trophy_key: Some("trophy.beauclair".into()),
            },
        ],
        base_random_pool: vec![W_STORM],
        skellige_random_pool: vec![S_MARDROEME],
    }
}

#[test]
fn deck_validator_enforces_witcher3_constraints() {
    let cat = mini_catalog();

    // Valid NR deck with neutral Skellige Storm
    let mut nr_cards = vec![U_NR_UNIT; 22];
    nr_cards.push(W_STORM);
    let valid_nr = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: nr_cards,
    };
    let sum = DeckValidator::validate(&valid_nr, &cat, None).expect("valid NR deck");
    assert_eq!(sum.unit_cards, 22);
    assert_eq!(sum.special_cards, 1);

    // Mardroeme rejected in NR deck, allowed in Skellige deck
    let mut bad_mard = valid_nr.clone();
    bad_mard.cards.push(S_MARDROEME);
    let errs = DeckValidator::validate(&bad_mard, &cat, None).unwrap_err();
    assert!(errs.iter().any(|e| matches!(e, DeckValidationError::CardFactionMismatch { card, .. } if *card == S_MARDROEME)));

    let mut sk_cards = vec![U_SK_UNIT; 22];
    sk_cards.push(S_MARDROEME);
    let valid_sk = DeckList {
        faction: Faction::Skellige,
        leader: L_SK,
        cards: sk_cards,
    };
    assert!(DeckValidator::validate(&valid_sk, &cat, None).is_ok());

    // Token & <22 units rejected
    let bad_small = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: vec![U_NR_UNIT, T_TOKEN],
    };
    let errs2 = DeckValidator::validate(&bad_small, &cat, None).unwrap_err();
    assert!(
        errs2
            .iter()
            .any(|e| matches!(e, DeckValidationError::TooFewUnits { .. }))
    );
    assert!(
        errs2
            .iter()
            .any(|e| matches!(e, DeckValidationError::CardNotDeckable(id) if *id == T_TOKEN))
    );
}

#[test]
fn action_tokens_round_trip_for_gwi_v1() {
    let samples = [
        PlayerAction::PlayCard {
            hand_index: 3,
            row: None,
        },
        PlayerAction::PlayCard {
            hand_index: 2,
            row: Some(CombatRow::Close),
        },
        PlayerAction::PlayCard {
            hand_index: 1,
            row: Some(CombatRow::Ranged),
        },
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Siege),
        },
        PlayerAction::UseLeader,
        PlayerAction::Pass,
        PlayerAction::MulliganCard { hand_index: 5 },
        PlayerAction::FinishMulligan,
        PlayerAction::PickRow {
            row: CombatRow::Ranged,
        },
        PlayerAction::PickBoardTarget {
            owner: Side::P1,
            row: CombatRow::Close,
            slot: 2,
        },
        PlayerAction::PickBoardTarget {
            owner: Side::P2,
            row: CombatRow::Siege,
            slot: 0,
        },
        PlayerAction::PickGraveyard { index: 4 },
        PlayerAction::PickDeck {
            def_id: CardDefId(42),
        },
        PlayerAction::PickDiscard { hand_index: 1 },
        PlayerAction::ChooseFirstTurn { starter: Side::P1 },
        PlayerAction::ChooseFirstTurn { starter: Side::P2 },
        PlayerAction::Acknowledge,
    ];
    for action in samples {
        for actor in Side::ALL {
            let tok = action.to_token(actor);
            let parsed = PlayerAction::from_token(&tok, actor)
                .unwrap_or_else(|e| panic!("token '{tok}' failed: {e}"));
            assert_eq!(parsed, action);
        }
    }
}

#[test]
fn replay_recorder_and_tamper_detection() {
    let cat = mini_catalog();
    let d1 = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: vec![U_NR_UNIT; 22],
    };
    let d2 = DeckList {
        faction: Faction::Skellige,
        leader: L_SK,
        cards: vec![U_SK_UNIT; 22],
    };
    let record = ReplayRecord::new(42, [d1, d2], ReplayMetadata::default());
    let mut rec = ReplayRecorder::new(record, &cat).unwrap();

    // Finish both mulligans, play one card, pass
    rec.apply_action(PlayerAction::FinishMulligan, &cat)
        .unwrap();
    rec.apply_action(PlayerAction::FinishMulligan, &cat)
        .unwrap();
    let first_action = rec.state().legal_actions(&cat)[0];
    rec.apply_action(first_action, &cat).unwrap();

    let saved = rec.into_record();
    assert!(saved.verify(&cat).is_ok());

    // Tamper checksum and verify rejection
    let mut tampered = saved.clone();
    tampered.steps[1].state_checksum ^= 0xDEAD_BEEF;
    let err = ReplayPlayer::new(tampered, &cat)
        .unwrap()
        .seek(2, &cat)
        .unwrap_err();
    assert!(matches!(err, ReplayError::ChecksumMismatch { .. }));
}

#[test]
fn career_miraculous_guide_and_dual_4_round_tournament_reset() {
    let cat = mini_catalog();
    let world = mini_world();

    let nr_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: vec![U_NR_UNIT; 22],
    };
    let sk_deck = DeckList {
        faction: Faction::Skellige,
        leader: L_SK,
        cards: vec![U_SK_UNIT; 22],
    };
    let mut inv = Inventory::default();
    inv.add_card(L_NR, 1, &cat);
    inv.add_card(L_SK, 1, &cat);
    inv.add_card(U_NR_UNIT, 22, &cat);
    inv.add_card(U_SK_UNIT, 22, &cat);

    let mut career = CareerState::new(nr_deck.clone(), inv, 500, 77);

    // Initial Miraculous Guide counts guaranteed drop (scholar -> Geralt) + 2 shop decoys in White Orchard
    let guide_before = career.miraculous_guide(&cat, &world);
    assert_eq!(guide_before.missing_by_region["white_orchard"], 3);
    assert_eq!(guide_before.missing_shop_cards, 2);
    assert_eq!(guide_before.missing_base_random_pool, 1);
    assert!(career.is_region_unlocked("white_orchard", &world));
    assert!(!career.is_region_unlocked("novigrad", &world));

    // Beat scholar -> gets Geralt, unlocks Novigrad
    let rew = career
        .record_npc_match("scholar", true, &world, &cat)
        .unwrap();
    assert_eq!(rew.awarded_cards, vec![U_NEUTRAL_HERO]);
    assert!(career.is_region_unlocked("novigrad", &world));

    // Buy 1 shop Decoy
    career
        .buy_shop_offer("shop_wo_decoy", &world, &cat)
        .unwrap();
    let guide_after = career.miraculous_guide(&cat, &world);
    assert_eq!(guide_after.missing_by_region["white_orchard"], 1);
    assert_eq!(guide_after.missing_shop_cards, 1);

    // Passiflora 4-round elimination: win 2 rounds, LOSE round 3 -> streak IMMEDIATELY resets to 0!
    career
        .start_tournament(TournamentId::PassifloraHighStakes, &nr_deck, &world, &cat)
        .unwrap();
    assert_eq!(
        career
            .record_tournament_match(TournamentId::PassifloraHighStakes, true, &world, &cat)
            .unwrap()
            .0,
        TournamentRoundOutcome::Advanced { next_round: 1 }
    );
    assert_eq!(
        career
            .record_tournament_match(TournamentId::PassifloraHighStakes, true, &world, &cat)
            .unwrap()
            .0,
        TournamentRoundOutcome::Advanced { next_round: 2 }
    );
    assert_eq!(
        career
            .record_tournament_match(TournamentId::PassifloraHighStakes, false, &world, &cat)
            .unwrap()
            .0,
        TournamentRoundOutcome::EliminatedAndReset
    );
    let pass_prog = career.tournaments[&TournamentId::PassifloraHighStakes];
    assert_eq!(
        pass_prog.current_round, 0,
        "loss must immediately reset win streak to 0"
    );
    assert!(!pass_prog.active);
    assert!(!pass_prog.completed);

    // Re-enter Passiflora and win all 4 consecutive rounds -> Champion!
    career
        .start_tournament(TournamentId::PassifloraHighStakes, &nr_deck, &world, &cat)
        .unwrap();
    for expected_round in 1..=3 {
        let (out, _) = career
            .record_tournament_match(TournamentId::PassifloraHighStakes, true, &world, &cat)
            .unwrap();
        assert_eq!(
            out,
            TournamentRoundOutcome::Advanced {
                next_round: expected_round
            }
        );
    }
    let (final_out, _) = career
        .record_tournament_match(TournamentId::PassifloraHighStakes, true, &world, &cat)
        .unwrap();
    assert_eq!(final_out, TournamentRoundOutcome::Champion);
    assert!(career.is_region_unlocked("toussaint", &world));

    // Beauclair Tournament strictly rejects non-Skellige deck!
    let err = career
        .start_tournament(TournamentId::BeauclairTournament, &nr_deck, &world, &cat)
        .unwrap_err();
    assert!(matches!(
        err,
        CareerError::WrongTournamentFaction {
            required: Faction::Skellige,
            actual: Faction::NorthernRealms,
            ..
        }
    ));

    // Beauclair accepts Skellige deck, and losing in Round 4 resets streak to 0!
    career
        .start_tournament(TournamentId::BeauclairTournament, &sk_deck, &world, &cat)
        .unwrap();
    for _ in 0..3 {
        career
            .record_tournament_match(TournamentId::BeauclairTournament, true, &world, &cat)
            .unwrap();
    }
    let (lost_final, _) = career
        .record_tournament_match(TournamentId::BeauclairTournament, false, &world, &cat)
        .unwrap();
    assert_eq!(lost_final, TournamentRoundOutcome::EliminatedAndReset);
    assert_eq!(
        career.tournaments[&TournamentId::BeauclairTournament].current_round,
        0
    );
}

#[test]
fn puzzles_tutorial_daily_workshop_achievements_i18n() {
    let cat = mini_catalog();
    let world = mini_world();

    // 1. PuzzleSession + undo/reset + Workshop export/import
    let mut st = MatchState::new_sandbox(
        &cat,
        [Faction::NorthernRealms, Faction::Skellige],
        [L_NR, L_SK],
        Side::P1,
        1,
    )
    .unwrap();
    let g = st.alloc_instance(U_NEUTRAL_HERO);
    let p2f = st.alloc_instance(U_SK_UNIT);
    st.player_mut(Side::P1).hand.push(g);
    st.player_mut(Side::P2).hand.push(p2f);

    let custom = CustomPuzzle {
        schema_version: 1,
        id: "custom_1".into(),
        title: "Reach 15".into(),
        author: "Tester".into(),
        description: "Play Geralt".into(),
        goal: PuzzleGoal::ReachScoreAtLeast { target: 15 },
        player_side: Side::P1,
        initial_state: st.clone(),
        verified_solution: None,
    };
    let code = custom.export_code().unwrap();
    let imported = CustomPuzzle::import_code(&code, &cat).unwrap();
    let mut ps = PuzzleSession::new(imported.into_puzzle_def(), &cat).unwrap();
    assert_eq!(ps.status(&cat), PuzzleStatus::InProgress);
    ps.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &cat,
    )
    .unwrap();
    assert_eq!(ps.status(&cat), PuzzleStatus::Solved);
    assert!(ps.undo());
    assert_eq!(ps.status(&cat), PuzzleStatus::InProgress);

    // 2. TutorialSession
    let lesson = TutorialLessonDef {
        id: "tut_1".into(),
        chapter: 1,
        title_key: "t1".into(),
        summary_key: "s1".into(),
        initial_state: st,
        steps: vec![TutorialStepDef {
            prompt_key: "p1".into(),
            hint_key: "h1".into(),
            expected_actions: vec![PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            }],
            scripted_followups: vec![PlayerAction::Pass],
        }],
    };
    let mut ts = TutorialSession::new(lesson, &cat).unwrap();
    assert!(ts.apply_action(PlayerAction::Pass, &cat).is_err());
    ts.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &cat,
    )
    .unwrap();
    assert!(ts.is_completed());

    // 3. DailyChallenge deterministic generation
    let date: DailyDate = "2026-12-20".parse().unwrap();
    let d1 = DailyChallenge::generate(date, None, &world).unwrap();
    let d2 = DailyChallenge::generate(date, None, &world).unwrap();
    assert_eq!(d1, d2);
    let sess = d1.start(&cat).unwrap();
    assert_eq!(sess.state().phase, MatchPhase::Setup);

    // 4. Achievements
    let mut ach = AchievementTracker::default();
    assert!(
        ach.record_daily_won()
            .contains(&AchievementId::DailyChallenger)
    );

    // 5. I18nCatalog 4-locale sync validation
    let mut locales = BTreeMap::new();
    for loc in Locale::ALL {
        let mut table = BTreeMap::new();
        table.insert("ui.play".into(), format!("Play ({loc})"));
        locales.insert(loc.code().to_string(), table);
    }
    let i18n = I18nCatalog {
        schema_version: 1,
        locales,
    };
    assert!(i18n.validate_sync().is_ok());
    assert_eq!(
        i18n.get_locale(Locale::ZhCn, "ui.play"),
        Some("Play (zh-CN)")
    );
}

fn rich_five_faction_catalog() -> CardCatalog {
    let mut cards = Vec::new();
    let mut next_id = 0u16;

    let mut push_leader = |faction: Faction, slug: &str, ability: LeaderAbility| {
        let id = CardDefId(next_id);
        next_id += 1;
        cards.push(CardDef {
            id,
            slug: slug.into(),
            faction,
            kind: CardKind::Leader,
            rows: vec![],
            base_strength: 0,
            is_hero: false,
            max_copies: 1,
            deckable: false,
            abilities: vec![CardAbility::Leader(ability)],
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: format!("leaders/{slug}.px"),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster: false,
        });
    };

    // 5 leaders each for NR/NG/ST/MO, 2 leaders for Skellige (matching canonical 22 leaders).
    for (i, ab) in [
        LeaderAbility::FoltestKingOfTemeria,
        LeaderAbility::FoltestLordCommander,
        LeaderAbility::FoltestTheSiegemaster,
        LeaderAbility::FoltestTheSteelForged,
        LeaderAbility::FoltestSonOfMedell,
    ]
    .into_iter()
    .enumerate()
    {
        push_leader(Faction::NorthernRealms, &format!("nr_leader_{i}"), ab);
    }
    for (i, ab) in [
        LeaderAbility::EmhyrHisImperialMajesty,
        LeaderAbility::EmhyrEmperorOfNilfgaard,
        LeaderAbility::EmhyrTheWhiteFlame,
        LeaderAbility::EmhyrTheRelentless,
        LeaderAbility::EmhyrInvaderOfTheNorth,
    ]
    .into_iter()
    .enumerate()
    {
        push_leader(Faction::Nilfgaard, &format!("ng_leader_{i}"), ab);
    }
    for (i, ab) in [
        LeaderAbility::FrancescaPurebloodElf,
        LeaderAbility::FrancescaTheBeautiful,
        LeaderAbility::FrancescaDaisyOfTheValley,
        LeaderAbility::FrancescaQueenOfDolBlathanna,
        LeaderAbility::FrancescaHopeOfTheAenSeidhe,
    ]
    .into_iter()
    .enumerate()
    {
        push_leader(Faction::ScoiaTael, &format!("st_leader_{i}"), ab);
    }
    for (i, ab) in [
        LeaderAbility::EredinCommanderOfTheRedRiders,
        LeaderAbility::EredinBringerOfDeath,
        LeaderAbility::EredinDestroyerOfWorlds,
        LeaderAbility::EredinKingOfTheWildHunt,
        LeaderAbility::EredinTheTreacherous,
    ]
    .into_iter()
    .enumerate()
    {
        push_leader(Faction::Monsters, &format!("mo_leader_{i}"), ab);
    }
    for (i, ab) in [LeaderAbility::CrachAnCraite, LeaderAbility::KingBran]
        .into_iter()
        .enumerate()
    {
        push_leader(Faction::Skellige, &format!("sk_leader_{i}"), ab);
    }

    // 18 distinct collectible units per playable faction (with 1..=3 max copies -> >= 32 unit copies each).
    for faction in Faction::PLAYABLE {
        for idx in 0u16..18 {
            let id = CardDefId(next_id);
            next_id += 1;
            let (rows, abilities) = match idx % 4 {
                0 => (vec![CombatRow::Close], vec![]),
                1 => (vec![CombatRow::Ranged], vec![]),
                2 => (vec![CombatRow::Siege], vec![]),
                _ => (
                    vec![CombatRow::Close, CombatRow::Ranged],
                    vec![CardAbility::Agile],
                ),
            };
            let max_copies = if idx < 2 {
                1
            } else if idx < 8 {
                2
            } else {
                3
            };
            cards.push(CardDef {
                id,
                slug: format!("{}_unit_{idx}", faction.code().to_ascii_lowercase()),
                faction,
                kind: CardKind::Unit,
                rows,
                base_strength: u8::try_from(2 + (idx % 9)).unwrap_or(5),
                is_hero: idx == 0,
                max_copies,
                deckable: true,
                abilities,
                art_style: ArtStyle::FfrkCharacter,
                sprite_key: format!("cards/{next_id}.px"),
                expansion: Expansion::Base,
                muster_target_group: None,
                one_way_muster: false,
            });
        }
    }

    // Neutral utility, ability, muster, and special/weather cards.
    let mut push_custom = |slug: &str,
                           faction: Faction,
                           kind: CardKind,
                           rows: Vec<CombatRow>,
                           base_strength: u8,
                           is_hero: bool,
                           max_copies: u8,
                           abilities: Vec<CardAbility>,
                           one_way_muster: bool| {
        let id = CardDefId(next_id);
        next_id += 1;
        cards.push(CardDef {
            id,
            slug: slug.into(),
            faction,
            kind,
            rows,
            base_strength,
            is_hero,
            max_copies,
            deckable: kind != CardKind::Token,
            abilities,
            art_style: ArtStyle::FfrkCharacter,
            sprite_key: format!("cards/{slug}.px"),
            expansion: Expansion::Base,
            muster_target_group: None,
            one_way_muster,
        });
    };

    push_custom(
        "geralt_of_rivia",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Close],
        15,
        true,
        1,
        vec![CardAbility::Muster("roach".into())],
        true,
    );
    push_custom(
        "cirilla_fiona_elen_riannon",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Close],
        15,
        true,
        1,
        vec![CardAbility::Muster("roach".into())],
        true,
    );
    push_custom(
        "dandelion",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Close],
        2,
        false,
        1,
        vec![CardAbility::UnitHorn],
        false,
    );
    push_custom(
        "villentretenmerth",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Close],
        7,
        false,
        1,
        vec![CardAbility::ScorchRow(CombatRow::Close)],
        false,
    );
    push_custom(
        "mysterious_elf",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Close],
        0,
        true,
        1,
        vec![CardAbility::Spy],
        false,
    );
    push_custom(
        "yennefer_of_vengerberg",
        Faction::Neutral,
        CardKind::Unit,
        vec![CombatRow::Ranged],
        7,
        true,
        1,
        vec![CardAbility::Medic],
        false,
    );
    push_custom(
        "blue_stripes_commando",
        Faction::NorthernRealms,
        CardKind::Unit,
        vec![CombatRow::Close],
        4,
        false,
        3,
        vec![CardAbility::TightBond("blue_stripes".into())],
        false,
    );
    push_custom(
        "nekker",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Close],
        2,
        false,
        3,
        vec![CardAbility::Muster("nekker".into())],
        false,
    );
    push_custom(
        "crone_brewess",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Close],
        6,
        false,
        1,
        vec![CardAbility::Muster("crone".into())],
        false,
    );
    push_custom(
        "crone_weavess",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Close],
        6,
        false,
        1,
        vec![CardAbility::Muster("crone".into())],
        false,
    );
    push_custom(
        "vampire_bruxa",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Close],
        4,
        false,
        1,
        vec![CardAbility::Muster("vampire".into())],
        false,
    );
    push_custom(
        "arachas_behemoth",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Siege],
        6,
        false,
        1,
        vec![CardAbility::Muster("arachas".into())],
        true,
    );
    push_custom(
        "arachas",
        Faction::Monsters,
        CardKind::Unit,
        vec![CombatRow::Close],
        4,
        false,
        3,
        vec![CardAbility::Muster("arachas".into())],
        false,
    );
    push_custom(
        "decoy_card",
        Faction::Neutral,
        CardKind::Special,
        vec![],
        0,
        false,
        3,
        vec![CardAbility::Decoy],
        false,
    );
    push_custom(
        "commanders_horn",
        Faction::Neutral,
        CardKind::Special,
        vec![],
        0,
        false,
        3,
        vec![CardAbility::RowHorn],
        false,
    );
    push_custom(
        "scorch_card",
        Faction::Neutral,
        CardKind::Special,
        vec![],
        0,
        false,
        3,
        vec![CardAbility::ScorchGlobal],
        false,
    );
    push_custom(
        "biting_frost",
        Faction::Neutral,
        CardKind::Weather,
        vec![],
        0,
        false,
        3,
        vec![CardAbility::Weather(WeatherKind::Frost)],
        false,
    );
    push_custom(
        "clear_weather",
        Faction::Neutral,
        CardKind::Weather,
        vec![],
        0,
        false,
        3,
        vec![CardAbility::Weather(WeatherKind::Clear)],
        false,
    );

    CardCatalog::from_cards(cards).expect("rich 5-faction catalog must build")
}

fn tiered_world(cat: &CardCatalog) -> WorldCatalog {
    let nr_leader = cat.leaders_for_faction(Faction::NorthernRealms)[0].id;
    let nr_units: Vec<CardDefId> = cat
        .cards()
        .iter()
        .filter(|c| c.faction == Faction::NorthernRealms && c.kind == CardKind::Unit)
        .flat_map(|c| std::iter::repeat_n(c.id, usize::from(c.max_copies)))
        .take(22)
        .collect();
    let deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: nr_leader,
        cards: nr_units,
    };

    let tiers = [
        (NpcDifficulty::Novice, "novice", 4),
        (NpcDifficulty::Adept, "adept", 4),
        (NpcDifficulty::Veteran, "veteran", 4),
        (NpcDifficulty::Master, "master", 4),
    ];
    let mut npcs = Vec::new();
    for (diff, prefix, count) in tiers {
        for idx in 0..count {
            npcs.push(NpcDef {
                id: format!("{prefix}_{idx}"),
                name_key: format!("npc.{prefix}_{idx}"),
                region_id: "continent".into(),
                settlement_id: "hub".into(),
                role: NpcRole::Merchant,
                faction: Faction::NorthernRealms,
                difficulty: diff,
                deck: deck.clone(),
                crown_reward: 50,
                guaranteed_drop: None,
                random_pool: None,
                quest_line: None,
            });
        }
    }

    WorldCatalog {
        schema_version: 1,
        regions: vec![RegionDef {
            id: "continent".into(),
            name_key: "region.continent".into(),
            unlock: UnlockRule::Initial,
            anchor: MapAnchor { x: 10, y: 10 },
            settlements: vec![],
            npcs,
        }],
        shops: vec![],
        tournaments: vec![],
        base_random_pool: vec![],
        skellige_random_pool: vec![],
    }
}

#[test]
fn deck_code_round_trip_and_rejection() {
    let cat = mini_catalog();
    assert_eq!(DECK_CODE_PREFIX, "gwd1:");
    assert_eq!(NAMED_DECK_SLOTS, 8);

    // Unsorted valid deck encodes canonically in ascending card_id order and round-trips cleanly.
    let mut cards = vec![S_DECOY, W_STORM, U_NEUTRAL_HERO];
    cards.extend(std::iter::repeat_n(U_NR_UNIT, 21));
    let deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards,
    };
    let code = encode_deck_code(&deck, &cat).expect("valid deck encodes");
    assert_eq!(code, "gwd1:NR|1|10x21,12x1,21x1,22x1");

    let decoded = decode_deck_code(&format!("  {code}\n"), &cat).expect("valid code decodes");
    assert_eq!(decoded.faction, deck.faction);
    assert_eq!(decoded.leader, deck.leader);
    assert_eq!(encode_deck_code(&decoded, &cat).unwrap(), code);

    // NamedDeckSlot serde round-trip
    let slot = NamedDeckSlot {
        name: "Temeria Siege".into(),
        deck: decoded,
    };
    let json = serde_json::to_string(&slot).unwrap();
    let parsed_slot: NamedDeckSlot = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed_slot, slot);

    // Error interceptions
    assert!(matches!(
        decode_deck_code("gwz1:NR|1|10x22", &cat),
        Err(DeckCodeError::InvalidPrefix)
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1", &cat),
        Err(DeckCodeError::InvalidFormat(_))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|10x22|extra", &cat),
        Err(DeckCodeError::InvalidFormat(_))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NE|1|10x22", &cat),
        Err(DeckCodeError::UnknownFaction(ref code)) if code == "NE"
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|999x1,10x22", &cat),
        Err(DeckCodeError::UnknownCard(999))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|10x0,12x1", &cat),
        Err(DeckCodeError::InvalidCount(10, 0))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|10x11,10x11", &cat),
        Err(DeckCodeError::InvalidFormat(_))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|10x5", &cat),
        Err(DeckCodeError::Validation(_))
    ));
    assert!(matches!(
        decode_deck_code("gwd1:NR|1|10x22,20x1", &cat),
        Err(DeckCodeError::Validation(_))
    ));

    // Encoding an invalid deck is also rejected via DeckValidator.
    let invalid = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_NR,
        cards: vec![U_NR_UNIT; 5],
    };
    assert!(matches!(
        encode_deck_code(&invalid, &cat),
        Err(DeckCodeError::Validation(_))
    ));
}

#[test]
fn deck_analytics_curve_abilities_and_muster_risks() {
    let cat = rich_five_faction_catalog();
    let mo_leader = cat.leaders_for_faction(Faction::Monsters)[0].id;

    // Empty deck returns 0 average without divide-by-zero.
    let empty_deck = DeckList {
        faction: Faction::Monsters,
        leader: mo_leader,
        cards: vec![],
    };
    let empty_stats = analyze_deck(&empty_deck, &cat);
    assert_eq!(empty_stats.total_cards, 0);
    assert_eq!(empty_stats.avg_unit_strength_x10, 0);
    assert!(empty_stats.muster_risks.is_empty());

    let id = |slug: &str| cat.get_by_slug(slug).unwrap().id;
    let deck = DeckList {
        faction: Faction::Monsters,
        leader: mo_leader,
        cards: vec![
            // Units: Close / Ranged / Siege / Agile + abilities + heroes
            id("mo_unit_0"),                  // Close, Hero, str 2
            id("mo_unit_1"),                  // Ranged, str 3
            id("mo_unit_2"),                  // Siege, str 4
            id("mo_unit_3"),                  // Agile [Close, Ranged], str 5
            id("geralt_of_rivia"),            // Close, Hero, str 15, one-way Muster(roach)
            id("cirilla_fiona_elen_riannon"), // Close, Hero, str 15, one-way Muster(roach)
            id("dandelion"),                  // Close, str 2, UnitHorn
            id("villentretenmerth"),          // Close, str 7, ScorchRow
            id("mysterious_elf"),             // Close, Hero, str 0, Spy
            id("yennefer_of_vengerberg"),     // Ranged, Hero, str 7, Medic
            // Bidirectional Muster groups: 3x Nekker (risk), 2x Crone (risk), 1x Vampire (no risk)
            id("nekker"),
            id("nekker"),
            id("nekker"),
            id("crone_brewess"),
            id("crone_weavess"),
            id("vampire_bruxa"),
            // One-way Arachas Behemoth + only 1x Arachas -> NOT a mutual muster brick
            id("arachas_behemoth"),
            id("arachas"),
            // Specials & Weathers
            id("decoy_card"),
            id("commanders_horn"),
            id("scorch_card"),
            id("biting_frost"),
            id("clear_weather"),
        ],
    };

    let a: DeckAnalytics = analyze_deck(&deck, &cat);
    assert_eq!(a.total_cards, 23);
    assert_eq!(a.unit_count, 18);
    assert_eq!(a.special_count, 5);
    assert_eq!(a.hero_count, 5);
    assert_eq!(
        a.close_units + a.ranged_units + a.siege_units + a.agile_units,
        a.unit_count
    );
    assert_eq!(a.agile_units, 1);
    assert_eq!(a.ranged_units, 2);
    assert_eq!(a.siege_units, 2);
    assert_eq!(a.close_units, 13);
    assert_eq!(
        a.close_strength + a.ranged_strength + a.siege_strength,
        a.total_base_strength
    );
    assert_eq!(a.total_base_strength, 92);
    assert_eq!(a.avg_unit_strength_x10, (92 * 10) / 18);
    assert_eq!(a.spy_count, 1);
    assert_eq!(a.medic_count, 1);
    assert_eq!(a.decoy_count, 1);
    assert_eq!(a.horn_count, 2); // Dandelion + Commander's Horn
    assert_eq!(a.scorch_count, 2); // Villentretenmerth + Scorch
    assert_eq!(a.weather_count, 2); // Biting Frost + Clear Weather
    assert_eq!(a.tight_bond_count, 0);

    // Muster risks sorted ascending by group: "crone" then "nekker".
    assert_eq!(
        a.muster_risks,
        vec![
            MusterRisk {
                group: "crone".into(),
                copies_in_deck: 2,
                card_ids: vec![id("crone_brewess"), id("crone_weavess")],
            },
            MusterRisk {
                group: "nekker".into(),
                copies_in_deck: 3,
                card_ids: vec![id("nekker")],
            },
        ]
    );

    // Also verify TightBond counting on a Northern Realms deck.
    let nr_leader = cat.leaders_for_faction(Faction::NorthernRealms)[0].id;
    let tb_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: nr_leader,
        cards: vec![id("blue_stripes_commando"); 3],
    };
    assert_eq!(analyze_deck(&tb_deck, &cat).tight_bond_count, 3);
}

#[test]
fn draft_session_all_five_factions_legal_decks_and_endgames() {
    let cat = rich_five_faction_catalog();
    let world = tiered_world(&cat);

    // 1. Multi-seed 26-pick stress test across ALL 5 factions, adversarially prioritizing
    //    Special/Weather cards whenever offered to prove the unit-floor clamp never fails.
    let mut seen_factions = BTreeSet::new();
    for seed in 1u32..=40 {
        let mut draft = DraftSession::new(seed);
        assert_eq!(draft.schema_version, DRAFT_SCHEMA_VERSION);
        assert_eq!(draft.phase, DraftPhase::PickFaction);
        assert_eq!(draft.faction_choices.len(), 3);
        assert_eq!(
            draft
                .faction_choices
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len(),
            3
        );
        assert!(draft.deck().is_none());
        assert_eq!(draft.choose_card(0, &cat), Err(DraftError::InvalidPhase));
        assert_eq!(
            draft.choose_faction(99, &cat),
            Err(DraftError::InvalidChoice(99))
        );

        let fac_idx = (seed as usize) % draft.faction_choices.len();
        let chosen_faction = draft.faction_choices[fac_idx];
        seen_factions.insert(chosen_faction);

        draft.choose_faction(fac_idx, &cat).unwrap();
        assert_eq!(draft.phase, DraftPhase::PickLeader);
        if chosen_faction == Faction::Skellige {
            assert_eq!(draft.leader_choices.len(), 2);
        } else {
            assert_eq!(draft.leader_choices.len(), 3);
        }

        let leader_idx = (seed as usize) % draft.leader_choices.len();
        draft.choose_leader(leader_idx, &cat).unwrap();
        assert_eq!(draft.phase, DraftPhase::PickCard);
        assert_eq!(draft.pick_round, 0);

        for expected_round in 0..DRAFT_TOTAL_PICKS {
            assert_eq!(draft.pick_round, expected_round);
            assert_eq!(draft.card_choices.len(), 3);
            // Adversarially pick any Special/Weather option if present.
            let pick_idx = draft
                .card_choices
                .iter()
                .position(|&cid| cat.get(cid).is_some_and(CardDef::is_special_or_weather))
                .unwrap_or(
                    (seed as usize + usize::from(expected_round)) % draft.card_choices.len(),
                );
            draft.choose_card(pick_idx, &cat).unwrap();
        }

        assert_eq!(draft.phase, DraftPhase::ReadyForMatch);
        assert_eq!(draft.pick_round, DRAFT_TOTAL_PICKS);
        assert_eq!(draft.picked_cards.len(), usize::from(DRAFT_TOTAL_PICKS));
        let deck = draft.deck().expect("completed draft exposes deck");
        let summary = DeckValidator::validate(&deck, &cat, None)
            .expect("every 26-pick draft branch must produce a legal Witcher 3 deck");
        assert!(summary.unit_cards >= gwt_core::MIN_DECK_UNITS);
        assert!(summary.special_cards <= gwt_core::MAX_DECK_SPECIALS);
    }
    assert_eq!(
        seen_factions.len(),
        5,
        "multi-seed draft sweep must exercise all 5 playable factions"
    );

    // 2. 5-win Grandmaster run with escalating opponent difficulty & medal progression.
    let mut win_run = DraftSession::new(2026);
    win_run.choose_faction(0, &cat).unwrap();
    win_run.choose_leader(0, &cat).unwrap();
    for _ in 0..DRAFT_TOTAL_PICKS {
        win_run.choose_card(0, &cat).unwrap();
    }

    let expected_tiers = [
        NpcDifficulty::Novice,
        NpcDifficulty::Adept,
        NpcDifficulty::Veteran,
        NpcDifficulty::Veteran,
        NpcDifficulty::Master,
    ];
    let expected_medals = [
        DraftMedal::None,
        DraftMedal::Bronze,
        DraftMedal::Silver,
        DraftMedal::Gold,
        DraftMedal::Grandmaster,
    ];
    let mut fought = BTreeSet::new();
    for (idx, (&tier, &medal)) in expected_tiers.iter().zip(&expected_medals).enumerate() {
        let opp_id = {
            let opp = win_run.next_opponent(&world).expect("opponent available");
            assert_eq!(opp.difficulty, tier);
            opp.id.clone()
        };
        assert_eq!(win_run.phase, DraftPhase::InMatch);
        assert!(fought.insert(opp_id.clone()));
        // Calling next_opponent again while InMatch returns the same opponent idempotently.
        assert_eq!(win_run.next_opponent(&world).unwrap().id, opp_id);

        let next_phase = win_run.record_match_result(true);
        assert_eq!(win_run.medal(), medal);
        if idx + 1 == usize::from(DRAFT_MAX_WINS) {
            assert_eq!(next_phase, DraftPhase::Completed);
        } else {
            assert_eq!(next_phase, DraftPhase::ReadyForMatch);
        }
    }
    assert!(win_run.next_opponent(&world).is_none());

    // 3. 3-loss elimination endgame (2 wins + 3 losses -> Bronze medal).
    let mut loss_run = DraftSession::new(777);
    loss_run.choose_faction(0, &cat).unwrap();
    loss_run.choose_leader(0, &cat).unwrap();
    for _ in 0..DRAFT_TOTAL_PICKS {
        loss_run.choose_card(0, &cat).unwrap();
    }
    for _ in 0..2 {
        assert!(loss_run.next_opponent(&world).is_some());
        assert_eq!(
            loss_run.record_match_result(true),
            DraftPhase::ReadyForMatch
        );
    }
    for loss_idx in 0..DRAFT_MAX_LOSSES {
        assert!(loss_run.next_opponent(&world).is_some());
        let phase = loss_run.record_match_result(false);
        if loss_idx + 1 == DRAFT_MAX_LOSSES {
            assert_eq!(phase, DraftPhase::Completed);
        } else {
            assert_eq!(phase, DraftPhase::ReadyForMatch);
        }
    }
    assert_eq!(loss_run.wins, 2);
    assert_eq!(loss_run.losses, 3);
    assert_eq!(loss_run.medal(), DraftMedal::Bronze);
    assert!(loss_run.next_opponent(&world).is_none());

    // DraftStats serde check
    let stats = DraftStats {
        runs_started: 2,
        runs_cleared: 1,
        best_wins: 5,
        total_wins: 7,
        total_losses: 3,
    };
    let stats_json = serde_json::to_string(&stats).unwrap();
    assert_eq!(
        serde_json::from_str::<DraftStats>(&stats_json).unwrap(),
        stats
    );
}

#[test]
fn gauntlet_session_tier_escalation_recent_window_and_loss_termination() {
    let cat = rich_five_faction_catalog();
    let world = tiered_world(&cat);

    let nr_leader = cat.leaders_for_faction(Faction::NorthernRealms)[0].id;
    let nr_cards: Vec<CardDefId> = cat
        .cards()
        .iter()
        .filter(|c| c.faction == Faction::NorthernRealms && c.kind == CardKind::Unit)
        .flat_map(|c| std::iter::repeat_n(c.id, usize::from(c.max_copies)))
        .take(22)
        .collect();
    let valid_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: nr_leader,
        cards: nr_cards,
    };

    // Invalid deck rejected on start.
    let invalid_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: nr_leader,
        cards: vec![],
    };
    assert!(GauntletSession::start(1, invalid_deck, &cat).is_err());

    let mut run = GauntletSession::start(9001, valid_deck, &cat).expect("valid gauntlet start");
    assert_eq!(run.schema_version, GAUNTLET_SCHEMA_VERSION);
    assert!(run.active);
    assert_eq!(run.streak, 0);

    let expected_tiers = [
        NpcDifficulty::Novice,  // streak 0
        NpcDifficulty::Novice,  // streak 1
        NpcDifficulty::Adept,   // streak 2
        NpcDifficulty::Adept,   // streak 3
        NpcDifficulty::Veteran, // streak 4
        NpcDifficulty::Veteran, // streak 5
        NpcDifficulty::Veteran, // streak 6
        NpcDifficulty::Master,  // streak 7
        NpcDifficulty::Master,  // streak 8
        NpcDifficulty::Master,  // streak 9
    ];

    for (win_num, &expected_tier) in expected_tiers.iter().enumerate() {
        assert_eq!(run.current_tier(), expected_tier);
        let prior_recent = run.recent_opponents.clone();
        let opp_id = {
            let opp = run.next_opponent(&world).expect("opponent found");
            assert!(
                opp.difficulty >= expected_tier,
                "opponent {:?} must be at least {:?}",
                opp.difficulty,
                expected_tier
            );
            assert!(
                !prior_recent.contains(&opp.id),
                "opponent {} should not repeat within recent 8-opponent window",
                opp.id
            );
            opp.id.clone()
        };
        // Idempotent while match is pending.
        assert_eq!(run.next_opponent(&world).unwrap().id, opp_id);
        assert!(run.record_match_result(true));
        assert_eq!(run.streak, u16::try_from(win_num + 1).unwrap());
        assert!(run.current_opponent_id.is_none());
        assert!(run.recent_opponents.len() <= 8);
    }

    // Loss terminates the gauntlet run cleanly.
    assert!(run.next_opponent(&world).is_some());
    assert!(!run.record_match_result(false));
    assert!(!run.active);
    assert_eq!(run.streak, 10);
    assert!(run.next_opponent(&world).is_none());
    assert!(!run.record_match_result(true));

    // GauntletStats serde round-trip.
    let mut best_by_faction = BTreeMap::new();
    best_by_faction.insert(Faction::NorthernRealms, 10);
    let stats = GauntletStats {
        runs_started: 1,
        best_streak: 10,
        total_wins: 10,
        best_by_faction,
    };
    let json = serde_json::to_string(&stats).unwrap();
    assert_eq!(serde_json::from_str::<GauntletStats>(&json).unwrap(), stats);
}
