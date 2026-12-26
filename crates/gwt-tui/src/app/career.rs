// SPDX-License-Identifier: GPL-3.0-only
//! ① Continent Career & HD World Map (`app/career.rs`):
//! - Halfblock `maps/continent_map.px` (160x90 / 96x54) with 6 region cursor anchors
//! - 22 settlements & 72 NPCs (unlock checks, drops, crowns, real 6-row battle launch)
//! - Regional Merchant Card Shop (`CareerState::buy_shop_offer`)
//! - "A Miraculous Guide to Gwent" live missing-card tracker (`CareerState::miraculous_guide`)
//! - Dual 4-round elimination Tournaments (Passiflora High Stakes & Beauclair Skellige)
//! - Forced secondary confirmation modal for New / Reset Career.

use crate::data::{Data, Locale, pick4};
use crate::input::{InputAction, PromptGlyphs};
use crate::renderer::halfblock::{
    GraphicsMode, SpriteBackdrop, compute_sprite_viewport, render_portrait_box,
    render_sprite_halfblock,
};
use crate::renderer::px3::Sprite;
use crate::renderer::sprite_loader::Sprites;
use crate::storage::ProgressRecord;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{
    centered_rect, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, render_panel_with_mode_pill,
    truncate_ellipsis, wrap_text_width,
};
use gwt_core::{CareerState, DeckValidator, Faction, TournamentId};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CareerTab {
    #[default]
    WorldNpcs,
    Shop,
    MiraculousGuide,
    Tournaments,
}

impl CareerTab {
    pub const ALL: [Self; 4] = [
        Self::WorldNpcs,
        Self::Shop,
        Self::MiraculousGuide,
        Self::Tournaments,
    ];

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::WorldNpcs => pick4(
                locale,
                "大陆巡礼 (72 NPC)",
                "大陸巡禮 (72 NPC)",
                "World & 72 NPCs",
                "大陸マップ (72人)",
            ),
            Self::Shop => pick4(locale, "商人商店", "商人商店", "Card Shop", "カード商店"),
            Self::MiraculousGuide => pick4(
                locale,
                "昆特牌神奇指南",
                "昆特牌神奇指南",
                "Miraculous Guide",
                "グウェントの書",
            ),
            Self::Tournaments => pick4(
                locale,
                "双 4 轮锦标赛",
                "雙 4 輪錦標賽",
                "Tournaments",
                "二大トーナメント",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingSourceTarget {
    Npc { region_idx: usize, npc_idx: usize },
    Shop { region_idx: usize, offer_idx: usize },
}

#[derive(Debug, Clone)]
pub struct MissingCardSource {
    pub card_name: String,
    pub source_label: String,
    pub target: MissingSourceTarget,
}

#[derive(Debug, Default, Clone)]
pub struct CareerHitMap {
    pub mode_pill: Option<HitRect>,
    pub settlement_toggle_rect: Option<HitRect>,
    pub tab_rects: Vec<(HitRect, usize)>,
    pub map_pin_rects: Vec<(HitRect, usize)>,
    pub region_rects: Vec<(HitRect, usize)>,
    pub list_rects: Vec<(HitRect, usize)>,
    pub guide_source_rects: Vec<(HitRect, usize)>,
    pub tourney_round_rects: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
    pub modal_buttons: Vec<HitRect>,
}

pub enum CareerEvent {
    LaunchNpcMatch(String),
    LaunchFreeNpcMatch {
        npc_id: String,
        tournament_id: Option<TournamentId>,
    },
    LaunchTournamentRound {
        tournament_id: TournamentId,
        npc_id: String,
    },
    OpenDeckBuilder,
    OpenCollection,
    ToggleFreeMode,
    SaveCareer,
    ResetCareer,
    Back,
}

#[derive(Debug, Default)]
pub struct CareerUiState {
    pub tab_idx: usize,
    pub region_idx: usize,
    pub list_cursor: usize,
    pub list_scroll: usize,
    pub guide_source_cursor: usize,
    pub guide_source_scroll: usize,
    pub show_settlements: bool,
    pub tournament_idx: usize,
    pub free_tourney_round: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_tab: Option<usize>,
    pub hovered_map_pin: Option<usize>,
    pub hovered_mode_pill: bool,
    pub confirm_reset_open: bool,
    pub confirm_reset_cursor: usize,
    pub notice: Option<String>,
    pub hits: CareerHitMap,
}

impl CareerUiState {
    pub fn tab(&self) -> CareerTab {
        CareerTab::ALL[self.tab_idx % CareerTab::ALL.len()]
    }

    pub fn toggle_settlements(&mut self, locale: Locale) {
        self.show_settlements = !self.show_settlements;
        self.notice = Some(
            if self.show_settlements {
                pick4(
                    locale,
                    "地图已开启 22 聚落点位标注",
                    "地圖已開啟 22 聚落點位標註",
                    "Map: 22 settlement markers ON",
                    "地図：22拠点マーカーを表示",
                )
            } else {
                pick4(
                    locale,
                    "地图已隐藏 22 聚落点位标注",
                    "地圖已隱藏 22 聚落點位標註",
                    "Map: 22 settlement markers OFF",
                    "地図：22拠点マーカーを非表示",
                )
            }
            .to_owned(),
        );
    }

    pub fn missing_sources_for_region(
        region_idx: usize,
        career: &CareerState,
        data: &Data,
        locale: Locale,
    ) -> Vec<MissingCardSource> {
        let Some(region) = data.world.regions.get(region_idx) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (npc_idx, npc) in region.npcs.iter().enumerate() {
            if let Some(cid) = npc.guaranteed_drop
                && let Some(def) = data.catalog.get(cid)
                && career.inventory.count(cid) < def.max_copies
            {
                out.push(MissingCardSource {
                    card_name: data.card_name(locale, def),
                    source_label: format!("NPC: {}", data.tr(locale, &npc.name_key)),
                    target: MissingSourceTarget::Npc {
                        region_idx,
                        npc_idx,
                    },
                });
            }
        }
        let offers = data.world.shops_in_region(&region.id);
        for (offer_idx, offer) in offers.iter().enumerate() {
            let bought = career.purchased_offers.get(&offer.id).copied().unwrap_or(0);
            let remaining_stock = offer.stock.saturating_sub(bought);
            if remaining_stock > 0
                && let Some(def) = data.catalog.get(offer.card_def_id)
                && career.inventory.count(offer.card_def_id) < def.max_copies
            {
                out.push(MissingCardSource {
                    card_name: data.card_name(locale, def),
                    source_label: format!(
                        "{}: {}Cr",
                        pick4(locale, "商店", "商店", "Shop", "商店"),
                        offer.price
                    ),
                    target: MissingSourceTarget::Shop {
                        region_idx,
                        offer_idx,
                    },
                });
            }
        }
        out
    }

    pub fn jump_to_missing_source(&mut self, source: &MissingCardSource, locale: Locale) {
        match source.target {
            MissingSourceTarget::Npc {
                region_idx,
                npc_idx,
            } => {
                self.region_idx = region_idx;
                self.tab_idx = 0; // WorldNpcs
                self.list_cursor = npc_idx;
                self.list_scroll = npc_idx.saturating_sub(2);
                self.focus_buttons = false;
                self.notice = Some(format!(
                    "{}: {} ({})",
                    pick4(
                        locale,
                        "已定位缺卡对手",
                        "已定位缺卡對手",
                        "Located NPC",
                        "対戦相手へ移動"
                    ),
                    source.card_name,
                    source.source_label
                ));
            }
            MissingSourceTarget::Shop {
                region_idx,
                offer_idx,
            } => {
                self.region_idx = region_idx;
                self.tab_idx = 1; // Shop
                self.list_cursor = offer_idx;
                self.list_scroll = offer_idx.saturating_sub(2);
                self.focus_buttons = false;
                self.notice = Some(format!(
                    "{}: {} ({})",
                    pick4(
                        locale,
                        "已定位商店卡牌",
                        "已定位商店卡牌",
                        "Located Shop",
                        "商店へ移動"
                    ),
                    source.card_name,
                    source.source_label
                ));
            }
        }
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        career: &mut CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<CareerEvent> {
        if self.confirm_reset_open {
            match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.confirm_reset_cursor = 1 - self.confirm_reset_cursor;
                }
                InputAction::Confirm => {
                    let do_reset = self.confirm_reset_cursor == 1;
                    self.confirm_reset_open = false;
                    if do_reset {
                        return Some(CareerEvent::ResetCareer);
                    }
                }
                InputAction::Cancel => self.confirm_reset_open = false,
                _ => {}
            }
            return None;
        }

        let region_count = data.world.regions.len();
        if region_count == 0 {
            if matches!(action, InputAction::Cancel | InputAction::Quit) {
                return Some(CareerEvent::Back);
            }
            return None;
        }
        let cur_region = &data.world.regions[self.region_idx % region_count];
        let guide_sources = if self.tab() == CareerTab::MiraculousGuide {
            Self::missing_sources_for_region(self.region_idx % region_count, career, data, locale)
        } else {
            Vec::new()
        };
        let item_count = match self.tab() {
            CareerTab::WorldNpcs => cur_region.npcs.len(),
            CareerTab::Shop => data.world.shops_in_region(&cur_region.id).len(),
            CareerTab::MiraculousGuide => guide_sources.len(),
            CareerTab::Tournaments => data.world.tournaments.len(),
        };

        match action {
            InputAction::PrevTab => {
                self.tab_idx = (self.tab_idx + CareerTab::ALL.len() - 1) % CareerTab::ALL.len();
                self.list_cursor = 0;
                self.list_scroll = 0;
                self.focus_buttons = false;
            }
            InputAction::NextTab | InputAction::Inspect => {
                self.tab_idx = (self.tab_idx + 1) % CareerTab::ALL.len();
                self.list_cursor = 0;
                self.list_scroll = 0;
                self.focus_buttons = false;
            }
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 4) % 5;
                } else if self.tab() == CareerTab::Tournaments {
                    if free_mode {
                        let rlen = data
                            .world
                            .tournaments
                            .get(self.tournament_idx)
                            .map(|t| t.rounds.len().max(1))
                            .unwrap_or(4);
                        self.free_tourney_round = (self.free_tourney_round + rlen - 1) % rlen;
                    } else {
                        let tlen = data.world.tournaments.len().max(1);
                        self.tournament_idx = (self.tournament_idx + tlen - 1) % tlen;
                    }
                } else {
                    self.region_idx = (self.region_idx + region_count - 1) % region_count;
                    self.list_cursor = 0;
                    self.list_scroll = 0;
                    self.guide_source_cursor = 0;
                    self.guide_source_scroll = 0;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 5;
                } else if self.tab() == CareerTab::Tournaments {
                    if free_mode {
                        let rlen = data
                            .world
                            .tournaments
                            .get(self.tournament_idx)
                            .map(|t| t.rounds.len().max(1))
                            .unwrap_or(4);
                        self.free_tourney_round = (self.free_tourney_round + 1) % rlen;
                    } else {
                        let tlen = data.world.tournaments.len().max(1);
                        self.tournament_idx = (self.tournament_idx + 1) % tlen;
                    }
                } else {
                    self.region_idx = (self.region_idx + 1) % region_count;
                    self.list_cursor = 0;
                    self.list_scroll = 0;
                    self.guide_source_cursor = 0;
                    self.guide_source_scroll = 0;
                }
            }
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if self.tab() == CareerTab::MiraculousGuide {
                    if !guide_sources.is_empty() {
                        self.guide_source_cursor = (self.guide_source_cursor + guide_sources.len()
                            - 1)
                            % guide_sources.len();
                    }
                } else if item_count > 0 {
                    if self.tab() == CareerTab::Tournaments {
                        self.tournament_idx = (self.tournament_idx + item_count - 1) % item_count;
                    } else {
                        self.list_cursor = (self.list_cursor + item_count - 1) % item_count;
                    }
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if self.tab() == CareerTab::MiraculousGuide {
                        if !guide_sources.is_empty()
                            && self.guide_source_cursor + 1 < guide_sources.len()
                        {
                            self.guide_source_cursor += 1;
                        } else {
                            self.focus_buttons = true;
                        }
                    } else if self.tab() == CareerTab::Tournaments {
                        if self.tournament_idx + 1 < item_count {
                            self.tournament_idx += 1;
                        } else {
                            self.focus_buttons = true;
                        }
                    } else if item_count > 0 && self.list_cursor + 1 < item_count {
                        self.list_cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::PagePrev => {
                if self.tab() == CareerTab::Tournaments {
                    self.tournament_idx = self.tournament_idx.saturating_sub(1);
                } else {
                    self.list_cursor = self.list_cursor.saturating_sub(6);
                }
            }
            InputAction::PageNext => {
                if item_count > 0 {
                    if self.tab() == CareerTab::Tournaments {
                        self.tournament_idx = (self.tournament_idx + 1).min(item_count - 1);
                    } else {
                        self.list_cursor = (self.list_cursor + 6).min(item_count - 1);
                    }
                }
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    return self.trigger_button(
                        self.button_cursor,
                        career,
                        free_mode,
                        data,
                        locale,
                    );
                }
                return self.activate_primary(career, free_mode, data, locale);
            }
            InputAction::Cancel | InputAction::Quit => return Some(CareerEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        self.hovered_tab = None;
        self.hovered_map_pin = None;
        self.hovered_mode_pill = false;

        if self.confirm_reset_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_reset_cursor = i;
            }
            return;
        }
        if self.hits.mode_pill.is_some_and(|r| r.contains(pos)) {
            self.hovered_mode_pill = true;
            return;
        }
        for &(r, idx) in &self.hits.tab_rects {
            if r.contains(pos) {
                self.hovered_tab = Some(idx);
                return;
            }
        }
        for &(r, idx) in &self.hits.map_pin_rects {
            if r.contains(pos) {
                self.hovered_map_pin = Some(idx);
                if self.region_idx != idx {
                    self.region_idx = idx;
                    self.list_cursor = 0;
                    self.list_scroll = 0;
                }
                self.focus_buttons = false;
                return;
            }
        }
        for &(r, idx) in &self.hits.region_rects {
            if r.contains(pos) {
                if self.region_idx != idx {
                    self.region_idx = idx;
                    self.list_cursor = 0;
                    self.list_scroll = 0;
                }
                self.focus_buttons = false;
                return;
            }
        }
        for &(r, idx) in &self.hits.guide_source_rects {
            if r.contains(pos) {
                self.guide_source_cursor = idx;
                self.focus_buttons = false;
                return;
            }
        }
        for &(r, idx) in &self.hits.tourney_round_rects {
            if r.contains(pos) {
                self.free_tourney_round = idx;
                self.focus_buttons = false;
                return;
            }
        }
        for &(r, idx) in &self.hits.list_rects {
            if r.contains(pos) {
                if self.tab() == CareerTab::Tournaments {
                    self.tournament_idx = idx;
                } else {
                    self.list_cursor = idx;
                }
                self.focus_buttons = false;
                return;
            }
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
        }
    }

    pub fn handle_click(
        &mut self,
        pos: Position,
        career: &mut CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<CareerEvent> {
        if self.confirm_reset_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_reset_cursor = i;
                return self.handle_action(InputAction::Confirm, career, free_mode, data, locale);
            }
            return None;
        }
        if self.hits.mode_pill.is_some_and(|r| r.contains(pos)) {
            return Some(CareerEvent::ToggleFreeMode);
        }
        if self
            .hits
            .settlement_toggle_rect
            .is_some_and(|r| r.contains(pos))
        {
            self.toggle_settlements(locale);
            return None;
        }
        for &(r, idx) in &self.hits.guide_source_rects {
            if r.contains(pos) {
                self.guide_source_cursor = idx;
                self.focus_buttons = false;
                let sources = Self::missing_sources_for_region(
                    self.region_idx % data.world.regions.len().max(1),
                    career,
                    data,
                    locale,
                );
                if let Some(src) = sources.get(idx) {
                    self.jump_to_missing_source(src, locale);
                }
                return None;
            }
        }
        for &(r, round_idx) in &self.hits.tourney_round_rects {
            if r.contains(pos) {
                let already = self.free_tourney_round == round_idx;
                self.free_tourney_round = round_idx;
                self.focus_buttons = false;
                if free_mode && already {
                    return self.activate_primary(career, free_mode, data, locale);
                }
                return None;
            }
        }
        for &(r, idx) in &self.hits.tab_rects {
            if r.contains(pos) {
                self.tab_idx = idx;
                self.list_cursor = 0;
                self.list_scroll = 0;
                self.focus_buttons = false;
                return None;
            }
        }
        for &(r, idx) in &self.hits.map_pin_rects {
            if r.contains(pos) {
                self.region_idx = idx;
                self.list_cursor = 0;
                self.list_scroll = 0;
                self.focus_buttons = false;
                return None;
            }
        }
        for &(r, idx) in &self.hits.region_rects {
            if r.contains(pos) {
                self.region_idx = idx;
                self.list_cursor = 0;
                self.list_scroll = 0;
                self.focus_buttons = false;
                return None;
            }
        }
        if let Some(idx) = self
            .hits
            .list_rects
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            if self.tab() == CareerTab::MiraculousGuide {
                self.region_idx = idx;
                self.list_cursor = idx;
                self.guide_source_cursor = 0;
                self.guide_source_scroll = 0;
                self.focus_buttons = false;
                return None;
            }
            let already_focused = !self.focus_buttons
                && if self.tab() == CareerTab::Tournaments {
                    self.tournament_idx == idx
                } else {
                    self.list_cursor == idx
                };
            if self.tab() == CareerTab::Tournaments {
                self.tournament_idx = idx;
            } else {
                self.list_cursor = idx;
            }
            self.focus_buttons = false;
            if already_focused {
                return self.activate_primary(career, free_mode, data, locale);
            }
            return None;
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            return self.trigger_button(i, career, free_mode, data, locale);
        }
        None
    }

    fn trigger_button(
        &mut self,
        idx: usize,
        career: &mut CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<CareerEvent> {
        match idx {
            0 => self.activate_primary(career, free_mode, data, locale),
            1 => Some(CareerEvent::OpenDeckBuilder),
            2 => Some(CareerEvent::OpenCollection),
            3 => {
                if free_mode {
                    self.notice = Some(
                        pick4(
                            locale,
                            "自由模式下不可重置生涯档案，请先按 [F] 切回生涯模式",
                            "自由模式下不可重置生涯檔案，請先按 [F] 切回生涯模式",
                            "Career reset is disabled in Free Mode (press [F] for Career)",
                            "フリーモード中はキャリア初期化できません（[F]で切替）",
                        )
                        .to_string(),
                    );
                } else {
                    self.confirm_reset_open = true;
                    self.confirm_reset_cursor = 0;
                }
                None
            }
            _ => Some(CareerEvent::Back),
        }
    }

    fn activate_primary(
        &mut self,
        career: &mut CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<CareerEvent> {
        let region = data.world.regions.get(self.region_idx)?;
        match self.tab() {
            CareerTab::WorldNpcs => {
                let npc = region.npcs.get(self.list_cursor)?;
                if free_mode {
                    return Some(CareerEvent::LaunchFreeNpcMatch {
                        npc_id: npc.id.clone(),
                        tournament_id: None,
                    });
                }
                if !career.is_region_unlocked(&region.id, &data.world) {
                    self.notice = Some(
                        pick4(
                            locale,
                            "该区域尚未解锁，请先完成前置地区对手！",
                            "該區域尚未解鎖，請先完成前置地區對手！",
                            "Region locked! Defeat prerequisite opponents first.",
                            "この地域はまだ未開放です！",
                        )
                        .to_string(),
                    );
                    return None;
                }
                // Verify player's active career deck is legal before challenging
                let deck = career
                    .saved_decks
                    .get(&career.active_faction)
                    .cloned()
                    .unwrap_or_else(|| data.starter_deck.clone());
                if let Err(errs) =
                    DeckValidator::validate(&deck, &data.catalog, Some(&career.inventory))
                {
                    self.notice = Some(format!(
                        "{} ({})",
                        pick4(
                            locale,
                            "当前牌组不合法，请先前往牌组构筑器调整",
                            "當前牌組不合法，請先前往牌組構築器調整",
                            "Active deck invalid — adjust in Deck Builder first",
                            "現在のデッキが無効です。デッキ構築画面で調整してください"
                        ),
                        errs.len()
                    ));
                    return None;
                }
                Some(CareerEvent::LaunchNpcMatch(npc.id.clone()))
            }
            CareerTab::Shop => {
                if free_mode {
                    self.notice = Some(
                        pick4(
                            locale,
                            "自由模式已免费开放全 185 卡，无需购卡（按 [F] 切回生涯模式交易）",
                            "自由模式已免費開放全 185 卡，無需購卡（按 [F] 切回生涯模式交易）",
                            "All 185 cards are open in Free Mode (press [F] to trade in Career)",
                            "フリーモードは全185枚開放済です（取引は [F] でキャリア切替）",
                        )
                        .to_string(),
                    );
                    return None;
                }
                if !career.is_region_unlocked(&region.id, &data.world) {
                    self.notice = Some(
                        pick4(
                            locale,
                            "区域未解锁，无法访问该地区商人。",
                            "區域未解鎖，無法訪問該地區商人。",
                            "Unlock this region to trade with its merchants.",
                            "未開放地域の商店は利用できません。",
                        )
                        .to_string(),
                    );
                    return None;
                }
                let offers = data.world.shops_in_region(&region.id);
                let offer = offers.get(self.list_cursor)?;
                match career.buy_shop_offer(&offer.id, &data.world, &data.catalog) {
                    Ok(card_id) => {
                        let name = data.card_name_by_id(locale, card_id);
                        self.notice = Some(format!(
                            "{}: {name} (-{} Cr)",
                            pick4(locale, "购入成功", "購入成功", "Purchased", "購入完了"),
                            offer.price
                        ));
                        Some(CareerEvent::SaveCareer)
                    }
                    Err(err) => {
                        self.notice = Some(err.to_string());
                        None
                    }
                }
            }
            CareerTab::MiraculousGuide => {
                let r_idx = self.region_idx % data.world.regions.len().max(1);
                let sources = Self::missing_sources_for_region(r_idx, career, data, locale);
                if let Some(src) = sources.get(self.guide_source_cursor) {
                    self.jump_to_missing_source(src, locale);
                } else {
                    self.region_idx = r_idx;
                    self.tab_idx = 0;
                    self.list_cursor = 0;
                    self.list_scroll = 0;
                }
                None
            }
            CareerTab::Tournaments => {
                let tourney = data.world.tournaments.get(self.tournament_idx)?;
                if free_mode {
                    let rlen = tourney.rounds.len();
                    if rlen == 0 {
                        return None;
                    }
                    let rdef = &tourney.rounds[self.free_tourney_round % rlen];
                    return Some(CareerEvent::LaunchFreeNpcMatch {
                        npc_id: rdef.npc_id.clone(),
                        tournament_id: Some(tourney.id),
                    });
                }
                if !career.is_region_unlocked(&tourney.region_id, &data.world) {
                    self.notice = Some(
                        pick4(
                            locale,
                            "请先解锁锦标赛所在地区（诺维格瑞/陶森特）！",
                            "請先解鎖錦標賽所在地區（諾維格瑞/陶森特）！",
                            "Unlock the tournament region first (Novigrad / Toussaint)!",
                            "開催地域（ノヴィグラド/トゥサン）を先に開放してください！",
                        )
                        .to_string(),
                    );
                    return None;
                }
                let prog = career
                    .tournaments
                    .get(&tourney.id)
                    .copied()
                    .unwrap_or_default();
                if !prog.active {
                    let target_faction = tourney.forced_faction.unwrap_or(career.active_faction);
                    let deck = career
                        .saved_decks
                        .get(&target_faction)
                        .cloned()
                        .unwrap_or_else(|| data.starter_deck.clone());
                    match career.start_tournament(tourney.id, &deck, &data.world, &data.catalog) {
                        Ok(()) => {
                            let round_npc = tourney.rounds.first()?.npc_id.clone();
                            return Some(CareerEvent::LaunchTournamentRound {
                                tournament_id: tourney.id,
                                npc_id: round_npc,
                            });
                        }
                        Err(err) => {
                            self.notice = Some(err.to_string());
                            return None;
                        }
                    }
                }
                let round_def = tourney.rounds.get(usize::from(prog.current_round))?;
                Some(CareerEvent::LaunchTournamentRound {
                    tournament_id: tourney.id,
                    npc_id: round_def.npc_id.clone(),
                })
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        progress: &ProgressRecord,
        active_free_faction: Faction,
        free_mode: bool,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = CareerHitMap::default();
        fill_rect(
            frame.buffer_mut(),
            area,
            Style::default().fg(theme.text).bg(theme.bg),
        );

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(14),
                Constraint::Length(3),
            ])
            .split(area);

        // Top tab bar + crowns / collection status + clickable Free Mode pill
        let guide = career.miraculous_guide(&data.catalog, &data.world);
        let collected = guide
            .total_collectible
            .saturating_sub(guide.total_missing_collectible);
        let header_title = if free_mode {
            pick4(
                locale,
                "自由大陆切磋 [不计生涯解锁/克朗/成就]",
                "自由大陸切磋 [不計生涯解鎖/克朗/成就]",
                "Free Continent Sparring [Career Untouched]",
                "フリー大陸対戦 [キャリア/実績未反映]",
            )
            .to_string()
        } else {
            format!(
                "{} | {}Cr | {}/{} | NPC {}/{}",
                pick4(
                    locale,
                    "大陆巡礼生涯",
                    "大陸巡禮生涯",
                    "Continent Career",
                    "大陸キャリア"
                ),
                career.crowns,
                collected,
                guide.total_collectible,
                career.defeated_npcs.len(),
                data.world.all_npcs().len()
            )
        };
        let (tab_inner, mode_pill) = render_panel_with_mode_pill(
            frame.buffer_mut(),
            outer[0],
            Some(&header_title),
            free_mode,
            self.hovered_mode_pill,
            locale,
            theme,
        );
        self.hits.mode_pill = mode_pill;
        if tab_inner.width > 0 && tab_inner.height > 0 {
            let tw = (tab_inner.width / 4).max(10);
            for (i, tab) in CareerTab::ALL.iter().enumerate() {
                let x = tab_inner.x + (i as u16) * tw;
                if x >= tab_inner.x + tab_inner.width {
                    break;
                }
                let w = tw.min((tab_inner.x + tab_inner.width).saturating_sub(x));
                let r = Rect::new(x, tab_inner.y, w, 1);
                let active = i == self.tab_idx;
                let hovered = self.hovered_tab == Some(i);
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
                    format!("▸ {}", tab.label(locale))
                } else {
                    tab.label(locale).to_string()
                };
                draw_centered_text(frame.buffer_mut(), r, r.y, &label, st);
                self.hits.tab_rects.push((r, i));
            }
        }

        // Main workspace split: Left HD Continent Map + Region Selector | Right active tab panel
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
            .split(outer[1]);

        self.render_continent_map_pane(
            frame,
            body[0],
            career,
            free_mode,
            data,
            sprites,
            locale,
            graphics_mode,
            theme,
        );

        match self.tab() {
            CareerTab::WorldNpcs => {
                self.render_npcs_pane(
                    frame,
                    body[1],
                    career,
                    progress,
                    active_free_faction,
                    free_mode,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                );
            }
            CareerTab::Shop => {
                self.render_shop_pane(
                    frame,
                    body[1],
                    career,
                    free_mode,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                );
            }
            CareerTab::MiraculousGuide => {
                self.render_guide_pane(frame, body[1], career, &guide, data, locale, theme);
            }
            CareerTab::Tournaments => {
                self.render_tournaments_pane(
                    frame,
                    body[1],
                    career,
                    free_mode,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                );
            }
        }

        // Bottom ButtonBar
        let primary_lbl = match self.tab() {
            CareerTab::WorldNpcs => pick4(
                locale,
                "[Enter] 发起挑战",
                "[Enter] 發起挑戰",
                "[Enter] Challenge",
                "[Enter] 挑戦",
            ),
            CareerTab::Shop => pick4(
                locale,
                "[Enter] 购买卡牌",
                "[Enter] 購買卡牌",
                "[Enter] Buy Card",
                "[Enter] 購入",
            ),
            CareerTab::MiraculousGuide => pick4(
                locale,
                "[Enter] 前往地区",
                "[Enter] 前往地區",
                "[Enter] Go Region",
                "[Enter] 地域へ",
            ),
            CareerTab::Tournaments => pick4(
                locale,
                "[Enter] 报名/出战",
                "[Enter] 報名/出戰",
                "[Enter] Enter/Play",
                "[Enter] 参加/対戦",
            ),
        };
        let b1 = pick4(locale, "牌组构筑", "牌組構築", "Deck Builder", "デッキ構築");
        let b2 = pick4(locale, "185卡图鉴", "185卡圖鑑", "Collection", "カード図鑑");
        let b3 = pick4(locale, "重置生涯", "重置生涯", "Reset Career", "初期化");
        let b4 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(primary_lbl, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.buff_green),
            ButtonSpec::new(b3, theme.debuff_red).enabled(!free_mode),
            ButtonSpec::new(b4, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            self.focus_buttons && !self.confirm_reset_open,
            ButtonOrientation::Horizontal,
            1,
            theme,
            glyphs,
        );

        // Forced Reset Career confirmation modal
        if self.confirm_reset_open {
            let modal = centered_rect(area, 56, 9);
            let minner = render_panel_styled(
                frame.buffer_mut(),
                modal,
                Some(pick4(
                    locale,
                    "确认开启新大陆生涯?",
                    "確認開啟新大陸生涯?",
                    "Confirm Reset Continent Career?",
                    "大陸キャリア初期化の確認",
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
                    "将清空克朗、72 NPC 战绩、商店记录与收藏进度!",
                    "將清空克朗、72 NPC 戰績、商店記錄與收藏進度!",
                    "This resets crowns, 72 NPC records, shops, and collection!",
                    "クラウン・72人戦績・商店・収集進行が初期化されます!",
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
                "[Enter] 确认重置",
                "[Enter] 確認重置",
                "[Enter] Reset",
                "[Enter] 初期化",
            );
            let mspecs = [
                ButtonSpec::new(mb0, theme.border),
                ButtonSpec::new(mb1, theme.debuff_red),
            ];
            self.hits.modal_buttons = render_button_bar(
                frame,
                msplit[1],
                &mspecs,
                self.confirm_reset_cursor,
                true,
                ButtonOrientation::Horizontal,
                2,
                theme,
                glyphs,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_continent_map_pane(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let inner = render_panel(
            frame.buffer_mut(),
            area,
            Some(pick4(
                locale,
                "《大陆》高清世界地图 [←/→ 切换地区]",
                "《大陸》高清世界地圖 [←/→ 切換地區]",
                "The Continent Map [Lt/Rt Region]",
                "大陸ワールドマップ [←/→ 地域切替]",
            )),
            false,
            theme,
        );
        let map_sp = sprites.continent_map();
        let (frame_rect, drawn_map_rect, reg_box) =
            compute_map_layout(inner, map_sp, graphics_mode);
        let map_strip = Rect::new(inner.x, inner.y, inner.width, frame_rect.height);
        let buf = frame.buffer_mut();

        // Warm parchment/oak backing around the framed chart (never solid ocean-blue bands!)
        fill_rect(
            buf,
            map_strip,
            Style::default().fg(theme.text).bg(theme.board_mat),
        );

        // Tight antique-bronze single-line frame around the aspect-matched sea chart
        if frame_rect.width >= 2 && frame_rect.height >= 2 {
            let x0 = frame_rect.x;
            let x1 = frame_rect.x + frame_rect.width - 1;
            let y0 = frame_rect.y;
            let y1 = frame_rect.y + frame_rect.height - 1;
            let fstyle = Style::default().fg(theme.border).bg(theme.board_mat);
            buf[(x0, y0)].set_symbol("┌").set_style(fstyle);
            buf[(x1, y0)].set_symbol("┐").set_style(fstyle);
            buf[(x0, y1)].set_symbol("└").set_style(fstyle);
            buf[(x1, y1)].set_symbol("┘").set_style(fstyle);
            for x in (x0 + 1)..x1 {
                buf[(x, y0)].set_symbol("─").set_style(fstyle);
                buf[(x, y1)].set_symbol("─").set_style(fstyle);
            }
            for y in (y0 + 1)..y1 {
                buf[(x0, y)].set_symbol("│").set_style(fstyle);
                buf[(x1, y)].set_symbol("│").set_style(fstyle);
            }
        }

        if graphics_mode == GraphicsMode::Halfblock
            && let Some(sp) = map_sp
            && drawn_map_rect.width > 0
            && drawn_map_rect.height > 0
        {
            render_sprite_halfblock(
                buf,
                drawn_map_rect,
                sp,
                SpriteBackdrop::EdgeClamp(theme.board_mat),
                theme,
                false,
            );
        } else if drawn_map_rect.width > 0 && drawn_map_rect.height > 0 {
            fill_rect(
                buf,
                drawn_map_rect,
                Style::default().fg(theme.text).bg(theme.board_mat),
            );
            draw_centered_text(
                buf,
                drawn_map_rect,
                drawn_map_rect.y + drawn_map_rect.height / 2,
                "[THE CONTINENT MAP — TextOnly]",
                Style::default().fg(theme.text_dim).bg(theme.board_mat),
            );
        }

        // Optional Pass 0: 22-settlement subtle golden dots when `[V]` toggle is enabled
        if self.show_settlements && drawn_map_rect.width >= 4 && drawn_map_rect.height >= 3 {
            for (ri, reg) in data.world.regions.iter().enumerate() {
                let is_cur = ri == self.region_idx;
                let dot_style = if is_cur {
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.border).bg(theme.board_mat)
                };
                for sett in &reg.settlements {
                    if let Some(anc) = sett.anchor {
                        let (sx, sy, _) = compute_map_pin_and_tag(drawn_map_rect, anc.x, anc.y, "");
                        buf[(sx, sy)].set_symbol("·").set_style(dot_style);
                    }
                }
            }
        }

        // Paint 6 region anchor markers aligned 100% to drawn_map_rect.
        // Pass 1: base pins; Pass 2: selected / hovered pin + CJK-safe floating label on top.
        if drawn_map_rect.width >= 4 && drawn_map_rect.height >= 3 {
            let mut highlighted = Vec::new();
            for (i, reg) in data.world.regions.iter().enumerate() {
                let tag = format!(" {} ", data.tr(locale, &reg.name_key));
                let (ax, ay, tag_rect) =
                    compute_map_pin_and_tag(drawn_map_rect, reg.anchor.x, reg.anchor.y, &tag);
                let unlocked = free_mode || career.is_region_unlocked(&reg.id, &data.world);
                let selected = i == self.region_idx;
                let hovered = self.hovered_map_pin == Some(i);

                let pin_x = ax.saturating_sub(1).max(drawn_map_rect.x);
                let pin_w =
                    3u16.min((drawn_map_rect.x + drawn_map_rect.width).saturating_sub(pin_x));
                self.hits
                    .map_pin_rects
                    .push((Rect::new(pin_x, ay, pin_w, 1), i));

                if selected || hovered {
                    highlighted.push((i, hovered, ax, ay, tag, tag_rect));
                } else {
                    let (sym, fg, bg) = if unlocked {
                        ("●", theme.buff_green, theme.panel_bg)
                    } else {
                        ("×", theme.debuff_red, theme.panel_bg)
                    };
                    buf[(ax, ay)]
                        .set_symbol(sym)
                        .set_style(Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD));
                }
            }

            // Ensure hovered pin renders last (on top of selected pin if distinct)
            highlighted.sort_by_key(|&(_, hovered, _, _, _, _)| hovered);
            for (i, _, ax, ay, tag, tag_rect) in highlighted {
                buf[(ax, ay)].set_symbol("◎").set_style(
                    Style::default()
                        .fg(theme.bg)
                        .bg(theme.hero_gold)
                        .add_modifier(Modifier::BOLD),
                );
                if let Some(tr) = tag_rect {
                    draw_text_clipped(
                        buf,
                        drawn_map_rect,
                        tr.x,
                        tr.y,
                        &tag,
                        Style::default()
                            .fg(theme.select_fg)
                            .bg(theme.select_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    self.hits.map_pin_rects.push((tr, i));
                }
            }
        }

        // Bottom region legend + 6-region quick selector + optional lore + notice
        if reg_box.width > 0 && reg_box.height > 0 {
            let mut cur_y = reg_box.y;
            let bottom_end = reg_box.y + reg_box.height;
            let notice_reserved = u16::from(self.notice.is_some() && reg_box.height >= 7);
            let content_end = bottom_end.saturating_sub(notice_reserved);

            if content_end.saturating_sub(cur_y) >= 8 {
                let legend = pick4(
                    locale,
                    "◎选中 ●已开 ×未开",
                    "◎選中 ●已開 ×未開",
                    "◎Sel ●Open ×Lock",
                    "◎選択 ●開 ×閉",
                );
                let pill_txt = if self.show_settlements {
                    pick4(
                        locale,
                        "[V]22聚落:开",
                        "[V]22聚落:開",
                        "[V]22Towns:ON",
                        "[V]22拠点:ON",
                    )
                } else {
                    pick4(
                        locale,
                        "[V]22聚落:关",
                        "[V]22聚落:關",
                        "[V]22Towns:OFF",
                        "[V]22拠点:OFF",
                    )
                };
                let pw = pill_txt.width() as u16;
                let pill_rect = Rect::new(
                    reg_box.right().saturating_sub(pw),
                    cur_y,
                    pw.min(reg_box.width),
                    1,
                );
                draw_row_with_right_badge(
                    buf,
                    Rect::new(reg_box.x, cur_y, reg_box.width, 1),
                    reg_box.x,
                    legend,
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                    pill_txt,
                    Style::default()
                        .fg(if self.show_settlements {
                            theme.bg
                        } else {
                            theme.hero_gold
                        })
                        .bg(if self.show_settlements {
                            theme.hero_gold
                        } else {
                            theme.panel_bg_alt
                        })
                        .add_modifier(Modifier::BOLD),
                );
                self.hits.settlement_toggle_rect = Some(pill_rect);
                cur_y += 1;
            }

            for (i, reg) in data.world.regions.iter().enumerate() {
                if cur_y >= content_end {
                    break;
                }
                let r = Rect::new(reg_box.x, cur_y, reg_box.width, 1);
                let unlocked = free_mode || career.is_region_unlocked(&reg.id, &data.world);
                let sel = i == self.region_idx;
                let wins = career.region_unique_wins(&reg.id, &data.world);
                let total = reg.npcs.len();
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else if unlocked {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                } else {
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let badge = if free_mode {
                    format!(
                        "[{}] {total} NPC",
                        pick4(locale, "自由", "自由", "FREE", "自由")
                    )
                } else if unlocked {
                    format!("{wins}/{total} NPC")
                } else {
                    pick4(locale, "[未解锁]", "[未解鎖]", "[LOCKED]", "[未開放]").to_string()
                };
                let prefix = if sel { "▸ " } else { "  " };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{}", data.tr(locale, &reg.name_key)),
                    st,
                    &badge,
                    Style::default()
                        .fg(if unlocked {
                            theme.buff_green
                        } else {
                            theme.debuff_red
                        })
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.region_rects.push((r, i));
                cur_y += 1;
            }

            // Fill remaining breathing room with selected region's settlements (if toggled) or lore summary
            if cur_y + 1 < content_end
                && let Some(sel_reg) = data.world.regions.get(self.region_idx)
            {
                cur_y += 1;
                if self.show_settlements {
                    let s_names: Vec<&str> = sel_reg
                        .settlements
                        .iter()
                        .map(|s| data.tr(locale, &s.name_key))
                        .collect();
                    let line_txt = format!(
                        "{} ({}): {}",
                        pick4(locale, "本区聚落", "本區聚落", "Settlements", "拠点"),
                        s_names.len(),
                        s_names.join(" · ")
                    );
                    for line in wrap_text_width(&line_txt, reg_box.width.saturating_sub(2) as usize)
                    {
                        if cur_y >= content_end {
                            break;
                        }
                        draw_text_clipped(
                            buf,
                            reg_box,
                            reg_box.x + 1,
                            cur_y,
                            &line,
                            Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
                        );
                        cur_y += 1;
                    }
                } else {
                    let desc_key = format!("region.{}.desc", sel_reg.id);
                    let desc = data.tr(locale, &desc_key);
                    for line in wrap_text_width(desc, reg_box.width.saturating_sub(2) as usize) {
                        if cur_y >= content_end {
                            break;
                        }
                        draw_text_clipped(
                            buf,
                            reg_box,
                            reg_box.x + 1,
                            cur_y,
                            &line,
                            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                        );
                        cur_y += 1;
                    }
                }
            }

            if let Some(msg) = &self.notice
                && notice_reserved > 0
            {
                draw_text_clipped(
                    buf,
                    reg_box,
                    reg_box.x,
                    bottom_end - 1,
                    msg,
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_npcs_pane(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        progress: &ProgressRecord,
        active_free_faction: Faction,
        free_mode: bool,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let Some(region) = data.world.regions.get(self.region_idx) else {
            return;
        };
        let unlocked = free_mode || career.is_region_unlocked(&region.id, &data.world);
        let title = format!(
            "{} ({} NPC, {} {})",
            data.tr(locale, &region.name_key),
            region.npcs.len(),
            region.settlements.len(),
            pick4(locale, "聚落", "聚落", "Settlements", "拠点")
        );
        let inner = render_panel(
            frame.buffer_mut(),
            area,
            Some(&title),
            !self.focus_buttons,
            theme,
        );

        // Classic 3-section rich dossier eliminating empty black gaps:
        // [Top] Region NPC list | [Middle] Selected NPC Leader Portrait + Faction Emblem & Dossier
        // | [Bottom] Player active career deck validity summary
        let dossier_h = if inner.height >= 26 {
            13
        } else if inner.height >= 20 {
            10
        } else if inner.height >= 14 {
            7
        } else {
            5
        };
        let deck_bar_h = if inner.height >= 12 { 3 } else { 2 };
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(4),
                Constraint::Length(dossier_h),
                Constraint::Length(deck_bar_h),
            ])
            .split(inner);

        let list_area = split[0];
        let vis = list_area.height as usize;
        if vis > 0 && !region.npcs.is_empty() {
            if self.list_cursor >= region.npcs.len() {
                self.list_cursor = region.npcs.len() - 1;
            }
            if self.list_cursor < self.list_scroll {
                self.list_scroll = self.list_cursor;
            } else if self.list_cursor >= self.list_scroll + vis {
                self.list_scroll = self.list_cursor + 1 - vis;
            }

            let buf = frame.buffer_mut();
            for row in 0..vis {
                let idx = self.list_scroll + row;
                let Some(npc) = region.npcs.get(idx) else {
                    break;
                };
                let y = list_area.y + row as u16;
                let r = Rect::new(list_area.x, y, list_area.width, 1);
                let sel = !self.focus_buttons && idx == self.list_cursor;
                let beaten = career.defeated_npcs.contains(&npc.id);
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else if !unlocked {
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let mark = if beaten { "✓" } else { "·" };
                let prefix = if sel { "▸" } else { " " };
                let left = format!(
                    "{prefix}{mark} {} [{}]",
                    data.tr(locale, &npc.name_key),
                    npc.faction.code()
                );
                let badge = format!("{:?} {}Cr", npc.difficulty, npc.crown_reward);
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &left,
                    st,
                    &badge,
                    Style::default()
                        .fg(if beaten {
                            theme.buff_green
                        } else {
                            theme.faction_color(npc.faction)
                        })
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.list_rects.push((r, idx));
            }
        }

        // Middle section: Selected NPC Leader HD Portrait + Faction Emblem & Dossier
        let detail = split[1];
        let buf = frame.buffer_mut();
        fill_rect(
            buf,
            detail,
            Style::default().fg(theme.text).bg(theme.panel_bg_alt),
        );
        if let Some(npc) = region.npcs.get(self.list_cursor) {
            let sett_name = region
                .settlements
                .iter()
                .find(|s| s.id == npc.settlement_id)
                .map(|s| data.tr(locale, &s.name_key))
                .unwrap_or(&npc.settlement_id);
            let wins = career.npc_wins.get(&npc.id).copied().unwrap_or(0);
            let losses = career.npc_losses.get(&npc.id).copied().unwrap_or(0);
            let leader_def = data.catalog.get(npc.deck.leader);
            let leader_name = data.card_name_by_id(locale, npc.deck.leader);

            let reward_txt = if let Some(cid) = npc.guaranteed_drop {
                let owned = career.inventory.count(cid);
                format!(
                    "{}: {} ({})",
                    pick4(
                        locale,
                        "首胜必掉",
                        "首勝必掉",
                        "First-Win Drop",
                        "初勝利報酬"
                    ),
                    data.card_name_by_id(locale, cid),
                    if owned > 0 {
                        pick4(locale, "已持有", "已持有", "Owned", "所持済")
                    } else {
                        pick4(locale, "未获得", "未獲得", "NEW", "未所持")
                    }
                )
            } else if npc.random_pool.is_some() {
                pick4(
                    locale,
                    "首胜随机奖励池抽 1 张未满额卡",
                    "首勝隨機獎勵池抽 1 張未滿額卡",
                    "First-Win: 1 missing card from random pool",
                    "初勝利：ランダムプールから未所持1枚",
                )
                .to_string()
            } else {
                pick4(
                    locale,
                    "锦标赛限定对手",
                    "錦標賽限定對手",
                    "Tournament Opponent",
                    "大会対戦相手",
                )
                .to_string()
            };

            // Side-by-side layout when width & height allow HD portrait
            let show_portrait = detail.width >= 38 && detail.height >= 6;
            let info_area = if show_portrait {
                let portrait_w = (detail.width / 3).clamp(16, 24);
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Length(portrait_w), Constraint::Min(18)])
                    .split(detail);
                let leader_sp = leader_def
                    .map(|d| sprites.card_or_fallback(&d.sprite_key, npc.faction).0)
                    .unwrap_or_else(|| sprites.faction_emblem(npc.faction));
                render_portrait_box(
                    buf,
                    cols[0],
                    leader_sp,
                    npc.faction,
                    &leader_name,
                    Some(npc.faction.code()),
                    graphics_mode,
                    theme,
                );
                cols[1]
            } else {
                detail
            };

            // Optional compact Faction Emblem badge on the far right of info_area on wide screens
            let text_area = if info_area.width >= 34 && info_area.height >= 6 {
                let sub = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(22), Constraint::Length(12)])
                    .split(info_area);
                let emblem = sprites.faction_emblem(npc.faction);
                render_portrait_box(
                    buf,
                    sub[1],
                    emblem,
                    npc.faction,
                    npc.faction.code(),
                    None,
                    graphics_mode,
                    theme,
                );
                sub[0]
            } else {
                info_area
            };

            let mut y = text_area.y;
            let max_y = text_area.y + text_area.height;
            if y < max_y {
                draw_text_clipped(
                    buf,
                    text_area,
                    text_area.x + 1,
                    y,
                    &format!("{} — {sett_name}", data.tr(locale, &npc.name_key)),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg_alt)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
            }
            if y < max_y {
                draw_text_clipped(
                    buf,
                    text_area,
                    text_area.x + 1,
                    y,
                    &format!(
                        "{} [{}] | {:?}",
                        data.faction_name(locale, npc.faction),
                        npc.faction.code(),
                        npc.difficulty
                    ),
                    Style::default()
                        .fg(theme.faction_color(npc.faction))
                        .bg(theme.panel_bg_alt)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
            }
            if y < max_y {
                draw_text_clipped(
                    buf,
                    text_area,
                    text_area.x + 1,
                    y,
                    &format!(
                        "{}: {wins}W / {losses}L  |  +{} Cr",
                        pick4(locale, "战绩", "戰績", "Record", "戦績"),
                        npc.crown_reward
                    ),
                    Style::default().fg(theme.text).bg(theme.panel_bg_alt),
                );
                y += 1;
            }
            if y < max_y {
                for line in wrap_text_width(&reward_txt, text_area.width.saturating_sub(2) as usize)
                    .into_iter()
                    .take(2)
                {
                    if y >= max_y {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        text_area,
                        text_area.x + 1,
                        y,
                        &line,
                        Style::default()
                            .fg(theme.buff_green)
                            .bg(theme.panel_bg_alt)
                            .add_modifier(Modifier::BOLD),
                    );
                    y += 1;
                }
            }
            if y < max_y
                && let Some(ld) = leader_def
            {
                let ab = format!(
                    "{}: {}",
                    pick4(locale, "领袖", "領袖", "Leader", "リーダー"),
                    data.card_ability_desc(locale, ld)
                );
                for line in wrap_text_width(&ab, text_area.width.saturating_sub(2) as usize) {
                    if y >= max_y {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        text_area,
                        text_area.x + 1,
                        y,
                        &line,
                        Style::default().fg(theme.text_dim).bg(theme.panel_bg_alt),
                    );
                    y += 1;
                }
            }
        }

        // Bottom section: Player active career (or Free Mode) deck validity summary
        let deck_bar = split[2];
        let deck_inner = render_panel_styled(
            frame.buffer_mut(),
            deck_bar,
            None,
            theme.panel_bg,
            if free_mode {
                theme.buff_green
            } else {
                theme.border
            },
            false,
            theme,
        );
        let (display_fac, active_deck) = if free_mode {
            let deck = progress
                .free_decks
                .get(&active_free_faction)
                .filter(|d| DeckValidator::validate(d, &data.catalog, None).is_ok())
                .cloned()
                .or_else(|| {
                    data.presets_for_faction(active_free_faction)
                        .first()
                        .map(|&pi| data.presets[pi].deck.clone())
                })
                .unwrap_or_else(|| data.starter_deck.clone());
            (deck.faction, deck)
        } else {
            let deck = career
                .saved_decks
                .get(&career.active_faction)
                .cloned()
                .unwrap_or_else(|| data.starter_deck.clone());
            (career.active_faction, deck)
        };
        let inv = if free_mode {
            None
        } else {
            Some(&career.inventory)
        };
        let val_res = DeckValidator::validate(&active_deck, &data.catalog, inv);
        let (unit_cnt, spec_cnt) =
            active_deck
                .cards
                .iter()
                .fold((0usize, 0usize), |(u, s), &cid| {
                    if let Some(d) = data.catalog.get(cid) {
                        if d.is_unit() { (u + 1, s) } else { (u, s + 1) }
                    } else {
                        (u, s)
                    }
                });
        let left_deck_txt = format!(
            "{}: {} ({}U/{}S)",
            if free_mode {
                pick4(
                    locale,
                    "自由出战牌组",
                    "自由出戰牌組",
                    "Free Deck",
                    "フリーデッキ",
                )
            } else {
                pick4(
                    locale,
                    "当前出战牌组",
                    "當前出戰牌組",
                    "Active Deck",
                    "使用デッキ",
                )
            },
            data.faction_name(locale, display_fac),
            unit_cnt,
            spec_cnt
        );
        let (badge_txt, badge_col) = if free_mode {
            (
                pick4(
                    locale,
                    "[自由切磋 · 不计生涯]",
                    "[自由切磋 · 不計生涯]",
                    "[FREE SPAR · No Career]",
                    "[フリー · 進行未反映]",
                ),
                theme.buff_green,
            )
        } else {
            match val_res {
                Ok(_) => (
                    pick4(
                        locale,
                        "[合法 ✓ · 双击/Enter 开战]",
                        "[合法 ✓ · 雙擊/Enter 開戰]",
                        "[VALID ✓ · Click/Enter Fight]",
                        "[有効 ✓ · クリック/Enter 対戦]",
                    ),
                    theme.buff_green,
                ),
                Err(_) => (
                    pick4(
                        locale,
                        "[牌组不合法 · 请点下方构筑]",
                        "[牌組不合法 · 請點下方構築]",
                        "[INVALID · Open Deck Builder]",
                        "[無効 · デッキ構築へ]",
                    ),
                    theme.debuff_red,
                ),
            }
        };
        if deck_inner.height >= 1 {
            draw_row_with_right_badge(
                frame.buffer_mut(),
                Rect::new(deck_inner.x, deck_inner.y, deck_inner.width, 1),
                deck_inner.x,
                &left_deck_txt,
                Style::default()
                    .fg(theme.faction_color(display_fac))
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
                badge_txt,
                Style::default()
                    .fg(badge_col)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_shop_pane(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let Some(region) = data.world.regions.get(self.region_idx) else {
            return;
        };
        let offers = data.world.shops_in_region(&region.id);
        let title = if free_mode {
            format!(
                "{} — {} ({})",
                data.tr(locale, &region.name_key),
                pick4(
                    locale,
                    "地区卡商",
                    "地區卡商",
                    "Regional Merchants",
                    "地域ショップ"
                ),
                pick4(
                    locale,
                    "自由模式仅浏览",
                    "自由模式僅瀏覽",
                    "Free Mode Browse",
                    "フリー閲覧のみ"
                )
            )
        } else {
            format!(
                "{} — {} ({} Cr)",
                data.tr(locale, &region.name_key),
                pick4(
                    locale,
                    "地区卡商",
                    "地區卡商",
                    "Regional Merchants",
                    "地域ショップ"
                ),
                career.crowns
            )
        };
        let inner = render_panel(
            frame.buffer_mut(),
            area,
            Some(&title),
            !self.focus_buttons,
            theme,
        );
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(8)])
            .split(inner);

        if offers.is_empty() {
            draw_centered_text(
                frame.buffer_mut(),
                split[0],
                split[0].y + split[0].height / 2,
                pick4(
                    locale,
                    "本区域暂无商铺",
                    "本區域暫無商鋪",
                    "No shops in this region",
                    "商店なし",
                ),
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
            return;
        }
        if self.list_cursor >= offers.len() {
            self.list_cursor = offers.len() - 1;
        }
        let vis = split[0].height as usize;
        if self.list_cursor < self.list_scroll {
            self.list_scroll = self.list_cursor;
        } else if vis > 0 && self.list_cursor >= self.list_scroll + vis {
            self.list_scroll = self.list_cursor + 1 - vis;
        }

        let buf = frame.buffer_mut();
        for row in 0..vis {
            let idx = self.list_scroll + row;
            let Some(offer) = offers.get(idx) else {
                break;
            };
            let y = split[0].y + row as u16;
            let r = Rect::new(split[0].x, y, split[0].width, 1);
            let sel = !self.focus_buttons && idx == self.list_cursor;
            let bought = career.purchased_offers.get(&offer.id).copied().unwrap_or(0);
            let left_stock = offer.stock.saturating_sub(bought);
            let owned = career.inventory.count(offer.card_def_id);
            let st = if sel {
                Style::default()
                    .fg(theme.select_fg)
                    .bg(theme.select_bg)
                    .add_modifier(Modifier::BOLD)
            } else if left_stock == 0 {
                Style::default().fg(theme.text_dim).bg(theme.panel_bg)
            } else {
                Style::default().fg(theme.text).bg(theme.panel_bg)
            };
            fill_rect(buf, r, st);
            let prefix = if sel { "▸ " } else { "  " };
            let name = data.card_name_by_id(locale, offer.card_def_id);
            let badge = if left_stock == 0 {
                pick4(locale, "售罄", "售罄", "SOLD", "売切").to_string()
            } else {
                format!("{}Cr | x{left_stock} (Own {owned})", offer.price)
            };
            draw_row_with_right_badge(
                buf,
                r,
                r.x,
                &format!("{prefix}{name}"),
                st,
                &badge,
                Style::default()
                    .fg(if left_stock == 0 {
                        theme.text_dim
                    } else if career.crowns >= offer.price {
                        theme.hero_gold
                    } else {
                        theme.debuff_red
                    })
                    .bg(if sel { theme.select_bg } else { theme.panel_bg }),
            );
            self.hits.list_rects.push((r, idx));
        }

        if let Some(offer) = offers.get(self.list_cursor)
            && let Some(def) = data.catalog.get(offer.card_def_id)
        {
            let p_cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(18), Constraint::Min(16)])
                .split(split[1]);
            let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
            render_portrait_box(
                buf,
                p_cols[0],
                sp,
                def.faction,
                &data.card_name(locale, def),
                Some(def.faction.code()),
                graphics_mode,
                theme,
            );
            draw_text_clipped(
                buf,
                p_cols[1],
                p_cols[1].x + 1,
                p_cols[1].y,
                &format!(
                    "{} | STR {} | Max {}",
                    data.card_name(locale, def),
                    def.base_strength,
                    def.max_copies
                ),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            draw_text_clipped(
                buf,
                p_cols[1],
                p_cols[1].x + 1,
                p_cols[1].y + 2,
                &truncate_ellipsis(
                    &data.card_ability_desc(locale, def),
                    p_cols[1].width.saturating_sub(2) as usize,
                ),
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_guide_pane(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        guide: &gwt_core::MiraculousGuideReport,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
    ) {
        let inner = render_panel(
            frame.buffer_mut(),
            area,
            Some(pick4(
                locale,
                "《昆特牌神奇指南》缺卡定位与直达 [←/→地区 · ↑/↓缺卡 · Enter直达]",
                "《昆特牌神奇指南》缺卡定位與直達 [←/→地區 · ↑/↓缺卡 · Enter直達]",
                "Miraculous Guide [Lt/Rt Region · Up/Dn Card · Enter Jump]",
                "グウェントの書 [←/→地域 · ↑/↓未所持 · Enter移動]",
            )),
            !self.focus_buttons,
            theme,
        );
        let buf = frame.buffer_mut();
        let collected = guide
            .total_collectible
            .saturating_sub(guide.total_missing_collectible);
        let bar = format_progress_bar(
            usize::from(collected),
            usize::from(guide.total_collectible.max(1)),
            20,
        );

        let mut y = inner.y;
        let max_y = inner.y + inner.height;
        if y < max_y {
            draw_text_clipped(
                buf,
                inner,
                inner.x,
                y,
                &format!(
                    "{}: {collected}/{}  {bar}  (Shop:{} Rand:{}+{})",
                    pick4(locale, "总收集", "總收集", "Total", "総収集"),
                    guide.total_collectible,
                    guide.missing_shop_cards,
                    guide.missing_base_random_pool,
                    guide.missing_skellige_random_pool
                ),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            y += 1;
        }

        // 6-region summary rows (clickable to focus region)
        for (i, reg) in data.world.regions.iter().enumerate() {
            if y >= max_y {
                break;
            }
            let r = Rect::new(inner.x, y, inner.width, 1);
            let miss = guide.missing_by_region.get(&reg.id).copied().unwrap_or(0);
            let sel = i == self.region_idx;
            let st = if sel {
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg_alt)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text).bg(theme.panel_bg)
            };
            fill_rect(buf, r, st);
            let prefix = if sel { "◎ " } else { "  " };
            let badge = if miss == 0 {
                pick4(locale, "已集齐 ✓", "已集齊 ✓", "Complete ✓", "完了 ✓").to_string()
            } else {
                format!(
                    "{}: {miss}",
                    pick4(locale, "缺卡", "缺卡", "Missing", "残り")
                )
            };
            draw_row_with_right_badge(
                buf,
                r,
                r.x,
                &format!("{prefix}{}", data.tr(locale, &reg.name_key)),
                st,
                &badge,
                Style::default()
                    .fg(if miss == 0 {
                        theme.buff_green
                    } else {
                        theme.accent
                    })
                    .bg(if sel {
                        theme.panel_bg_alt
                    } else {
                        theme.panel_bg
                    }),
            );
            self.hits.list_rects.push((r, i));
            y += 1;
        }

        // Bottom scrollable missing-card source list for selected region (one-click/Enter jump!)
        let detail_top = (y + 1).min(max_y);
        let detail_h = max_y.saturating_sub(detail_top);
        if detail_h < 3 {
            return;
        }
        let r_idx = self.region_idx % data.world.regions.len().max(1);
        let reg_name = data
            .world
            .regions
            .get(r_idx)
            .map(|r| data.tr(locale, &r.name_key))
            .unwrap_or("-");
        let sources = Self::missing_sources_for_region(r_idx, career, data, locale);
        let detail_rect = Rect::new(inner.x, detail_top, inner.width, detail_h);
        let d_inner = render_panel_styled(
            buf,
            detail_rect,
            Some(&format!(
                "{reg_name} — {} ({})",
                pick4(
                    locale,
                    "缺卡来源直达 [Enter/点击跳转]",
                    "缺卡來源直達 [Enter/點擊跳轉]",
                    "Missing Sources [Enter/Click Jump]",
                    "未所持入手先 [Enter/クリック移動]"
                ),
                sources.len()
            )),
            theme.panel_bg_alt,
            theme.border_focus,
            !self.focus_buttons && !sources.is_empty(),
            theme,
        );
        if sources.is_empty() {
            draw_centered_text(
                buf,
                d_inner,
                d_inner.y + d_inner.height / 2,
                pick4(
                    locale,
                    "本地区具名 NPC 与商店卡牌已全部集齐 ✓（剩余请刷随机商人池）",
                    "本地區具名 NPC 與商店卡牌已全部集齊 ✓（剩餘請刷隨機商人池）",
                    "All fixed NPC & Shop cards in this region collected ✓",
                    "この地域の固定NPC・商店カードは全収集済 ✓",
                ),
                Style::default().fg(theme.buff_green).bg(theme.panel_bg_alt),
            );
            return;
        }
        if self.guide_source_cursor >= sources.len() {
            self.guide_source_cursor = sources.len() - 1;
        }
        let vis = d_inner.height as usize;
        if vis > 0 {
            if self.guide_source_cursor < self.guide_source_scroll {
                self.guide_source_scroll = self.guide_source_cursor;
            } else if self.guide_source_cursor >= self.guide_source_scroll + vis {
                self.guide_source_scroll = self.guide_source_cursor + 1 - vis;
            }
            for row in 0..vis {
                let idx = self.guide_source_scroll + row;
                let Some(src) = sources.get(idx) else {
                    break;
                };
                let ry = d_inner.y + row as u16;
                let r = Rect::new(d_inner.x, ry, d_inner.width, 1);
                let sel = !self.focus_buttons && idx == self.guide_source_cursor;
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg_alt)
                };
                fill_rect(buf, r, st);
                let prefix = if sel { "▸ " } else { "  " };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{}", src.card_name),
                    st,
                    &src.source_label,
                    Style::default().fg(theme.hero_gold).bg(if sel {
                        theme.select_bg
                    } else {
                        theme.panel_bg_alt
                    }),
                );
                self.hits.guide_source_rects.push((r, idx));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_tournaments_pane(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let inner = render_panel(
            frame.buffer_mut(),
            area,
            Some(if free_mode {
                pick4(
                    locale,
                    "双 4 轮锦标赛对阵树 [↑/↓切换赛事 · ←/→选轮次 · 免报名费]",
                    "雙 4 輪錦標賽對陣樹 [↑/↓切換賽事 · ←/→選輪次 · 免報名費]",
                    "Tournament Bracket [Up/Dn Event · Lt/Rt Round · Free]",
                    "二大トーナメント対戦表 [↑/↓大会 · ←/→回戦 · 無料]",
                )
            } else {
                pick4(
                    locale,
                    "双 4 轮淘汰锦标赛可视化对阵树（任意轮败北连胜清零）",
                    "雙 4 輪淘汰錦標賽視覺化對陣樹（任意輪敗北連勝清零）",
                    "Dual 4-Round Elimination Bracket (Loss Resets Streak)",
                    "二大4回戦トーナメント対戦表（1敗で連勝リセット）",
                )
            }),
            !self.focus_buttons,
            theme,
        );
        if inner.width < 12 || inner.height < 6 || data.world.tournaments.is_empty() {
            return;
        }
        let t_idx = self.tournament_idx % data.world.tournaments.len();
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(8),
                Constraint::Length(2),
            ])
            .split(inner);

        // Top 2 clickable tournament selector cards
        let t_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
            .split(split[0]);
        let buf = frame.buffer_mut();
        for (i, t) in data.world.tournaments.iter().take(2).enumerate() {
            let sel = i == t_idx;
            let prog = career.tournaments.get(&t.id).copied().unwrap_or_default();
            let bg = if sel {
                theme.select_bg
            } else {
                theme.panel_bg_alt
            };
            let ci = render_panel_styled(
                buf,
                t_cols[i],
                None,
                bg,
                if sel {
                    theme.hero_gold
                } else if prog.completed {
                    theme.buff_green
                } else {
                    theme.border
                },
                sel,
                theme,
            );
            let badge = if prog.completed {
                "★"
            } else if prog.active {
                "LIVE"
            } else if free_mode {
                "FREE"
            } else {
                "OPEN"
            };
            draw_row_with_right_badge(
                buf,
                ci,
                ci.x,
                &format!(
                    "{}{}",
                    if sel { "▸ " } else { "  " },
                    data.tr(locale, &t.name_key)
                ),
                Style::default()
                    .fg(if sel { theme.hero_gold } else { theme.text })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
                badge,
                Style::default().fg(theme.buff_green).bg(bg),
            );
            self.hits.list_rects.push((t_cols[i], i));
        }

        // Middle: Visual 4-Round Elimination Bracket Tree (left) + Active Round Opponent Dossier (right)
        let t = &data.world.tournaments[t_idx];
        let prog = career.tournaments.get(&t.id).copied().unwrap_or_default();
        let active_round = if free_mode {
            self.free_tourney_round % t.rounds.len().max(1)
        } else if prog.completed {
            t.rounds.len().saturating_sub(1)
        } else {
            usize::from(prog.current_round).min(t.rounds.len().saturating_sub(1))
        };

        let body_cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(split[1]);

        let tree_inner = render_panel_styled(
            buf,
            body_cols[0],
            Some(pick4(
                locale,
                "4 轮晋级对阵树",
                "4 輪晉級對陣樹",
                "4-Round Bracket Tree",
                "4回戦トーナメント表",
            )),
            theme.panel_bg,
            theme.border,
            false,
            theme,
        );

        let stage_labels = [
            pick4(locale, "R1 首轮", "R1 首輪", "R1 Opening", "R1 1回戦"),
            pick4(locale, "R2 复赛", "R2 複賽", "R2 Quarter", "R2 2回戦"),
            pick4(locale, "R3 半决赛", "R3 準決賽", "R3 Semi", "R3 準決勝"),
            pick4(locale, "R4 总决赛", "R4 總決賽", "R4 Final", "R4 決勝"),
        ];
        let mut ty = tree_inner.y;
        let tmax_y = tree_inner.bottom();
        for (ri, rdef) in t.rounds.iter().enumerate() {
            if ty >= tmax_y {
                break;
            }
            let r_npc_name = data
                .world
                .npc(&rdef.npc_id)
                .map(|n| data.tr(locale, &n.name_key))
                .unwrap_or(&rdef.npc_id);
            let defeated = !free_mode
                && (prog.completed || (prog.active && ri < usize::from(prog.current_round)));
            let is_current = ri == active_round && (!prog.completed || free_mode);
            let connector = match ri {
                0 => "┌─",
                3 => "└─",
                _ => "├─",
            };
            let (mark, col, bg) = if defeated {
                ("✓", theme.buff_green, theme.panel_bg)
            } else if is_current {
                ("▶", theme.hero_gold, theme.select_bg)
            } else {
                ("·", theme.text_dim, theme.panel_bg)
            };
            let row_rect = Rect::new(tree_inner.x, ty, tree_inner.width, 1);
            fill_rect(buf, row_rect, Style::default().fg(col).bg(bg));
            let stg = stage_labels.get(ri).copied().unwrap_or("R");
            let line = format!("{connector} {mark} [{stg}] {r_npc_name}");
            draw_text_clipped(
                buf,
                tree_inner,
                tree_inner.x,
                ty,
                &line,
                Style::default()
                    .fg(col)
                    .bg(bg)
                    .add_modifier(if is_current || defeated {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            );
            self.hits.tourney_round_rects.push((row_rect, ri));
            ty += 1;
            if ri < 3 && ty < tmax_y.saturating_sub(2) {
                draw_text_clipped(
                    buf,
                    tree_inner,
                    tree_inner.x,
                    ty,
                    "│   └──▶",
                    Style::default().fg(theme.border_subtle).bg(theme.panel_bg),
                );
                ty += 1;
            }
        }
        if ty < tmax_y {
            let cup = if prog.completed {
                pick4(
                    locale,
                    "  ★ 冠军金杯已夺得！",
                    "  ★ 冠軍金盃已奪得！",
                    "  ★ CHAMPION TROPHY WON!",
                    "  ★ 優勝トロフィー獲得済！",
                )
            } else {
                pick4(
                    locale,
                    "  ──▶ ★ 冠军金杯 (4 连胜加冕)",
                    "  ──▶ ★ 冠軍金盃 (4 連勝加冕)",
                    "  ──▶ ★ CHAMPION CUP (4-0 Crown)",
                    "  ──▶ ★ 優勝トロフィー (4連勝)",
                )
            };
            draw_text_clipped(
                buf,
                tree_inner,
                tree_inner.x,
                ty,
                cup,
                Style::default()
                    .fg(if prog.completed {
                        theme.buff_green
                    } else {
                        theme.hero_gold
                    })
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }

        // Right: Active Round Opponent Portrait + Faction + Reward Card Preview
        let opp_inner = render_panel(
            buf,
            body_cols[1],
            Some(pick4(
                locale,
                "当前轮次对手档案",
                "當前輪次對手檔案",
                "Round Opponent",
                "対戦相手詳細",
            )),
            false,
            theme,
        );
        if let Some(rdef) = t.rounds.get(active_round)
            && let Some(npc) = data.world.npc(&rdef.npc_id)
        {
            let o_split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(5), Constraint::Length(4)])
                .split(opp_inner);
            let ldef = data.catalog.get(npc.deck.leader);
            let lsp = ldef
                .and_then(|d| sprites.card_or_fallback(&d.sprite_key, npc.faction).0)
                .or_else(|| sprites.faction_emblem(npc.faction));
            render_portrait_box(
                buf,
                o_split[0],
                lsp,
                npc.faction,
                data.tr(locale, &npc.name_key),
                Some(npc.faction.code()),
                graphics_mode,
                theme,
            );
            let info = o_split[1];
            let reward_line = if let Some(cid) = rdef.reward_card.or(npc.guaranteed_drop) {
                format!(
                    "{}: {}",
                    pick4(locale, "奖励卡", "獎勵卡", "Reward", "報酬"),
                    data.card_name_by_id(locale, cid)
                )
            } else {
                format!("Fee {}Cr / Prize {}Cr", t.entry_fee, t.prize_crowns)
            };
            let lines = [
                format!(
                    "{} | {:?}",
                    data.faction_name(locale, npc.faction),
                    npc.difficulty
                ),
                reward_line,
                format!(
                    "Best: {}/4 | Runs: {}",
                    prog.best_round_reached, prog.attempts
                ),
            ];
            for (li, l) in lines.iter().enumerate() {
                let ly = info.y + li as u16;
                if ly >= info.bottom() {
                    break;
                }
                draw_text_clipped(
                    buf,
                    info,
                    info.x,
                    ly,
                    l,
                    Style::default()
                        .fg(if li == 0 {
                            theme.hero_gold
                        } else if li == 1 {
                            theme.buff_green
                        } else {
                            theme.text_dim
                        })
                        .bg(theme.panel_bg),
                );
            }
        }

        // Bottom rule banner
        let req_fac = match t.forced_faction {
            Some(Faction::Skellige) => pick4(
                locale,
                "强制史凯利杰牌组",
                "強制史凱利傑牌組",
                "Skellige Deck Required",
                "スケリッジ限定",
            ),
            _ => pick4(
                locale,
                "任意合法阵营牌组",
                "任意合法陣營牌組",
                "Any Legal Faction",
                "全勢力参加可",
            ),
        };
        let rule_txt = if free_mode {
            format!(
                "{req_fac}  |  {}",
                pick4(
                    locale,
                    "自由直挑模式：免克朗且不计生涯进度",
                    "自由直挑模式：免克朗且不計生涯進度",
                    "Free Mode: No entry fee, career untouched",
                    "フリー対戦：参加費無料・キャリア未反映"
                )
            )
        } else {
            format!(
                "{req_fac}  |  Fee {}Cr / Prize {}Cr  |  {}",
                t.entry_fee,
                t.prize_crowns,
                pick4(
                    locale,
                    "! 任意轮落败连胜清零！",
                    "! 任意輪落敗連勝清零！",
                    "Any loss resets 4-round streak to 0/4!",
                    "1敗で4連勝がリセット！"
                )
            )
        };
        draw_centered_text(
            buf,
            split[2],
            split[2].y,
            &rule_txt,
            Style::default()
                .fg(theme.debuff_red)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
    }
}

/// Computes `(map_frame_rect, drawn_map_rect, bottom_list_rect)` inside the Continent Map panel
/// so the `160:90` sea chart fits tightly inside its antique-bronze frame with zero ocean-blue
/// letterbox bands, leaving all remaining vertical space to the region legend, list, and lore.
pub(crate) fn compute_map_layout(
    inner: Rect,
    map_sp: Option<&Sprite>,
    graphics_mode: GraphicsMode,
) -> (Rect, Rect, Rect) {
    if inner.width == 0 || inner.height == 0 {
        return (Rect::default(), Rect::default(), Rect::default());
    }
    let min_list_h = 7u16.min(inner.height.saturating_sub(4));
    let max_map_h = inner
        .height
        .saturating_sub(min_list_h)
        .max(4.min(inner.height));

    let (frame_rect, drawn_map_rect) = if inner.width >= 6 && max_map_h >= 4 {
        let avail_w = inner.width - 2;
        let avail_h = max_map_h - 2;
        if graphics_mode == GraphicsMode::Halfblock
            && let Some(sp) = map_sp
        {
            let vp = compute_sprite_viewport(Rect::new(0, 0, avail_w, avail_h), sp, false);
            let frame_w = (vp.width + 2).min(inner.width);
            let frame_h = (vp.height + 2).min(max_map_h);
            let frame_x = inner.x + inner.width.saturating_sub(frame_w) / 2;
            let frame = Rect::new(frame_x, inner.y, frame_w, frame_h);
            let drawn = Rect::new(
                frame.x + 1,
                frame.y + 1,
                frame.width.saturating_sub(2),
                frame.height.saturating_sub(2),
            );
            (frame, drawn)
        } else {
            let frame_h = max_map_h.min(10);
            let frame = Rect::new(inner.x, inner.y, inner.width, frame_h);
            let drawn = Rect::new(
                frame.x + 1,
                frame.y + 1,
                frame.width.saturating_sub(2),
                frame.height.saturating_sub(2),
            );
            (frame, drawn)
        }
    } else {
        let frame = Rect::new(inner.x, inner.y, inner.width, max_map_h);
        (frame, frame)
    };

    let bottom = Rect::new(
        inner.x,
        inner.y + frame_rect.height,
        inner.width,
        inner.height.saturating_sub(frame_rect.height),
    );
    (frame_rect, drawn_map_rect, bottom)
}

/// Computes exact `(ax, ay)` pin coordinates and a CJK-width-aware floating label `Rect`
/// strictly clamped inside `bounds` so edge regions like `toussaint (96, 78)` never clip.
pub(crate) fn compute_map_pin_and_tag(
    bounds: Rect,
    anchor_x: u16,
    anchor_y: u16,
    tag: &str,
) -> (u16, u16, Option<Rect>) {
    let ax = bounds.x
        + ((u32::from(anchor_x.min(100)) * u32::from(bounds.width.saturating_sub(1))) / 100) as u16;
    let ay = bounds.y
        + ((u32::from(anchor_y.min(100)) * u32::from(bounds.height.saturating_sub(1))) / 100)
            as u16;
    let tag_w = (tag.width() as u16).min(bounds.width);
    if tag_w == 0 || bounds.height < 2 {
        return (ax, ay, None);
    }
    let min_x = bounds.x;
    let max_x = bounds.x + bounds.width.saturating_sub(tag_w);
    let lx = ax.saturating_sub(tag_w / 2).clamp(min_x, max_x);
    let ly = if ay > bounds.y { ay - 1 } else { ay + 1 };
    if ly < bounds.y + bounds.height {
        (ax, ay, Some(Rect::new(lx, ly, tag_w, 1)))
    } else {
        (ax, ay, None)
    }
}
