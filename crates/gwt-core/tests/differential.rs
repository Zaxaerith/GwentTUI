// SPDX-License-Identifier: GPL-3.0-only
//! Differential integration test suite locking all 24 original Witcher 3 Gwent edge-rule
//! probes (`P01`–`P24`, `docs/02-w3-rules-and-evidence.md §2`) against `tests/differential/*.json`.

use std::path::Path;

use gwt_core::{
    ArtStyle, BotView, CardAbility, CardCatalog, CardDef, CardDefId, CardKind, CombatRow, DeckList,
    Expansion, Faction, GWPos, LeaderAbility, LeaderUnavailableReason, MatchOutcome, MatchPhase,
    MatchState, PendingEffect, PlayerAction, RoundWinner, RowSlot, Side, WeatherCard, WeatherKind,
    compute_row_strengths, recalculate_board,
};

// Canonical test fixture IDs matching exact Witcher 3 Complete Edition card stats & abilities
const L_FOLTEST_FOG: CardDefId = CardDefId(1);
const L_FOLTEST_CLEAR: CardDefId = CardDefId(2);
const L_FOLTEST_SIEGE: CardDefId = CardDefId(3);
const L_FOLTEST_STEEL: CardDefId = CardDefId(4);
const L_FOLTEST_MEDELL: CardDefId = CardDefId(5);
const L_EMHYR_RAIN: CardDefId = CardDefId(6);
const L_EMHYR_EMPEROR: CardDefId = CardDefId(7);
const L_EMHYR_WHITE_FLAME: CardDefId = CardDefId(8);
const L_EMHYR_RELENTLESS: CardDefId = CardDefId(9);
const L_EMHYR_INVADER: CardDefId = CardDefId(10);
const L_FRANCESCA_FROST: CardDefId = CardDefId(11);
const L_FRANCESCA_BEAUTIFUL: CardDefId = CardDefId(12);
const L_FRANCESCA_DAISY: CardDefId = CardDefId(13);
const L_FRANCESCA_QUEEN: CardDefId = CardDefId(14);
const L_FRANCESCA_HOPE: CardDefId = CardDefId(15);
const L_EREDIN_COMMANDER: CardDefId = CardDefId(16);
const L_EREDIN_BRINGER: CardDefId = CardDefId(17);
const L_EREDIN_DESTROYER: CardDefId = CardDefId(18);
const L_EREDIN_KING: CardDefId = CardDefId(19);
const L_EREDIN_TREACHEROUS: CardDefId = CardDefId(20);
const L_CRACH: CardDefId = CardDefId(21);
const L_KING_BRAN: CardDefId = CardDefId(22);

// Tokens
const T_BDF: CardDefId = CardDefId(30);
const T_HEMDALL: CardDefId = CardDefId(31);
const T_VILDKAARL: CardDefId = CardDefId(32);
const T_YOUNG_VILDKAARL: CardDefId = CardDefId(33);

// Weather & Specials
const W_FROST: CardDefId = CardDefId(40);
const W_FOG: CardDefId = CardDefId(41);
const W_RAIN: CardDefId = CardDefId(42);
const W_STORM: CardDefId = CardDefId(43);
const W_CLEAR: CardDefId = CardDefId(44);
const S_HORN: CardDefId = CardDefId(45);
const S_MARDROEME: CardDefId = CardDefId(46);
const S_DECOY: CardDefId = CardDefId(47);
const S_SCORCH: CardDefId = CardDefId(48);

// Units & Heroes
const U_BLUE_STRIPES: CardDefId = CardDefId(50);
const U_KAEDWENI_EXPERT: CardDefId = CardDefId(51);
const U_PRINCE_STENNIS: CardDefId = CardDefId(52);
const U_DUN_BANNER_MEDIC: CardDefId = CardDefId(53);
const U_VERNON_ROCHE: CardDefId = CardDefId(54);
const U_IMPERA_BRIGADE: CardDefId = CardDefId(55);
const U_ISENGRIM: CardDefId = CardDefId(56);
const U_YENNEFER: CardDefId = CardDefId(57);
const U_MYSTERIOUS_ELF: CardDefId = CardDefId(58);
const U_COW: CardDefId = CardDefId(59);
const U_KAMBI: CardDefId = CardDefId(60);
const U_DANDELION: CardDefId = CardDefId(61);
const U_DRAIG_BON_DHU: CardDefId = CardDefId(62);
const U_CRONE_WHISPESS: CardDefId = CardDefId(63);
const U_CRONE_BREWESS: CardDefId = CardDefId(64);
const U_CRONE_WEAVESS: CardDefId = CardDefId(65);
const U_CERYS: CardDefId = CardDefId(66);
const U_SHIELD_MAIDEN: CardDefId = CardDefId(67);
const U_GAUNTER: CardDefId = CardDefId(68);
const U_GAUNTER_DARKNESS: CardDefId = CardDefId(69);
const U_ARACHAS_BEHEMOTH: CardDefId = CardDefId(70);
const U_ARACHAS: CardDefId = CardDefId(71);
const U_GERALT: CardDefId = CardDefId(72);
const U_CIRI: CardDefId = CardDefId(73);
const U_ROACH: CardDefId = CardDefId(74);
const U_BARCLAY_ELS: CardDefId = CardDefId(75);
const U_OLGIERD: CardDefId = CardDefId(76);
const U_DIMUN_PIRATE: CardDefId = CardDefId(77);
const U_FIEND: CardDefId = CardDefId(78);
const U_BROKVAR_ARCHER: CardDefId = CardDefId(79);
const U_VILLEN: CardDefId = CardDefId(80);
const U_DRAUG: CardDefId = CardDefId(81);
const U_BERSERKER: CardDefId = CardDefId(82);
const U_YOUNG_BERSERKER: CardDefId = CardDefId(83);
const U_ERMION: CardDefId = CardDefId(84);
const U_OLAF: CardDefId = CardDefId(85);
const U_MADMAN_LUGOS: CardDefId = CardDefId(86);
const U_BIRNA_BRAN: CardDefId = CardDefId(87);
const U_WAR_LONGSHIP: CardDefId = CardDefId(88);
const U_MAHAKAMAN_DEFENDER: CardDefId = CardDefId(89);
const U_DOL_BLATHANNA_ARCHER: CardDefId = CardDefId(90);
const U_ETOLIAN_MEDIC: CardDefId = CardDefId(91);
const U_REDANIAN_FOOT: CardDefId = CardDefId(92);

fn load_fixture_json(filename: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/differential")
        .join(filename);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed reading fixture {}: {e}", path.display()));
    serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("failed parsing fixture {}: {e}", path.display()))
}

fn make_leader(id: CardDefId, slug: &str, faction: Faction, ability: LeaderAbility) -> CardDef {
    CardDef {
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
    }
}

#[allow(clippy::too_many_arguments)]
fn make_unit(
    id: CardDefId,
    slug: &str,
    faction: Faction,
    rows: Vec<CombatRow>,
    base_strength: u8,
    is_hero: bool,
    max_copies: u8,
    abilities: Vec<CardAbility>,
) -> CardDef {
    CardDef {
        id,
        slug: slug.into(),
        faction,
        kind: CardKind::Unit,
        rows,
        base_strength,
        is_hero,
        max_copies,
        deckable: true,
        abilities,
        art_style: ArtStyle::FfrkCharacter,
        sprite_key: format!("cards/{:03}_{slug}.px", id.0),
        expansion: Expansion::Base,
        muster_target_group: None,
        one_way_muster: false,
    }
}

fn make_token(
    id: CardDefId,
    slug: &str,
    faction: Faction,
    row: CombatRow,
    base_strength: u8,
    is_hero: bool,
    abilities: Vec<CardAbility>,
) -> CardDef {
    CardDef {
        id,
        slug: slug.into(),
        faction,
        kind: CardKind::Token,
        rows: vec![row],
        base_strength,
        is_hero,
        max_copies: 0,
        deckable: false,
        abilities,
        art_style: ArtStyle::PixelMonster,
        sprite_key: format!("cards/{:03}_{slug}.px", id.0),
        expansion: Expansion::Base,
        muster_target_group: None,
        one_way_muster: false,
    }
}

fn make_special(
    id: CardDefId,
    slug: &str,
    faction: Faction,
    kind: CardKind,
    ability: CardAbility,
) -> CardDef {
    CardDef {
        id,
        slug: slug.into(),
        faction,
        kind,
        rows: vec![],
        base_strength: 0,
        is_hero: false,
        max_copies: 3,
        deckable: true,
        abilities: vec![ability],
        art_style: ArtStyle::HeraldicEmblem,
        sprite_key: format!("cards/{:03}_{slug}.px", id.0),
        expansion: Expansion::Base,
        muster_target_group: None,
        one_way_muster: false,
    }
}

fn build_test_catalog() -> CardCatalog {
    let mut cards = vec![
        // 22 Leaders
        make_leader(
            L_FOLTEST_FOG,
            "foltest_king_of_temeria",
            Faction::NorthernRealms,
            LeaderAbility::FoltestKingOfTemeria,
        ),
        make_leader(
            L_FOLTEST_CLEAR,
            "foltest_lord_commander",
            Faction::NorthernRealms,
            LeaderAbility::FoltestLordCommander,
        ),
        make_leader(
            L_FOLTEST_SIEGE,
            "foltest_the_siegemaster",
            Faction::NorthernRealms,
            LeaderAbility::FoltestTheSiegemaster,
        ),
        make_leader(
            L_FOLTEST_STEEL,
            "foltest_the_steel_forged",
            Faction::NorthernRealms,
            LeaderAbility::FoltestTheSteelForged,
        ),
        make_leader(
            L_FOLTEST_MEDELL,
            "foltest_son_of_medell",
            Faction::NorthernRealms,
            LeaderAbility::FoltestSonOfMedell,
        ),
        make_leader(
            L_EMHYR_RAIN,
            "emhyr_his_imperial_majesty",
            Faction::Nilfgaard,
            LeaderAbility::EmhyrHisImperialMajesty,
        ),
        make_leader(
            L_EMHYR_EMPEROR,
            "emhyr_emperor_of_nilfgaard",
            Faction::Nilfgaard,
            LeaderAbility::EmhyrEmperorOfNilfgaard,
        ),
        make_leader(
            L_EMHYR_WHITE_FLAME,
            "emhyr_the_white_flame",
            Faction::Nilfgaard,
            LeaderAbility::EmhyrTheWhiteFlame,
        ),
        make_leader(
            L_EMHYR_RELENTLESS,
            "emhyr_the_relentless",
            Faction::Nilfgaard,
            LeaderAbility::EmhyrTheRelentless,
        ),
        make_leader(
            L_EMHYR_INVADER,
            "emhyr_invader_of_the_north",
            Faction::Nilfgaard,
            LeaderAbility::EmhyrInvaderOfTheNorth,
        ),
        make_leader(
            L_FRANCESCA_FROST,
            "francesca_pureblood_elf",
            Faction::ScoiaTael,
            LeaderAbility::FrancescaPurebloodElf,
        ),
        make_leader(
            L_FRANCESCA_BEAUTIFUL,
            "francesca_the_beautiful",
            Faction::ScoiaTael,
            LeaderAbility::FrancescaTheBeautiful,
        ),
        make_leader(
            L_FRANCESCA_DAISY,
            "francesca_daisy_of_the_valley",
            Faction::ScoiaTael,
            LeaderAbility::FrancescaDaisyOfTheValley,
        ),
        make_leader(
            L_FRANCESCA_QUEEN,
            "francesca_queen_of_dol_blathanna",
            Faction::ScoiaTael,
            LeaderAbility::FrancescaQueenOfDolBlathanna,
        ),
        make_leader(
            L_FRANCESCA_HOPE,
            "francesca_hope_of_the_aen_seidhe",
            Faction::ScoiaTael,
            LeaderAbility::FrancescaHopeOfTheAenSeidhe,
        ),
        make_leader(
            L_EREDIN_COMMANDER,
            "eredin_commander_of_the_red_riders",
            Faction::Monsters,
            LeaderAbility::EredinCommanderOfTheRedRiders,
        ),
        make_leader(
            L_EREDIN_BRINGER,
            "eredin_bringer_of_death",
            Faction::Monsters,
            LeaderAbility::EredinBringerOfDeath,
        ),
        make_leader(
            L_EREDIN_DESTROYER,
            "eredin_destroyer_of_worlds",
            Faction::Monsters,
            LeaderAbility::EredinDestroyerOfWorlds,
        ),
        make_leader(
            L_EREDIN_KING,
            "eredin_king_of_the_wild_hunt",
            Faction::Monsters,
            LeaderAbility::EredinKingOfTheWildHunt,
        ),
        make_leader(
            L_EREDIN_TREACHEROUS,
            "eredin_the_treacherous",
            Faction::Monsters,
            LeaderAbility::EredinTheTreacherous,
        ),
        make_leader(
            L_CRACH,
            "crach_an_craite",
            Faction::Skellige,
            LeaderAbility::CrachAnCraite,
        ),
        make_leader(
            L_KING_BRAN,
            "king_bran",
            Faction::Skellige,
            LeaderAbility::KingBran,
        ),
        // 4 Tokens
        make_token(
            T_BDF,
            "bovine_defense_force",
            Faction::Neutral,
            CombatRow::Close,
            8,
            false,
            vec![],
        ),
        make_token(
            T_HEMDALL,
            "hemdall",
            Faction::Skellige,
            CombatRow::Close,
            11,
            true,
            vec![],
        ),
        make_token(
            T_VILDKAARL,
            "transformed_vildkaarl",
            Faction::Skellige,
            CombatRow::Close,
            14,
            false,
            vec![CardAbility::MoraleBoost],
        ),
        make_token(
            T_YOUNG_VILDKAARL,
            "transformed_young_vildkaarl",
            Faction::Skellige,
            CombatRow::Ranged,
            8,
            false,
            vec![CardAbility::TightBond("transformed_young_vildkaarl".into())],
        ),
        // 9 Weather & Specials
        make_special(
            W_FROST,
            "biting_frost",
            Faction::Neutral,
            CardKind::Weather,
            CardAbility::Weather(WeatherKind::Frost),
        ),
        make_special(
            W_FOG,
            "impenetrable_fog",
            Faction::Neutral,
            CardKind::Weather,
            CardAbility::Weather(WeatherKind::Fog),
        ),
        make_special(
            W_RAIN,
            "torrential_rain",
            Faction::Neutral,
            CardKind::Weather,
            CardAbility::Weather(WeatherKind::Rain),
        ),
        make_special(
            W_STORM,
            "skellige_storm",
            Faction::Neutral,
            CardKind::Weather,
            CardAbility::Weather(WeatherKind::SkelligeStorm),
        ),
        make_special(
            W_CLEAR,
            "clear_weather",
            Faction::Neutral,
            CardKind::Weather,
            CardAbility::Weather(WeatherKind::Clear),
        ),
        make_special(
            S_HORN,
            "commanders_horn",
            Faction::Neutral,
            CardKind::Special,
            CardAbility::RowHorn,
        ),
        make_special(
            S_MARDROEME,
            "mardroeme",
            Faction::Skellige,
            CardKind::Special,
            CardAbility::RowMardroeme,
        ),
        make_special(
            S_DECOY,
            "decoy",
            Faction::Neutral,
            CardKind::Special,
            CardAbility::Decoy,
        ),
        make_special(
            S_SCORCH,
            "scorch",
            Faction::Neutral,
            CardKind::Special,
            CardAbility::ScorchGlobal,
        ),
        // Units
        make_unit(
            U_BLUE_STRIPES,
            "blue_stripes_commando",
            Faction::NorthernRealms,
            vec![CombatRow::Close],
            4,
            false,
            3,
            vec![CardAbility::TightBond("blue_stripes_commando".into())],
        ),
        make_unit(
            U_KAEDWENI_EXPERT,
            "kaedweni_siege_expert",
            Faction::NorthernRealms,
            vec![CombatRow::Siege],
            1,
            false,
            3,
            vec![CardAbility::MoraleBoost],
        ),
        make_unit(
            U_PRINCE_STENNIS,
            "prince_stennis",
            Faction::NorthernRealms,
            vec![CombatRow::Close],
            5,
            false,
            1,
            vec![CardAbility::Spy],
        ),
        make_unit(
            U_DUN_BANNER_MEDIC,
            "dun_banner_medic",
            Faction::NorthernRealms,
            vec![CombatRow::Siege],
            5,
            false,
            1,
            vec![CardAbility::Medic],
        ),
        make_unit(
            U_VERNON_ROCHE,
            "vernon_roche",
            Faction::NorthernRealms,
            vec![CombatRow::Close],
            10,
            true,
            1,
            vec![],
        ),
        make_unit(
            U_IMPERA_BRIGADE,
            "impera_brigade_guard",
            Faction::Nilfgaard,
            vec![CombatRow::Close],
            3,
            false,
            4,
            vec![CardAbility::TightBond("impera_brigade_guard".into())],
        ),
        make_unit(
            U_ISENGRIM,
            "isengrim_faoiltiarna",
            Faction::ScoiaTael,
            vec![CombatRow::Close],
            10,
            true,
            1,
            vec![CardAbility::MoraleBoost],
        ),
        make_unit(
            U_YENNEFER,
            "yennefer_of_vengerberg",
            Faction::Neutral,
            vec![CombatRow::Ranged],
            7,
            true,
            1,
            vec![CardAbility::Medic],
        ),
        make_unit(
            U_MYSTERIOUS_ELF,
            "mysterious_elf",
            Faction::Neutral,
            vec![CombatRow::Close],
            0,
            true,
            1,
            vec![CardAbility::Spy],
        ),
        make_unit(
            U_COW,
            "cow",
            Faction::Neutral,
            vec![CombatRow::Ranged],
            0,
            false,
            1,
            vec![CardAbility::Avenger(T_BDF)],
        ),
        make_unit(
            U_KAMBI,
            "kambi",
            Faction::Skellige,
            vec![CombatRow::Close],
            0,
            false,
            1,
            vec![CardAbility::Avenger(T_HEMDALL)],
        ),
        make_unit(
            U_DANDELION,
            "dandelion",
            Faction::Neutral,
            vec![CombatRow::Close],
            2,
            false,
            1,
            vec![CardAbility::UnitHorn],
        ),
        make_unit(
            U_DRAIG_BON_DHU,
            "draig_bon_dhu",
            Faction::Skellige,
            vec![CombatRow::Siege],
            2,
            false,
            1,
            vec![CardAbility::UnitHorn],
        ),
        make_unit(
            U_CRONE_WHISPESS,
            "crone_whispess",
            Faction::Monsters,
            vec![CombatRow::Close],
            6,
            false,
            1,
            vec![CardAbility::Muster("crone".into())],
        ),
        make_unit(
            U_CRONE_BREWESS,
            "crone_brewess",
            Faction::Monsters,
            vec![CombatRow::Close],
            6,
            false,
            1,
            vec![CardAbility::Muster("crone".into())],
        ),
        make_unit(
            U_CRONE_WEAVESS,
            "crone_weavess",
            Faction::Monsters,
            vec![CombatRow::Close],
            6,
            false,
            1,
            vec![CardAbility::Muster("crone".into())],
        ),
        make_unit(
            U_SHIELD_MAIDEN,
            "clan_drummond_shield_maiden",
            Faction::Skellige,
            vec![CombatRow::Close],
            4,
            false,
            3,
            vec![CardAbility::TightBond("clan_drummond_shield_maiden".into())],
        ),
        make_unit(
            U_GAUNTER_DARKNESS,
            "gaunter_odimm_darkness",
            Faction::Neutral,
            vec![CombatRow::Ranged],
            4,
            false,
            3,
            vec![CardAbility::Muster("gaunter_darkness".into())],
        ),
        make_unit(
            U_ARACHAS,
            "arachas",
            Faction::Monsters,
            vec![CombatRow::Close],
            4,
            false,
            3,
            vec![CardAbility::Muster("arachas".into())],
        ),
        make_unit(
            U_ROACH,
            "roach",
            Faction::Neutral,
            vec![CombatRow::Close],
            3,
            false,
            1,
            vec![],
        ),
        make_unit(
            U_BARCLAY_ELS,
            "barclay_els",
            Faction::ScoiaTael,
            vec![CombatRow::Close, CombatRow::Ranged],
            6,
            false,
            1,
            vec![CardAbility::Agile],
        ),
        make_unit(
            U_OLGIERD,
            "olgierd_von_everec",
            Faction::Neutral,
            vec![CombatRow::Close, CombatRow::Ranged],
            6,
            false,
            1,
            vec![CardAbility::Agile, CardAbility::MoraleBoost],
        ),
        make_unit(
            U_DIMUN_PIRATE,
            "clan_dimun_pirate",
            Faction::Skellige,
            vec![CombatRow::Ranged],
            6,
            false,
            1,
            vec![CardAbility::ScorchGlobal],
        ),
        make_unit(
            U_FIEND,
            "fiend",
            Faction::Monsters,
            vec![CombatRow::Close],
            6,
            false,
            1,
            vec![],
        ),
        make_unit(
            U_BROKVAR_ARCHER,
            "clan_brokvar_archer",
            Faction::Skellige,
            vec![CombatRow::Ranged],
            6,
            false,
            3,
            vec![],
        ),
        make_unit(
            U_VILLEN,
            "villentretenmerth",
            Faction::Neutral,
            vec![CombatRow::Close],
            7,
            false,
            1,
            vec![CardAbility::ScorchRow(CombatRow::Close)],
        ),
        make_unit(
            U_DRAUG,
            "draug",
            Faction::Monsters,
            vec![CombatRow::Close],
            10,
            true,
            1,
            vec![],
        ),
        make_unit(
            U_BERSERKER,
            "berserker",
            Faction::Skellige,
            vec![CombatRow::Close],
            4,
            false,
            1,
            vec![CardAbility::Berserker(T_VILDKAARL)],
        ),
        make_unit(
            U_YOUNG_BERSERKER,
            "young_berserker",
            Faction::Skellige,
            vec![CombatRow::Ranged],
            2,
            false,
            3,
            vec![CardAbility::Berserker(T_YOUNG_VILDKAARL)],
        ),
        make_unit(
            U_ERMION,
            "ermion",
            Faction::Skellige,
            vec![CombatRow::Ranged],
            8,
            true,
            1,
            vec![CardAbility::UnitMardroeme],
        ),
        make_unit(
            U_OLAF,
            "olaf",
            Faction::Skellige,
            vec![CombatRow::Close, CombatRow::Ranged],
            12,
            false,
            1,
            vec![CardAbility::Agile, CardAbility::MoraleBoost],
        ),
        make_unit(
            U_MADMAN_LUGOS,
            "madman_lugos",
            Faction::Skellige,
            vec![CombatRow::Close],
            6,
            false,
            1,
            vec![],
        ),
        make_unit(
            U_BIRNA_BRAN,
            "birna_bran",
            Faction::Skellige,
            vec![CombatRow::Close],
            2,
            false,
            1,
            vec![CardAbility::Medic],
        ),
        make_unit(
            U_WAR_LONGSHIP,
            "war_longship",
            Faction::Skellige,
            vec![CombatRow::Siege],
            6,
            false,
            3,
            vec![CardAbility::TightBond("war_longship".into())],
        ),
        make_unit(
            U_MAHAKAMAN_DEFENDER,
            "mahakaman_defender",
            Faction::ScoiaTael,
            vec![CombatRow::Close],
            5,
            false,
            5,
            vec![],
        ),
        make_unit(
            U_DOL_BLATHANNA_ARCHER,
            "dol_blathanna_archer",
            Faction::ScoiaTael,
            vec![CombatRow::Ranged],
            4,
            false,
            1,
            vec![],
        ),
        make_unit(
            U_ETOLIAN_MEDIC,
            "etolian_auxiliary_archers",
            Faction::Nilfgaard,
            vec![CombatRow::Ranged],
            1,
            false,
            2,
            vec![CardAbility::Medic],
        ),
        make_unit(
            U_REDANIAN_FOOT,
            "redanian_foot_soldier",
            Faction::NorthernRealms,
            vec![CombatRow::Close],
            1,
            false,
            2,
            vec![],
        ),
    ];

    // One-way muster callers
    let mut cerys = make_unit(
        U_CERYS,
        "cerys",
        Faction::Skellige,
        vec![CombatRow::Close],
        10,
        true,
        1,
        vec![CardAbility::Muster("shield_maiden".into())],
    );
    cerys.one_way_muster = true;
    let mut gaunter = make_unit(
        U_GAUNTER,
        "gaunter_odimm",
        Faction::Neutral,
        vec![CombatRow::Siege],
        2,
        false,
        1,
        vec![CardAbility::Muster("gaunter_darkness".into())],
    );
    gaunter.one_way_muster = true;
    let mut behemoth = make_unit(
        U_ARACHAS_BEHEMOTH,
        "arachas_behemoth",
        Faction::Monsters,
        vec![CombatRow::Siege],
        6,
        false,
        1,
        vec![CardAbility::Muster("arachas".into())],
    );
    behemoth.one_way_muster = true;
    let mut geralt = make_unit(
        U_GERALT,
        "geralt_of_rivia",
        Faction::Neutral,
        vec![CombatRow::Close],
        15,
        true,
        1,
        vec![CardAbility::Muster("roach".into())],
    );
    geralt.one_way_muster = true;
    let mut ciri = make_unit(
        U_CIRI,
        "cirilla_fiona_elen_riannon",
        Faction::Neutral,
        vec![CombatRow::Close],
        15,
        true,
        1,
        vec![CardAbility::Muster("roach".into())],
    );
    ciri.one_way_muster = true;

    cards.extend([cerys, gaunter, behemoth, geralt, ciri]);
    CardCatalog::from_cards(cards).expect("valid test catalog")
}

#[test]
fn all_24_differential_fixtures_exist_and_parse() {
    let manifest = load_fixture_json("manifest.json");
    let probes = manifest["probes"].as_array().expect("probes array");
    assert_eq!(probes.len(), 24, "must contain all 24 probes P01-P24");
    for probe in probes {
        let file = probe["file"].as_str().expect("file field");
        let fixture = load_fixture_json(file);
        assert_eq!(fixture["id"], probe["id"]);
        assert_eq!(fixture["name"], probe["name"]);
    }
}

#[test]
fn p01_strength_pipeline_full_stack() {
    let fx = load_fixture_json("p01_strength_pipeline_full_stack.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_TREACHEROUS],
        Side::P1,
        1,
    )
    .unwrap();

    // 3x Blue Stripes (4, TightBond) + 2x Kaedweni (Morale) + Row Horn + Frost
    let cards = vec![
        state.alloc_instance(U_BLUE_STRIPES),
        state.alloc_instance(U_BLUE_STRIPES),
        state.alloc_instance(U_BLUE_STRIPES),
        state.alloc_instance(U_KAEDWENI_EXPERT),
        state.alloc_instance(U_KAEDWENI_EXPERT),
    ];
    let res = compute_row_strengths(&cards, &catalog, true, true, false, false);
    assert_eq!(
        u64::from(res[0].final_strength),
        fx["expected"]["weather_bond3_morale2_horn_unit"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(res[0].final_strength, 10);

    // 5-strength Spy + Eredin: Treacherous + 1 Morale + Row Horn (clear weather) => (5*2 + 1)*2 = 22
    let spy_row = vec![
        state.alloc_instance(U_PRINCE_STENNIS),
        state.alloc_instance(U_KAEDWENI_EXPERT),
    ];
    let res_spy = compute_row_strengths(&spy_row, &catalog, false, true, true, false);
    assert_eq!(
        u64::from(res_spy[0].final_strength),
        fx["expected"]["spy5_treacherous_morale1_horn"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(res_spy[0].final_strength, 22);

    // 5-strength Spy + Eredin: Treacherous under Biting Frost => 1*2 = 2
    let spy_frost = compute_row_strengths(
        &[state.alloc_instance(U_PRINCE_STENNIS)],
        &catalog,
        true,
        false,
        true,
        false,
    );
    assert_eq!(
        u64::from(spy_frost[0].final_strength),
        fx["expected"]["spy5_treacherous_frost"].as_u64().unwrap()
    );
    assert_eq!(spy_frost[0].final_strength, 2);
}

#[test]
fn p02_hero_absolute_immunity() {
    let fx = load_fixture_json("p02_hero_absolute_immunity.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::ScoiaTael, Faction::Nilfgaard],
        [L_FRANCESCA_FROST, L_EMHYR_RELENTLESS],
        Side::P1,
        2,
    )
    .unwrap();

    // Isengrim (10 Hero Morale) + Mahakaman Defender (5) under Frost + Horn
    let isengrim = state.alloc_instance(U_ISENGRIM);
    let defender = state.alloc_instance(U_MAHAKAMAN_DEFENDER);
    state
        .board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .extend([isengrim, defender]);
    state.board.row_mut(Side::P1, CombatRow::Close).slot = Some(RowSlot::LeaderHorn);
    let frost = state.alloc_instance(W_FROST);
    state.board.weather.push(WeatherCard {
        instance: frost,
        owner: Side::P2,
        kind: WeatherKind::Frost,
    });

    let scores = recalculate_board(&state, &catalog);
    let close = scores.row(Side::P1, CombatRow::Close);
    assert_eq!(
        u64::from(close.cards[0].final_strength),
        fx["expected"]["hero_under_weather_morale_horn"]
            .as_u64()
            .unwrap()
    );
    // Defender: Frost 5->1, Isengrim Morale +1 => 2, Horn x2 => 4
    assert_eq!(close.cards[1].morale_bonus, 1);
    assert_eq!(close.cards[1].final_strength, 4);

    // Hero is immune to Scorch, Decoy, Medic, Emhyr: Relentless
    let roche = state.alloc_instance(U_VERNON_ROCHE);
    state.player_mut(Side::P1).graveyard.push(roche);
    assert!(state.medic_candidate_indices(Side::P1, &catalog).is_empty());
    assert_eq!(
        state.leader_unavailable_reason(Side::P2, &catalog),
        Some(LeaderUnavailableReason::NotYourTurn)
    );
    state.active_side = Side::P2;
    assert_eq!(
        state.leader_unavailable_reason(Side::P2, &catalog),
        Some(LeaderUnavailableReason::NoValidGraveyardUnit)
    );

    // Scorch destroys defender (4) while Isengrim (10 Hero) survives
    let p1_filler = state.alloc_instance(U_DOL_BLATHANNA_ARCHER);
    let p2_filler = state.alloc_instance(U_IMPERA_BRIGADE);
    let scorch = state.alloc_instance(S_SCORCH);
    state.player_mut(Side::P1).hand.push(p1_filler);
    state.player_mut(Side::P2).hand.extend([scorch, p2_filler]);
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: None,
            },
            &catalog,
        )
        .unwrap();
    assert_eq!(state.board.row(Side::P1, CombatRow::Close).units.len(), 1);
    assert_eq!(
        state.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        U_ISENGRIM
    );

    // Decoy illegal when only hero remains on P1's board
    assert!(!state.has_decoy_target(Side::P1, &catalog));
}

#[test]
fn p03_zero_strength_under_weather() {
    let fx = load_fixture_json("p03_zero_strength_under_weather.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_KING_BRAN, L_EREDIN_COMMANDER],
        Side::P1,
        3,
    )
    .unwrap();

    let cow = state.alloc_instance(U_COW);
    let kambi = state.alloc_instance(U_KAMBI);
    let cow_res = compute_row_strengths(&[cow], &catalog, true, false, false, false);
    let kambi_res = compute_row_strengths(&[kambi], &catalog, true, false, false, true);
    assert_eq!(
        u64::from(cow_res[0].final_strength),
        fx["expected"]["cow_under_fog"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(kambi_res[0].final_strength),
        fx["expected"]["kambi_under_frost"].as_u64().unwrap()
    );
}

#[test]
fn p04_dandelion_draig_no_self_double() {
    let fx = load_fixture_json("p04_dandelion_draig_no_self_double.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        4,
    )
    .unwrap();

    let dandelion = state.alloc_instance(U_DANDELION);
    let defender = state.alloc_instance(U_MAHAKAMAN_DEFENDER); // base 5
    let solo = compute_row_strengths(&[dandelion, defender], &catalog, false, false, false, false);
    assert_eq!(
        u64::from(solo[0].final_strength),
        fx["expected"]["solo_dandelion"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(solo[1].final_strength),
        fx["expected"]["ally_with_solo_dandelion"].as_u64().unwrap()
    );

    // With Row Horn: Dandelion doubles (2->4), defender stays 10 (NOT 20!)
    let with_horn =
        compute_row_strengths(&[dandelion, defender], &catalog, false, true, false, false);
    assert_eq!(
        u64::from(with_horn[0].final_strength),
        fx["expected"]["dandelion_with_row_horn"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(with_horn[1].final_strength),
        fx["expected"]["ally_with_dandelion_and_row_horn"]
            .as_u64()
            .unwrap()
    );

    // Two unit horns double each other
    let draig = state.alloc_instance(U_DRAIG_BON_DHU);
    let dual = compute_row_strengths(&[dandelion, draig], &catalog, false, false, false, false);
    assert_eq!(
        u64::from(dual[0].final_strength),
        fx["expected"]["dual_unit_horns_each"].as_u64().unwrap()
    );
    assert_eq!(
        u64::from(dual[1].final_strength),
        fx["expected"]["dual_unit_horns_each"].as_u64().unwrap()
    );
}

#[test]
fn p05_tight_bond_four_copies() {
    let fx = load_fixture_json("p05_tight_bond_four_copies.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::Monsters],
        [L_EMHYR_RAIN, L_EREDIN_COMMANDER],
        Side::P1,
        5,
    )
    .unwrap();

    let guards: Vec<_> = (0..4)
        .map(|_| state.alloc_instance(U_IMPERA_BRIGADE))
        .collect();
    let clear = compute_row_strengths(&guards, &catalog, false, false, false, false);
    assert!(
        clear
            .iter()
            .all(|c| u64::from(c.final_strength) == fx["expected"]["clear_each"].as_u64().unwrap())
    );
    let clear_total: u64 = clear.iter().map(|c| u64::from(c.final_strength)).sum();
    assert_eq!(clear_total, fx["expected"]["clear_total"].as_u64().unwrap());

    let frost = compute_row_strengths(&guards, &catalog, true, false, false, false);
    assert!(
        frost
            .iter()
            .all(|c| u64::from(c.final_strength) == fx["expected"]["frost_each"].as_u64().unwrap())
    );
    let frost_total: u64 = frost.iter().map(|c| u64::from(c.final_strength)).sum();
    assert_eq!(frost_total, fx["expected"]["frost_total"].as_u64().unwrap());
}

#[test]
fn p06_muster_pulls_deck_and_hand() {
    let fx = load_fixture_json("p06_muster_pulls_deck_and_hand.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::NorthernRealms],
        [L_EREDIN_COMMANDER, L_FOLTEST_CLEAR],
        Side::P1,
        6,
    )
    .unwrap();

    let w = state.alloc_instance(U_CRONE_WHISPESS);
    let b = state.alloc_instance(U_CRONE_BREWESS);
    let v = state.alloc_instance(U_CRONE_WEAVESS);
    let filler = state.alloc_instance(U_FIEND);
    state.player_mut(Side::P1).hand.extend([w, b, filler]);
    state.player_mut(Side::P1).deck.push(v);
    let p2_filler = state.alloc_instance(U_REDANIAN_FOOT);
    state.player_mut(Side::P2).hand.push(p2_filler);

    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();

    assert_eq!(
        state.board.row(Side::P1, CombatRow::Close).units.len() as u64,
        fx["expected"]["crones_on_board"].as_u64().unwrap()
    );
    assert_eq!(
        state.player(Side::P1).hand.len(),
        1,
        "hand reduced by 2 crones"
    );
    assert!(state.player(Side::P1).deck.is_empty(), "deck crone pulled");
}

#[test]
fn p07_muster_one_way_groups() {
    let _fx = load_fixture_json("p07_muster_one_way_groups.json");
    let catalog = build_test_catalog();

    // 1. Cerys -> Shield Maiden (one-way)
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        7,
    )
    .unwrap();
    let cerys = s.alloc_instance(U_CERYS);
    let sm1 = s.alloc_instance(U_SHIELD_MAIDEN);
    let sm2 = s.alloc_instance(U_SHIELD_MAIDEN);
    s.player_mut(Side::P1).hand.extend([cerys, sm1]);
    s.player_mut(Side::P1).deck.push(sm2);
    let p2f = s.alloc_instance(U_FIEND);
    s.player_mut(Side::P2).hand.push(p2f);
    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(s.board.row(Side::P1, CombatRow::Close).units.len(), 3);

    // Reverse: Shield Maiden does NOT pull Cerys
    let mut s_rev = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        7,
    )
    .unwrap();
    let sm = s_rev.alloc_instance(U_SHIELD_MAIDEN);
    let cerys2 = s_rev.alloc_instance(U_CERYS);
    s_rev.player_mut(Side::P1).hand.push(sm);
    s_rev.player_mut(Side::P1).deck.push(cerys2);
    let p2f2 = s_rev.alloc_instance(U_FIEND);
    s_rev.player_mut(Side::P2).hand.push(p2f2);
    s_rev
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();
    assert_eq!(s_rev.player(Side::P1).deck.len(), 1);

    // 2. Gaunter -> Darkness (one-way)
    let gaunter_def = catalog.get(U_GAUNTER).unwrap();
    let dark_def = catalog.get(U_GAUNTER_DARKNESS).unwrap();
    assert!(dark_def.is_muster_pulled_by(gaunter_def));
    assert!(!gaunter_def.is_muster_pulled_by(dark_def));

    // 3. Arachas Behemoth -> Arachas (one-way)
    let beh_def = catalog.get(U_ARACHAS_BEHEMOTH).unwrap();
    let ara_def = catalog.get(U_ARACHAS).unwrap();
    assert!(ara_def.is_muster_pulled_by(beh_def));
    assert!(!beh_def.is_muster_pulled_by(ara_def));

    // 4. Geralt & Ciri -> Roach (one-way)
    let geralt_def = catalog.get(U_GERALT).unwrap();
    let ciri_def = catalog.get(U_CIRI).unwrap();
    let roach_def = catalog.get(U_ROACH).unwrap();
    assert!(roach_def.is_muster_pulled_by(geralt_def));
    assert!(roach_def.is_muster_pulled_by(ciri_def));
    assert!(!geralt_def.is_muster_pulled_by(roach_def));
    assert!(!ciri_def.is_muster_pulled_by(roach_def));
}

#[test]
fn p08_spy_hero_mysterious_elf() {
    let fx = load_fixture_json("p08_spy_hero_mysterious_elf.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_TREACHEROUS],
        Side::P1,
        8,
    )
    .unwrap();

    let elf = state.alloc_instance(U_MYSTERIOUS_ELF);
    let d1 = state.alloc_instance(U_REDANIAN_FOOT);
    let d2 = state.alloc_instance(U_REDANIAN_FOOT);
    let decoy = state.alloc_instance(S_DECOY);
    state.player_mut(Side::P1).hand.push(elf);
    state.player_mut(Side::P1).deck.extend([d1, d2]);
    state.player_mut(Side::P2).hand.push(decoy);

    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();

    assert_eq!(
        state.player(Side::P1).hand.len() as u64,
        fx["expected"]["cards_drawn"].as_u64().unwrap()
    );
    assert_eq!(state.board.row(Side::P2, CombatRow::Close).units.len(), 1);
    assert_eq!(
        state.scores(&catalog).side_total(Side::P2),
        0,
        "Treacherous does not double hero spy"
    );
    assert!(
        !state.has_decoy_target(Side::P2, &catalog),
        "opponent cannot decoy Mysterious Elf"
    );

    // After round end, Elf enters P2 graveyard and is NOT a medic candidate
    state.apply_action(PlayerAction::Pass, &catalog).unwrap();
    state.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert!(
        state
            .player(Side::P2)
            .graveyard
            .iter()
            .any(|c| c.def_id == U_MYSTERIOUS_ELF)
    );
    assert!(state.medic_candidate_indices(Side::P2, &catalog).is_empty());
}

#[test]
fn p09_decoy_legality_and_no_avenger() {
    let _fx = load_fixture_json("p09_decoy_legality_and_no_avenger.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Nilfgaard],
        [L_FOLTEST_CLEAR, L_EMHYR_RAIN],
        Side::P1,
        9,
    )
    .unwrap();

    // Only Hero + Token + Decoy placeholder on board => Decoy illegal
    let hero = state.alloc_instance(U_VERNON_ROCHE);
    let bdf = state.alloc_instance(T_BDF);
    let decoy_placeholder = state.alloc_instance(S_DECOY);
    state
        .board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .extend([hero, bdf, decoy_placeholder]);
    let decoy_in_hand = state.alloc_instance(S_DECOY);
    state.player_mut(Side::P1).hand.push(decoy_in_hand);
    assert!(!state.has_decoy_target(Side::P1, &catalog));
    assert!(
        state
            .apply_action(
                PlayerAction::PlayCard {
                    hand_index: 0,
                    row: None
                },
                &catalog
            )
            .is_err()
    );

    // Place Cow on P1 Ranged & enemy-played Prince Stennis on P1 Close
    let cow = state.alloc_instance(U_COW);
    let stennis = state.alloc_instance(U_PRINCE_STENNIS);
    state
        .board
        .row_mut(Side::P1, CombatRow::Ranged)
        .units
        .push(cow);
    state
        .board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(stennis);
    let decoy2 = state.alloc_instance(S_DECOY);
    state.player_mut(Side::P1).hand.push(decoy2);
    let p1_d1 = state.alloc_instance(U_REDANIAN_FOOT);
    let p1_d2 = state.alloc_instance(U_REDANIAN_FOOT);
    state.player_mut(Side::P1).deck.extend([p1_d1, p1_d2]);
    let p2_filler = state.alloc_instance(U_IMPERA_BRIGADE);
    state.player_mut(Side::P2).hand.push(p2_filler);

    // Decoy Cow back to hand => NO Avenger triggered now or next round!
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: None,
            },
            &catalog,
        )
        .unwrap();
    state
        .apply_action(
            PlayerAction::PickBoardTarget {
                owner: Side::P1,
                row: CombatRow::Ranged,
                slot: 0,
            },
            &catalog,
        )
        .unwrap();
    assert!(
        state
            .player(Side::P1)
            .hand
            .iter()
            .any(|c| c.def_id == U_COW)
    );
    assert!(state.player(Side::P1).pending_next_round_spawns.is_empty());
    assert_eq!(
        state
            .board
            .row(Side::P1, CombatRow::Close)
            .units
            .iter()
            .filter(|c| c.def_id == T_BDF)
            .count(),
        1,
        "no new BDF spawned from decoyed Cow"
    );

    // P2 passes; P1 decoys Stennis into hand, then plays Stennis onto P2's board and draws 2!
    state.apply_action(PlayerAction::Pass, &catalog).unwrap();
    let decoy_idx = state
        .player(Side::P1)
        .hand
        .iter()
        .position(|c| c.def_id == S_DECOY)
        .unwrap();
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: decoy_idx,
                row: None,
            },
            &catalog,
        )
        .unwrap();
    let stennis_slot = state
        .board
        .row(Side::P1, CombatRow::Close)
        .units
        .iter()
        .position(|c| c.def_id == U_PRINCE_STENNIS)
        .unwrap();
    state
        .apply_action(
            PlayerAction::PickBoardTarget {
                owner: Side::P1,
                row: CombatRow::Close,
                slot: stennis_slot,
            },
            &catalog,
        )
        .unwrap();
    let stennis_hand_idx = state
        .player(Side::P1)
        .hand
        .iter()
        .position(|c| c.def_id == U_PRINCE_STENNIS)
        .unwrap();
    let hand_before = state.player(Side::P1).hand.len();
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: stennis_hand_idx,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();
    assert_eq!(state.player(Side::P1).hand.len(), hand_before - 1 + 2);
    assert!(
        state
            .board
            .row(Side::P2, CombatRow::Close)
            .units
            .iter()
            .any(|c| c.def_id == U_PRINCE_STENNIS)
    );
}

#[test]
fn p10_medic_nested_chain() {
    let _fx = load_fixture_json("p10_medic_nested_chain.json");
    let catalog = build_test_catalog();
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_COMMANDER],
        Side::P1,
        10,
    )
    .unwrap();

    // Hand: Yennefer (Medic). Graveyard: Dun Banner Medic, Barclay Els (Agile), Prince Stennis (Spy)
    let yen = state.alloc_instance(U_YENNEFER);
    let medic2 = state.alloc_instance(U_DUN_BANNER_MEDIC);
    let barclay = state.alloc_instance(U_BARCLAY_ELS);
    let stennis = state.alloc_instance(U_PRINCE_STENNIS);
    let d1 = state.alloc_instance(U_REDANIAN_FOOT);
    let d2 = state.alloc_instance(U_REDANIAN_FOOT);
    let p2f = state.alloc_instance(U_FIEND);
    state.player_mut(Side::P1).hand.push(yen);
    state
        .player_mut(Side::P1)
        .graveyard
        .extend([medic2, barclay, stennis]);
    state.player_mut(Side::P1).deck.extend([d1, d2]);
    state.player_mut(Side::P2).hand.push(p2f);

    // 1. Play Yennefer -> ChooseMedicTarget (depth 1)
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Ranged),
            },
            &catalog,
        )
        .unwrap();
    assert!(matches!(
        state.pending_stack.last(),
        Some(PendingEffect::ChooseMedicTarget {
            side: Side::P1,
            chain_depth: 1
        })
    ));

    // 2. Revive Dun Banner Medic (grave index 0) -> ChooseMedicTarget (depth 2)
    state
        .apply_action(PlayerAction::PickGraveyard { index: 0 }, &catalog)
        .unwrap();
    assert!(matches!(
        state.pending_stack.last(),
        Some(PendingEffect::ChooseMedicTarget {
            side: Side::P1,
            chain_depth: 2
        })
    ));

    // 3. Revive Barclay Els (now grave index 0) -> ChooseAgileRow
    state
        .apply_action(PlayerAction::PickGraveyard { index: 0 }, &catalog)
        .unwrap();
    assert!(matches!(
        state.pending_stack.last(),
        Some(PendingEffect::ChooseAgileRow { side: Side::P1, .. })
    ));

    // 4. Pick Ranged row -> pending stack clears, turn passes to P2
    state
        .apply_action(
            PlayerAction::PickRow {
                row: CombatRow::Ranged,
            },
            &catalog,
        )
        .unwrap();
    assert!(state.pending_stack.is_empty());
    assert!(
        state
            .board
            .row(Side::P1, CombatRow::Ranged)
            .units
            .iter()
            .any(|c| c.def_id == U_BARCLAY_ELS)
    );
    assert_eq!(state.active_side, Side::P2);

    // Also verify Medic -> Spy revives onto opponent board and draws 2
    state.active_side = Side::P1;
    let birna = state.alloc_instance(U_BIRNA_BRAN);
    state.player_mut(Side::P1).hand.push(birna);
    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();
    state
        .apply_action(PlayerAction::PickGraveyard { index: 0 }, &catalog)
        .unwrap();
    assert_eq!(
        state.player(Side::P1).hand.len(),
        2,
        "revived spy drew 2 cards"
    );
    assert!(
        state
            .board
            .row(Side::P2, CombatRow::Close)
            .units
            .iter()
            .any(|c| c.def_id == U_PRINCE_STENNIS)
    );
}

#[test]
fn p11_medic_invader_randomization() {
    let _fx = load_fixture_json("p11_medic_invader_randomization.json");
    let catalog = build_test_catalog();

    // Active Invader of the North: P1 (NR) Medic revives automatically with no prompt
    let mut state = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Nilfgaard],
        [L_FOLTEST_CLEAR, L_EMHYR_INVADER],
        Side::P1,
        11,
    )
    .unwrap();
    let medic = state.alloc_instance(U_DUN_BANNER_MEDIC);
    let g1 = state.alloc_instance(U_BLUE_STRIPES);
    let g2 = state.alloc_instance(U_REDANIAN_FOOT);
    let p2f = state.alloc_instance(U_IMPERA_BRIGADE);
    state.player_mut(Side::P1).hand.push(medic);
    state.player_mut(Side::P1).graveyard.extend([g1, g2]);
    state.player_mut(Side::P2).hand.push(p2f);

    state
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Siege),
            },
            &catalog,
        )
        .unwrap();
    assert!(
        state.pending_stack.is_empty(),
        "Invader auto-revives without manual choice"
    );
    assert_eq!(state.player(Side::P1).graveyard.len(), 1);
    assert_eq!(state.board.row(Side::P1, CombatRow::Close).units.len(), 1);

    // Cancelled by White Flame: manual ChooseMedicTarget restored!
    let mut cancelled = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::Nilfgaard],
        [L_EMHYR_WHITE_FLAME, L_EMHYR_INVADER],
        Side::P1,
        11,
    )
    .unwrap();
    let m = cancelled.alloc_instance(U_ETOLIAN_MEDIC);
    let g = cancelled.alloc_instance(U_IMPERA_BRIGADE);
    cancelled.player_mut(Side::P1).hand.push(m);
    cancelled.player_mut(Side::P1).graveyard.push(g);
    cancelled
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Ranged),
            },
            &catalog,
        )
        .unwrap();
    assert!(matches!(
        cancelled.pending_stack.last(),
        Some(PendingEffect::ChooseMedicTarget { side: Side::P1, .. })
    ));
}

#[test]
fn p12_scorch_global_and_pirate_excludes_self() {
    let fx = load_fixture_json("p12_scorch_global_and_pirate_excludes_self.json");
    let catalog = build_test_catalog();

    // Part A: Special Scorch destroys tied max (6) on BOTH sides while hero (10) survives
    let mut s1 = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::Skellige],
        [L_EREDIN_COMMANDER, L_CRACH],
        Side::P1,
        12,
    )
    .unwrap();
    let fiend = s1.alloc_instance(U_FIEND);
    let draug = s1.alloc_instance(U_DRAUG);
    let archer = s1.alloc_instance(U_BROKVAR_ARCHER);
    let scorch = s1.alloc_instance(S_SCORCH);
    s1.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .extend([fiend, draug]);
    s1.board
        .row_mut(Side::P2, CombatRow::Ranged)
        .units
        .push(archer);
    s1.player_mut(Side::P1).hand.push(scorch);
    let p2f = s1.alloc_instance(U_MADMAN_LUGOS);
    s1.player_mut(Side::P2).hand.push(p2f);

    s1.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: None,
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(s1.board.row(Side::P1, CombatRow::Close).units.len(), 1);
    assert_eq!(
        s1.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        U_DRAUG
    );
    assert!(s1.board.row(Side::P2, CombatRow::Ranged).units.is_empty());

    // Part B: Clan Dimun Pirate (6) destroys own Archer (6) and enemy Fiend (6), NEVER itself!
    let mut s2 = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        12,
    )
    .unwrap();
    let own_archer = s2.alloc_instance(U_BROKVAR_ARCHER);
    let opp_fiend = s2.alloc_instance(U_FIEND);
    let opp_draug = s2.alloc_instance(U_DRAUG);
    let pirate = s2.alloc_instance(U_DIMUN_PIRATE);
    s2.board
        .row_mut(Side::P1, CombatRow::Ranged)
        .units
        .push(own_archer);
    s2.board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .extend([opp_fiend, opp_draug]);
    s2.player_mut(Side::P1).hand.push(pirate);
    let p2f2 = s2.alloc_instance(U_FIEND);
    s2.player_mut(Side::P2).hand.push(p2f2);

    s2.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Ranged),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(s2.board.row(Side::P1, CombatRow::Ranged).units.len(), 1);
    assert_eq!(
        s2.board.row(Side::P1, CombatRow::Ranged).units[0].def_id,
        U_DIMUN_PIRATE
    );
    assert_eq!(
        s2.player(Side::P1).graveyard.len() + s2.player(Side::P2).graveyard.len(),
        fx["expected"]["pirate_destroys_other_tied_max"]
            .as_u64()
            .unwrap() as usize
    );
}

#[test]
fn p13_row_scorch_threshold_counts_heroes() {
    let _fx = load_fixture_json("p13_row_scorch_threshold_counts_heroes.json");
    let catalog = build_test_catalog();

    // Enemy Close: Draug (10 Hero) + Blue Stripes (4) = 14 >= 10 -> Villen burns Blue Stripes, Draug survives
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::ScoiaTael, Faction::Monsters],
        [L_FRANCESCA_QUEEN, L_EREDIN_COMMANDER],
        Side::P1,
        13,
    )
    .unwrap();
    let draug = s.alloc_instance(U_DRAUG);
    let bs = s.alloc_instance(U_BLUE_STRIPES);
    let villen = s.alloc_instance(U_VILLEN);
    s.board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .extend([draug, bs]);
    s.player_mut(Side::P1).hand.push(villen);
    let p2f = s.alloc_instance(U_FIEND);
    s.player_mut(Side::P2).hand.push(p2f);

    assert_eq!(s.scores(&catalog).row(Side::P2, CombatRow::Close).total, 14);
    assert!(s.leader_unavailable_reason(Side::P1, &catalog).is_none());
    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(s.board.row(Side::P2, CombatRow::Close).units.len(), 1);
    assert_eq!(
        s.board.row(Side::P2, CombatRow::Close).units[0].def_id,
        U_DRAUG
    );

    // Below threshold (total 9): leader unavailable & Villen destroys nothing
    let mut s_low = MatchState::new_sandbox(
        &catalog,
        [Faction::ScoiaTael, Faction::Monsters],
        [L_FRANCESCA_QUEEN, L_EREDIN_COMMANDER],
        Side::P1,
        13,
    )
    .unwrap();
    let u5 = s_low.alloc_instance(U_MAHAKAMAN_DEFENDER);
    let u4 = s_low.alloc_instance(U_BLUE_STRIPES);
    let villen2 = s_low.alloc_instance(U_VILLEN);
    s_low
        .board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .extend([u5, u4]);
    s_low.player_mut(Side::P1).hand.push(villen2);
    let p2f2 = s_low.alloc_instance(U_FIEND);
    s_low.player_mut(Side::P2).hand.push(p2f2);
    assert_eq!(
        s_low.leader_unavailable_reason(Side::P1, &catalog),
        Some(LeaderUnavailableReason::EnemyRowBelowTen)
    );
    s_low
        .apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close),
            },
            &catalog,
        )
        .unwrap();
    assert_eq!(s_low.board.row(Side::P2, CombatRow::Close).units.len(), 2);
}

#[test]
fn p14_row_scorch_all_heroes_noop() {
    let _fx = load_fixture_json("p14_row_scorch_all_heroes_noop.json");
    let catalog = build_test_catalog();
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::ScoiaTael, Faction::Monsters],
        [L_FRANCESCA_QUEEN, L_EREDIN_COMMANDER],
        Side::P1,
        14,
    )
    .unwrap();
    let draug = s.alloc_instance(U_DRAUG);
    let villen = s.alloc_instance(U_VILLEN);
    s.board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .push(draug);
    s.player_mut(Side::P1).hand.push(villen);
    let p2f = s.alloc_instance(U_FIEND);
    s.player_mut(Side::P2).hand.push(p2f);

    assert_eq!(
        s.leader_unavailable_reason(Side::P1, &catalog),
        Some(LeaderUnavailableReason::EnemyRowOnlyHeroes)
    );
    assert!(!s.legal_actions(&catalog).contains(&PlayerAction::UseLeader));

    // Villen plays safely with no crash and Draug untouched
    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(s.board.row(Side::P2, CombatRow::Close).units.len(), 1);
    assert!(!s.player(Side::P1).leader_used);
}

#[test]
fn p15_berserker_mardroeme_slot_and_token() {
    let fx = load_fixture_json("p15_berserker_mardroeme_slot_and_token.json");
    let catalog = build_test_catalog();
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        15,
    )
    .unwrap();

    // Mardroeme on Close transforms Berserker -> Transformed Vildkaarl (14), original Berserker enters graveyard
    let berserker = s.alloc_instance(U_BERSERKER);
    let mard = s.alloc_instance(S_MARDROEME);
    let horn = s.alloc_instance(S_HORN);
    let ermion = s.alloc_instance(U_ERMION);
    let yb1 = s.alloc_instance(U_YOUNG_BERSERKER);
    let yb2 = s.alloc_instance(U_YOUNG_BERSERKER);
    s.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(berserker);
    s.board
        .row_mut(Side::P1, CombatRow::Ranged)
        .units
        .extend([yb1, yb2]);
    s.player_mut(Side::P1).hand.extend([mard, horn, ermion]);
    let p2f = s.alloc_instance(U_FIEND);
    s.player_mut(Side::P2).hand.push(p2f);

    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Close),
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(
        s.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        T_VILDKAARL
    );
    assert_eq!(
        u64::from(s.scores(&catalog).row(Side::P1, CombatRow::Close).total),
        fx["expected"]["transformed_vildkaarl_strength"]
            .as_u64()
            .unwrap()
    );
    assert!(
        s.player(Side::P1)
            .graveyard
            .iter()
            .any(|c| c.def_id == U_BERSERKER)
    );

    // Horn cannot be placed on Close row (occupied by Mardroeme)
    s.active_side = Side::P1;
    assert!(
        s.apply_action(
            PlayerAction::PlayCard {
                hand_index: 0,
                row: Some(CombatRow::Close)
            },
            &catalog
        )
        .is_err()
    );

    // Ermion transforms both Young Berserkers into bonded 16+16 bears AND leaves Ranged slot open for Horn!
    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 1,
            row: Some(CombatRow::Ranged),
        },
        &catalog,
    )
    .unwrap();
    assert!(s.board.row(Side::P1, CombatRow::Ranged).slot.is_none());
    let ranged = s.scores(&catalog).row(Side::P1, CombatRow::Ranged).clone();
    assert_eq!(
        u64::from(ranged.cards[0].final_strength),
        fx["expected"]["two_transformed_young_vildkaarl_each"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(ranged.cards[1].final_strength, 16);

    // Horn CAN be placed on Ermion's Ranged row
    s.active_side = Side::P1;
    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: Some(CombatRow::Ranged),
        },
        &catalog,
    )
    .unwrap();
    assert!(s.board.row(Side::P1, CombatRow::Ranged).slot.is_some());

    // Bear token cannot be decoyed
    assert!(!catalog.get(T_VILDKAARL).unwrap().is_decoy_target());

    // End round -> bears vanish (never enter graveyard!), original berserkers + mardroeme + horn are in graveyard
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert!(
        !s.player(Side::P1)
            .graveyard
            .iter()
            .any(|c| c.def_id == T_VILDKAARL || c.def_id == T_YOUNG_VILDKAARL)
    );
    assert_eq!(
        s.player(Side::P1)
            .graveyard
            .iter()
            .filter(|c| c.def_id == U_YOUNG_BERSERKER)
            .count(),
        2
    );
}

#[test]
fn p16_avenger_scorch_vs_round_end_and_discard() {
    let fx = load_fixture_json("p16_avenger_scorch_vs_round_end_and_discard.json");
    let catalog = build_test_catalog();

    // 1. Scorched Cow spawns BDF immediately on Close row (takes Close horn & weather, not burned by same scorch)
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::Skellige],
        [L_EREDIN_COMMANDER, L_CRACH],
        Side::P1,
        16,
    )
    .unwrap();
    let cow = s.alloc_instance(U_COW);
    let draug = s.alloc_instance(U_DRAUG);
    let scorch = s.alloc_instance(S_SCORCH);
    s.board.row_mut(Side::P1, CombatRow::Ranged).units.push(cow);
    s.board.row_mut(Side::P1, CombatRow::Close).slot = Some(RowSlot::LeaderHorn);
    s.board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .push(draug);
    s.player_mut(Side::P1).hand.push(scorch);
    let p2f = s.alloc_instance(U_MADMAN_LUGOS);
    s.player_mut(Side::P2).hand.push(p2f);

    s.apply_action(
        PlayerAction::PlayCard {
            hand_index: 0,
            row: None,
        },
        &catalog,
    )
    .unwrap();
    assert_eq!(
        s.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        T_BDF
    );
    assert_eq!(
        u64::from(s.scores(&catalog).row(Side::P1, CombatRow::Close).total),
        fx["expected"]["bdf_strength_with_close_horn"]
            .as_u64()
            .unwrap()
    );

    let frost = s.alloc_instance(W_FROST);
    s.board.weather.push(WeatherCard {
        instance: frost,
        owner: Side::P2,
        kind: WeatherKind::Frost,
    });
    assert_eq!(
        u64::from(s.scores(&catalog).row(Side::P1, CombatRow::Close).total),
        fx["expected"]["bdf_strength_with_close_horn_and_frost"]
            .as_u64()
            .unwrap()
    );

    // 2. Round-end cleanup of Kambi does NOT change frozen round score, spawns Hemdall (11 Hero) in Round 2
    let mut s2 = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::NorthernRealms],
        [L_CRACH, L_FOLTEST_CLEAR],
        Side::P1,
        16,
    )
    .unwrap();
    let kambi = s2.alloc_instance(U_KAMBI);
    let p1f = s2.alloc_instance(U_MADMAN_LUGOS);
    let p2f2 = s2.alloc_instance(U_REDANIAN_FOOT);
    s2.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(kambi);
    s2.player_mut(Side::P1).hand.push(p1f);
    s2.player_mut(Side::P2).hand.push(p2f2);

    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(
        s2.round_history[0].score_p1 as u64,
        fx["expected"]["round_end_frozen_score_unaffected"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(s2.round, 2);
    assert_eq!(
        s2.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        T_HEMDALL
    );
    assert_eq!(
        u64::from(s2.scores(&catalog).row(Side::P1, CombatRow::Close).total),
        fx["expected"]["hemdall_strength"].as_u64().unwrap()
    );

    // 3. Discarding Cow via Eredin: Destroyer of Worlds queues BDF for next round
    let mut s3 = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::NorthernRealms],
        [L_EREDIN_DESTROYER, L_FOLTEST_CLEAR],
        Side::P1,
        16,
    )
    .unwrap();
    let cow3 = s3.alloc_instance(U_COW);
    let f1 = s3.alloc_instance(U_FIEND);
    let deck_card = s3.alloc_instance(U_ARACHAS);
    let p2_c = s3.alloc_instance(U_REDANIAN_FOOT);
    s3.player_mut(Side::P1).hand.extend([cow3, f1]);
    s3.player_mut(Side::P1).deck.push(deck_card);
    s3.player_mut(Side::P2).hand.push(p2_c);

    s3.apply_action(PlayerAction::UseLeader, &catalog).unwrap();
    s3.apply_action(PlayerAction::PickDiscard { hand_index: 0 }, &catalog)
        .unwrap(); // discard Cow
    s3.apply_action(PlayerAction::PickDiscard { hand_index: 0 }, &catalog)
        .unwrap(); // discard Fiend
    s3.apply_action(PlayerAction::PickDeck { def_id: U_ARACHAS }, &catalog)
        .unwrap();
    assert!(
        s3.board.row(Side::P1, CombatRow::Close).units.is_empty(),
        "not spawned yet during round 1"
    );
    assert_eq!(s3.player(Side::P1).pending_next_round_spawns, vec![T_BDF]);
    s3.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s3.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s3.round, 2);
    assert_eq!(
        s3.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        T_BDF
    );
}

#[test]
fn p17_monsters_keep_filters_and_delays_avenger() {
    let _fx = load_fixture_json("p17_monsters_keep_filters_and_delays_avenger.json");
    let catalog = build_test_catalog();

    // Only Hero + Decoy on Monsters board -> nothing kept
    let mut s1 = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::NorthernRealms],
        [L_EREDIN_COMMANDER, L_FOLTEST_CLEAR],
        Side::P1,
        17,
    )
    .unwrap();
    let draug = s1.alloc_instance(U_DRAUG);
    let decoy = s1.alloc_instance(S_DECOY);
    let p1f = s1.alloc_instance(U_FIEND);
    let p2f = s1.alloc_instance(U_REDANIAN_FOOT);
    s1.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .extend([draug, decoy]);
    s1.player_mut(Side::P1).hand.push(p1f);
    s1.player_mut(Side::P2).hand.push(p2f);
    s1.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s1.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert!(s1.board.row(Side::P1, CombatRow::Close).units.is_empty());

    // Only Cow on Monsters board -> Monsters keeps Cow and Avenger does NOT trigger!
    let mut s2 = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::NorthernRealms],
        [L_EREDIN_COMMANDER, L_FOLTEST_CLEAR],
        Side::P1,
        17,
    )
    .unwrap();
    let cow = s2.alloc_instance(U_COW);
    let p1f2 = s2.alloc_instance(U_FIEND);
    let p2f2 = s2.alloc_instance(U_REDANIAN_FOOT);
    s2.board
        .row_mut(Side::P1, CombatRow::Ranged)
        .units
        .push(cow);
    s2.player_mut(Side::P1).hand.push(p1f2);
    s2.player_mut(Side::P2).hand.push(p2f2);
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s2.board.row(Side::P1, CombatRow::Ranged).units.len(), 1);
    assert_eq!(
        s2.board.row(Side::P1, CombatRow::Ranged).units[0].def_id,
        U_COW
    );
    assert!(
        s2.board.row(Side::P1, CombatRow::Close).units.is_empty(),
        "kept Cow did not spawn BDF"
    );

    // Non-hero Spy or BDF on Monsters board IS eligible to be kept
    assert!(
        catalog
            .get(U_PRINCE_STENNIS)
            .unwrap()
            .is_monsters_keep_candidate()
    );
    assert!(catalog.get(T_BDF).unwrap().is_monsters_keep_candidate());
}

#[test]
fn p18_nilfgaard_tie_and_mirror_tie() {
    let _fx = load_fixture_json("p18_nilfgaard_tie_and_mirror_tie.json");
    let catalog = build_test_catalog();

    // Single Nilfgaard wins tie (gems [2, 1])
    let mut s1 = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::NorthernRealms],
        [L_EMHYR_RAIN, L_FOLTEST_CLEAR],
        Side::P1,
        18,
    )
    .unwrap();
    let p1f = s1.alloc_instance(U_IMPERA_BRIGADE);
    let p2f = s1.alloc_instance(U_REDANIAN_FOOT);
    s1.player_mut(Side::P1).hand.push(p1f);
    s1.player_mut(Side::P2).hand.push(p2f);
    s1.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s1.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s1.round_history[0].winner, RoundWinner::P1);
    assert_eq!([s1.player(Side::P1).gems, s1.player(Side::P2).gems], [2, 1]);

    // Nilfgaard mirror tie -> true Draw (gems [1, 1])
    let mut s2 = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::Nilfgaard],
        [L_EMHYR_RAIN, L_EMHYR_RAIN],
        Side::P1,
        18,
    )
    .unwrap();
    let p1f2 = s2.alloc_instance(U_IMPERA_BRIGADE);
    let p2f2 = s2.alloc_instance(U_IMPERA_BRIGADE);
    s2.player_mut(Side::P1).hand.push(p1f2);
    s2.player_mut(Side::P2).hand.push(p2f2);
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s2.round_history[0].winner, RoundWinner::Draw);
    assert_eq!([s2.player(Side::P1).gems, s2.player(Side::P2).gems], [1, 1]);
}

#[test]
fn p19_northern_realms_draw_timing() {
    let _fx = load_fixture_json("p19_northern_realms_draw_timing.json");
    let catalog = build_test_catalog();

    // Win R1 with cards in deck -> draws 1
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_COMMANDER],
        Side::P1,
        19,
    )
    .unwrap();
    let u = s.alloc_instance(U_VERNON_ROCHE);
    let d1 = s.alloc_instance(U_REDANIAN_FOOT);
    let d2 = s.alloc_instance(U_BLUE_STRIPES);
    let p1f = s.alloc_instance(U_REDANIAN_FOOT);
    let p2f = s.alloc_instance(U_FIEND);
    s.board.row_mut(Side::P1, CombatRow::Close).units.push(u);
    s.player_mut(Side::P1).hand.push(p1f);
    s.player_mut(Side::P1).deck.extend([d1, d2]);
    s.player_mut(Side::P2).hand.push(p2f);
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(
        s.player(Side::P1).hand.len(),
        2,
        "NR drew 1 after winning R1"
    );

    // Win R2 (2:0 match end) -> does NOT draw (Step 2 short-circuit!)
    let u2 = s.alloc_instance(U_VERNON_ROCHE);
    s.board.row_mut(Side::P1, CombatRow::Close).units.push(u2);
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(
        s.phase,
        MatchPhase::Finished(MatchOutcome::Winner(Side::P1))
    );
    assert_eq!(
        s.player(Side::P1).hand.len(),
        2,
        "no draw on match-ending win"
    );
    assert_eq!(s.player(Side::P1).deck.len(), 1);

    // Tied round -> NR does NOT draw
    let mut s_tie = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_COMMANDER],
        Side::P1,
        19,
    )
    .unwrap();
    let td = s_tie.alloc_instance(U_REDANIAN_FOOT);
    let p1h = s_tie.alloc_instance(U_REDANIAN_FOOT);
    let p2h = s_tie.alloc_instance(U_FIEND);
    s_tie.player_mut(Side::P1).deck.push(td);
    s_tie.player_mut(Side::P1).hand.push(p1h);
    s_tie.player_mut(Side::P2).hand.push(p2h);
    s_tie.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s_tie.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s_tie.player(Side::P1).hand.len(), 1, "no NR draw on tie");

    // Empty deck on win -> safe skip without panic
    let mut s_empty = MatchState::new_sandbox(
        &catalog,
        [Faction::NorthernRealms, Faction::Monsters],
        [L_FOLTEST_CLEAR, L_EREDIN_COMMANDER],
        Side::P1,
        19,
    )
    .unwrap();
    let w = s_empty.alloc_instance(U_VERNON_ROCHE);
    let p1h2 = s_empty.alloc_instance(U_REDANIAN_FOOT);
    let p2h2 = s_empty.alloc_instance(U_FIEND);
    s_empty
        .board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(w);
    s_empty.player_mut(Side::P1).hand.push(p1h2);
    s_empty.player_mut(Side::P2).hand.push(p2h2);
    s_empty.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s_empty.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(
        s_empty.player(Side::P1).hand.len(),
        1,
        "empty deck safely skipped"
    );
}

#[test]
fn p20_scoiatael_first_turn_and_mirror() {
    let _fx = load_fixture_json("p20_scoiatael_first_turn_and_mirror.json");
    let catalog = build_test_catalog();

    let st_deck = DeckList {
        faction: Faction::ScoiaTael,
        leader: L_FRANCESCA_FROST,
        cards: vec![U_MAHAKAMAN_DEFENDER; 22],
    };
    let nr_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_FOLTEST_CLEAR,
        cards: vec![U_REDANIAN_FOOT; 22],
    };

    // Single Scoia'tael -> ScoiaTaelFirstTurn on top of pending_stack
    let mut single = MatchState::new(&catalog, [st_deck.clone(), nr_deck], 20).unwrap();
    assert!(matches!(
        single.pending_stack.last(),
        Some(PendingEffect::ScoiaTaelFirstTurn { chooser: Side::P1 })
    ));
    single
        .apply_action(
            PlayerAction::ChooseFirstTurn { starter: Side::P2 },
            &catalog,
        )
        .unwrap();
    assert_eq!(single.round_starter, Side::P2);

    // Mirror Scoia'tael -> skips ScoiaTaelFirstTurn straight to Mulligan
    let mirror = MatchState::new(&catalog, [st_deck.clone(), st_deck], 20).unwrap();
    assert!(matches!(
        mirror.pending_stack.last(),
        Some(PendingEffect::Mulligan { side: Side::P1, .. })
    ));
}

#[test]
fn p21_skellige_r3_revive_and_crach() {
    let _fx = load_fixture_json("p21_skellige_r3_revive_and_crach.json");
    let catalog = build_test_catalog();

    // Enter Round 3 with mixed graveyard: Hero, Spy, Decoy, Lugos, Brokvar Archer -> revives ONLY Lugos + Archer
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        21,
    )
    .unwrap();
    s.round = 2;
    s.player_mut(Side::P1).gems = 1;
    s.player_mut(Side::P2).gems = 2;
    let hero = s.alloc_instance(U_ERMION);
    let spy = s.alloc_instance(U_PRINCE_STENNIS);
    let decoy = s.alloc_instance(S_DECOY);
    let lugos = s.alloc_instance(U_MADMAN_LUGOS);
    let archer = s.alloc_instance(U_BROKVAR_ARCHER);
    s.player_mut(Side::P1)
        .graveyard
        .extend([hero, spy, decoy, lugos, archer]);
    // P1 wins R2 so match enters R3 (gems [1, 1])
    let win_unit = s.alloc_instance(U_VERNON_ROCHE);
    s.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(win_unit);
    let p1f = s.alloc_instance(U_BROKVAR_ARCHER);
    let p2f = s.alloc_instance(U_FIEND);
    s.player_mut(Side::P1).hand.push(p1f);
    s.player_mut(Side::P2).hand.push(p2f);

    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s.round, 3);
    assert_eq!(s.board.row(Side::P1, CombatRow::Close).units.len(), 1);
    assert_eq!(s.board.row(Side::P1, CombatRow::Ranged).units.len(), 1);
    assert_eq!(
        s.board.row(Side::P1, CombatRow::Close).units[0].def_id,
        U_MADMAN_LUGOS
    );
    assert_eq!(
        s.board.row(Side::P1, CombatRow::Ranged).units[0].def_id,
        U_BROKVAR_ARCHER
    );

    // Crach an Craite shuffles both graveyards back into decks -> R3 revives 0
    let mut s2 = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_CRACH, L_EREDIN_COMMANDER],
        Side::P1,
        21,
    )
    .unwrap();
    s2.round = 2;
    s2.player_mut(Side::P1).gems = 1;
    s2.player_mut(Side::P2).gems = 2;
    let g_unit = s2.alloc_instance(U_MADMAN_LUGOS);
    s2.player_mut(Side::P1).graveyard.push(g_unit);
    let win_h = s2.alloc_instance(U_VERNON_ROCHE);
    s2.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(win_h);
    let p1f2 = s2.alloc_instance(U_BROKVAR_ARCHER);
    let p2f2 = s2.alloc_instance(U_FIEND);
    s2.player_mut(Side::P1).hand.push(p1f2);
    s2.player_mut(Side::P2).hand.push(p2f2);

    s2.apply_action(PlayerAction::UseLeader, &catalog).unwrap();
    assert!(s2.player(Side::P1).graveyard.is_empty());
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    s2.apply_action(PlayerAction::Pass, &catalog).unwrap();
    assert_eq!(s2.round, 3);
    assert_eq!(s2.scores(&catalog).side_total(Side::P1), 0);
}

#[test]
fn p22_king_bran_and_skellige_storm() {
    let fx = load_fixture_json("p22_king_bran_and_skellige_storm.json");
    let catalog = build_test_catalog();

    // Skellige Storm hits Ranged & Siege (not Close)
    assert!(!WeatherKind::SkelligeStorm.affects_row(CombatRow::Close));
    assert!(WeatherKind::SkelligeStorm.affects_row(CombatRow::Ranged));
    assert!(WeatherKind::SkelligeStorm.affects_row(CombatRow::Siege));

    // King Bran under Frost: Olaf(12->6), Lugos(6->3 +1 = 4), Birna(2->1 +1 = 2), Kambi(0->0 +1 = 1)
    let mut s = MatchState::new_sandbox(
        &catalog,
        [Faction::Skellige, Faction::Monsters],
        [L_KING_BRAN, L_EREDIN_COMMANDER],
        Side::P1,
        22,
    )
    .unwrap();
    let olaf = s.alloc_instance(U_OLAF);
    let lugos = s.alloc_instance(U_MADMAN_LUGOS);
    let birna = s.alloc_instance(U_BIRNA_BRAN);
    let kambi = s.alloc_instance(U_KAMBI);
    let opp_fiend = s.alloc_instance(U_FIEND);
    let frost = s.alloc_instance(W_FROST);
    s.board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .extend([olaf, lugos, birna, kambi]);
    s.board
        .row_mut(Side::P2, CombatRow::Close)
        .units
        .push(opp_fiend);
    s.board.weather.push(WeatherCard {
        instance: frost,
        owner: Side::P2,
        kind: WeatherKind::Frost,
    });

    let sc = s.scores(&catalog);
    let actual: Vec<u64> = sc
        .row(Side::P1, CombatRow::Close)
        .cards
        .iter()
        .map(|c| u64::from(c.final_strength))
        .collect();
    let expected: Vec<u64> = fx["expected"]["king_bran_frost_row_with_olaf_morale"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(
        sc.row(Side::P2, CombatRow::Close).cards[0].final_strength,
        1
    );

    // Cancelled by White Flame -> [1, 2, 2, 1]
    s.player_mut(Side::P1).leader_disabled = true;
    let sc2 = s.scores(&catalog);
    let actual2: Vec<u64> = sc2
        .row(Side::P1, CombatRow::Close)
        .cards
        .iter()
        .map(|c| u64::from(c.final_strength))
        .collect();
    let expected2: Vec<u64> = fx["expected"]["white_flame_cancelled_row"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(actual2, expected2);
}

#[test]
fn p23_eredin_destroyer_hope_and_white_flame() {
    let fx = load_fixture_json("p23_eredin_destroyer_hope_and_white_flame.json");
    let catalog = build_test_catalog();

    // 1. Eredin: Destroyer of Worlds unavailable with hand < 2 or empty deck
    let mut s_dest = MatchState::new_sandbox(
        &catalog,
        [Faction::Monsters, Faction::NorthernRealms],
        [L_EREDIN_DESTROYER, L_FOLTEST_CLEAR],
        Side::P1,
        23,
    )
    .unwrap();
    let f1 = s_dest.alloc_instance(U_FIEND);
    s_dest.player_mut(Side::P1).hand.push(f1);
    assert_eq!(
        s_dest.leader_unavailable_reason(Side::P1, &catalog),
        Some(LeaderUnavailableReason::InsufficientHandOrDeckForDestroyer)
    );

    // 2. Francesca: Hope of the Aen Seidhe judges individual strength gain (Olgierd test from gwent-legacy)
    let mut s_hope = MatchState::new_sandbox(
        &catalog,
        [Faction::ScoiaTael, Faction::Monsters],
        [L_FRANCESCA_HOPE, L_EREDIN_COMMANDER],
        Side::P1,
        23,
    )
    .unwrap();
    let olgierd = s_hope.alloc_instance(U_OLGIERD);
    let a1 = s_hope.alloc_instance(U_DOL_BLATHANNA_ARCHER);
    let a2 = s_hope.alloc_instance(U_DOL_BLATHANNA_ARCHER);
    s_hope
        .board
        .row_mut(Side::P1, CombatRow::Close)
        .units
        .push(olgierd);
    s_hope
        .board
        .row_mut(Side::P1, CombatRow::Ranged)
        .units
        .extend([a1, a2]);
    // Moving Olgierd to Ranged helps archers (+2 total) but Olgierd himself stays 6 -> NoAgileGain!
    assert_eq!(
        s_hope.leader_unavailable_reason(Side::P1, &catalog),
        Some(LeaderUnavailableReason::NoAgileGain)
    );
    // Add Frost on Close + 6 defenders: moving Olgierd helps himself (1 -> 6) even though side loses morale!
    for _ in 0..6 {
        let d = s_hope.alloc_instance(U_MAHAKAMAN_DEFENDER);
        s_hope
            .board
            .row_mut(Side::P1, CombatRow::Close)
            .units
            .push(d);
    }
    let frost = s_hope.alloc_instance(W_FROST);
    s_hope.board.weather.push(WeatherCard {
        instance: frost,
        owner: Side::P2,
        kind: WeatherKind::Frost,
    });
    let p2f = s_hope.alloc_instance(U_FIEND);
    s_hope.player_mut(Side::P2).hand.push(p2f);
    assert!(
        s_hope
            .leader_unavailable_reason(Side::P1, &catalog)
            .is_none()
    );
    s_hope
        .apply_action(PlayerAction::UseLeader, &catalog)
        .unwrap();
    assert!(
        s_hope
            .board
            .row(Side::P1, CombatRow::Ranged)
            .units
            .iter()
            .any(|c| c.def_id == U_OLGIERD)
    );

    // 3. White Flame cancels Francesca: Daisy of the Valley's 11th starting card (draws only 10!)
    let st_deck = DeckList {
        faction: Faction::ScoiaTael,
        leader: L_FRANCESCA_DAISY,
        cards: vec![U_MAHAKAMAN_DEFENDER; 22],
    };
    let ng_deck = DeckList {
        faction: Faction::Nilfgaard,
        leader: L_EMHYR_WHITE_FLAME,
        cards: vec![U_IMPERA_BRIGADE; 22],
    };
    let m = MatchState::new(&catalog, [st_deck.clone(), ng_deck], 23).unwrap();
    assert_eq!(
        m.player(Side::P1).hand.len() as u64,
        fx["expected"]["white_flame_cancels_daisy_11th_card"]
            .as_u64()
            .unwrap()
    );
    assert!(m.player(Side::P1).leader_disabled);

    // Without White Flame, Daisy draws 11
    let nr_deck = DeckList {
        faction: Faction::NorthernRealms,
        leader: L_FOLTEST_CLEAR,
        cards: vec![U_REDANIAN_FOOT; 22],
    };
    let m_ok = MatchState::new(&catalog, [st_deck, nr_deck], 23).unwrap();
    assert_eq!(m_ok.player(Side::P1).hand.len(), 11);
}

#[test]
fn p24_bot_view_zero_leak_invariant() {
    let _fx = load_fixture_json("p24_bot_view_zero_leak_invariant.json");
    let catalog = build_test_catalog();

    // Two states differing ONLY in P2 hidden hand cards, P1 deck order, and RNG seed
    let mut s_a = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::NorthernRealms],
        [L_EMHYR_EMPEROR, L_FOLTEST_CLEAR],
        Side::P1,
        100,
    )
    .unwrap();
    let mut s_b = MatchState::new_sandbox(
        &catalog,
        [Faction::Nilfgaard, Faction::NorthernRealms],
        [L_EMHYR_EMPEROR, L_FOLTEST_CLEAR],
        Side::P1,
        99999,
    )
    .unwrap();

    // Same P1 hand
    let p1_h_a = s_a.alloc_instance(U_IMPERA_BRIGADE);
    let p1_h_b = s_b.alloc_instance(U_IMPERA_BRIGADE);
    s_a.player_mut(Side::P1).hand.push(p1_h_a);
    s_b.player_mut(Side::P1).hand.push(p1_h_b);

    // Same P1 deck multiset in OPPOSITE order!
    let d1_a = s_a.alloc_instance(U_IMPERA_BRIGADE);
    let d2_a = s_a.alloc_instance(U_ETOLIAN_MEDIC);
    s_a.player_mut(Side::P1).deck.extend([d1_a, d2_a]);
    let d1_b = s_b.alloc_instance(U_ETOLIAN_MEDIC);
    let d2_b = s_b.alloc_instance(U_IMPERA_BRIGADE);
    s_b.player_mut(Side::P1).deck.extend([d1_b, d2_b]);

    // DIFFERENT hidden P2 hands of same length (4)
    for id in [
        U_VERNON_ROCHE,
        U_PRINCE_STENNIS,
        U_BLUE_STRIPES,
        U_REDANIAN_FOOT,
    ] {
        let c = s_a.alloc_instance(id);
        s_a.player_mut(Side::P2).hand.push(c);
    }
    for id in [U_DUN_BANNER_MEDIC, U_KAEDWENI_EXPERT, U_COW, U_DANDELION] {
        let c = s_b.alloc_instance(id);
        s_b.player_mut(Side::P2).hand.push(c);
    }

    let view_a = s_a.bot_view(Side::P1, &catalog);
    let view_b = s_b.bot_view(Side::P1, &catalog);
    assert_eq!(
        view_a, view_b,
        "BotView must be 100% invariant to deck order, hidden opp hand, and RNG seed"
    );

    let json_a = serde_json::to_string(&view_a).unwrap();
    BotView::validate_zero_leak_json(&json_a).expect("BotView JSON must pass zero-leak check");

    // Masked GWPos round-trips and strictly rejects Full GWPos
    let masked_str = GWPos::from_bot_view(&view_a).to_string();
    let parsed_view = GWPos::parse_masked_strict(&masked_str).unwrap();
    assert_eq!(parsed_view, view_a);
    let full_str = GWPos::from_match_state(&s_a).to_string();
    assert!(GWPos::parse_masked_strict(&full_str).is_err());

    // After Emhyr: Emperor of Nilfgaard reveals 3 cards, ONLY those 3 appear in opp_known_hand (4th remains hidden!)
    s_a.apply_action(PlayerAction::UseLeader, &catalog).unwrap();
    let view_during_ack = s_a.bot_view(Side::P1, &catalog);
    let json_ack = serde_json::to_string(&view_during_ack).unwrap();
    BotView::validate_zero_leak_json(&json_ack).unwrap();
    assert_eq!(view_during_ack.opp_known_hand.len(), 3);
    assert_eq!(view_during_ack.opp_hand_count, 4);
    // Opponent's view during P1's AcknowledgeRevealedHand does NOT see private details
    let opp_view = s_a.bot_view(Side::P2, &catalog);
    BotView::validate_zero_leak_json(&serde_json::to_string(&opp_view).unwrap()).unwrap();
    assert!(opp_view.opp_known_hand.is_empty());
}
