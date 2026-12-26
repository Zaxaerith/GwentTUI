// SPDX-License-Identifier: GPL-3.0-only
//! Wave 2 core screens:
//! - Two-column Title Stage (engraved crest + menu + focus-responsive 32x40 Hero showcase + ButtonBar)
//! - 3-category Play Hub (Battle / Continent & Story / Tools & Archive; Wave 3 entries tagged cleanly)
//! - Quick Match Setup (both factions, 10 curated presets, 22 leaders, AI 4 tiers / Local 2P / External GWI, seed)
//! - System Settings (4 languages, 7 Witcher themes w/ live swatches, graphics mode, anim speed, PassConfirmMode, gamepad prompts, reset confirmation modal)

use crate::data::{Data, Locale, locale_label, pick4};
use crate::input::{GamepadPromptStyle, PromptGlyphs};
use crate::renderer::halfblock::{GraphicsMode, render_portrait_box};
use crate::renderer::sprite_loader::Sprites;
use crate::storage::{ProgressRecord, SettingsRecord};
use crate::theme::{ThemeId, ThemePalette};
use crate::widgets::button_bar::{ButtonOrientation, ButtonSpec, HitRect, render_button_bar};
use crate::widgets::{
    centered_rect, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    render_panel, render_panel_styled, render_panel_with_mode_pill, truncate_ellipsis,
    wrap_text_width,
};
use gwt_ai::AiDifficulty;
use gwt_core::{CardDefId, CareerState, DeckList, DeckValidator, Faction, NpcDef};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpponentKind {
    Ai(AiDifficulty),
    ClassicNpc,
    Local2P,
    AiSpectate,
    ExternalGwi,
}

impl OpponentKind {
    pub fn next(self, has_external: bool) -> Self {
        match self {
            Self::Ai(AiDifficulty::Novice) => Self::Ai(AiDifficulty::Adept),
            Self::Ai(AiDifficulty::Adept) => Self::Ai(AiDifficulty::Veteran),
            Self::Ai(AiDifficulty::Veteran) => Self::Ai(AiDifficulty::Master),
            Self::Ai(AiDifficulty::Master) => Self::ClassicNpc,
            Self::ClassicNpc => Self::Local2P,
            Self::Local2P => Self::AiSpectate,
            Self::AiSpectate => {
                if has_external {
                    Self::ExternalGwi
                } else {
                    Self::Ai(AiDifficulty::Novice)
                }
            }
            Self::ExternalGwi => Self::Ai(AiDifficulty::Novice),
        }
    }

    pub fn prev(self, has_external: bool) -> Self {
        match self {
            Self::Ai(AiDifficulty::Novice) => {
                if has_external {
                    Self::ExternalGwi
                } else {
                    Self::AiSpectate
                }
            }
            Self::Ai(AiDifficulty::Adept) => Self::Ai(AiDifficulty::Novice),
            Self::Ai(AiDifficulty::Veteran) => Self::Ai(AiDifficulty::Adept),
            Self::Ai(AiDifficulty::Master) => Self::Ai(AiDifficulty::Veteran),
            Self::ClassicNpc => Self::Ai(AiDifficulty::Master),
            Self::Local2P => Self::ClassicNpc,
            Self::AiSpectate => Self::Local2P,
            Self::ExternalGwi => Self::AiSpectate,
        }
    }

    pub fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Ai(AiDifficulty::Novice) => pick4(
                locale,
                "AI 新手 (Novice)",
                "AI 新手 (Novice)",
                "AI Novice",
                "AI 初級 (Novice)",
            ),
            Self::Ai(AiDifficulty::Adept) => pick4(
                locale,
                "AI 熟练 (Adept)",
                "AI 熟練 (Adept)",
                "AI Adept",
                "AI 中級 (Adept)",
            ),
            Self::Ai(AiDifficulty::Veteran) => pick4(
                locale,
                "AI 老手 (Veteran)",
                "AI 老手 (Veteran)",
                "AI Veteran",
                "AI 上級 (Veteran)",
            ),
            Self::Ai(AiDifficulty::Master) => pick4(
                locale,
                "AI 大师 (Master)",
                "AI 大師 (Master)",
                "AI Master",
                "AI 達人 (Master)",
            ),
            Self::ClassicNpc => pick4(
                locale,
                "原版经典 NPC 切磋 (72人)",
                "原版經典 NPC 切磋 (72人)",
                "Classic W3 NPC Sparring (72)",
                "原作クラシックNPC対戦 (72人)",
            ),
            Self::Local2P => pick4(
                locale,
                "本地双人热座 (Local 2P)",
                "本地雙人熱座 (Local 2P)",
                "Local 2P Hotseat",
                "ローカル2人対戦 (2P)",
            ),
            Self::AiSpectate => pick4(
                locale,
                "AI vs AI 观战模式 (Spectate)",
                "AI vs AI 觀戰模式 (Spectate)",
                "AI vs AI Spectate",
                "AI vs AI 観戦モード",
            ),
            Self::ExternalGwi => pick4(
                locale,
                "外部 GWI v1 引擎 (--engine-p2)",
                "外部 GWI v1 引擎 (--engine-p2)",
                "External GWI v1 Engine",
                "外部 GWI v1 エンジン",
            ),
        }
    }
}

/// Persistent hit map for Title Stage, Play Hub, Quick Match Setup, and System Settings.
#[derive(Debug, Default, Clone)]
pub struct ScreenHitMap {
    pub mode_pill: Option<HitRect>,
    pub list_rects: Vec<(HitRect, usize)>,
    pub tab_rects: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
    pub modal_buttons: Vec<HitRect>,
}

/// Title Stage state.
#[derive(Debug, Default)]
pub struct TitleState {
    pub cursor: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
}

impl TitleState {
    pub const MENU_COUNT: usize = 6;
}

/// 3-Category Play Hub state.
#[derive(Debug, Default)]
pub struct PlayHubState {
    pub category: usize,
    pub cursor: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_tab: Option<usize>,
    pub hovered_mode_pill: bool,
}

impl PlayHubState {
    pub fn items_in_category(&self) -> usize {
        match self.category {
            0 => 5, // Quick Match, Local 2P, Daily Challenge, Tavern Draft, Endless Gauntlet
            1 => 4, // Continent Career, Dual Tournaments, Tactical Puzzles, Interactive Tutorials
            _ => 6, // Pixel Gallery, Deck Builder, Collection Binder, Replays & Coach, Achievements, Workshop
        }
    }
}

/// Deck source selectable in Quick Match Setup for P1 and P2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickDeckChoice {
    Preset(usize),
    NamedSlot(usize),
    FreeDeck,
    CareerDeck,
}

/// Quick Match Setup state.
#[derive(Debug, Clone)]
pub struct QuickSetupState {
    pub cursor: usize,
    pub p1_faction_idx: usize,
    pub p1_preset_idx: usize,
    pub p1_leader_idx: usize,
    pub opponent: OpponentKind,
    pub p2_faction_idx: usize,
    pub p2_preset_idx: usize,
    pub p2_leader_idx: usize,
    pub p1_ai_diff: AiDifficulty,
    pub p2_ai_diff: AiDifficulty,
    pub npc_idx: usize,
    pub seed: u32,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_mode_pill: bool,
}

impl QuickSetupState {
    pub const ROW_COUNT: usize = 8;

    pub fn new(has_external_engine: bool) -> Self {
        Self {
            cursor: 0,
            p1_faction_idx: 0, // Northern Realms
            p1_preset_idx: 0,
            p1_leader_idx: 0,
            opponent: if has_external_engine {
                OpponentKind::ExternalGwi
            } else {
                OpponentKind::Ai(AiDifficulty::Adept)
            },
            p2_faction_idx: 1, // Nilfgaard
            p2_preset_idx: 0,
            p2_leader_idx: 0,
            p1_ai_diff: AiDifficulty::Veteran,
            p2_ai_diff: AiDifficulty::Veteran,
            npc_idx: 0,
            seed: 20261220,
            focus_buttons: false,
            button_cursor: 0,
            hovered_mode_pill: false,
        }
    }

    pub fn cycle_spectate_diffs(&mut self, forward: bool) {
        const PAIRS: [(AiDifficulty, AiDifficulty); 6] = [
            (AiDifficulty::Veteran, AiDifficulty::Veteran),
            (AiDifficulty::Master, AiDifficulty::Master),
            (AiDifficulty::Adept, AiDifficulty::Master),
            (AiDifficulty::Master, AiDifficulty::Adept),
            (AiDifficulty::Novice, AiDifficulty::Veteran),
            (AiDifficulty::Adept, AiDifficulty::Adept),
        ];
        let cur = PAIRS
            .iter()
            .position(|&p| p == (self.p1_ai_diff, self.p2_ai_diff))
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % PAIRS.len()
        } else {
            (cur + PAIRS.len() - 1) % PAIRS.len()
        };
        let (d1, d2) = PAIRS[next];
        self.p1_ai_diff = d1;
        self.p2_ai_diff = d2;
    }

    pub fn p1_faction(&self) -> Faction {
        Faction::PLAYABLE[self.p1_faction_idx % Faction::PLAYABLE.len()]
    }

    pub fn p2_faction(&self) -> Faction {
        Faction::PLAYABLE[self.p2_faction_idx % Faction::PLAYABLE.len()]
    }

    pub fn deck_options(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
    ) -> Vec<QuickDeckChoice> {
        let faction = if is_p1 {
            self.p1_faction()
        } else {
            self.p2_faction()
        };
        let mut opts: Vec<QuickDeckChoice> = data
            .presets_for_faction(faction)
            .into_iter()
            .map(QuickDeckChoice::Preset)
            .collect();
        for (slot_idx, slot) in progress.named_decks.iter().enumerate() {
            if let Some(named) = slot
                && named.deck.faction == faction
                && DeckValidator::validate(&named.deck, &data.catalog, None).is_ok()
            {
                opts.push(QuickDeckChoice::NamedSlot(slot_idx));
            }
        }
        if let Some(fd) = progress.free_decks.get(&faction)
            && DeckValidator::validate(fd, &data.catalog, None).is_ok()
        {
            opts.push(QuickDeckChoice::FreeDeck);
        }
        if let Some(cd) = career.saved_decks.get(&faction)
            && DeckValidator::validate(cd, &data.catalog, None).is_ok()
        {
            opts.push(QuickDeckChoice::CareerDeck);
        }
        opts
    }

    pub fn selected_deck_choice(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
    ) -> Option<QuickDeckChoice> {
        let opts = self.deck_options(is_p1, data, career, progress);
        if opts.is_empty() {
            return None;
        }
        let idx = if is_p1 {
            self.p1_preset_idx
        } else {
            self.p2_preset_idx
        };
        Some(opts[idx % opts.len()])
    }

    pub fn selected_deck_default_leader_idx(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
    ) -> Option<usize> {
        let faction = if is_p1 {
            self.p1_faction()
        } else {
            self.p2_faction()
        };
        let leader_id = match self.selected_deck_choice(is_p1, data, career, progress)? {
            QuickDeckChoice::Preset(pi) => data.presets.get(pi)?.deck.leader,
            QuickDeckChoice::NamedSlot(si) => progress.named_decks.get(si)?.as_ref()?.deck.leader,
            QuickDeckChoice::FreeDeck => progress.free_decks.get(&faction)?.leader,
            QuickDeckChoice::CareerDeck => career.saved_decks.get(&faction)?.leader,
        };
        data.catalog
            .leaders_for_faction(faction)
            .iter()
            .position(|l| l.id == leader_id)
    }

    pub fn build_deck(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
    ) -> DeckList {
        let faction = if is_p1 {
            self.p1_faction()
        } else {
            self.p2_faction()
        };
        let leader_idx = if is_p1 {
            self.p1_leader_idx
        } else {
            self.p2_leader_idx
        };

        let mut deck = match self.selected_deck_choice(is_p1, data, career, progress) {
            Some(QuickDeckChoice::Preset(pi)) => data
                .presets
                .get(pi)
                .map(|p| p.deck.clone())
                .unwrap_or_else(|| data.starter_deck.clone()),
            Some(QuickDeckChoice::NamedSlot(si)) => progress
                .named_decks
                .get(si)
                .and_then(|s| s.as_ref())
                .map(|s| s.deck.clone())
                .unwrap_or_else(|| data.starter_deck.clone()),
            Some(QuickDeckChoice::FreeDeck) => progress
                .free_decks
                .get(&faction)
                .cloned()
                .unwrap_or_else(|| data.starter_deck.clone()),
            Some(QuickDeckChoice::CareerDeck) => career
                .saved_decks
                .get(&faction)
                .cloned()
                .unwrap_or_else(|| data.starter_deck.clone()),
            None => data.starter_deck.clone(),
        };

        let leaders = data.catalog.leaders_for_faction(faction);
        if !leaders.is_empty() {
            deck.leader = leaders[leader_idx % leaders.len()].id;
        }
        deck
    }

    pub fn preset_name(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
        locale: Locale,
    ) -> String {
        match self.selected_deck_choice(is_p1, data, career, progress) {
            Some(QuickDeckChoice::Preset(pi)) => data
                .presets
                .get(pi)
                .map(|p| data.tr(locale, &p.name_key).to_string())
                .unwrap_or_else(|| "Starter".into()),
            Some(QuickDeckChoice::NamedSlot(si)) => progress
                .named_decks
                .get(si)
                .and_then(|s| s.as_ref())
                .map(|s| format!("★ #{} {}", si + 1, s.name))
                .unwrap_or_else(|| format!("★ Slot #{}", si + 1)),
            Some(QuickDeckChoice::FreeDeck) => pick4(
                locale,
                "★ 自建自由牌组",
                "★ 自建自由牌組",
                "★ Custom Free Deck",
                "★ 自作フリーデッキ",
            )
            .to_string(),
            Some(QuickDeckChoice::CareerDeck) => pick4(
                locale,
                "生涯出战牌组",
                "生涯出戰牌組",
                "Career Saved Deck",
                "キャリア保存デッキ",
            )
            .to_string(),
            None => "Starter".into(),
        }
    }

    pub fn preset_desc(
        &self,
        is_p1: bool,
        data: &Data,
        career: &CareerState,
        progress: &ProgressRecord,
        locale: Locale,
    ) -> String {
        match self.selected_deck_choice(is_p1, data, career, progress) {
            Some(QuickDeckChoice::Preset(pi)) => data
                .presets
                .get(pi)
                .filter(|p| !p.desc_key.is_empty())
                .map(|p| data.tr(locale, &p.desc_key).to_string())
                .unwrap_or_default(),
            Some(QuickDeckChoice::NamedSlot(si)) => progress
                .named_decks
                .get(si)
                .and_then(|s| s.as_ref())
                .map(|s| {
                    format!(
                        "{}: #{} {}",
                        pick4(
                            locale,
                            "命名自由卡组槽",
                            "命名自由卡組槽",
                            "Named Free Slot",
                            "名前付きスロット"
                        ),
                        si + 1,
                        s.name
                    )
                })
                .unwrap_or_default(),
            Some(QuickDeckChoice::FreeDeck) => pick4(
                locale,
                "来自 progress.v1.json 的玩家自建自由模式牌组。",
                "來自 progress.v1.json 的玩家自建自由模式牌組。",
                "Your custom Free Mode deck saved in progress.v1.json.",
                "progress.v1.json に保存された自作フリーデッキ。",
            )
            .to_string(),
            Some(QuickDeckChoice::CareerDeck) => pick4(
                locale,
                "来自 career.v1.json 的当前生涯构筑牌组。",
                "來自 career.v1.json 的當前生涯構築牌組。",
                "Your saved Continent Career deck from career.v1.json.",
                "career.v1.json に保存されたキャリアデッキ。",
            )
            .to_string(),
            None => String::new(),
        }
    }

    pub fn leader_id(&self, is_p1: bool, data: &Data) -> CardDefId {
        let faction = if is_p1 {
            self.p1_faction()
        } else {
            self.p2_faction()
        };
        let idx = if is_p1 {
            self.p1_leader_idx
        } else {
            self.p2_leader_idx
        };
        let leaders = data.catalog.leaders_for_faction(faction);
        if leaders.is_empty() {
            CardDefId(0)
        } else {
            leaders[idx % leaders.len()].id
        }
    }

    pub fn selected_npc<'a>(&self, data: &'a Data) -> Option<&'a NpcDef> {
        let npcs = data.world.all_npcs();
        if npcs.is_empty() {
            None
        } else {
            Some(npcs[self.npc_idx % npcs.len()])
        }
    }

    pub fn selected_npc_region_info(&self, data: &Data, locale: Locale) -> String {
        let Some(npc) = self.selected_npc(data) else {
            return "-".into();
        };
        for reg in &data.world.regions {
            if reg.id == npc.region_id {
                let sett = reg
                    .settlements
                    .iter()
                    .find(|s| s.id == npc.settlement_id)
                    .map(|s| data.tr(locale, &s.name_key))
                    .unwrap_or(&npc.settlement_id);
                return format!(
                    "{} — {sett} | {:?}",
                    data.tr(locale, &reg.name_key),
                    npc.difficulty
                );
            }
        }
        format!("{:?}", npc.difficulty)
    }

    pub fn step_npc_region(&mut self, data: &Data, forward: bool) {
        let mut starts = Vec::new();
        let mut offset = 0usize;
        for reg in &data.world.regions {
            if !reg.npcs.is_empty() {
                starts.push(offset);
                offset += reg.npcs.len();
            }
        }
        if starts.is_empty() || offset == 0 {
            return;
        }
        let cur = self.npc_idx % offset;
        let cur_reg = starts.iter().rposition(|&st| cur >= st).unwrap_or(0);
        let next_reg = if forward {
            (cur_reg + 1) % starts.len()
        } else {
            (cur_reg + starts.len() - 1) % starts.len()
        };
        self.npc_idx = starts[next_reg];
    }
}

/// System Settings state.
#[derive(Debug, Default)]
pub struct SettingsState {
    pub cursor: usize,
    pub confirm_reset_open: bool,
    pub confirm_reset_cursor: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_mode_pill: bool,
}

impl SettingsState {
    pub const ROW_COUNT: usize = 10;
}

/// Render the two-column Title Stage.
#[allow(clippy::too_many_arguments)]
pub fn render_title_stage(
    frame: &mut Frame,
    area: Rect,
    state: &TitleState,
    data: &Data,
    sprites: &Sprites,
    settings: &SettingsRecord,
    graphics_mode: GraphicsMode,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
    status_toast: Option<&str>,
) -> ScreenHitMap {
    let mut hits = ScreenHitMap::default();
    let locale = settings.locale;
    fill_rect(
        frame.buffer_mut(),
        area,
        Style::default().fg(theme.text).bg(theme.bg),
    );

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(5),
            Constraint::Min(12),
            Constraint::Length(3),
        ])
        .split(area);

    // Top engraved title banner
    let banner = render_panel_styled(
        frame.buffer_mut(),
        outer[0],
        Some("WITCHER 3 GWENT TUI"),
        theme.panel_bg,
        theme.border_focus,
        true,
        theme,
    );
    if banner.height >= 2 {
        draw_centered_text(
            frame.buffer_mut(),
            banner,
            banner.y,
            data.tr(locale, "ui.app.title"),
            Style::default()
                .fg(theme.hero_gold)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        let sub = format!(
            "{}  |  v{}  |  {}",
            data.tr(locale, "ui.app.subtitle"),
            env!("CARGO_PKG_VERSION"),
            settings.theme.name(locale)
        );
        draw_centered_text(
            frame.buffer_mut(),
            banner,
            banner.y + 1,
            &sub,
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );
    }

    // Two-column body: Left high-frequency menu | Right 32x40 Hero Showcase
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(outer[1]);

    let menu_inner = render_panel(
        frame.buffer_mut(),
        cols[0],
        Some(pick4(
            locale,
            "酒馆主菜单",
            "酒館主選單",
            "Tavern Menu",
            "酒場メニュー",
        )),
        !state.focus_buttons,
        theme,
    );

    let items: [(&str, &str); TitleState::MENU_COUNT] = [
        (
            pick4(
                locale,
                "大陆巡礼生涯 (Continent Career)",
                "大陸巡禮生涯 (Continent Career)",
                "Continent Career (72 NPCs)",
                "大陸キャリア (72 NPC)",
            ),
            "RPG",
        ),
        (
            pick4(
                locale,
                "快速对战 (Quick Match)",
                "快速對戰 (Quick Match)",
                "Quick Match (vs AI / 2P / GWI)",
                "クイック対戦 (AI / 2P / GWI)",
            ),
            "PLAY",
        ),
        (
            pick4(
                locale,
                "游玩大厅 (Play Hub · 全 9 大模式)",
                "遊玩大廳 (Play Hub · 全 9 大模式)",
                "Play Hub (All 9 Systems)",
                "プレイハブ (全9モード)",
            ),
            "HUB",
        ),
        (
            pick4(
                locale,
                "像素画廊 (.px v3 Gallery)",
                "像素畫廊 (.px v3 Gallery)",
                "Pixel Gallery (.px v3)",
                "ピクセルギャラリー (.px v3)",
            ),
            "ART",
        ),
        (
            pick4(
                locale,
                "系统设置 (Settings)",
                "系統設定 (Settings)",
                "System Settings",
                "システム設定",
            ),
            "CFG",
        ),
        (
            pick4(locale, "退出游戏 (Quit)", "退出遊戲 (Quit)", "Quit", "終了"),
            "ESC",
        ),
    ];

    for (idx, (label, badge)) in items.iter().enumerate() {
        let y = menu_inner.y + (idx as u16) * 2;
        if y >= menu_inner.y + menu_inner.height {
            break;
        }
        let r = Rect::new(menu_inner.x, y, menu_inner.width, 1);
        let sel = !state.focus_buttons && state.cursor == idx;
        let style = if sel {
            Style::default()
                .fg(theme.select_fg)
                .bg(theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text).bg(theme.panel_bg)
        };
        fill_rect(frame.buffer_mut(), r, style);
        let prefix = if sel { "▸ " } else { "  " };
        draw_row_with_right_badge(
            frame.buffer_mut(),
            r,
            r.x,
            &format!("{prefix}{label}"),
            style,
            badge,
            Style::default()
                .fg(if sel { theme.hero_gold } else { theme.text_dim })
                .bg(if sel { theme.select_bg } else { theme.panel_bg }),
        );
        hits.list_rects.push((r, idx));
    }

    if let Some(toast) = status_toast
        && menu_inner.height >= 2
    {
        draw_text_clipped(
            frame.buffer_mut(),
            menu_inner,
            menu_inner.x,
            menu_inner.y + menu_inner.height - 1,
            toast,
            Style::default().fg(theme.accent).bg(theme.panel_bg),
        );
    }

    // Right focus-responsive 32x40 Hero / Leader Showcase
    let showcase_inner = render_panel(
        frame.buffer_mut(),
        cols[1],
        Some(pick4(
            locale,
            "大陆领袖展柜 (32x40)",
            "大陸領袖展櫃 (32x40)",
            "Leader Showcase (32x40)",
            "リーダー展示 (32x40)",
        )),
        false,
        theme,
    );

    let showcase_leaders = [
        ("foltest_king_of_temeria", Faction::NorthernRealms),
        ("emhyr_emperor_of_nilfgaard", Faction::Nilfgaard),
        ("francesca_the_beautiful", Faction::ScoiaTael),
        ("eredin_king_of_the_wild_hunt", Faction::Monsters),
        ("crach_an_craite", Faction::Skellige),
    ];
    let (slug, faction) = showcase_leaders[state.cursor % showcase_leaders.len()];
    let leader_def = data.catalog.get_by_slug(slug);
    let leader_name = leader_def
        .map(|d| data.card_name(locale, d))
        .unwrap_or_else(|| slug.to_string());
    let leader_desc = leader_def
        .map(|d| data.card_ability_desc(locale, d))
        .unwrap_or_default();

    let right_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(5)])
        .split(showcase_inner);

    let sprite_key = format!("leaders/{slug}.px");
    let (sp, _) = sprites.card_or_fallback(&sprite_key, faction);
    render_portrait_box(
        frame.buffer_mut(),
        right_split[0],
        sp,
        faction,
        &leader_name,
        Some(faction.code()),
        graphics_mode,
        theme,
    );

    let info = right_split[1];
    let mut y = info.y;
    let max_y = info.y + info.height;
    let stats = format!(
        "185 {} | 22 {} | {} {} | {} .px",
        pick4(locale, "卡", "卡", "Cards", "枚"),
        pick4(locale, "领袖", "領袖", "Leaders", "リーダー"),
        data.world.all_npcs().len(),
        "NPC",
        sprites.len()
    );
    if y < max_y {
        draw_text_clipped(
            frame.buffer_mut(),
            info,
            info.x,
            y,
            &stats,
            Style::default()
                .fg(theme.accent)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        y += 1;
    }
    for line in wrap_text_width(&leader_desc, info.width as usize) {
        if y >= max_y {
            break;
        }
        draw_text_clipped(
            frame.buffer_mut(),
            info,
            info.x,
            y,
            &line,
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );
        y += 1;
    }

    // Bottom real ButtonBar
    let b0 = format!(
        "[Enter] {}",
        pick4(locale, "进入所选项", "進入所選項", "Select", "決定")
    );
    let b1 = format!(
        "[T] {}",
        pick4(locale, "切换主题", "切換主題", "Next Theme", "テーマ切替")
    );
    let b2 = format!("[M] {}", settings.graphics_mode.label(locale));
    let b3 = format!("[Q] {}", pick4(locale, "退出", "退出", "Quit", "終了"));
    let specs = [
        ButtonSpec::new(&b0, theme.hero_gold),
        ButtonSpec::new(&b1, theme.accent),
        ButtonSpec::new(&b2, theme.border_focus),
        ButtonSpec::new(&b3, theme.debuff_red),
    ];
    hits.button_rects = render_button_bar(
        frame,
        outer[2],
        &specs,
        state.button_cursor,
        state.focus_buttons,
        ButtonOrientation::Horizontal,
        2,
        theme,
        glyphs,
    );

    hits
}

/// Render the 3-category Play Hub (`Battle` / `Continent & Story` / `Tools & Archive`).
#[allow(clippy::too_many_arguments)]
pub fn render_play_hub(
    frame: &mut Frame,
    area: Rect,
    state: &PlayHubState,
    data: &Data,
    sprites: &Sprites,
    locale: Locale,
    free_mode: bool,
    graphics_mode: GraphicsMode,
    career_crowns: u32,
    defeated_npcs: usize,
    saved_replays: usize,
    unlocked_achievements: usize,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
) -> ScreenHitMap {
    let mut hits = ScreenHitMap::default();
    fill_rect(
        frame.buffer_mut(),
        area,
        Style::default().fg(theme.text).bg(theme.bg),
    );

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(3),
        ])
        .split(area);

    // Top 3 category tabs + clickable Career/Free mode pill
    let (tab_inner, mode_pill) = render_panel_with_mode_pill(
        frame.buffer_mut(),
        outer[0],
        Some(pick4(
            locale,
            "游玩大厅 (Play Hub)",
            "遊玩大廳 (Play Hub)",
            "Play Hub",
            "プレイハブ",
        )),
        free_mode,
        state.hovered_mode_pill,
        locale,
        theme,
    );
    hits.mode_pill = mode_pill;
    let tabs = [
        pick4(
            locale,
            "对战模式 (Battle)",
            "對戰模式 (Battle)",
            "Battle Modes",
            "対戦モード",
        ),
        pick4(
            locale,
            "大陆生涯与挑战 (Continent)",
            "大陸生涯與挑戰 (Continent)",
            "Continent & Challenges",
            "大陸キャリア・挑戦",
        ),
        pick4(
            locale,
            "图鉴与工坊 (Tools)",
            "圖鑑與工坊 (Tools)",
            "Gallery & Archive",
            "ギャラリー・記録",
        ),
    ];
    if tab_inner.width > 0 && tab_inner.height > 0 {
        let tw = (tab_inner.width / 3).max(8);
        for (i, t) in tabs.iter().enumerate() {
            let x = tab_inner.x + (i as u16) * tw;
            let w = tw.min((tab_inner.x + tab_inner.width).saturating_sub(x));
            let r = Rect::new(x, tab_inner.y, w, 1);
            let active = i == state.category;
            let hovered = state.hovered_tab == Some(i);
            let st = if active {
                Style::default()
                    .fg(theme.select_fg)
                    .bg(theme.select_bg)
                    .add_modifier(Modifier::BOLD)
            } else if hovered {
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg_alt)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_dim).bg(theme.panel_bg)
            };
            fill_rect(frame.buffer_mut(), r, st);
            let label = if hovered && !active {
                format!("▸ {t}")
            } else {
                (*t).to_string()
            };
            draw_centered_text(frame.buffer_mut(), r, r.y, &label, st);
            hits.tab_rects.push((r, i));
        }
    }

    // Body: Left mode list | Right 3-section briefing + sprite preview
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(42), Constraint::Percentage(58)])
        .split(outer[1]);

    let entries: Vec<(&str, &str, bool, Faction, String)> = match state.category {
        0 => vec![
            (
                pick4(
                    locale,
                    "快速对战 (vs AI / GWI)",
                    "快速對戰 (vs AI / GWI)",
                    "Quick Match (vs AI / GWI)",
                    "クイック対戦 (AI / GWI)",
                ),
                "READY",
                true,
                Faction::NorthernRealms,
                pick4(
                    locale,
                    "任选 5 阵营、10 套原版预设牌组与 22 位领袖，挑战 4 档宏观 AI 或外挂 GWI v1 引擎。",
                    "任選 5 陣營、10 套原版預設牌組與 22 位領袖，挑戰 4 檔宏觀 AI 或外掛 GWI v1 引擎。",
                    "Pick any of 5 factions, 10 curated decks & 22 leaders against 4-tier AI or external GWI v1 engine.",
                    "5勢力・10デッキ・22リーダーから選択し、4段階AIまたは外部GWI v1エンジンと対戦。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "本地双人热座 (Local 2P)",
                    "本地雙人熱座 (Local 2P)",
                    "Local 2P Hotseat",
                    "ローカル2人熱座対戦",
                ),
                "READY",
                true,
                Faction::Nilfgaard,
                pick4(
                    locale,
                    "同屏双人对局，内置回合切换防偷看幕布，完整支持全部 11 类嵌套交互与双保险 Pass。",
                    "同屏雙人對局，內建回合切換防偷看幕布，完整支援全部 11 類嵌套交互與雙保險 Pass。",
                    "Same-terminal 2-player Gwent with automatic turn privacy curtain and full rules.",
                    "同一端末での2人対戦。手札の覗き見防止カーテン付き。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "每日挑战 (Daily Challenge)",
                    "每日挑戰 (Daily Challenge)",
                    "Daily Challenge",
                    "デイリーチャレンジ",
                ),
                "READY",
                true,
                Faction::Skellige,
                pick4(
                    locale,
                    "按当前日期由 Mulberry32 确定性生成镜像对决，记录每日最高分与胜负至本地存档。",
                    "按當前日期由 Mulberry32 確定性生成鏡像對決，記錄每日最高分與勝負至本地存檔。",
                    "Date-seeded deterministic daily matchup with persistent personal best scores.",
                    "日付シードで毎日生成される決定論的対戦。自己ベストを記録。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "酒馆轮抽竞技场 (Tavern Draft)",
                    "酒館輪抽競技場 (Tavern Draft)",
                    "Tavern Draft Arena (5W / 3L)",
                    "酒場ドラフト闘技場 (5勝/3敗)",
                ),
                "NEW",
                true,
                Faction::ScoiaTael,
                pick4(
                    locale,
                    "3选1阵营 → 3选1领袖 → 26轮3选1现场组牌，冲击5胜大宗师勋章（3败出局，支持断点续玩，不污染生涯）。",
                    "3選1陣營 → 3選1領袖 → 26輪3選1現場組牌，衝擊5勝大宗師勳章（3敗出局，支援斷點續玩，不污染生涯）。",
                    "Pick 1-of-3 faction, leader & 26 cards into a legal W3 deck; race to 5 wins before 3 losses with mid-run resume.",
                    "3択で勢力・リーダー・26枚を選び即席デッキを構築。3敗前に5勝を目指せ（中断再開対応）。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "无尽连胜挑战 (Tavern Gauntlet)",
                    "無盡連勝挑戰 (Tavern Gauntlet)",
                    "Tavern Endless Gauntlet",
                    "酒場エンドレス連勝挑戦",
                ),
                "NEW",
                true,
                Faction::Monsters,
                pick4(
                    locale,
                    "携带任意合法牌组迎战阶梯升级的原版72位NPC（新手→熟练→老手→大师），冲刺全阵营最高连胜纪录！",
                    "攜帶任意合法牌組迎戰階梯升級的原版72位NPC（新手→熟練→老手→大師），衝刺全陣營最高連勝紀錄！",
                    "Take any legal deck into escalating NPC tiers (Novice to Master) and climb per-faction streak leaderboards!",
                    "任意の合法デッキで段階的に強くなる原作72NPCに挑み、勢力別最高連勝記録を更新せよ！",
                )
                .to_string(),
            ),
        ],
        1 => vec![
            (
                pick4(
                    locale,
                    "大陆巡礼生涯 (72 NPC)",
                    "大陸巡禮生涯 (72 NPC)",
                    "Continent Career (72 NPCs)",
                    "大陸キャリア (72 NPC)",
                ),
                "READY",
                true,
                Faction::NorthernRealms,
                format!(
                    "{} ({} {}, {defeated_npcs}/{} NPC, {career_crowns} Cr, {} {})",
                    pick4(
                        locale,
                        "高清大陆世界地图、6 大区域 22 聚落 72 名对手、地区卡商与「昆特牌神奇指南」实时缺卡追踪。",
                        "高清大陸世界地圖、6 大區域 22 聚落 72 名對手、地區卡商與「昆特牌神奇指南」即時缺卡追蹤。",
                        "HD Continent map, 6 regions, 22 settlements, 72 NPCs, shops & Miraculous Guide.",
                        "HD大陸マップ・6地域72NPC・商店・グウェントの書を完全収録。"
                    ),
                    data.world.regions.len(),
                    pick4(locale, "区域", "區域", "Regions", "地域"),
                    data.world.all_npcs().len(),
                    data.world.shops.len(),
                    pick4(locale, "商铺条目", "商鋪條目", "Shop Offers", "商品"),
                ),
            ),
            (
                pick4(
                    locale,
                    "双 4 轮锦标赛 (帕西弗罗拉 / 鲍克兰)",
                    "雙 4 輪錦標賽 (帕西弗羅拉 / 鮑克蘭)",
                    "Dual 4-Round Tournaments",
                    "二大4回戦トーナメント",
                ),
                "READY",
                true,
                Faction::Skellige,
                pick4(
                    locale,
                    "诺维格瑞高注大会与陶森特史凯利杰限定锦标赛：完整 4 轮淘汰赛程树，任意轮战败连胜清零。",
                    "諾維格瑞高注大會與陶森特史凱利傑限定錦標賽：完整 4 輪淘汰賽程樹，任意輪戰敗連勝清零。",
                    "Passiflora High Stakes & Beauclair Skellige-only 4-round elimination brackets.",
                    "パシフローラ大会＆ボークレール・スケリッジ限定4連戦トーナメント。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "战术残局 (Tactical Puzzles)",
                    "戰術殘局 (Tactical Puzzles)",
                    "Tactical Puzzles",
                    "戦術パズル",
                ),
                "READY",
                true,
                Faction::ScoiaTael,
                format!(
                    "{} ({} {})",
                    pick4(
                        locale,
                        "求解器 100% 验题必胜的官方残局，支持撤回 [U] / 重置 [R] / 提示 [H]。",
                        "求解器 100% 驗題必勝的官方殘局，支援撤回 [U] / 重置 [R] / 提示 [H]。",
                        "Solver-verified official tactical Gwent puzzles with Undo, Reset, and Hints.",
                        "解検証済みの公式戦術パズル。戻す・リセット・ヒント対応。"
                    ),
                    data.puzzles.len(),
                    pick4(locale, "关", "關", "puzzles", "問")
                ),
            ),
            (
                pick4(
                    locale,
                    "互动学院教程 (Tutorials)",
                    "互動學院教程 (Tutorials)",
                    "Interactive Tutorials",
                    "インタラクティブ講座",
                ),
                "READY",
                true,
                Faction::Monsters,
                format!(
                    "{} ({} {}, {} {})",
                    pick4(
                        locale,
                        "手把手交互步骤教学：涵盖 6 排、天气、同袍号角、间谍诱饵与领袖实战，自动执行应手。",
                        "手把手交互步驟教學：涵蓋 6 排、天氣、同袍號角、間諜誘餌與領袖實戰，自動執行應手。",
                        "Guided step-by-step drills with scripted opponent followups and friendly feedback.",
                        "ステップ別の実践演習と自動応手で基本から応用まで習得。"
                    ),
                    data.tutorial_chapters.len(),
                    pick4(locale, "课", "課", "lessons", "章"),
                    data.tutorials.len(),
                    pick4(locale, "练", "練", "drills", "演習"),
                ),
            ),
        ],
        _ => vec![
            (
                pick4(
                    locale,
                    "像素画廊 (.px v3 Gallery)",
                    "像素畫廊 (.px v3 Gallery)",
                    "Pixel Gallery (.px v3)",
                    "ピクセルギャラリー (.px v3)",
                ),
                "READY",
                true,
                Faction::NorthernRealms,
                format!(
                    "{} ({} .px v3)",
                    pick4(
                        locale,
                        "以 24-bit Halfblock 原尺寸检视全部原创 16-bit 人物、怪物、阵营徽章与大陆地图精灵。",
                        "以 24-bit Halfblock 原尺寸檢視全部原創 16-bit 人物、怪物、陣營徽章與大陸地圖精靈。",
                        "Inspect all loaded original 16-bit .px v3 portraits, crests, and Continent map live.",
                        "全オリジナル16-bit .px v3スプライトを一覧プレビュー。"
                    ),
                    sprites.len()
                ),
            ),
            (
                pick4(
                    locale,
                    "双栏牌组构筑器 (Deck Builder)",
                    "雙欄牌組構築器 (Deck Builder)",
                    "Dual-Column Deck Builder",
                    "デッキ構築 (Deck Builder)",
                ),
                "READY",
                true,
                Faction::Nilfgaard,
                pick4(
                    locale,
                    "切换 5 大阵营、挑选已拥有领袖，实时校验 >=22 单位 / <=10 特殊并保存至生涯存档。",
                    "切換 5 大陣營、挑選已擁有領袖，即時校驗 >=22 單位 / <=10 特殊並保存至生涯存檔。",
                    "Build & validate career decks across 5 factions (>=22 units, <=10 specials) with 32x40 previews.",
                    "5勢力のキャリアデッキをリアルタイム検証＆32x40プレビュー付きで構築。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "185 卡收藏图鉴 (Collection Binder)",
                    "185 卡收藏圖鑑 (Collection Binder)",
                    "185-Card Collection Binder",
                    "185枚カード図鑑",
                ),
                "READY",
                true,
                Faction::NorthernRealms,
                pick4(
                    locale,
                    "按阵营/类别/已收集与缺失筛选全部 185 卡，查看持有上限、32x40 原尺寸立绘与获取来源。",
                    "按陣營/類別/已收集與缺失篩選全部 185 卡，查看持有上限、32x40 原尺寸立繪與獲取來源。",
                    "Browse & filter all 185 canonical cards with owned/max counts, 32x40 art, and drop sources.",
                    "全185枚を勢力・種類・所持状況で絞込、入手先と32x40イラストを表示。",
                )
                .to_string(),
            ),
            (
                pick4(
                    locale,
                    "录像馆与赛后宏观 Coach",
                    "錄像館與賽後宏觀 Coach",
                    "Replays & Post-Match Coach",
                    "リプレイ＆試合後コーチ",
                ),
                "READY",
                true,
                Faction::ScoiaTael,
                format!(
                    "{} ({}: {saved_replays})",
                    pick4(
                        locale,
                        "逐手同步 6 排棋盘与双方手牌，后台异步 Coach 扫描输出胜率曲线、准确率与 6 大宏观失误诊断。",
                        "逐手同步 6 排棋盤與雙方手牌，後台非同步 Coach 掃描輸出勝率曲線、準確率與 6 大宏觀失誤診斷。",
                        "Ply-by-ply board scrub with async Macro Coach win-prob curve, Multi-PV, and 6 blunder tags.",
                        "盤面同期リプレイ再生＆非同期マクロコーチによる勝率曲線・6種失策診断。"
                    ),
                    pick4(locale, "已存录像", "已存錄像", "Saved replays", "保存済")
                ),
            ),
            (
                pick4(
                    locale,
                    "成就荣誉墙 (Achievements)",
                    "成就榮譽牆 (Achievements)",
                    "Achievements Hall (15)",
                    "実績殿堂 (15)",
                ),
                "READY",
                true,
                Faction::Monsters,
                format!(
                    "{} ({unlocked_achievements}/15)",
                    pick4(
                        locale,
                        "自动追踪 15 项原版昆特牌里程碑成就与实时解锁进度。",
                        "自動追蹤 15 項原版昆特牌里程碑成就與即時解鎖進度。",
                        "Track all 15 Witcher 3 Gwent milestone achievements unlocked across every mode.",
                        "全モードで自動解除される15種類のグウェント実績一覧。"
                    )
                ),
            ),
            (
                pick4(
                    locale,
                    "残局工坊 (Workshop · gwz1:)",
                    "殘局工坊 (Workshop · gwz1:)",
                    "Puzzle Workshop (gwz1:)",
                    "パズル工房 (gwz1:)",
                ),
                "READY",
                true,
                Faction::Skellige,
                pick4(
                    locale,
                    "自定义阵营、天气、手牌与战场，后台一键求解验题、试玩并导入/导出 gwz1: 分享码。",
                    "自訂陣營、天氣、手牌與戰場，後台一鍵求解驗題、試玩並匯入/匯出 gwz1: 分享碼。",
                    "Design custom puzzles, verify solvability asynchronously, play-test, and share via gwz1: codes.",
                    "カスタムパズル作成・非同期解検証・試遊・gwz1:コード共有。",
                )
                .to_string(),
            ),
        ],
    };

    let list_inner = render_panel(
        frame.buffer_mut(),
        body[0],
        Some(tabs[state.category.min(2)]),
        !state.focus_buttons,
        theme,
    );
    let sel_idx = state.cursor.min(entries.len().saturating_sub(1));
    for (idx, (title, badge, ready, _, _)) in entries.iter().enumerate() {
        let y = list_inner.y + (idx as u16) * 2;
        if y >= list_inner.y + list_inner.height {
            break;
        }
        let r = Rect::new(list_inner.x, y, list_inner.width, 1);
        let sel = !state.focus_buttons && sel_idx == idx;
        let st = if sel {
            Style::default()
                .fg(theme.select_fg)
                .bg(theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else if *ready {
            Style::default().fg(theme.text).bg(theme.panel_bg)
        } else {
            Style::default().fg(theme.text_dim).bg(theme.panel_bg)
        };
        fill_rect(frame.buffer_mut(), r, st);
        let prefix = if sel { "▸ " } else { "  " };
        draw_row_with_right_badge(
            frame.buffer_mut(),
            r,
            r.x,
            &format!("{prefix}{title}"),
            st,
            badge,
            Style::default()
                .fg(if *ready {
                    theme.buff_green
                } else {
                    theme.accent
                })
                .bg(if sel { theme.select_bg } else { theme.panel_bg }),
        );
        hits.list_rects.push((r, idx));
    }

    // Right 3-section briefing + emblem preview
    let right_inner = render_panel(
        frame.buffer_mut(),
        body[1],
        Some(pick4(
            locale,
            "模式档案与预览",
            "模式檔案與預覽",
            "Mode Briefing & Preview",
            "モード詳細・プレビュー",
        )),
        false,
        theme,
    );
    if let Some((title, badge, ready, faction, desc)) = entries.get(sel_idx) {
        let r_parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Length(5),
                Constraint::Min(6),
            ])
            .split(right_inner);

        draw_text_clipped(
            frame.buffer_mut(),
            r_parts[0],
            r_parts[0].x,
            r_parts[0].y,
            title,
            Style::default()
                .fg(theme.hero_gold)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        draw_text_clipped(
            frame.buffer_mut(),
            r_parts[0],
            r_parts[0].x,
            r_parts[0].y + 1,
            &format!("Status: {badge}"),
            Style::default()
                .fg(if *ready {
                    theme.buff_green
                } else {
                    theme.accent
                })
                .bg(theme.panel_bg),
        );

        for (i, line) in wrap_text_width(desc, r_parts[1].width as usize)
            .into_iter()
            .enumerate()
        {
            if (i as u16) >= r_parts[1].height {
                break;
            }
            draw_text_clipped(
                frame.buffer_mut(),
                r_parts[1],
                r_parts[1].x,
                r_parts[1].y + i as u16,
                &line,
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
        }

        let sp = sprites.faction_emblem(*faction);
        render_portrait_box(
            frame.buffer_mut(),
            r_parts[2],
            sp,
            *faction,
            &data.faction_name(locale, *faction),
            Some(badge),
            graphics_mode,
            theme,
        );
    }

    let can_launch = entries.get(sel_idx).is_some_and(|e| e.2);
    let b0 = format!(
        "[Enter] {}",
        pick4(locale, "进入模式", "進入模式", "Open Mode", "開始")
    );
    let b1 = format!(
        "[ [/] ] {}",
        pick4(locale, "切换分类", "切換分類", "Switch Tab", "タブ切替")
    );
    let b2 = format!("[Esc] {}", pick4(locale, "返回", "返回", "Back", "戻る"));
    let specs = [
        ButtonSpec::new(&b0, theme.hero_gold).enabled(can_launch),
        ButtonSpec::new(&b1, theme.accent),
        ButtonSpec::new(&b2, theme.border),
    ];
    hits.button_rects = render_button_bar(
        frame,
        outer[2],
        &specs,
        state.button_cursor,
        state.focus_buttons,
        ButtonOrientation::Horizontal,
        2,
        theme,
        glyphs,
    );

    hits
}

/// Render Quick Match Setup screen.
#[allow(clippy::too_many_arguments)]
pub fn render_quick_setup(
    frame: &mut Frame,
    area: Rect,
    state: &QuickSetupState,
    career: &CareerState,
    progress: &ProgressRecord,
    free_mode: bool,
    data: &Data,
    sprites: &Sprites,
    locale: Locale,
    graphics_mode: GraphicsMode,
    external_engine_cmd: Option<&str>,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
) -> ScreenHitMap {
    let mut hits = ScreenHitMap::default();
    fill_rect(
        frame.buffer_mut(),
        area,
        Style::default().fg(theme.text).bg(theme.bg),
    );

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(3),
        ])
        .split(area);

    let (head, mode_pill) = render_panel_with_mode_pill(
        frame.buffer_mut(),
        outer[0],
        Some(pick4(
            locale,
            "快速对战配置 (Quick Match Setup)",
            "快速對戰配置 (Quick Match Setup)",
            "Quick Match Setup",
            "クイック対戦設定",
        )),
        free_mode,
        state.hovered_mode_pill,
        locale,
        theme,
    );
    hits.mode_pill = mode_pill;
    draw_centered_text(
        frame.buffer_mut(),
        head,
        head.y,
        pick4(
            locale,
            "[↑/↓] 选行  [←/→] 切换阵营/自建牌组/72原版NPC  [Enter] 开赛",
            "[↑/↓] 選行  [←/→] 切換陣營/自建牌組/72原版NPC  [Enter] 開賽",
            "[Up/Dn] Row  [Lt/Rt] Cycle Faction/Custom Deck/72 NPCs  [Enter] Start",
            "[↑/↓]選択 [←/→]勢力・自作デッキ・72NPC切替 [Enter]対戦開始",
        ),
        Style::default().fg(theme.text_dim).bg(theme.panel_bg),
    );

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
        .split(outer[1]);

    let left = render_panel(
        frame.buffer_mut(),
        body[0],
        Some(pick4(
            locale,
            "对战参数",
            "對戰參數",
            "Match Parameters",
            "対戦パラメータ",
        )),
        !state.focus_buttons,
        theme,
    );

    let p1_leader = state.leader_id(true, data);
    let p2_leader = state.leader_id(false, data);
    let opp_val = match state.opponent {
        OpponentKind::ExternalGwi => format!(
            "{} ({})",
            state.opponent.label(locale),
            external_engine_cmd.unwrap_or("none")
        ),
        other => other.label(locale).to_string(),
    };

    let (r4, r5, r6) = if state.opponent == OpponentKind::ClassicNpc {
        let total_npcs = data.world.all_npcs().len().max(1);
        let npc_disp = if let Some(npc) = state.selected_npc(data) {
            format!(
                "#{} {} [{}]",
                (state.npc_idx % total_npcs) + 1,
                data.tr(locale, &npc.name_key),
                npc.faction.code()
            )
        } else {
            "-".into()
        };
        let npc_region = state.selected_npc_region_info(data, locale);
        let npc_leader = state
            .selected_npc(data)
            .map(|n| data.card_name_by_id(locale, n.deck.leader))
            .unwrap_or_else(|| "-".into());
        (
            (
                pick4(
                    locale,
                    "原版 NPC 对手",
                    "原版 NPC 對手",
                    "Classic NPC",
                    "クラシックNPC",
                ),
                npc_disp,
            ),
            (
                pick4(
                    locale,
                    "所属地区 / 难度",
                    "所屬地區 / 難度",
                    "Region / Tier",
                    "地域 / 難易度",
                ),
                npc_region,
            ),
            (
                pick4(locale, "NPC 领袖", "NPC 領袖", "NPC Leader", "NPC リーダー"),
                npc_leader,
            ),
        )
    } else {
        (
            (
                pick4(locale, "P2 阵营", "P2 陣營", "P2 Faction", "P2 勢力"),
                data.faction_name(locale, state.p2_faction()),
            ),
            (
                pick4(locale, "P2 牌组", "P2 牌組", "P2 Deck", "P2 デッキ"),
                state.preset_name(false, data, career, progress, locale),
            ),
            (
                pick4(locale, "P2 领袖", "P2 領袖", "P2 Leader", "P2 リーダー"),
                data.card_name_by_id(locale, p2_leader),
            ),
        )
    };

    let r7 = if state.opponent == OpponentKind::AiSpectate {
        let p2_lbl = if external_engine_cmd.is_some() {
            "GWI".to_owned()
        } else {
            state.p2_ai_diff.as_str().to_owned()
        };
        (
            pick4(
                locale,
                "观战 AI 难度 (P1/P2)",
                "觀戰 AI 難度 (P1/P2)",
                "Spectate AI Tiers",
                "観戦AI難易度 (P1/P2)",
            ),
            format!(
                "{} vs {p2_lbl} (#{})",
                state.p1_ai_diff.as_str(),
                state.seed
            ),
        )
    } else {
        (
            pick4(locale, "随机种子", "隨機種子", "Match Seed", "乱数シード"),
            format!("#{}", state.seed),
        )
    };

    let rows: [(&str, String); QuickSetupState::ROW_COUNT] = [
        (
            pick4(locale, "P1 阵营", "P1 陣營", "P1 Faction", "P1 勢力"),
            data.faction_name(locale, state.p1_faction()),
        ),
        (
            pick4(locale, "P1 牌组", "P1 牌組", "P1 Deck", "P1 デッキ"),
            state.preset_name(true, data, career, progress, locale),
        ),
        (
            pick4(locale, "P1 领袖", "P1 領袖", "P1 Leader", "P1 リーダー"),
            data.card_name_by_id(locale, p1_leader),
        ),
        (
            pick4(locale, "对手类型", "對手類型", "Opponent", "対戦相手"),
            opp_val,
        ),
        r4,
        r5,
        r6,
        r7,
    ];

    let stride: u16 = if left.height >= (QuickSetupState::ROW_COUNT as u16) * 2 - 1 {
        2
    } else {
        1
    };
    for (idx, (label, val)) in rows.iter().enumerate() {
        let y = left.y + (idx as u16) * stride;
        if y >= left.y + left.height {
            break;
        }
        let r = Rect::new(left.x, y, left.width, 1);
        let sel = !state.focus_buttons && state.cursor == idx;
        let st = if sel {
            Style::default()
                .fg(theme.select_fg)
                .bg(theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text).bg(theme.panel_bg)
        };
        fill_rect(frame.buffer_mut(), r, st);
        let prefix = if sel { "▸ " } else { "  " };
        let val_disp = if sel {
            format!("< {val} >")
        } else {
            val.clone()
        };
        draw_row_with_right_badge(
            frame.buffer_mut(),
            r,
            r.x,
            &format!("{prefix}{label}"),
            st,
            &truncate_ellipsis(&val_disp, (left.width as usize / 2).max(12)),
            Style::default()
                .fg(if sel { theme.hero_gold } else { theme.accent })
                .bg(if sel { theme.select_bg } else { theme.panel_bg })
                .add_modifier(Modifier::BOLD),
        );
        hits.list_rects.push((r, idx));
    }

    // Right preview: focused side's leader portrait + deck validation summary
    let preview_is_p1 = state.cursor <= 3;
    let (preview_faction, preview_deck, preview_title, preview_subdesc) =
        if !preview_is_p1 && state.opponent == OpponentKind::ClassicNpc {
            if let Some(npc) = state.selected_npc(data) {
                (
                    npc.faction,
                    npc.deck.clone(),
                    format!("NPC: {}", data.tr(locale, &npc.name_key)),
                    state.selected_npc_region_info(data, locale),
                )
            } else {
                (
                    state.p2_faction(),
                    state.build_deck(false, data, career, progress),
                    "P2 Deck & Leader".into(),
                    state.preset_desc(false, data, career, progress, locale),
                )
            }
        } else if preview_is_p1 {
            (
                state.p1_faction(),
                state.build_deck(true, data, career, progress),
                "P1 Deck & Leader".into(),
                state.preset_desc(true, data, career, progress, locale),
            )
        } else {
            (
                state.p2_faction(),
                state.build_deck(false, data, career, progress),
                "P2 Deck & Leader".into(),
                state.preset_desc(false, data, career, progress, locale),
            )
        };
    let preview_leader = data.catalog.get(preview_deck.leader);
    let right = render_panel(
        frame.buffer_mut(),
        body[1],
        Some(&preview_title),
        false,
        theme,
    );
    let r_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(6)])
        .split(right);

    if let Some(ld) = preview_leader {
        let (sp, _) = sprites.card_or_fallback(&ld.sprite_key, preview_faction);
        render_portrait_box(
            frame.buffer_mut(),
            r_split[0],
            sp,
            preview_faction,
            &data.card_name(locale, ld),
            Some(preview_faction.code()),
            graphics_mode,
            theme,
        );
    }

    let summary_box = r_split[1];
    let mut y = summary_box.y;
    let max_y = summary_box.y + summary_box.height;
    let val_line = match DeckValidator::validate(&preview_deck, &data.catalog, None) {
        Ok(s) => format!(
            "OK | Units:{} (Heroes:{}) | Sp:{} | Power:{}",
            s.unit_cards, s.hero_cards, s.special_cards, s.total_unit_strength
        ),
        Err(errs) => format!("Deck warning ({} issues)", errs.len()),
    };
    if y < max_y {
        draw_text_clipped(
            frame.buffer_mut(),
            summary_box,
            summary_box.x,
            y,
            &val_line,
            Style::default()
                .fg(theme.buff_green)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        y += 1;
    }
    if y < max_y && !preview_subdesc.is_empty() {
        draw_text_clipped(
            frame.buffer_mut(),
            summary_box,
            summary_box.x,
            y,
            &preview_subdesc,
            Style::default().fg(theme.accent).bg(theme.panel_bg),
        );
        y += 1;
    }
    if y < max_y {
        let passive = data.faction_passive(locale, preview_faction);
        for line in wrap_text_width(&passive, summary_box.width as usize) {
            if y >= max_y {
                break;
            }
            draw_text_clipped(
                frame.buffer_mut(),
                summary_box,
                summary_box.x,
                y,
                &line,
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
            y += 1;
        }
    }
    if let Some(ld) = preview_leader {
        let ab = data.card_ability_desc(locale, ld);
        for line in wrap_text_width(&ab, summary_box.width as usize) {
            if y >= max_y {
                break;
            }
            draw_text_clipped(
                frame.buffer_mut(),
                summary_box,
                summary_box.x,
                y,
                &line,
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
            y += 1;
        }
    }

    let b0 = format!(
        "[Enter] {}",
        pick4(
            locale,
            "开始对局!",
            "開始對局!",
            "Start Match!",
            "対戦開始!"
        )
    );
    let b1 = format!(
        "[F5] {}",
        pick4(locale, "随机种子", "隨機種子", "New Seed", "シード変更")
    );
    let b2 = format!("[Esc] {}", pick4(locale, "返回", "返回", "Back", "戻る"));
    let specs = [
        ButtonSpec::new(&b0, theme.hero_gold),
        ButtonSpec::new(&b1, theme.accent),
        ButtonSpec::new(&b2, theme.border),
    ];
    hits.button_rects = render_button_bar(
        frame,
        outer[2],
        &specs,
        state.button_cursor,
        state.focus_buttons,
        ButtonOrientation::Horizontal,
        2,
        theme,
        glyphs,
    );

    hits
}

/// Render System Settings screen with live 7-theme palette swatches and Reset confirmation modal.
#[allow(clippy::too_many_arguments)]
pub fn render_settings_screen(
    frame: &mut Frame,
    area: Rect,
    state: &SettingsState,
    settings: &SettingsRecord,
    detected_pad: Option<&str>,
    detected_style: GamepadPromptStyle,
    sprite_count: usize,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
) -> ScreenHitMap {
    let mut hits = ScreenHitMap::default();
    let locale = settings.locale;
    fill_rect(
        frame.buffer_mut(),
        area,
        Style::default().fg(theme.text).bg(theme.bg),
    );

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(3),
        ])
        .split(area);

    let (head, mode_pill) = render_panel_with_mode_pill(
        frame.buffer_mut(),
        outer[0],
        Some(pick4(
            locale,
            "系统设置 (System Settings)",
            "系統設定 (System Settings)",
            "System Settings",
            "システム設定",
        )),
        settings.free_mode,
        state.hovered_mode_pill,
        locale,
        theme,
    );
    hits.mode_pill = mode_pill;
    draw_centered_text(
        frame.buffer_mut(),
        head,
        head.y,
        pick4(
            locale,
            "所有改动实时原子写入 settings.json",
            "所有改動即時原子寫入 settings.json",
            "All changes save atomically to settings.json",
            "変更は settings.json に即時アトミック保存されます",
        ),
        Style::default().fg(theme.text_dim).bg(theme.panel_bg),
    );

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
        .split(outer[1]);

    let left = render_panel(
        frame.buffer_mut(),
        body[0],
        Some(pick4(locale, "配置项", "配置項", "Preferences", "設定項目")),
        !state.focus_buttons && !state.confirm_reset_open,
        theme,
    );

    let swap_lbl = if settings.controls.swap_confirm_cancel {
        pick4(
            locale,
            "已交换 (东确认)",
            "已交換 (東確認)",
            "Swapped (East=OK)",
            "入替済",
        )
    } else {
        pick4(
            locale,
            "标准 (南确认)",
            "標準 (南確認)",
            "Standard (South=OK)",
            "標準",
        )
    };

    let rows: [(&str, String); SettingsState::ROW_COUNT] = [
        (
            pick4(locale, "界面语言", "介面語言", "Language", "言語"),
            locale_label(settings.locale).to_string(),
        ),
        (
            pick4(
                locale,
                "终端主题 (7套)",
                "終端主題 (7套)",
                "Theme (7 Witcher)",
                "テーマ (7種)",
            ),
            settings.theme.name(locale).to_string(),
        ),
        (
            pick4(
                locale,
                "渲染模式",
                "渲染模式",
                "Graphics Mode",
                "描画モード",
            ),
            settings.graphics_mode.label(locale).to_string(),
        ),
        (
            pick4(
                locale,
                "演出速度",
                "演出速度",
                "Animation Speed",
                "演出速度",
            ),
            settings.anim_speed.label(locale).to_string(),
        ),
        (
            pick4(
                locale,
                "Pass 防误触",
                "Pass 防誤觸",
                "Pass Protection",
                "パス誤操作防止",
            ),
            settings.pass_confirm_mode.label(locale).to_string(),
        ),
        (
            pick4(
                locale,
                "手柄提示风格",
                "手把提示風格",
                "Gamepad Prompts",
                "パッド表示",
            ),
            settings.controls.prompt_style.label(locale).to_string(),
        ),
        (
            pick4(
                locale,
                "手柄确认/取消",
                "手把確認/取消",
                "Pad Confirm/Cancel",
                "決定/キャンセル",
            ),
            swap_lbl.to_string(),
        ),
        (
            pick4(
                locale,
                "卡池与解锁模式 [F]",
                "卡池與解鎖模式 [F]",
                "Card Pool Mode [F]",
                "カードプール設定 [F]",
            ),
            if settings.free_mode {
                pick4(
                    locale,
                    "自由卡池 (185全卡&全对手)",
                    "自由卡池 (185全卡&全對手)",
                    "Free Pool (All 185 & NPCs)",
                    "フリー (全185枚＆全NPC)",
                )
            } else {
                pick4(
                    locale,
                    "★生涯卡池 (收集锁)",
                    "★生涯卡池 (收集鎖)",
                    "★Career Pool (Locked)",
                    "★キャリア (収集制限)",
                )
            }
            .to_string(),
        ),
        (
            pick4(
                locale,
                "精灵热重载",
                "精靈熱重載",
                "Hot Reload Sprites",
                "スプライト再読込",
            ),
            format!("[Ctrl+R] ({sprite_count} .px)"),
        ),
        (
            pick4(
                locale,
                "重置全部存档",
                "重置全部存檔",
                "Reset All Saves",
                "全セーブ初期化",
            ),
            pick4(
                locale,
                "[Enter] 需二次确认",
                "[Enter] 需二次確認",
                "[Enter] Confirm",
                "[Enter] 要確認",
            )
            .to_string(),
        ),
    ];

    let stride: u16 = if left.height >= (SettingsState::ROW_COUNT as u16) * 2 - 1 {
        2
    } else {
        1
    };
    for (idx, (label, val)) in rows.iter().enumerate() {
        let y = left.y + (idx as u16) * stride;
        if y >= left.y + left.height {
            break;
        }
        let r = Rect::new(left.x, y, left.width, 1);
        let sel = !state.focus_buttons && !state.confirm_reset_open && state.cursor == idx;
        let is_danger = idx == 9;
        let st = if sel {
            Style::default()
                .fg(theme.select_fg)
                .bg(theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else if is_danger {
            Style::default().fg(theme.debuff_red).bg(theme.panel_bg)
        } else {
            Style::default().fg(theme.text).bg(theme.panel_bg)
        };
        fill_rect(frame.buffer_mut(), r, st);
        let prefix = if sel { "▸ " } else { "  " };
        let val_disp = if sel && idx <= 7 {
            format!("< {val} >")
        } else {
            val.clone()
        };
        draw_row_with_right_badge(
            frame.buffer_mut(),
            r,
            r.x,
            &format!("{prefix}{label}"),
            st,
            &truncate_ellipsis(&val_disp, (left.width as usize / 2).max(14)),
            Style::default()
                .fg(if is_danger {
                    theme.debuff_red
                } else if sel {
                    theme.hero_gold
                } else {
                    theme.accent
                })
                .bg(if sel { theme.select_bg } else { theme.panel_bg }),
        );
        hits.list_rects.push((r, idx));
    }

    // Right panel: 7-theme live color palette preview + controller status
    let right = render_panel(
        frame.buffer_mut(),
        body[1],
        Some(pick4(
            locale,
            "主题色板与设备状态",
            "主題色板與設備狀態",
            "Theme Swatches & Devices",
            "テーマ色見本・機器状態",
        )),
        false,
        theme,
    );
    let mut y = right.y;
    let max_y = right.y + right.height;
    for th in ThemeId::ALL {
        if y >= max_y {
            break;
        }
        let pal = th.palette();
        let active = th == settings.theme;
        let mark = if active { "▸" } else { " " };
        let buf = frame.buffer_mut();
        let sw = [
            pal.bg,
            pal.panel_bg,
            pal.border_focus,
            pal.hero_gold,
            pal.buff_green,
            pal.ruby_alive,
        ];
        let mut x = right.x;
        buf.set_string(
            x,
            y,
            mark,
            Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
        );
        x += 2;
        for c in sw {
            if x + 2 <= right.x + right.width {
                buf.set_string(x, y, "██", Style::default().fg(c).bg(theme.panel_bg));
                x += 2;
            }
        }
        draw_text_clipped(
            buf,
            right,
            x + 1,
            y,
            th.code(),
            Style::default()
                .fg(if active {
                    theme.hero_gold
                } else {
                    theme.text_dim
                })
                .bg(theme.panel_bg)
                .add_modifier(if active {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        );
        y += 1;
    }

    y += 1;
    if y < max_y {
        let pad_status = match detected_pad {
            Some(name) => format!("Gamepad: {name} ({detected_style:?})"),
            None => pick4(
                locale,
                "手柄: 未检测到 (支持 XInput / PS / Switch)",
                "手把: 未偵測到 (支援 XInput / PS / Switch)",
                "Gamepad: None (XInput / PS / Switch ready)",
                "パッド: 未接続 (XInput / PS / Switch対応)",
            )
            .to_string(),
        };
        for line in wrap_text_width(&pad_status, right.width as usize) {
            if y >= max_y {
                break;
            }
            draw_text_clipped(
                frame.buffer_mut(),
                right,
                right.x,
                y,
                &line,
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
            y += 1;
        }
    }

    let b0 = format!(
        "[Esc] {}",
        pick4(
            locale,
            "保存并返回",
            "保存並返回",
            "Save & Back",
            "保存して戻る"
        )
    );
    let specs = [ButtonSpec::new(&b0, theme.hero_gold)];
    hits.button_rects = render_button_bar(
        frame,
        outer[2],
        &specs,
        state.button_cursor,
        state.focus_buttons && !state.confirm_reset_open,
        ButtonOrientation::Horizontal,
        2,
        theme,
        glyphs,
    );

    // Forced secondary confirmation modal for Reset All Saves
    if state.confirm_reset_open {
        let modal = centered_rect(area, 56, 9);
        let minner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(pick4(
                locale,
                "确认重置全部存档?",
                "確認重置全部存檔?",
                "Confirm Reset All Saves?",
                "全セーブ初期化の確認",
            )),
            theme.panel_bg,
            theme.debuff_red,
            true,
            theme,
        );
        let msplit = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(3)])
            .split(minner);
        draw_centered_text(
            frame.buffer_mut(),
            msplit[0],
            msplit[0].y + 1,
            pick4(
                locale,
                "此操作将清除 settings / career / progress 与录像!",
                "此操作將清除 settings / career / progress 與錄像!",
                "This will erase settings, career, progress, and replays!",
                "settings / career / progress とリプレイを消去します!",
            ),
            Style::default()
                .fg(theme.debuff_red)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        let mb0 = pick4(
            locale,
            "[Esc] 取消",
            "[Esc] 取消",
            "[Esc] Cancel",
            "[Esc] キャンセル",
        );
        let mb1 = pick4(
            locale,
            "[Enter] 确认清除",
            "[Enter] 確認清除",
            "[Enter] Erase All",
            "[Enter] 初期化実行",
        );
        let mspecs = [
            ButtonSpec::new(mb0, theme.border),
            ButtonSpec::new(mb1, theme.debuff_red),
        ];
        hits.modal_buttons = render_button_bar(
            frame,
            msplit[1],
            &mspecs,
            state.confirm_reset_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }

    hits
}

pub fn apply_settings_delta(settings: &mut SettingsRecord, row: usize, forward: bool) {
    match row {
        0 => {
            settings.locale = if forward {
                crate::data::locale_next(settings.locale)
            } else {
                crate::data::locale_prev(settings.locale)
            };
        }
        1 => {
            settings.theme = if forward {
                settings.theme.next()
            } else {
                settings.theme.prev()
            };
        }
        2 => {
            settings.graphics_mode = settings.graphics_mode.toggle();
        }
        3 => {
            settings.anim_speed = if forward {
                settings.anim_speed.next()
            } else {
                settings.anim_speed.prev()
            };
        }
        4 => {
            settings.pass_confirm_mode = if forward {
                settings.pass_confirm_mode.next()
            } else {
                settings.pass_confirm_mode.prev()
            };
        }
        5 => {
            settings.controls.prompt_style = if forward {
                settings.controls.prompt_style.next()
            } else {
                settings.controls.prompt_style.prev()
            };
        }
        6 => {
            settings.controls.swap_confirm_cancel = !settings.controls.swap_confirm_cancel;
        }
        7 => {
            settings.free_mode = !settings.free_mode;
        }
        _ => {}
    }
}
