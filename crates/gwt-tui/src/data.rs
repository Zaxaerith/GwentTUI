// SPDX-License-Identifier: GPL-3.0-only
//! Embedded Witcher 3 Gwent data catalogs (`cards.v1.json`, `world.v1.json`,
//! `puzzles.v1.json`, `tutorials.v1.json`, `i18n.v1.json`) with optional
//! `--assets-dir` overrides, full `PuzzleDef`/`TutorialLessonDef` parsers (`docs/05 §5`),
//! and 4-language (`zh-CN`, `zh-TW`, `en`, `ja`) localization helpers.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use gwt_ai::{CoachRating, CoachTag};
pub use gwt_core::Locale;
use gwt_core::{
    AchievementId, ArtStyle, CardAbility, CardCatalog, CardDef, CardDefId, CardKind, CareerState,
    CombatRow, DeckList, Expansion, Faction, I18N_SCHEMA_VERSION, I18nCatalog, Inventory,
    LeaderAbility, LeaderUnavailableReason, MapAnchor, MatchState, NpcDef, NpcDifficulty, NpcRole,
    PlayerAction, PuzzleDef, PuzzleGoal, RandomPoolKind, RegionDef, RowSlot, RowSlotKind,
    SettlementDef, ShopOffer, Side, TournamentDef, TournamentId, TournamentRoundDef,
    TutorialLessonDef, TutorialStepDef, UnlockRule, WORLD_SCHEMA_VERSION, WeatherCard, WeatherKind,
    WorldCatalog,
};
use serde::Deserialize;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const EMBEDDED_CARDS_JSON: &str = include_str!("../../../assets/data/cards.v1.json");
const EMBEDDED_WORLD_JSON: &str = include_str!("../../../assets/data/world.v1.json");
const EMBEDDED_PUZZLES_JSON: &str = include_str!("../../../assets/data/puzzles.v1.json");
const EMBEDDED_TUTORIALS_JSON: &str = include_str!("../../../assets/data/tutorials.v1.json");
const EMBEDDED_BANTER_JSON: &str = include_str!("../../../assets/data/banter.v1.json");
const EMBEDDED_I18N_JSON: &str = include_str!("../../../assets/i18n/i18n.v1.json");

#[inline]
pub const fn pick4(
    locale: Locale,
    zh_cn: &'static str,
    zh_tw: &'static str,
    en: &'static str,
    ja: &'static str,
) -> &'static str {
    match locale {
        Locale::ZhCn => zh_cn,
        Locale::ZhTw => zh_tw,
        Locale::En => en,
        Locale::Ja => ja,
    }
}

pub const fn locale_next(locale: Locale) -> Locale {
    match locale {
        Locale::ZhCn => Locale::ZhTw,
        Locale::ZhTw => Locale::En,
        Locale::En => Locale::Ja,
        Locale::Ja => Locale::ZhCn,
    }
}

pub const fn locale_prev(locale: Locale) -> Locale {
    match locale {
        Locale::ZhCn => Locale::Ja,
        Locale::ZhTw => Locale::ZhCn,
        Locale::En => Locale::ZhTw,
        Locale::Ja => Locale::En,
    }
}

pub const fn locale_label(locale: Locale) -> &'static str {
    match locale {
        Locale::ZhCn => "简体中文 (zh-CN)",
        Locale::ZhTw => "繁體中文 (zh-TW)",
        Locale::En => "English (en)",
        Locale::Ja => "日本語 (ja)",
    }
}

pub fn locale_from_cli(raw: &str) -> Option<Locale> {
    raw.parse::<Locale>().ok()
}

/// Curated Quick Match deck preset loaded from `world.v1.json`.
#[derive(Debug, Clone)]
pub struct QuickMatchPreset {
    #[allow(dead_code)]
    pub id: String,
    pub name_key: String,
    pub desc_key: String,
    pub deck: DeckList,
}

/// Chapter grouping metadata for the Tutorial lobby (`5 lessons / 16 drills`).
#[derive(Debug, Clone)]
pub struct TutorialChapterMeta {
    pub chapter: u8,
    pub title_key: String,
    pub summary_key: String,
}

/// Tavern banter i18n keys for a canonical named NPC (`assets/data/banter.v1.json`).
#[derive(Debug, Clone, Deserialize)]
pub struct NpcBanter {
    pub npc_id: String,
    pub opening_key: String,
    pub win_key: String,
    pub lose_key: String,
}

/// Resolved localized tavern banter lines for a named NPC.
#[derive(Debug, Clone)]
pub struct NpcBanterLines<'a> {
    pub npc_name: &'a str,
    pub opening: &'a str,
    pub npc_win: &'a str,
    pub npc_lose: &'a str,
}

pub struct Data {
    pub catalog: CardCatalog,
    pub world: WorldCatalog,
    pub i18n: I18nCatalog,
    pub presets: Vec<QuickMatchPreset>,
    pub starter_deck: DeckList,
    pub starter_inventory: Inventory,
    pub puzzles: Vec<PuzzleDef>,
    pub tutorials: Vec<TutorialLessonDef>,
    pub tutorial_chapters: Vec<TutorialChapterMeta>,
    pub banter: BTreeMap<String, NpcBanter>,
}

impl Data {
    pub fn load(assets_dir: Option<&Path>) -> Result<Self> {
        let cards_json = read_override(assets_dir, "data/cards.v1.json", EMBEDDED_CARDS_JSON)?;
        let world_json = read_override(assets_dir, "data/world.v1.json", EMBEDDED_WORLD_JSON)?;
        let puzzles_json =
            read_override(assets_dir, "data/puzzles.v1.json", EMBEDDED_PUZZLES_JSON)?;
        let tutorials_json = read_override(
            assets_dir,
            "data/tutorials.v1.json",
            EMBEDDED_TUTORIALS_JSON,
        )?;
        let banter_json = read_override(assets_dir, "data/banter.v1.json", EMBEDDED_BANTER_JSON)?;
        let i18n_json = read_override(assets_dir, "i18n/i18n.v1.json", EMBEDDED_I18N_JSON)?;

        let catalog = parse_cards_catalog(&cards_json)?;
        let i18n = parse_i18n_catalog(&i18n_json)?;
        let (world, presets, starter_deck, starter_inventory) =
            parse_world_bundle(&world_json, &catalog)?;
        let puzzles = parse_puzzles_catalog(&puzzles_json, &catalog)?;
        let (tutorials, tutorial_chapters) = parse_tutorials_catalog(&tutorials_json, &catalog)?;
        let banter = parse_banter_catalog(&banter_json)?;

        Ok(Self {
            catalog,
            world,
            i18n,
            presets,
            starter_deck,
            starter_inventory,
            puzzles,
            tutorials,
            tutorial_chapters,
            banter,
        })
    }

    pub fn npc_banter(&self, locale: Locale, npc_id: &str) -> Option<NpcBanterLines<'_>> {
        let entry = self.banter.get(npc_id)?;
        let npc_name = self
            .world
            .npc(npc_id)
            .map(|n| self.tr(locale, &n.name_key))
            .unwrap_or(entry.npc_id.as_str());
        Some(NpcBanterLines {
            npc_name,
            opening: self.tr(locale, &entry.opening_key),
            npc_win: self.tr(locale, &entry.win_key),
            npc_lose: self.tr(locale, &entry.lose_key),
        })
    }

    pub fn tr(&self, locale: Locale, key: &str) -> &str {
        self.i18n.get_locale(locale, key).unwrap_or_else(|| {
            pick4(
                locale,
                "文本缺失",
                "文字缺失",
                "Text unavailable",
                "テキスト未登録",
            )
        })
    }

    pub fn card_name(&self, locale: Locale, def: &CardDef) -> String {
        let key = format!("card.{}.name", def.slug);
        self.i18n
            .get_locale(locale, &key)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| humanize_slug(&def.slug))
    }

    pub fn card_name_by_id(&self, locale: Locale, id: CardDefId) -> String {
        self.catalog
            .get(id)
            .map(|def| self.card_name(locale, def))
            .unwrap_or_else(|| format!("Card #{id}"))
    }

    pub fn card_ability_desc(&self, locale: Locale, def: &CardDef) -> String {
        let key = format!("card.{}.ability", def.slug);
        self.i18n
            .get_locale(locale, &key)
            .map(ToOwned::to_owned)
            .unwrap_or_default()
    }

    pub fn faction_name(&self, locale: Locale, faction: Faction) -> String {
        let key = match faction {
            Faction::NorthernRealms => "faction.northern_realms.name",
            Faction::Nilfgaard => "faction.nilfgaard.name",
            Faction::ScoiaTael => "faction.scoiatael.name",
            Faction::Monsters => "faction.monsters.name",
            Faction::Skellige => "faction.skellige.name",
            Faction::Neutral => "faction.neutral.name",
        };
        self.i18n
            .get_locale(locale, key)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| faction.to_string())
    }

    pub fn faction_passive(&self, locale: Locale, faction: Faction) -> String {
        let key = match faction {
            Faction::NorthernRealms => "faction.northern_realms.passive",
            Faction::Nilfgaard => "faction.nilfgaard.passive",
            Faction::ScoiaTael => "faction.scoiatael.passive",
            Faction::Monsters => "faction.monsters.passive",
            Faction::Skellige => "faction.skellige.passive",
            Faction::Neutral => "faction.neutral.passive",
        };
        self.i18n
            .get_locale(locale, key)
            .map(ToOwned::to_owned)
            .unwrap_or_default()
    }

    pub fn row_name(&self, locale: Locale, row: CombatRow) -> String {
        let key = match row {
            CombatRow::Close => "ui.row.close",
            CombatRow::Ranged => "ui.row.ranged",
            CombatRow::Siege => "ui.row.siege",
        };
        self.i18n
            .get_locale(locale, key)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match row {
                CombatRow::Close => "Close".into(),
                CombatRow::Ranged => "Ranged".into(),
                CombatRow::Siege => "Siege".into(),
            })
    }

    pub fn weather_name(&self, locale: Locale, kind: WeatherKind) -> String {
        let key = match kind {
            WeatherKind::Frost => "ui.weather.frost",
            WeatherKind::Fog => "ui.weather.fog",
            WeatherKind::Rain => "ui.weather.rain",
            WeatherKind::SkelligeStorm => "ui.weather.skellige_storm",
            WeatherKind::Clear => "ui.weather.clear",
        };
        self.i18n
            .get_locale(locale, key)
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match kind {
                WeatherKind::Frost => "Frost".into(),
                WeatherKind::Fog => "Fog".into(),
                WeatherKind::Rain => "Rain".into(),
                WeatherKind::SkelligeStorm => "Skellige Storm".into(),
                WeatherKind::Clear => "Clear".into(),
            })
    }

    pub fn leader_unavailable_text(
        &self,
        locale: Locale,
        reason: LeaderUnavailableReason,
    ) -> &'static str {
        match reason {
            LeaderUnavailableReason::AlreadyUsed => {
                pick4(locale, "已使用", "已使用", "Already used", "使用済み")
            }
            LeaderUnavailableReason::DisabledByWhiteFlame => pick4(
                locale,
                "被白色火焰禁用",
                "被白色火焰禁用",
                "Cancelled by White Flame",
                "白い炎により無効",
            ),
            LeaderUnavailableReason::PassiveAbility => pick4(
                locale,
                "被动生效",
                "被動生效",
                "Passive ability",
                "常時発動",
            ),
            LeaderUnavailableReason::NotYourTurn => pick4(
                locale,
                "非己方回合",
                "非己方回合",
                "Not your turn",
                "相手ターン",
            ),
            LeaderUnavailableReason::PendingChoiceActive => pick4(
                locale,
                "待完成选择",
                "待完成選擇",
                "Resolve choice first",
                "選択処理中",
            ),
            LeaderUnavailableReason::MatchNotInPlay => {
                pick4(locale, "非对局阶段", "非對局階段", "Not in play", "対戦外")
            }
            LeaderUnavailableReason::NoMatchingWeatherInDeck => pick4(
                locale,
                "牌库无对应天气",
                "牌庫無對應天氣",
                "No matching weather in deck",
                "山札に該当天候なし",
            ),
            LeaderUnavailableReason::NoWeatherToClear => pick4(
                locale,
                "场上无天气可清",
                "場上無天氣可清",
                "No active weather",
                "解除する天候なし",
            ),
            LeaderUnavailableReason::RowAlreadyHasHorn => pick4(
                locale,
                "该排已有号角",
                "該排已有號角",
                "Row already has Horn",
                "列に角笛あり",
            ),
            LeaderUnavailableReason::RowSlotOccupiedByMardroeme => pick4(
                locale,
                "该排已被致幻菌占用",
                "該排已被致幻菌占用",
                "Slot occupied by Mardroeme",
                "列にマルドロームあり",
            ),
            LeaderUnavailableReason::EnemyRowBelowTen => pick4(
                locale,
                "敌排战力不足 10",
                "敵排戰力不足 10",
                "Enemy row strength < 10",
                "敵列戦力10未満",
            ),
            LeaderUnavailableReason::EnemyRowOnlyHeroes => pick4(
                locale,
                "敌排仅含英雄",
                "敵排僅含英雄",
                "Enemy row has only Heroes",
                "敵列はヒーローのみ",
            ),
            LeaderUnavailableReason::NoAgileGain => pick4(
                locale,
                "敏捷移动无增益",
                "敏捷移動無增益",
                "No agile unit gains strength",
                "移動で戦力上昇なし",
            ),
            LeaderUnavailableReason::OpponentHandEmpty => pick4(
                locale,
                "对手手牌为空",
                "對手手牌為空",
                "Opponent hand empty",
                "相手手札なし",
            ),
            LeaderUnavailableReason::NoValidGraveyardUnit => pick4(
                locale,
                "墓地无合法单位",
                "墓地無合法單位",
                "No valid graveyard unit",
                "墓地に有効ユニットなし",
            ),
            LeaderUnavailableReason::InsufficientHandOrDeckForDestroyer => pick4(
                locale,
                "需手牌>=2 且牌库>=1",
                "需手牌>=2 且牌庫>=1",
                "Need >=2 hand & >=1 deck",
                "手札2枚以上・山札1枚以上必要",
            ),
            LeaderUnavailableReason::BothGraveyardsEmpty => pick4(
                locale,
                "双方墓地均空",
                "雙方墓地均空",
                "Both graveyards empty",
                "双方の墓地が空",
            ),
        }
    }

    pub fn format_action(
        &self,
        action: PlayerAction,
        state: &MatchState,
        locale: Locale,
    ) -> String {
        let actor = state.current_actor();
        match action {
            PlayerAction::PlayCard { hand_index, row } => {
                let name = state
                    .player(actor)
                    .hand
                    .get(hand_index)
                    .map(|c| self.card_name_by_id(locale, c.def_id))
                    .unwrap_or_else(|| format!("#{hand_index}"));
                if let Some(r) = row {
                    format!(
                        "{} {name} -> {}",
                        pick4(locale, "打出", "打出", "Play", "出す"),
                        self.row_name(locale, r)
                    )
                } else {
                    format!("{} {name}", pick4(locale, "打出", "打出", "Play", "出す"))
                }
            }
            PlayerAction::UseLeader => pick4(
                locale,
                "发动领袖技能",
                "發動領袖技能",
                "Activate Leader",
                "リーダー発動",
            )
            .to_string(),
            PlayerAction::Pass => pick4(
                locale,
                "放弃本小局 (Pass)",
                "放棄本小局 (Pass)",
                "Pass Round",
                "パス",
            )
            .to_string(),
            PlayerAction::MulliganCard { hand_index } => {
                let name = state
                    .player(actor)
                    .hand
                    .get(hand_index)
                    .map(|c| self.card_name_by_id(locale, c.def_id))
                    .unwrap_or_else(|| format!("#{hand_index}"));
                format!(
                    "{} {name}",
                    pick4(locale, "换牌", "換牌", "Mulligan", "交換")
                )
            }
            PlayerAction::FinishMulligan => pick4(
                locale,
                "结束换牌",
                "結束換牌",
                "Finish Mulligan",
                "マリガン終了",
            )
            .to_string(),
            PlayerAction::PickRow { row } => format!(
                "{} {}",
                pick4(locale, "选择排", "選擇排", "Pick Row", "列選択"),
                self.row_name(locale, row)
            ),
            PlayerAction::PickBoardTarget { owner, row, slot } => {
                let name = state
                    .board
                    .row(owner, row)
                    .units
                    .get(slot)
                    .map(|c| self.card_name_by_id(locale, c.def_id))
                    .unwrap_or_else(|| format!("#{slot}"));
                format!(
                    "{} {name} ({})",
                    pick4(locale, "指定目标", "指定目標", "Target", "対象"),
                    self.row_name(locale, row)
                )
            }
            PlayerAction::PickGraveyard { index } => {
                let name = state
                    .player(actor)
                    .graveyard
                    .get(index)
                    .or_else(|| state.player(actor.opponent()).graveyard.get(index))
                    .map(|c| self.card_name_by_id(locale, c.def_id))
                    .unwrap_or_else(|| format!("G#{index}"));
                format!(
                    "{} {name}",
                    pick4(locale, "墓地选择", "墓地選擇", "Graveyard", "墓地選択")
                )
            }
            PlayerAction::PickDeck { def_id } => format!(
                "{} {}",
                pick4(locale, "牌库检索", "牌庫檢索", "Deck Pick", "山札選択"),
                self.card_name_by_id(locale, def_id)
            ),
            PlayerAction::PickDiscard { hand_index } => {
                let name = state
                    .player(actor)
                    .hand
                    .get(hand_index)
                    .map(|c| self.card_name_by_id(locale, c.def_id))
                    .unwrap_or_else(|| format!("#{hand_index}"));
                format!(
                    "{} {name}",
                    pick4(locale, "弃置", "棄置", "Discard", "捨てる")
                )
            }
            PlayerAction::ChooseFirstTurn { starter } => {
                let who = match starter {
                    Side::P1 => "P1",
                    Side::P2 => "P2",
                };
                format!(
                    "{}: {who}",
                    pick4(locale, "先手选择", "先手選擇", "First Turn", "先攻選択")
                )
            }
            PlayerAction::Acknowledge => pick4(
                locale,
                "确认已观测手牌",
                "確認已觀測手牌",
                "Acknowledge",
                "確認",
            )
            .to_string(),
        }
    }

    pub fn presets_for_faction(&self, faction: Faction) -> Vec<usize> {
        self.presets
            .iter()
            .enumerate()
            .filter_map(|(i, p)| (p.deck.faction == faction).then_some(i))
            .collect()
    }

    pub fn build_starter_career(&self, seed: u32) -> CareerState {
        CareerState::new(
            self.starter_deck.clone(),
            self.starter_inventory.clone(),
            100,
            seed,
        )
    }

    pub fn card_source_hint(&self, card_id: CardDefId, locale: Locale) -> String {
        for reg in &self.world.regions {
            for npc in &reg.npcs {
                if npc.guaranteed_drop == Some(card_id) {
                    return format!(
                        "{}: {} ({})",
                        pick4(
                            locale,
                            "固定掉落",
                            "固定掉落",
                            "Guaranteed Drop",
                            "確定入手"
                        ),
                        self.tr(locale, &npc.name_key),
                        self.tr(locale, &reg.name_key)
                    );
                }
            }
        }
        for offer in &self.world.shops {
            if offer.card_def_id == card_id {
                let reg_name = self
                    .world
                    .region(&offer.region_id)
                    .map(|r| self.tr(locale, &r.name_key))
                    .unwrap_or(&offer.region_id);
                return format!(
                    "{}: {} ({} Cr)",
                    pick4(locale, "商店购买", "商店購買", "Merchant Shop", "商店購入"),
                    reg_name,
                    offer.price
                );
            }
        }
        for t in &self.world.tournaments {
            for r in &t.rounds {
                if r.reward_card == Some(card_id) {
                    return format!(
                        "{}: {} R{}",
                        pick4(
                            locale,
                            "锦标赛奖励",
                            "錦標賽獎勵",
                            "Tournament Reward",
                            "大会報酬"
                        ),
                        self.tr(locale, &t.name_key),
                        r.round_index + 1
                    );
                }
            }
        }
        if self.world.skellige_random_pool.contains(&card_id) {
            return pick4(
                locale,
                "陶森特/史凯利杰收集池",
                "陶森特/史凱利傑收集池",
                "Skellige Random / Toussaint Pool",
                "スケリッジ・トゥサン収集プール",
            )
            .to_string();
        }
        if self.world.base_random_pool.contains(&card_id) {
            return pick4(
                locale,
                "大陆无名商人首胜随机奖池",
                "大陸無名商人首勝隨機獎池",
                "Continent Merchant Random Pool",
                "大陸商人ランダム報酬プール",
            )
            .to_string();
        }
        if self.starter_inventory.count(card_id) > 0 {
            return pick4(
                locale,
                "生涯初始自带卡牌",
                "生涯初始自帶卡牌",
                "Starter Career Deck",
                "初期デッキ付属",
            )
            .to_string();
        }
        pick4(
            locale,
            "衍生/特殊卡牌",
            "衍生/特殊卡牌",
            "Summoned Token / Special",
            "トークン/特殊",
        )
        .to_string()
    }
}

pub const fn achievement_title(id: AchievementId, locale: Locale) -> &'static str {
    match id {
        AchievementId::FirstVictory => pick4(
            locale,
            "酒馆初胜",
            "酒館初勝",
            "First Tavern Victory",
            "酒場の初勝利",
        ),
        AchievementId::CleanSweep => pick4(
            locale,
            "完胜两局",
            "完勝兩局",
            "Clean Sweep (2-0)",
            "ストレート勝利",
        ),
        AchievementId::Overkill100 => pick4(
            locale,
            "百点雄师",
            "百點雄師",
            "Century Force (100+)",
            "100点突破",
        ),
        AchievementId::Overkill187 => pick4(
            locale,
            "杀敌一千 (187+)",
            "殺敵一千 (187+)",
            "Killed It (187+)",
            "圧倒的戦力 (187+)",
        ),
        AchievementId::ScorchMaster => pick4(
            locale,
            "烈焰大师",
            "烈焰大師",
            "Scorch Master",
            "焦土の達人",
        ),
        AchievementId::SpyNetwork => pick4(locale, "谍网纵横", "諜網縱橫", "Spy Network", "諜報網"),
        AchievementId::MusterWave => {
            pick4(locale, "蜂拥集结", "蜂擁集結", "Muster Wave", "一斉招集")
        }
        AchievementId::BearAwakening => {
            pick4(locale, "狂熊觉醒", "狂熊覺醒", "Bear Awakening", "熊の覚醒")
        }
        AchievementId::WhiteFlameNullifier => pick4(
            locale,
            "白色火焰之威",
            "白色火焰之威",
            "White Flame Nullifier",
            "白い炎の威光",
        ),
        AchievementId::CardCollector => pick4(
            locale,
            "全卡大收藏家",
            "全卡大收藏家",
            "Card Collector",
            "カードコレクター",
        ),
        AchievementId::PassifloraChampion => pick4(
            locale,
            "帕西弗罗拉冠军",
            "帕西弗羅拉冠軍",
            "Passiflora Champion",
            "パシフローラ覇者",
        ),
        AchievementId::BeauclairChampion => pick4(
            locale,
            "鲍克兰桂冠",
            "鮑克蘭桂冠",
            "Beauclair Champion",
            "ボークレール覇者",
        ),
        AchievementId::ContinentLegend => pick4(
            locale,
            "大陆牌王",
            "大陸牌王",
            "Continent Legend",
            "大陸の伝説",
        ),
        AchievementId::PuzzleMaster => pick4(
            locale,
            "残局破阵大师",
            "殘局破陣大師",
            "Puzzle Master",
            "パズルマスター",
        ),
        AchievementId::DailyChallenger => pick4(
            locale,
            "每日挑战勇者",
            "每日挑戰勇者",
            "Daily Challenger",
            "デイリー挑戦者",
        ),
    }
}

pub const fn achievement_desc(id: AchievementId, locale: Locale) -> &'static str {
    match id {
        AchievementId::FirstVictory => pick4(
            locale,
            "赢得你的第一场昆特牌胜利。",
            "贏得你的第一場昆特牌勝利。",
            "Win your first match of Gwent.",
            "グウェントで初勝利を収める。",
        ),
        AchievementId::CleanSweep => pick4(
            locale,
            "在未损失任何红宝石的情况下赢得整场对局。",
            "在未損失任何紅寶石的情況下贏得整場對局。",
            "Win a match without losing a single ruby gem.",
            "ジェムを1つも失わずに試合に勝利する。",
        ),
        AchievementId::Overkill100 => pick4(
            locale,
            "在单小局中达到至少 100 点总战力。",
            "在單小局中達到至少 100 點總戰力。",
            "Reach at least 100 total strength in a single round.",
            "1ラウンドで総戦力100以上に到達する。",
        ),
        AchievementId::Overkill187 => pick4(
            locale,
            "在单小局中达到至少 187 点总战力（原版成就致敬）。",
            "在單小局中達到至少 187 點總戰力（原版成就致敬）。",
            "Reach 187+ total strength in a single round (Witcher 3 homage).",
            "1ラウンドで総戦力187以上に到達する。",
        ),
        AchievementId::ScorchMaster => pick4(
            locale,
            "单次灼烧同时摧毁至少 3 个单位。",
            "單次灼燒同時摧毀至少 3 個單位。",
            "Destroy 3 or more units with a single Scorch effect.",
            "1回の焦土で3体以上のユニットを同時破壊する。",
        ),
        AchievementId::SpyNetwork => pick4(
            locale,
            "单场对局内打出至少 3 张间谍牌。",
            "單場對局內打出至少 3 張間諜牌。",
            "Play 3 or more Spy cards in a single match.",
            "1試合でスパイを3枚以上プレイする。",
        ),
        AchievementId::MusterWave => pick4(
            locale,
            "单次集结呼出至少 2 张额外同组卡牌。",
            "單次集結呼出至少 2 張額外同組卡牌。",
            "Pull 2 or more cards with a single Muster trigger.",
            "1回の招集で2枚以上を追加展開する。",
        ),
        AchievementId::BearAwakening => pick4(
            locale,
            "通过致幻菌成功将狂战士变身为维德卡尔狂熊。",
            "透過致幻菌成功將狂戰士變身為維德卡爾狂熊。",
            "Transform a Berserker into a Vildkaarl using Mardroeme.",
            "マルドロームで狂戦士を熊に変身させる。",
        ),
        AchievementId::WhiteFlameNullifier => pick4(
            locale,
            "使用尼弗迦德「白色火焰」禁用对手领袖并获胜。",
            "使用尼弗迦德「白色火焰」禁用對手領袖並獲勝。",
            "Win as Nilfgaard while Emhyr: The White Flame disables the opponent leader.",
            "白い炎で相手リーダーを無効化して勝利する。",
        ),
        AchievementId::CardCollector => pick4(
            locale,
            "在大陆生涯中收集全部可收藏卡牌。",
            "在大陸生涯中收集全部可收藏卡牌。",
            "Collect every collectible card in Continent Career.",
            "大陸キャリアで全コレクションカードを集める。",
        ),
        AchievementId::PassifloraChampion => pick4(
            locale,
            "连胜 4 轮夺得诺维格瑞帕西弗罗拉高注大会冠军。",
            "連勝 4 輪奪得諾維格瑞帕西弗羅拉高注大會冠軍。",
            "Win all 4 elimination rounds of Passiflora High Stakes.",
            "パシフローラ大会の4連戦を制覇する。",
        ),
        AchievementId::BeauclairChampion => pick4(
            locale,
            "以史凯利杰牌组连胜 4 轮夺得陶森特鲍克兰锦标赛冠军。",
            "以史凱利傑牌組連勝 4 輪奪得陶森特鮑克蘭錦標賽冠軍。",
            "Win all 4 rounds of the Beauclair Skellige Tournament.",
            "ボークレール・スケリッジ大会の4連戦を制覇する。",
        ),
        AchievementId::ContinentLegend => pick4(
            locale,
            "击败大陆 6 大区域的全部 72 名昆特对手。",
            "擊敗大陸 6 大區域的全部 72 名昆特對手。",
            "Defeat all 72 Gwent opponents across the 6 Continent regions.",
            "大陸6地域の全72人の対戦相手を撃破する。",
        ),
        AchievementId::PuzzleMaster => pick4(
            locale,
            "通关全部官方精编战术残局。",
            "通關全部官方精編戰術殘局。",
            "Solve every official tactical Gwent puzzle.",
            "公式戦術パズルをすべてクリアする。",
        ),
        AchievementId::DailyChallenger => pick4(
            locale,
            "赢得一场确定性每日挑战对局。",
            "贏得一場確定性每日挑戰對局。",
            "Win a deterministic Daily Challenge match.",
            "デイリーチャレンジで勝利する。",
        ),
    }
}

pub const fn coach_rating_label(rating: CoachRating, locale: Locale) -> &'static str {
    match rating {
        CoachRating::Best => pick4(
            locale,
            "妙手 (Best)",
            "妙手 (Best)",
            "Best",
            "最善手 (Best)",
        ),
        CoachRating::Good => pick4(locale, "佳着 (Good)", "佳著 (Good)", "Good", "好手 (Good)"),
        CoachRating::Inaccuracy => pick4(locale, "不精确", "不精確", "Inaccuracy", "疑問手"),
        CoachRating::Mistake => pick4(
            locale,
            "失误 (Mistake)",
            "失誤 (Mistake)",
            "Mistake",
            "悪手",
        ),
        CoachRating::Blunder => pick4(
            locale,
            "重大失误 (Blunder)",
            "重大失誤 (Blunder)",
            "Blunder",
            "大悪手",
        ),
    }
}

pub const fn coach_tag_label(tag: CoachTag, locale: Locale) -> &'static str {
    match tag {
        CoachTag::LatePassCardBleed => pick4(
            locale,
            "过晚 Pass 亏牌差",
            "過晚 Pass 虧牌差",
            "Late Pass Card Bleed",
            "パス遅れによる手札損",
        ),
        CoachTag::PrematureScorchOrHorn => pick4(
            locale,
            "过早交出灼烧/号角",
            "過早交出灼燒/號角",
            "Premature Scorch / Horn",
            "焦土・角笛の早打ち",
        ),
        CoachTag::MissedSpyDecoyChain => pick4(
            locale,
            "错失间谍/诱饵循环",
            "錯失間諜/誘餌循環",
            "Missed Spy/Decoy Chain",
            "スパイ・おとり連鎖の見逃し",
        ),
        CoachTag::MusterMulliganTrap => pick4(
            locale,
            "集结换牌陷阱",
            "集結換牌陷阱",
            "Muster Mulligan Trap",
            "招集マリガン失策",
        ),
        CoachTag::OvercommitRoundOne => pick4(
            locale,
            "R1 过度透支资源",
            "R1 過度透支資源",
            "Overcommit Round 1",
            "R1 過剰投入",
        ),
        CoachTag::WeatherBackfire => pick4(
            locale,
            "天气反噬己方战力",
            "天氣反噬己方戰力",
            "Weather Backfire",
            "天候の自軍ダメージ",
        ),
    }
}

fn read_override(assets_dir: Option<&Path>, rel: &str, fallback: &str) -> Result<String> {
    if let Some(root) = assets_dir {
        let direct = root.join(rel);
        if direct.is_file() {
            return Ok(fs::read_to_string(direct)?);
        }
        let nested = root.join("assets").join(rel);
        if nested.is_file() {
            return Ok(fs::read_to_string(nested)?);
        }
    }
    Ok(fallback.to_owned())
}

fn humanize_slug(slug: &str) -> String {
    slug.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Deserialize)]
struct RawCardsFile {
    schema_version: u8,
    cards: Vec<RawCardEntry>,
}

#[derive(Deserialize)]
struct RawCardEntry {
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

fn parse_cards_catalog(json: &str) -> Result<CardCatalog> {
    if let Ok(native) = CardCatalog::from_json_str(json) {
        return Ok(native);
    }

    let raw: RawCardsFile = serde_json::from_str(json)?;
    if raw.schema_version != 1 {
        return Err(format!("unsupported cards schema version {}", raw.schema_version).into());
    }

    let mut cards = Vec::with_capacity(raw.cards.len());
    for entry in raw.cards {
        let mut abilities = Vec::with_capacity(entry.abilities.len());
        for val in &entry.abilities {
            abilities.push(parse_card_ability_value(val, &entry.slug)?);
        }
        let one_way_muster = entry.one_way_muster
            || matches!(
                entry.slug.as_str(),
                "arachas_behemoth"
                    | "gaunter_odimm"
                    | "cerys"
                    | "geralt_of_rivia"
                    | "cirilla_fiona_elen_riannon"
            );
        let muster_target_group = entry
            .muster_target_group
            .or_else(|| match entry.slug.as_str() {
                "roach" => Some("roach".into()),
                "clan_drummond_shield_maiden" => Some("clan_drummond_shield_maiden".into()),
                _ => None,
            });
        cards.push(CardDef {
            id: entry.id,
            slug: entry.slug,
            faction: entry.faction,
            kind: entry.kind,
            rows: entry.rows,
            base_strength: entry.base_strength,
            is_hero: entry.is_hero,
            max_copies: entry.max_copies,
            deckable: entry.deckable,
            abilities,
            art_style: entry.art_style,
            sprite_key: entry.sprite_key,
            expansion: entry.expansion,
            muster_target_group,
            one_way_muster,
        });
    }

    let catalog = CardCatalog::from_cards(cards)?;
    Ok(catalog)
}

fn parse_card_ability_value(val: &serde_json::Value, slug: &str) -> Result<CardAbility> {
    if let Ok(native) = serde_json::from_value::<CardAbility>(val.clone()) {
        return Ok(native);
    }
    if let Some(s) = val.as_str() {
        return match s {
            "MoraleBoost" | "morale_boost" => Ok(CardAbility::MoraleBoost),
            "Medic" | "medic" => Ok(CardAbility::Medic),
            "Spy" | "spy" => Ok(CardAbility::Spy),
            "Agile" | "agile" => Ok(CardAbility::Agile),
            "UnitHorn" | "unit_horn" => Ok(CardAbility::UnitHorn),
            "UnitMardroeme" | "unit_mardroeme" => Ok(CardAbility::UnitMardroeme),
            "ScorchGlobal" | "scorch_global" => Ok(CardAbility::ScorchGlobal),
            "Decoy" | "decoy" => Ok(CardAbility::Decoy),
            "RowHorn" | "row_horn" => Ok(CardAbility::RowHorn),
            "RowMardroeme" | "row_mardroeme" => Ok(CardAbility::RowMardroeme),
            other => Err(format!("{slug}: unknown string ability '{other}'").into()),
        };
    }
    if let Some(map) = val.as_object() {
        if let Some(v) = map.get("TightBond").and_then(|v| v.as_str()) {
            return Ok(CardAbility::TightBond(v.to_owned()));
        }
        if let Some(v) = map.get("Muster").and_then(|v| v.as_str()) {
            return Ok(CardAbility::Muster(v.to_owned()));
        }
        if let Some(v) = map.get("ScorchRow") {
            let row: CombatRow = serde_json::from_value(v.clone())?;
            return Ok(CardAbility::ScorchRow(row));
        }
        if let Some(v) = map.get("Avenger").and_then(|v| v.as_u64()) {
            return Ok(CardAbility::Avenger(CardDefId(v as u16)));
        }
        if let Some(v) = map.get("Berserker").and_then(|v| v.as_u64()) {
            return Ok(CardAbility::Berserker(CardDefId(v as u16)));
        }
        if let Some(v) = map.get("Weather") {
            let kind: WeatherKind = serde_json::from_value(v.clone())?;
            return Ok(CardAbility::Weather(kind));
        }
        if let Some(v) = map.get("Leader").and_then(|v| v.as_str()) {
            let leader = map_leader_ability_name(v)
                .ok_or_else(|| format!("{slug}: unknown leader ability '{v}'"))?;
            return Ok(CardAbility::Leader(leader));
        }
    }
    Err(format!("{slug}: unrecognized ability payload {val}").into())
}

fn map_leader_ability_name(name: &str) -> Option<LeaderAbility> {
    match name {
        "PlayFogFromDeck" | "foltest_king_of_temeria" => Some(LeaderAbility::FoltestKingOfTemeria),
        "ClearWeather" | "foltest_lord_commander" => Some(LeaderAbility::FoltestLordCommander),
        "SiegeHorn" | "foltest_the_siegemaster" => Some(LeaderAbility::FoltestTheSiegemaster),
        "ScorchEnemySiege" | "foltest_the_steel_forged" => {
            Some(LeaderAbility::FoltestTheSteelForged)
        }
        "ScorchEnemyRanged" | "foltest_son_of_medell" => Some(LeaderAbility::FoltestSonOfMedell),
        "PlayRainFromDeck" | "emhyr_his_imperial_majesty" => {
            Some(LeaderAbility::EmhyrHisImperialMajesty)
        }
        "RevealOpponentHand3" | "emhyr_emperor_of_nilfgaard" => {
            Some(LeaderAbility::EmhyrEmperorOfNilfgaard)
        }
        "CancelOpponentLeader" | "emhyr_the_white_flame" => Some(LeaderAbility::EmhyrTheWhiteFlame),
        "TakeOpponentGraveyardUnit" | "emhyr_the_relentless" => {
            Some(LeaderAbility::EmhyrTheRelentless)
        }
        "RandomizeAllMedics" | "emhyr_invader_of_the_north" => {
            Some(LeaderAbility::EmhyrInvaderOfTheNorth)
        }
        "PlayFrostFromDeck" | "francesca_pureblood_elf" => {
            Some(LeaderAbility::FrancescaPurebloodElf)
        }
        "RangedHorn" | "francesca_the_beautiful" => Some(LeaderAbility::FrancescaTheBeautiful),
        "DrawExtraStartingCard" | "francesca_daisy_of_the_valley" => {
            Some(LeaderAbility::FrancescaDaisyOfTheValley)
        }
        "ScorchEnemyClose" | "francesca_queen_of_dol_blathanna" => {
            Some(LeaderAbility::FrancescaQueenOfDolBlathanna)
        }
        "RepositionAgileUnits" | "francesca_hope_of_the_aen_seidhe" => {
            Some(LeaderAbility::FrancescaHopeOfTheAenSeidhe)
        }
        "CloseHorn" | "eredin_commander_of_the_red_riders" => {
            Some(LeaderAbility::EredinCommanderOfTheRedRiders)
        }
        "TakeOwnGraveyardUnit" | "eredin_bringer_of_death" => {
            Some(LeaderAbility::EredinBringerOfDeath)
        }
        "DiscardTwoDrawOne" | "eredin_destroyer_of_worlds" => {
            Some(LeaderAbility::EredinDestroyerOfWorlds)
        }
        "PlayAnyWeatherFromDeck" | "eredin_king_of_the_wild_hunt" => {
            Some(LeaderAbility::EredinKingOfTheWildHunt)
        }
        "DoubleAllSpies" | "eredin_the_treacherous" => Some(LeaderAbility::EredinTheTreacherous),
        "ShuffleBothGraveyards" | "crach_an_craite" => Some(LeaderAbility::CrachAnCraite),
        "HalveWeatherPenalty" | "king_bran" => Some(LeaderAbility::KingBran),
        _ => None,
    }
}

#[derive(Deserialize)]
struct RawI18nFile {
    schema_version: u8,
    strings: BTreeMap<String, BTreeMap<String, String>>,
}

fn parse_i18n_catalog(json: &str) -> Result<I18nCatalog> {
    if let Ok(native) = I18nCatalog::from_json_str(json) {
        return Ok(native);
    }
    let raw: RawI18nFile = serde_json::from_str(json)?;
    if raw.schema_version != I18N_SCHEMA_VERSION {
        return Err(format!("unsupported i18n schema version {}", raw.schema_version).into());
    }
    Ok(I18nCatalog {
        schema_version: raw.schema_version,
        locales: raw.strings,
    })
}

#[derive(Deserialize)]
struct RawSlugCount {
    slug: String,
    count: u8,
}

#[derive(Deserialize)]
struct RawSlugDeck {
    faction: Faction,
    leader: String,
    cards: Vec<RawSlugCount>,
}

#[derive(Deserialize)]
struct RawPresetEntry {
    id: String,
    name_key: String,
    #[serde(default)]
    desc_key: String,
    deck: RawSlugDeck,
}

#[derive(Deserialize)]
struct RawRegionEntry {
    id: String,
    name_key: String,
    #[serde(default)]
    map_anchor: Option<MapAnchor>,
    #[serde(default)]
    unlock: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawSettlementEntry {
    id: String,
    region_id: String,
    name_key: String,
    #[serde(default)]
    map_pos: Option<MapAnchor>,
}

#[derive(Deserialize)]
struct RawNpcEntry {
    id: String,
    region_id: String,
    settlement_id: String,
    name_key: String,
    #[serde(default)]
    tier: Option<String>,
    faction: Faction,
    #[serde(default)]
    quest_line: Option<String>,
    #[serde(default)]
    is_boss: bool,
    #[serde(default)]
    is_tournament_only: bool,
    #[serde(default)]
    reward_crowns: u32,
    #[serde(default)]
    fixed_card_rewards: Vec<String>,
    #[serde(default)]
    random_pool_id: Option<String>,
    deck: RawSlugDeck,
}

#[derive(Deserialize)]
struct RawShopItem {
    slug: String,
    price: u32,
    stock: u8,
}

#[derive(Deserialize)]
struct RawShopEntry {
    id: String,
    region_id: String,
    settlement_id: String,
    items: Vec<RawShopItem>,
}

#[derive(Deserialize)]
struct RawTournamentRound {
    round: u8,
    npc_id: String,
    #[serde(default)]
    reward_card: Option<String>,
}

#[derive(Deserialize)]
struct RawTournamentEntry {
    id: String,
    name_key: String,
    region_id: String,
    entry_fee: u32,
    #[serde(default)]
    required_faction: Option<Faction>,
    #[serde(default)]
    grand_prize_crowns: u32,
    rounds: Vec<RawTournamentRound>,
}

#[derive(Deserialize)]
struct RawWorldFile {
    schema_version: u8,
    #[serde(default)]
    regions: Vec<RawRegionEntry>,
    #[serde(default)]
    settlements: Vec<RawSettlementEntry>,
    #[serde(default)]
    npcs: Vec<RawNpcEntry>,
    #[serde(default)]
    shops: Vec<RawShopEntry>,
    #[serde(default)]
    tournaments: Vec<RawTournamentEntry>,
    #[serde(default)]
    random_pools: BTreeMap<String, Vec<RawSlugCount>>,
    #[serde(default)]
    preset_decks: Vec<RawPresetEntry>,
    #[serde(default)]
    starter_deck: Option<RawSlugDeck>,
    #[serde(default)]
    starter_inventory: Vec<RawSlugCount>,
}

fn resolve_slug_deck(raw: &RawSlugDeck, catalog: &CardCatalog) -> Result<DeckList> {
    let leader = catalog
        .get_by_slug(&raw.leader)
        .ok_or_else(|| format!("unknown leader slug '{}'", raw.leader))?
        .id;
    let mut cards = Vec::new();
    for entry in &raw.cards {
        let id = catalog
            .get_by_slug(&entry.slug)
            .ok_or_else(|| format!("unknown card slug '{}'", entry.slug))?
            .id;
        for _ in 0..entry.count {
            cards.push(id);
        }
    }
    Ok(DeckList {
        faction: raw.faction,
        leader,
        cards,
    })
}

fn parse_unlock_rule(val: Option<&serde_json::Value>) -> UnlockRule {
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return UnlockRule::Initial;
    };
    match obj.get("kind").and_then(|k| k.as_str()).unwrap_or("") {
        "AlwaysUnlocked" => UnlockRule::Initial,
        "BeatNpc" => UnlockRule::DefeatNpc {
            npc_id: obj
                .get("npc_id")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned(),
        },
        "RegionWinsAtLeast" => UnlockRule::RegionWins {
            region_id: obj
                .get("region_id")
                .and_then(|s| s.as_str())
                .unwrap_or_default()
                .to_owned(),
            min_wins: obj.get("count").and_then(|n| n.as_u64()).unwrap_or(1) as u16,
        },
        "TotalWinsAtLeast" => UnlockRule::TotalWins {
            min_wins: obj.get("count").and_then(|n| n.as_u64()).unwrap_or(1) as u16,
        },
        "WinTournament" => {
            let tid = match obj
                .get("tournament_id")
                .and_then(|s| s.as_str())
                .unwrap_or("")
            {
                "beauclair_tournament" => TournamentId::BeauclairTournament,
                _ => TournamentId::PassifloraHighStakes,
            };
            UnlockRule::CompleteTournament { tournament_id: tid }
        }
        "AnyOf" => {
            let rules = obj
                .get("conditions")
                .and_then(|c| c.as_array())
                .map(|arr| arr.iter().map(|v| parse_unlock_rule(Some(v))).collect())
                .unwrap_or_default();
            UnlockRule::AnyOf { rules }
        }
        "AllOf" => {
            let rules = obj
                .get("conditions")
                .and_then(|c| c.as_array())
                .map(|arr| arr.iter().map(|v| parse_unlock_rule(Some(v))).collect())
                .unwrap_or_default();
            UnlockRule::AllOf { rules }
        }
        _ => UnlockRule::Initial,
    }
}

fn parse_world_bundle(
    json: &str,
    catalog: &CardCatalog,
) -> Result<(WorldCatalog, Vec<QuickMatchPreset>, DeckList, Inventory)> {
    let raw: RawWorldFile = serde_json::from_str(json)?;
    if raw.schema_version != WORLD_SCHEMA_VERSION {
        return Err(format!("unsupported world schema version {}", raw.schema_version).into());
    }

    let mut presets = Vec::with_capacity(raw.preset_decks.len());
    for p in &raw.preset_decks {
        let deck = resolve_slug_deck(&p.deck, catalog)?;
        presets.push(QuickMatchPreset {
            id: p.id.clone(),
            name_key: p.name_key.clone(),
            desc_key: p.desc_key.clone(),
            deck,
        });
    }

    let starter_deck = match &raw.starter_deck {
        Some(sd) => resolve_slug_deck(sd, catalog)?,
        None => presets
            .first()
            .map(|p| p.deck.clone())
            .ok_or("world.v1.json missing starter_deck and preset_decks")?,
    };

    let mut starter_inventory = Inventory::default();
    if raw.starter_inventory.is_empty() {
        starter_inventory.add_card(starter_deck.leader, 1, catalog);
        for &cid in &starter_deck.cards {
            starter_inventory.add_card(cid, 1, catalog);
        }
    } else {
        for item in &raw.starter_inventory {
            if let Some(def) = catalog.get_by_slug(&item.slug) {
                starter_inventory.add_card(def.id, item.count, catalog);
            }
        }
    }

    let mut regions = Vec::with_capacity(raw.regions.len());
    for reg in &raw.regions {
        let settlements = raw
            .settlements
            .iter()
            .filter(|s| s.region_id == reg.id)
            .map(|s| SettlementDef {
                id: s.id.clone(),
                region_id: s.region_id.clone(),
                name_key: s.name_key.clone(),
                anchor: s.map_pos,
            })
            .collect();

        let mut npcs = Vec::new();
        for npc in raw.npcs.iter().filter(|n| n.region_id == reg.id) {
            let deck = resolve_slug_deck(&npc.deck, catalog)?;
            let difficulty = match npc.tier.as_deref().unwrap_or("Adept") {
                "Novice" => NpcDifficulty::Novice,
                "Veteran" => NpcDifficulty::Veteran,
                "Master" => NpcDifficulty::Master,
                _ => NpcDifficulty::Adept,
            };
            let role = if npc.is_tournament_only {
                NpcRole::TournamentContender
            } else if npc.quest_line.as_deref() == Some("tutorial") {
                NpcRole::TutorialMentor
            } else if npc.is_boss {
                NpcRole::QuestBoss
            } else {
                NpcRole::Merchant
            };
            let guaranteed_drop = npc
                .fixed_card_rewards
                .first()
                .and_then(|slug| catalog.get_by_slug(slug))
                .map(|c| c.id);
            let random_pool = match npc.random_pool_id.as_deref() {
                Some("base_random" | "base_random_pool") => Some(RandomPoolKind::BaseRandom),
                Some("skellige_random" | "skellige_random_pool") => {
                    Some(RandomPoolKind::SkelligeRandom)
                }
                _ => None,
            };
            npcs.push(NpcDef {
                id: npc.id.clone(),
                name_key: npc.name_key.clone(),
                region_id: npc.region_id.clone(),
                settlement_id: npc.settlement_id.clone(),
                role,
                faction: npc.faction,
                difficulty,
                deck,
                crown_reward: npc.reward_crowns,
                guaranteed_drop,
                random_pool,
                quest_line: npc.quest_line.clone(),
            });
        }

        regions.push(RegionDef {
            id: reg.id.clone(),
            name_key: reg.name_key.clone(),
            unlock: parse_unlock_rule(reg.unlock.as_ref()),
            anchor: reg.map_anchor.unwrap_or(MapAnchor { x: 50, y: 50 }),
            settlements,
            npcs,
        });
    }

    let mut shops = Vec::new();
    for shop in &raw.shops {
        for (idx, item) in shop.items.iter().enumerate() {
            if let Some(def) = catalog.get_by_slug(&item.slug) {
                shops.push(ShopOffer {
                    id: format!("{}_{idx}", shop.id),
                    region_id: shop.region_id.clone(),
                    settlement_id: shop.settlement_id.clone(),
                    merchant_id: shop.id.clone(),
                    card_def_id: def.id,
                    price: item.price,
                    stock: item.stock,
                });
            }
        }
    }

    let mut tournaments = Vec::new();
    for t in &raw.tournaments {
        let tid = match t.id.as_str() {
            "beauclair_tournament" => TournamentId::BeauclairTournament,
            _ => TournamentId::PassifloraHighStakes,
        };
        let rounds = t
            .rounds
            .iter()
            .map(|r| TournamentRoundDef {
                round_index: r.round.saturating_sub(1),
                npc_id: r.npc_id.clone(),
                reward_card: r
                    .reward_card
                    .as_deref()
                    .and_then(|s| catalog.get_by_slug(s))
                    .map(|c| c.id),
            })
            .collect();
        tournaments.push(TournamentDef {
            id: tid,
            name_key: t.name_key.clone(),
            region_id: t.region_id.clone(),
            entry_fee: t.entry_fee,
            forced_faction: t.required_faction,
            rounds,
            prize_crowns: t.grand_prize_crowns,
            trophy_key: None,
        });
    }

    let resolve_pool = |primary: &str, fallback: &str| -> Vec<CardDefId> {
        let mut out = Vec::new();
        if let Some(entries) = raw
            .random_pools
            .get(primary)
            .or_else(|| raw.random_pools.get(fallback))
        {
            for entry in entries {
                if let Some(def) = catalog.get_by_slug(&entry.slug) {
                    for _ in 0..entry.count {
                        out.push(def.id);
                    }
                }
            }
        }
        out
    };

    let world = WorldCatalog {
        schema_version: WORLD_SCHEMA_VERSION,
        regions,
        shops,
        tournaments,
        base_random_pool: resolve_pool("base_random_pool", "base_random"),
        skellige_random_pool: resolve_pool("skellige_random_pool", "skellige_random"),
    };

    Ok((world, presets, starter_deck, starter_inventory))
}

// ---------------------------------------------------------------------------
// Frozen Wave 3 Puzzles & Tutorials Parsers (`docs/05 §5`)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RawMatchSetup {
    #[serde(default = "default_round")]
    round: u8,
    #[serde(default = "default_gem")]
    p1_gems: u8,
    #[serde(default = "default_gem")]
    p2_gems: u8,
    p1_faction: Faction,
    p2_faction: Faction,
    p1_leader: String,
    p2_leader: String,
    #[serde(default = "default_true")]
    p1_leader_used: bool,
    #[serde(default = "default_true")]
    p2_leader_used: bool,
    #[serde(default)]
    p1_passed: bool,
    #[serde(default = "default_true")]
    p2_passed: bool,
    #[serde(default)]
    weather: Vec<WeatherKind>,
    #[serde(default)]
    p1_hand: Vec<String>,
    #[serde(default)]
    p2_hand: Vec<String>,
    #[serde(default)]
    p1_board: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    p2_board: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    p1_row_slots: BTreeMap<String, String>,
    #[serde(default)]
    p2_row_slots: BTreeMap<String, String>,
    #[serde(default)]
    p1_graveyard: Vec<String>,
    #[serde(default)]
    p2_graveyard: Vec<String>,
    #[serde(default)]
    p1_deck: Vec<String>,
    #[serde(default)]
    p2_deck: Vec<String>,
}

const fn default_round() -> u8 {
    3
}

const fn default_gem() -> u8 {
    1
}

const fn default_true() -> bool {
    true
}

fn parse_row_name(name: &str) -> Option<CombatRow> {
    match name.trim().to_ascii_lowercase().as_str() {
        "close" | "melee" | "m" | "c" => Some(CombatRow::Close),
        "ranged" | "range" | "r" => Some(CombatRow::Ranged),
        "siege" | "s" => Some(CombatRow::Siege),
        _ => None,
    }
}

fn build_state_from_setup(
    setup: &RawMatchSetup,
    catalog: &CardCatalog,
    seed: u32,
) -> Result<MatchState> {
    let p1_leader = catalog
        .get_by_slug(&setup.p1_leader)
        .ok_or_else(|| format!("unknown p1_leader '{}'", setup.p1_leader))?
        .id;
    let p2_leader = catalog
        .get_by_slug(&setup.p2_leader)
        .ok_or_else(|| format!("unknown p2_leader '{}'", setup.p2_leader))?
        .id;

    let mut state = MatchState::new_sandbox(
        catalog,
        [setup.p1_faction, setup.p2_faction],
        [p1_leader, p2_leader],
        Side::P1,
        seed,
    )?;

    state.round = setup.round.clamp(1, 3);
    state.player_mut(Side::P1).gems = setup.p1_gems.min(2);
    state.player_mut(Side::P2).gems = setup.p2_gems.min(2);
    state.player_mut(Side::P1).leader_used = setup.p1_leader_used;
    state.player_mut(Side::P2).leader_used = setup.p2_leader_used;
    state.player_mut(Side::P1).passed = setup.p1_passed;
    state.player_mut(Side::P2).passed = setup.p2_passed;

    for &wk in &setup.weather {
        if let Some(wdef) = catalog.find_weather(wk) {
            let inst = state.alloc_instance(wdef.id);
            state.board.weather.push(WeatherCard {
                instance: inst,
                owner: Side::P2,
                kind: wk,
            });
        }
    }

    let push_slugs =
        |state: &mut MatchState, slugs: &[String]| -> Result<Vec<gwt_core::CardInstance>> {
            let mut out = Vec::with_capacity(slugs.len());
            for slug in slugs {
                let def = catalog
                    .get_by_slug(slug)
                    .ok_or_else(|| format!("unknown card slug '{slug}' in setup"))?;
                out.push(state.alloc_instance(def.id));
            }
            Ok(out)
        };

    let p1_hand = push_slugs(&mut state, &setup.p1_hand)?;
    let p2_hand = push_slugs(&mut state, &setup.p2_hand)?;
    let p1_gy = push_slugs(&mut state, &setup.p1_graveyard)?;
    let p2_gy = push_slugs(&mut state, &setup.p2_graveyard)?;
    let p1_deck = push_slugs(&mut state, &setup.p1_deck)?;
    let p2_deck = push_slugs(&mut state, &setup.p2_deck)?;

    state.player_mut(Side::P1).hand = p1_hand;
    state.player_mut(Side::P2).hand = p2_hand;
    state.player_mut(Side::P1).graveyard = p1_gy;
    state.player_mut(Side::P2).graveyard = p2_gy;
    state.player_mut(Side::P1).deck = p1_deck;
    state.player_mut(Side::P2).deck = p2_deck;

    for (side, board_map, slots_map) in [
        (Side::P1, &setup.p1_board, &setup.p1_row_slots),
        (Side::P2, &setup.p2_board, &setup.p2_row_slots),
    ] {
        for (row_key, slugs) in board_map {
            let row = parse_row_name(row_key)
                .ok_or_else(|| format!("unknown board row '{row_key}' in setup"))?;
            let units = push_slugs(&mut state, slugs)?;
            state.board.row_mut(side, row).units = units;
        }
        for (row_key, slot_val) in slots_map {
            let row = parse_row_name(row_key)
                .ok_or_else(|| format!("unknown row_slot row '{row_key}' in setup"))?;
            let slot = match slot_val.trim().to_ascii_lowercase().as_str() {
                "leaderhorn" | "leader_horn" => RowSlot::LeaderHorn,
                "mardroeme" => {
                    let id = catalog
                        .get_by_slug("mardroeme")
                        .ok_or("missing mardroeme in catalog")?
                        .id;
                    RowSlot::Card {
                        instance: state.alloc_instance(id),
                        slot_kind: RowSlotKind::Mardroeme,
                    }
                }
                _ => {
                    let id = catalog
                        .get_by_slug("commanders_horn")
                        .ok_or("missing commanders_horn in catalog")?
                        .id;
                    RowSlot::Card {
                        instance: state.alloc_instance(id),
                        slot_kind: RowSlotKind::Horn,
                    }
                }
            };
            state.board.row_mut(side, row).slot = Some(slot);
        }
    }

    state.validate(catalog)?;
    Ok(state)
}

#[derive(Deserialize)]
struct RawPuzzleEntry {
    id: String,
    #[serde(default)]
    order: u32,
    difficulty: serde_json::Value,
    title_key: String,
    #[serde(alias = "description_key")]
    desc_key: String,
    #[serde(default)]
    hint_key: String,
    goal: String,
    #[serde(default)]
    goal_target: Option<u32>,
    setup: RawMatchSetup,
}

#[derive(Deserialize)]
struct RawPuzzlesFile {
    schema_version: u8,
    puzzles: Vec<RawPuzzleEntry>,
}

fn parse_puzzles_catalog(json: &str, catalog: &CardCatalog) -> Result<Vec<PuzzleDef>> {
    let raw: RawPuzzlesFile = serde_json::from_str(json)?;
    if raw.schema_version != 1 {
        return Err(format!("unsupported puzzles schema version {}", raw.schema_version).into());
    }
    let mut entries = raw.puzzles;
    entries.sort_by_key(|e| e.order);

    let mut out = Vec::with_capacity(entries.len());
    for (idx, p) in entries.into_iter().enumerate() {
        let difficulty = if let Some(n) = p.difficulty.as_u64() {
            n.clamp(1, 4) as u8
        } else {
            match p.difficulty.as_str().unwrap_or("Adept") {
                "Novice" => 1,
                "Veteran" => 3,
                "Master" => 4,
                _ => 2,
            }
        };
        let goal = match p.goal.as_str() {
            "WinMatch" | "win_match" => PuzzleGoal::WinMatch,
            "ReachScoreAtLeast" | "reach_score_at_least" => PuzzleGoal::ReachScoreAtLeast {
                target: p.goal_target.unwrap_or(20),
            },
            "WinWithinPlies" | "win_within_plies" => PuzzleGoal::WinWithinPlies {
                max_plies: p.goal_target.unwrap_or(6) as u16,
            },
            _ => PuzzleGoal::WinCurrentRound,
        };
        let seed = 7000u32.wrapping_add(idx as u32 * 37);
        let initial_state = build_state_from_setup(&p.setup, catalog, seed)?;
        out.push(PuzzleDef {
            id: p.id,
            title_key: p.title_key,
            description_key: p.desc_key,
            hint_key: p.hint_key,
            difficulty,
            goal,
            player_side: Side::P1,
            initial_state,
        });
    }
    Ok(out)
}

#[derive(Deserialize)]
struct RawTutorialStep {
    prompt_key: String,
    #[serde(default)]
    hint_key: String,
    #[serde(default)]
    expected_actions: Vec<String>,
    #[serde(default)]
    scripted_followups: Vec<String>,
}

#[derive(Deserialize)]
struct RawTutorialDrill {
    id: String,
    prompt_key: String,
    #[serde(default)]
    hint_key: String,
    #[serde(default)]
    setup: Option<RawMatchSetup>,
    #[serde(default)]
    steps: Vec<RawTutorialStep>,
    // Fallback flattened fields for Wave 1 drill schema compatibility
    #[serde(default)]
    p1_faction: Option<Faction>,
    #[serde(default)]
    p2_faction: Option<Faction>,
    #[serde(default)]
    p1_leader: Option<String>,
    #[serde(default)]
    p2_leader: Option<String>,
    #[serde(default)]
    p1_hand: Vec<String>,
    #[serde(default)]
    p2_hand: Vec<String>,
    #[serde(default)]
    p1_board: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    p2_board: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    weather: Vec<WeatherKind>,
}

#[derive(Deserialize)]
struct RawTutorialLesson {
    #[allow(dead_code)]
    id: String,
    order: u8,
    title_key: String,
    summary_key: String,
    drills: Vec<RawTutorialDrill>,
}

#[derive(Deserialize)]
struct RawTutorialsFile {
    schema_version: u8,
    lessons: Vec<RawTutorialLesson>,
}

fn parse_tutorial_action_token(tok: &str, actor: Side) -> Result<PlayerAction> {
    if let Ok(act) = PlayerAction::from_token(tok, actor) {
        return Ok(act);
    }
    // Normalize `:row:c` -> `:row:m`, `:me:c:` -> `:me:m:`, `:opp:c:` -> `:opp:m:`
    let normalized = tok
        .replace(":row:c", ":row:m")
        .replace(":me:c:", ":me:m:")
        .replace(":opp:c:", ":opp:m:");
    PlayerAction::from_token(&normalized, actor)
        .map_err(|e| format!("invalid tutorial action token '{tok}': {e}").into())
}

fn parse_tutorials_catalog(
    json: &str,
    catalog: &CardCatalog,
) -> Result<(Vec<TutorialLessonDef>, Vec<TutorialChapterMeta>)> {
    let raw: RawTutorialsFile = serde_json::from_str(json)?;
    if raw.schema_version != 1 {
        return Err(format!(
            "unsupported tutorials schema version {}",
            raw.schema_version
        )
        .into());
    }
    let mut lessons = raw.lessons;
    lessons.sort_by_key(|l| l.order);

    let mut drills_out = Vec::new();
    let mut chapters_out = Vec::with_capacity(lessons.len());
    let mut seed_counter = 9000u32;

    for lesson in lessons {
        chapters_out.push(TutorialChapterMeta {
            chapter: lesson.order,
            title_key: lesson.title_key.clone(),
            summary_key: lesson.summary_key.clone(),
        });

        for drill in lesson.drills {
            seed_counter = seed_counter.wrapping_add(19);
            let setup = match drill.setup {
                Some(s) => s,
                None => RawMatchSetup {
                    round: 3,
                    p1_gems: 1,
                    p2_gems: 1,
                    p1_faction: drill.p1_faction.unwrap_or(Faction::NorthernRealms),
                    p2_faction: drill.p2_faction.unwrap_or(Faction::Nilfgaard),
                    p1_leader: drill
                        .p1_leader
                        .unwrap_or_else(|| "foltest_lord_commander_of_the_north".into()),
                    p2_leader: drill
                        .p2_leader
                        .unwrap_or_else(|| "emhyr_his_imperial_majesty".into()),
                    p1_leader_used: true,
                    p2_leader_used: true,
                    p1_passed: false,
                    p2_passed: true,
                    weather: drill.weather,
                    p1_hand: drill.p1_hand,
                    p2_hand: drill.p2_hand,
                    p1_board: drill.p1_board,
                    p2_board: drill.p2_board,
                    p1_row_slots: BTreeMap::new(),
                    p2_row_slots: BTreeMap::new(),
                    p1_graveyard: Vec::new(),
                    p2_graveyard: Vec::new(),
                    p1_deck: Vec::new(),
                    p2_deck: Vec::new(),
                },
            };

            let initial_state = build_state_from_setup(&setup, catalog, seed_counter)?;
            let steps = if drill.steps.is_empty() {
                vec![TutorialStepDef {
                    prompt_key: drill.prompt_key.clone(),
                    hint_key: drill.hint_key.clone(),
                    expected_actions: Vec::new(),
                    scripted_followups: Vec::new(),
                }]
            } else {
                let mut parsed_steps = Vec::with_capacity(drill.steps.len());
                for st in drill.steps {
                    let mut expected_actions = Vec::with_capacity(st.expected_actions.len());
                    for tok in &st.expected_actions {
                        expected_actions.push(parse_tutorial_action_token(tok, Side::P1)?);
                    }
                    let mut scripted_followups = Vec::with_capacity(st.scripted_followups.len());
                    for tok in &st.scripted_followups {
                        scripted_followups.push(parse_tutorial_action_token(tok, Side::P2)?);
                    }
                    parsed_steps.push(TutorialStepDef {
                        prompt_key: st.prompt_key,
                        hint_key: st.hint_key,
                        expected_actions,
                        scripted_followups,
                    });
                }
                parsed_steps
            };

            drills_out.push(TutorialLessonDef {
                id: drill.id,
                chapter: lesson.order,
                title_key: drill.prompt_key,
                summary_key: if drill.hint_key.is_empty() {
                    lesson.summary_key.clone()
                } else {
                    drill.hint_key
                },
                initial_state,
                steps,
            });
        }
    }

    Ok((drills_out, chapters_out))
}

#[derive(Deserialize)]
struct RawBanterCatalog {
    schema_version: u8,
    entries: Vec<NpcBanter>,
}

fn parse_banter_catalog(json: &str) -> Result<BTreeMap<String, NpcBanter>> {
    let raw: RawBanterCatalog = serde_json::from_str(json)?;
    if raw.schema_version != 1 {
        return Err(format!("unsupported banter schema version {}", raw.schema_version).into());
    }
    let mut map = BTreeMap::new();
    for entry in raw.entries {
        map.insert(entry.npc_id.clone(), entry);
    }
    Ok(map)
}
