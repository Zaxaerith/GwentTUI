// SPDX-License-Identifier: GPL-3.0-only
//! Integration tests covering DeckValidator, GWI v1 tokens, Replay tamper detection,
//! Continent Career + Miraculous Guide + dual 4-round tournament streak reset,
//! Puzzles, Tutorials, Daily, Workshop, Achievements, and I18n sync.

use std::collections::BTreeMap;

use gwt_core::{
    AchievementId, AchievementTracker, ArtStyle, CardAbility, CardCatalog, CardDef, CardDefId,
    CardKind, CareerError, CareerState, CombatRow, CustomPuzzle, DailyChallenge, DailyDate,
    DeckList, DeckValidationError, DeckValidator, Expansion, Faction, I18nCatalog, Inventory,
    LeaderAbility, Locale, MapAnchor, MatchPhase, MatchState, NpcDef, NpcDifficulty, NpcRole,
    PlayerAction, PuzzleGoal, PuzzleSession, PuzzleStatus, RandomPoolKind, RegionDef, ReplayError,
    ReplayMetadata, ReplayPlayer, ReplayRecord, ReplayRecorder, SettlementDef, ShopOffer, Side,
    TournamentDef, TournamentId, TournamentRoundDef, TournamentRoundOutcome, TutorialLessonDef,
    TutorialSession, TutorialStepDef, UnlockRule, WeatherKind, WorldCatalog,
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
