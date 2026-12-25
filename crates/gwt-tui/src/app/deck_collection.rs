// SPDX-License-Identifier: GPL-3.0-only
//! ② Dual-Column Deck Builder (`DeckBuilderState`) & ③ 185-Card Collection Binder
//! (`CollectionState`) wired directly to `CareerState::inventory`, `CareerState::saved_decks`,
//! `DeckValidator::validate`, and 32x40 Halfblock portrait previews.

use crate::data::{Data, Locale, pick4};
use crate::input::{InputAction, PromptGlyphs};
use crate::renderer::halfblock::{GraphicsMode, render_portrait_box};
use crate::renderer::sprite_loader::Sprites;
use crate::storage::ProgressRecord;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{
    draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect, render_panel,
    render_panel_with_mode_pill, truncate_ellipsis, wrap_text_width,
};
use gwt_core::{
    CardDefId, CardKind, CareerState, DeckList, DeckValidator, Faction, MAX_DECK_SPECIALS,
    MIN_DECK_UNITS,
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// ② Dual-Column Deck Builder
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct DeckBuilderHits {
    pub mode_pill: Option<HitRect>,
    pub faction_tabs: Vec<(HitRect, usize)>,
    pub left_rows: Vec<(HitRect, usize)>,
    pub right_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

pub enum DeckBuilderEvent {
    SavedCareer,
    SaveFreeDeck(Faction, DeckList),
    ToggleFreeMode,
    Back,
}

#[derive(Debug)]
pub struct DeckBuilderState {
    pub faction_idx: usize,
    pub draft: DeckList,
    pub focus_right: bool,
    pub left_cursor: usize,
    pub left_scroll: usize,
    pub right_cursor: usize,
    pub right_scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_tab: Option<usize>,
    pub hovered_mode_pill: bool,
    pub notice: Option<String>,
    pub hits: DeckBuilderHits,
}

impl DeckBuilderState {
    pub fn open(
        career: &CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
    ) -> Self {
        let initial_fac = if free_mode {
            progress
                .free_decks
                .keys()
                .next()
                .copied()
                .unwrap_or(career.active_faction)
        } else {
            career.active_faction
        };
        let faction_idx = Faction::PLAYABLE
            .iter()
            .position(|&f| f == initial_fac)
            .unwrap_or(0);
        let faction = Faction::PLAYABLE[faction_idx];
        let draft = load_or_init_faction_deck(career, progress, free_mode, data, faction);
        Self {
            faction_idx,
            draft,
            focus_right: false,
            left_cursor: 0,
            left_scroll: 0,
            right_cursor: 0,
            right_scroll: 0,
            focus_buttons: false,
            button_cursor: 0,
            hovered_tab: None,
            hovered_mode_pill: false,
            notice: None,
            hits: DeckBuilderHits::default(),
        }
    }

    pub fn sync_for_mode(
        &mut self,
        career: &CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
    ) {
        self.draft = load_or_init_faction_deck(career, progress, free_mode, data, self.faction());
        self.left_cursor = 0;
        self.left_scroll = 0;
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.notice = None;
    }

    pub fn faction(&self) -> Faction {
        Faction::PLAYABLE[self.faction_idx % Faction::PLAYABLE.len()]
    }

    fn switch_faction(
        &mut self,
        new_idx: usize,
        career: &CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
    ) {
        self.faction_idx = new_idx % Faction::PLAYABLE.len();
        self.draft = load_or_init_faction_deck(career, progress, free_mode, data, self.faction());
        self.left_cursor = 0;
        self.left_scroll = 0;
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.notice = None;
    }

    fn deck_counts(&self) -> BTreeMap<CardDefId, usize> {
        let mut m = BTreeMap::new();
        for &cid in &self.draft.cards {
            *m.entry(cid).or_insert(0) += 1;
        }
        m
    }

    /// Left pool entries: `(CardDefId, remaining_available, allowed_max)`.
    pub(crate) fn available_pool(
        &self,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
    ) -> Vec<(CardDefId, usize, u8)> {
        let in_deck = self.deck_counts();
        let faction = self.faction();
        let mut out = Vec::new();
        for def in data.catalog.cards() {
            if !def.deckable || def.is_leader() || def.is_token() {
                continue;
            }
            if def.faction != faction && def.faction != Faction::Neutral {
                continue;
            }
            let allowed = if free_mode {
                def.max_copies
            } else {
                career.inventory.count(def.id)
            };
            if allowed == 0 {
                continue;
            }
            let used = in_deck.get(&def.id).copied().unwrap_or(0);
            let avail = usize::from(allowed).saturating_sub(used);
            if avail > 0 {
                out.push((def.id, avail, allowed));
            }
        }
        out
    }

    /// Right column entries: distinct `(CardDefId, count_in_deck)`.
    fn deck_entries(&self) -> Vec<(CardDefId, usize)> {
        self.deck_counts().into_iter().collect()
    }

    fn cycle_leader(&mut self, career: &CareerState, free_mode: bool, data: &Data) {
        let leaders = data.catalog.leaders_for_faction(self.faction());
        let pool: Vec<CardDefId> = if free_mode {
            leaders.iter().map(|l| l.id).collect()
        } else {
            let owned: Vec<CardDefId> = leaders
                .iter()
                .filter(|l| career.inventory.count(l.id) > 0)
                .map(|l| l.id)
                .collect();
            if owned.is_empty() {
                leaders.iter().map(|l| l.id).collect()
            } else {
                owned
            }
        };
        if pool.is_empty() {
            return;
        }
        let pos = pool
            .iter()
            .position(|&id| id == self.draft.leader)
            .unwrap_or(0);
        self.draft.leader = pool[(pos + 1) % pool.len()];
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_action(
        &mut self,
        action: InputAction,
        career: &mut CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<DeckBuilderEvent> {
        let pool = self.available_pool(career, free_mode, data);
        let deck_list = self.deck_entries();

        match action {
            InputAction::PrevTab => {
                let n = Faction::PLAYABLE.len();
                self.switch_faction(
                    (self.faction_idx + n - 1) % n,
                    career,
                    progress,
                    free_mode,
                    data,
                );
            }
            InputAction::NextTab => {
                self.switch_faction(self.faction_idx + 1, career, progress, free_mode, data);
            }
            InputAction::UseLeader => {
                self.cycle_leader(career, free_mode, data);
            }
            InputAction::Inspect => {
                self.focus_right = !self.focus_right;
                self.focus_buttons = false;
            }
            InputAction::PagePrev => {
                if self.focus_right {
                    self.right_cursor = self.right_cursor.saturating_sub(8);
                } else {
                    self.left_cursor = self.left_cursor.saturating_sub(8);
                }
            }
            InputAction::PageNext => {
                if self.focus_right && !deck_list.is_empty() {
                    self.right_cursor = (self.right_cursor + 8).min(deck_list.len() - 1);
                } else if !self.focus_right && !pool.is_empty() {
                    self.left_cursor = (self.left_cursor + 8).min(pool.len() - 1);
                }
            }
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 2) % 3;
                } else {
                    self.focus_right = false;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 3;
                } else {
                    self.focus_right = true;
                }
            }
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if self.focus_right && !deck_list.is_empty() {
                    self.right_cursor = (self.right_cursor + deck_list.len() - 1) % deck_list.len();
                } else if !self.focus_right && !pool.is_empty() {
                    self.left_cursor = (self.left_cursor + pool.len() - 1) % pool.len();
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if self.focus_right {
                        if !deck_list.is_empty() && self.right_cursor + 1 < deck_list.len() {
                            self.right_cursor += 1;
                        } else {
                            self.focus_buttons = true;
                        }
                    } else if !pool.is_empty() && self.left_cursor + 1 < pool.len() {
                        self.left_cursor += 1;
                    } else {
                        self.focus_buttons = true;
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
                if self.focus_right {
                    if let Some(&(cid, _)) = deck_list.get(self.right_cursor)
                        && let Some(pos) = self.draft.cards.iter().position(|&c| c == cid)
                    {
                        self.draft.cards.remove(pos);
                    }
                } else if let Some(&(cid, _, _)) = pool.get(self.left_cursor) {
                    self.draft.cards.push(cid);
                }
            }
            InputAction::Cancel | InputAction::Quit => return Some(DeckBuilderEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        self.hovered_tab = None;
        self.hovered_mode_pill = self.hits.mode_pill.is_some_and(|r| r.contains(pos));
        if self.hovered_mode_pill {
            return;
        }
        for &(r, idx) in &self.hits.faction_tabs {
            if r.contains(pos) {
                self.hovered_tab = Some(idx);
                return;
            }
        }
        for &(r, idx) in &self.hits.left_rows {
            if r.contains(pos) {
                self.focus_right = false;
                self.focus_buttons = false;
                self.left_cursor = idx;
                return;
            }
        }
        for &(r, idx) in &self.hits.right_rows {
            if r.contains(pos) {
                self.focus_right = true;
                self.focus_buttons = false;
                self.right_cursor = idx;
                return;
            }
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_click(
        &mut self,
        pos: Position,
        career: &mut CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<DeckBuilderEvent> {
        if self.hits.mode_pill.is_some_and(|r| r.contains(pos)) {
            return Some(DeckBuilderEvent::ToggleFreeMode);
        }
        if let Some(idx) = self
            .hits
            .faction_tabs
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            self.switch_faction(idx, career, progress, free_mode, data);
            return None;
        }
        if let Some(idx) = self
            .hits
            .left_rows
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            self.focus_right = false;
            self.focus_buttons = false;
            self.left_cursor = idx;
            let pool = self.available_pool(career, free_mode, data);
            if let Some(&(cid, _, _)) = pool.get(idx) {
                self.draft.cards.push(cid);
            }
            return None;
        }
        if let Some(idx) = self
            .hits
            .right_rows
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            self.focus_right = true;
            self.focus_buttons = false;
            self.right_cursor = idx;
            let entries = self.deck_entries();
            if let Some(&(cid, _)) = entries.get(idx)
                && let Some(p) = self.draft.cards.iter().position(|&c| c == cid)
            {
                self.draft.cards.remove(p);
            }
            return None;
        }
        if let Some(i) = self.hits.button_rects.iter().position(|r| r.contains(pos)) {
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
    ) -> Option<DeckBuilderEvent> {
        match idx {
            0 => {
                let inv = if free_mode {
                    None
                } else {
                    Some(&career.inventory)
                };
                match DeckValidator::validate(&self.draft, &data.catalog, inv) {
                    Ok(_) => {
                        if free_mode {
                            self.notice = Some(
                                pick4(
                                    locale,
                                    "自由牌组已保存至 progress.v1.json ✓（不影响生涯存档）",
                                    "自由牌組已保存至 progress.v1.json ✓（不影響生涯存檔）",
                                    "Free deck saved to progress.v1.json ✓ (career untouched)",
                                    "フリーデッキを progress.v1.json に保存 ✓（キャリア未反映）",
                                )
                                .to_string(),
                            );
                            Some(DeckBuilderEvent::SaveFreeDeck(
                                self.faction(),
                                self.draft.clone(),
                            ))
                        } else {
                            career
                                .saved_decks
                                .insert(self.faction(), self.draft.clone());
                            career.active_faction = self.faction();
                            self.notice = Some(
                                pick4(
                                    locale,
                                    "牌组已保存并设为当前出战阵营！",
                                    "牌組已保存並設為當前出戰陣營！",
                                    "Deck saved & set as active career faction!",
                                    "デッキを保存し使用勢力に設定しました！",
                                )
                                .to_string(),
                            );
                            Some(DeckBuilderEvent::SavedCareer)
                        }
                    }
                    Err(errs) => {
                        self.notice = Some(format!(
                            "{}: {}",
                            pick4(
                                locale,
                                "校验未通过",
                                "校驗未通過",
                                "Invalid deck",
                                "無効デッキ"
                            ),
                            errs.first().map(ToString::to_string).unwrap_or_default()
                        ));
                        None
                    }
                }
            }
            1 => {
                self.cycle_leader(career, free_mode, data);
                None
            }
            _ => Some(DeckBuilderEvent::Back),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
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
        glyphs: &PromptGlyphs,
    ) {
        self.hits = DeckBuilderHits::default();
        fill_rect(
            frame.buffer_mut(),
            area,
            Style::default().fg(theme.text).bg(theme.bg),
        );

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(4),
                Constraint::Min(12),
                Constraint::Length(3),
            ])
            .split(area);

        // Top Faction Tabs + Real-time DeckValidator bar + Clickable Mode Pill
        let header_title = if free_mode {
            pick4(
                locale,
                "双栏牌组构筑器 [自由模式 · 全185卡]",
                "雙欄牌組構築器 [自由模式 · 全185卡]",
                "Deck Builder [FREE MODE · All 185 Cards]",
                "デッキ構築 [フリーモード · 全185枚]",
            )
        } else {
            pick4(
                locale,
                "双栏牌组构筑器 (Deck Builder)",
                "雙欄牌組構築器 (Deck Builder)",
                "Dual-Column Deck Builder",
                "デッキ構築 (Deck Builder)",
            )
        };
        let (top_inner, mode_pill) = render_panel_with_mode_pill(
            frame.buffer_mut(),
            outer[0],
            Some(header_title),
            free_mode,
            self.hovered_mode_pill,
            locale,
            theme,
        );
        self.hits.mode_pill = mode_pill;
        let buf = frame.buffer_mut();
        if top_inner.height >= 2 {
            let tw = (top_inner.width / 5).max(8);
            for (i, fac) in Faction::PLAYABLE.iter().enumerate() {
                let x = top_inner.x + (i as u16) * tw;
                let w = tw.min((top_inner.x + top_inner.width).saturating_sub(x));
                let r = Rect::new(x, top_inner.y, w, 1);
                let active = i == self.faction_idx;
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
                    Style::default()
                        .fg(theme.faction_color(*fac))
                        .bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let name = data.faction_name(locale, *fac);
                let label = if hovered && !active {
                    format!("▸ {name}")
                } else {
                    name
                };
                draw_centered_text(buf, r, r.y, &label, st);
                self.hits.faction_tabs.push((r, i));
            }

            let inv = if free_mode {
                None
            } else {
                Some(&career.inventory)
            };
            let val_res = DeckValidator::validate(&self.draft, &data.catalog, inv);
            let (status_line, status_col) = match val_res {
                Ok(sum) => (
                    format!(
                        "VALID ✓ | Leader: {} | Units:{}/{MIN_DECK_UNITS}+ (Heroes:{}) | Sp:{}/{MAX_DECK_SPECIALS} | Power:{}",
                        data.card_name_by_id(locale, self.draft.leader),
                        sum.unit_cards,
                        sum.hero_cards,
                        sum.special_cards,
                        sum.total_unit_strength
                    ),
                    theme.buff_green,
                ),
                Err(errs) => (
                    format!(
                        "INVALID ({}) | Leader: {} | {}",
                        errs.len(),
                        data.card_name_by_id(locale, self.draft.leader),
                        errs.first().map(ToString::to_string).unwrap_or_default()
                    ),
                    theme.debuff_red,
                ),
            };
            draw_text_clipped(
                buf,
                top_inner,
                top_inner.x,
                top_inner.y + 1,
                self.notice.as_deref().unwrap_or(&status_line),
                Style::default()
                    .fg(status_col)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }

        // 3-column body: Left Available Pool | Middle Current Deck | Right 32x40 Preview
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(34),
                Constraint::Percentage(34),
                Constraint::Percentage(32),
            ])
            .split(outer[1]);

        let pool = self.available_pool(career, free_mode, data);
        let deck_entries = self.deck_entries();
        if pool.is_empty() {
            self.left_cursor = 0;
            self.left_scroll = 0;
        } else if self.left_cursor >= pool.len() {
            self.left_cursor = pool.len() - 1;
        }
        if deck_entries.is_empty() {
            self.right_cursor = 0;
            self.right_scroll = 0;
        } else if self.right_cursor >= deck_entries.len() {
            self.right_cursor = deck_entries.len() - 1;
        }

        // Left: Available collection (or full Free Pool)
        let pool_title = if free_mode {
            pick4(
                locale,
                "全185自由卡池",
                "全185自由卡池",
                "Free Pool (All 185)",
                "フリー全185プール",
            )
        } else {
            pick4(
                locale,
                "可用收藏池",
                "可用收藏池",
                "Collection Pool",
                "所持プール",
            )
        };
        let left_inner = render_panel(
            frame.buffer_mut(),
            cols[0],
            Some(&format!("{pool_title} ({})", pool.len())),
            !self.focus_right && !self.focus_buttons,
            theme,
        );
        let lvis = left_inner.height as usize;
        if lvis > 0 {
            if self.left_cursor < self.left_scroll {
                self.left_scroll = self.left_cursor;
            } else if self.left_cursor >= self.left_scroll + lvis {
                self.left_scroll = self.left_cursor + 1 - lvis;
            }
            let buf = frame.buffer_mut();
            for row in 0..lvis {
                let idx = self.left_scroll + row;
                let Some(&(cid, avail, _owned)) = pool.get(idx) else {
                    break;
                };
                let y = left_inner.y + row as u16;
                let r = Rect::new(left_inner.x, y, left_inner.width, 1);
                let sel = !self.focus_right && !self.focus_buttons && idx == self.left_cursor;
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let name = data.card_name_by_id(locale, cid);
                let str_s = data
                    .catalog
                    .get(cid)
                    .map(|d| format!("{} x{avail}", d.base_strength))
                    .unwrap_or_default();
                let prefix = if sel { "▸ " } else { "  " };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{name}"),
                    st,
                    &str_s,
                    Style::default().fg(theme.hero_gold).bg(if sel {
                        theme.select_bg
                    } else {
                        theme.panel_bg
                    }),
                );
                self.hits.left_rows.push((r, idx));
            }
        }

        // Middle: Current deck
        let right_inner = render_panel(
            frame.buffer_mut(),
            cols[1],
            Some(&format!(
                "{} ({})",
                pick4(
                    locale,
                    "当前牌组",
                    "當前牌組",
                    "Current Deck",
                    "構築中デッキ"
                ),
                self.draft.cards.len()
            )),
            self.focus_right && !self.focus_buttons,
            theme,
        );
        let rvis = right_inner.height as usize;
        if rvis > 0 {
            if self.right_cursor < self.right_scroll {
                self.right_scroll = self.right_cursor;
            } else if self.right_cursor >= self.right_scroll + rvis {
                self.right_scroll = self.right_cursor + 1 - rvis;
            }
            let buf = frame.buffer_mut();
            for row in 0..rvis {
                let idx = self.right_scroll + row;
                let Some(&(cid, cnt)) = deck_entries.get(idx) else {
                    break;
                };
                let y = right_inner.y + row as u16;
                let r = Rect::new(right_inner.x, y, right_inner.width, 1);
                let sel = self.focus_right && !self.focus_buttons && idx == self.right_cursor;
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let name = data.card_name_by_id(locale, cid);
                let str_s = data
                    .catalog
                    .get(cid)
                    .map(|d| format!("{} x{cnt}", d.base_strength))
                    .unwrap_or_default();
                let prefix = if sel { "▸ " } else { "  " };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{name}"),
                    st,
                    &str_s,
                    Style::default().fg(theme.buff_green).bg(if sel {
                        theme.select_bg
                    } else {
                        theme.panel_bg
                    }),
                );
                self.hits.right_rows.push((r, idx));
            }
        }

        // Right: 32x40 Halfblock Card Preview
        let focused_cid = if self.focus_right {
            deck_entries.get(self.right_cursor).map(|&(c, _)| c)
        } else {
            pool.get(self.left_cursor).map(|&(c, _, _)| c)
        }
        .unwrap_or(self.draft.leader);
        let prev_inner = render_panel(
            frame.buffer_mut(),
            cols[2],
            Some(pick4(
                locale,
                "32x40 立绘预览",
                "32x40 立繪預覽",
                "32x40 Preview",
                "32x40 プレビュー",
            )),
            false,
            theme,
        );
        if let Some(def) = data.catalog.get(focused_cid) {
            let p_split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(10), Constraint::Length(6)])
                .split(prev_inner);
            let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
            render_portrait_box(
                frame.buffer_mut(),
                p_split[0],
                sp,
                def.faction,
                &data.card_name(locale, def),
                if def.is_hero {
                    Some("HERO")
                } else {
                    Some(def.faction.code())
                },
                graphics_mode,
                theme,
            );
            let info = p_split[1];
            let buf = frame.buffer_mut();
            let desc = data.card_ability_desc(locale, def);
            for (i, line) in wrap_text_width(&desc, info.width as usize)
                .into_iter()
                .enumerate()
            {
                if (i as u16) >= info.height {
                    break;
                }
                draw_text_clipped(
                    buf,
                    info,
                    info.x,
                    info.y + i as u16,
                    &line,
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                );
            }
        }

        let b0 = pick4(
            locale,
            "[Enter] 保存牌组",
            "[Enter] 保存牌組",
            "[Enter] Save Deck",
            "[Enter] デッキ保存",
        );
        let b1 = pick4(
            locale,
            "[X] 切换领袖",
            "[X] 切換領袖",
            "[X] Cycle Leader",
            "[X] リーダー切替",
        );
        let b2 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            self.focus_buttons,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }
}

fn load_or_init_faction_deck(
    career: &CareerState,
    progress: &ProgressRecord,
    free_mode: bool,
    data: &Data,
    faction: Faction,
) -> DeckList {
    if free_mode {
        if let Some(saved) = progress.free_decks.get(&faction) {
            return saved.clone();
        }
        if let Some(&preset_idx) = data.presets_for_faction(faction).first() {
            return data.presets[preset_idx].deck.clone();
        }
    }
    if let Some(saved) = career.saved_decks.get(&faction) {
        return saved.clone();
    }
    let leader = data
        .catalog
        .leaders_for_faction(faction)
        .into_iter()
        .find(|l| career.inventory.count(l.id) > 0)
        .or_else(|| data.catalog.leaders_for_faction(faction).into_iter().next())
        .map(|l| l.id)
        .unwrap_or(CardDefId(0));
    let mut cards = Vec::new();
    for def in data.catalog.cards() {
        if def.deckable
            && !def.is_leader()
            && !def.is_token()
            && (def.faction == faction || def.faction == Faction::Neutral)
        {
            let owned = career.inventory.count(def.id);
            for _ in 0..owned {
                if def.is_special_or_weather() && cards.len() >= 28 {
                    continue;
                }
                cards.push(def.id);
            }
        }
    }
    DeckList {
        faction,
        leader,
        cards,
    }
}

// ---------------------------------------------------------------------------
// ③ 185-Card Collection Binder
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OwnershipFilter {
    #[default]
    All,
    Owned,
    Missing,
}

impl OwnershipFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Owned,
            Self::Owned => Self::Missing,
            Self::Missing => Self::All,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::All => pick4(locale, "全部", "全部", "All", "すべて"),
            Self::Owned => pick4(locale, "已收集", "已收集", "Owned", "所持済"),
            Self::Missing => pick4(locale, "未集齐", "未集齊", "Missing", "未所持"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectionEvent {
    ToggleFreeMode,
    Back,
}

#[derive(Debug, Default, Clone)]
pub struct CollectionHits {
    pub mode_pill: Option<HitRect>,
    pub faction_tabs: Vec<(HitRect, usize)>,
    pub list_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

#[derive(Debug, Default)]
pub struct CollectionState {
    /// 0 = All, 1..=6 = Faction::ALL[idx-1]
    pub faction_filter: usize,
    /// 0 = All, 1 = Leader, 2 = Unit, 3 = Special/Weather, 4 = Token
    pub kind_filter: usize,
    pub ownership: OwnershipFilter,
    pub cursor: usize,
    pub scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_tab: Option<usize>,
    pub hovered_mode_pill: bool,
    pub hits: CollectionHits,
}

impl CollectionState {
    fn filtered_cards(&self, career: &CareerState, data: &Data) -> Vec<CardDefId> {
        data.catalog
            .cards()
            .iter()
            .filter(|def| {
                if self.faction_filter > 0 {
                    let target = Faction::ALL[(self.faction_filter - 1) % Faction::ALL.len()];
                    if def.faction != target {
                        return false;
                    }
                }
                match self.kind_filter {
                    1 if def.kind != CardKind::Leader => return false,
                    2 if def.kind != CardKind::Unit => return false,
                    3 if !def.is_special_or_weather() => return false,
                    4 if def.kind != CardKind::Token => return false,
                    _ => {}
                }
                let owned = career.inventory.count(def.id);
                match self.ownership {
                    OwnershipFilter::All => true,
                    OwnershipFilter::Owned => owned > 0,
                    OwnershipFilter::Missing => def.max_copies > 0 && owned < def.max_copies,
                }
            })
            .map(|c| c.id)
            .collect()
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        career: &CareerState,
        data: &Data,
    ) -> Option<CollectionEvent> {
        let cards = self.filtered_cards(career, data);
        let len = cards.len();
        match action {
            InputAction::PrevTab => {
                self.faction_filter = (self.faction_filter + 6) % 7;
                self.cursor = 0;
                self.scroll = 0;
            }
            InputAction::NextTab | InputAction::Inspect => {
                self.faction_filter = (self.faction_filter + 1) % 7;
                self.cursor = 0;
                self.scroll = 0;
            }
            InputAction::UseLeader => {
                self.ownership = self.ownership.next();
                self.cursor = 0;
                self.scroll = 0;
            }
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if len > 0 {
                    self.cursor = (self.cursor + len - 1) % len;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if len > 0 && self.cursor + 1 < len {
                        self.cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::PagePrev => self.cursor = self.cursor.saturating_sub(10),
            InputAction::PageNext => {
                if len > 0 {
                    self.cursor = (self.cursor + 10).min(len - 1);
                }
            }
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 2) % 3;
                } else {
                    self.kind_filter = (self.kind_filter + 4) % 5;
                    self.cursor = 0;
                    self.scroll = 0;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 3;
                } else {
                    self.kind_filter = (self.kind_filter + 1) % 5;
                    self.cursor = 0;
                    self.scroll = 0;
                }
            }
            InputAction::Confirm if self.focus_buttons => match self.button_cursor {
                0 => {
                    self.kind_filter = (self.kind_filter + 1) % 5;
                    self.cursor = 0;
                    self.scroll = 0;
                }
                1 => {
                    self.ownership = self.ownership.next();
                    self.cursor = 0;
                    self.scroll = 0;
                }
                _ => return Some(CollectionEvent::Back),
            },
            InputAction::Cancel | InputAction::Quit => return Some(CollectionEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        self.hovered_tab = None;
        self.hovered_mode_pill = self.hits.mode_pill.is_some_and(|r| r.contains(pos));
        if self.hovered_mode_pill {
            return;
        }
        for &(r, idx) in &self.hits.faction_tabs {
            if r.contains(pos) {
                self.hovered_tab = Some(idx);
                return;
            }
        }
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                self.cursor = idx;
                self.focus_buttons = false;
                return;
            }
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
        }
    }

    pub fn handle_click(&mut self, pos: Position) -> Option<CollectionEvent> {
        if self.hits.mode_pill.is_some_and(|r| r.contains(pos)) {
            return Some(CollectionEvent::ToggleFreeMode);
        }
        for &(r, idx) in &self.hits.faction_tabs {
            if r.contains(pos) {
                self.faction_filter = idx;
                self.cursor = 0;
                self.scroll = 0;
                return None;
            }
        }
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                self.cursor = idx;
                self.focus_buttons = false;
                return None;
            }
        }
        for (i, r) in self.hits.button_rects.iter().enumerate() {
            if r.contains(pos) {
                self.button_cursor = i;
                self.focus_buttons = true;
                match i {
                    0 => {
                        self.kind_filter = (self.kind_filter + 1) % 5;
                        self.cursor = 0;
                        self.scroll = 0;
                    }
                    1 => {
                        self.ownership = self.ownership.next();
                        self.cursor = 0;
                        self.scroll = 0;
                    }
                    _ => return Some(CollectionEvent::Back),
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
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
        glyphs: &PromptGlyphs,
    ) {
        self.hits = CollectionHits::default();
        fill_rect(
            frame.buffer_mut(),
            area,
            Style::default().fg(theme.text).bg(theme.bg),
        );

        let cards = self.filtered_cards(career, data);
        if cards.is_empty() {
            self.cursor = 0;
            self.scroll = 0;
        } else if self.cursor >= cards.len() {
            self.cursor = cards.len() - 1;
        }

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(12),
                Constraint::Length(3),
            ])
            .split(area);

        let kind_lbl = match self.kind_filter {
            1 => pick4(locale, "领袖", "領袖", "Leaders", "リーダー"),
            2 => pick4(locale, "单位", "單位", "Units", "ユニット"),
            3 => pick4(
                locale,
                "特殊/天气",
                "特殊/天氣",
                "Special/Weather",
                "特殊/天候",
            ),
            4 => pick4(locale, "衍生物", "衍生物", "Tokens", "トークン"),
            _ => pick4(locale, "全类别", "全類別", "All Kinds", "全種"),
        };
        let top_title = format!(
            "{} | {kind_lbl} | {} | {}/{}",
            pick4(
                locale,
                "185 卡收藏图鉴",
                "185 卡收藏圖鑑",
                "185-Card Binder",
                "185枚カード図鑑"
            ),
            self.ownership.label(locale),
            cards.len(),
            data.catalog.len()
        );
        let (top_inner, mode_pill) = render_panel_with_mode_pill(
            frame.buffer_mut(),
            outer[0],
            Some(&top_title),
            free_mode,
            self.hovered_mode_pill,
            locale,
            theme,
        );
        self.hits.mode_pill = mode_pill;
        let tab_labels = ["ALL", "NR", "NG", "ST", "MO", "SK", "NE"];
        if top_inner.height > 0 && top_inner.width > 0 {
            let tw = (top_inner.width / 7).max(5);
            let buf = frame.buffer_mut();
            for (i, lbl) in tab_labels.iter().enumerate() {
                let x = top_inner.x + (i as u16) * tw;
                if x >= top_inner.x + top_inner.width {
                    break;
                }
                let w = tw.min((top_inner.x + top_inner.width).saturating_sub(x));
                let r = Rect::new(x, top_inner.y, w, 1);
                let active = i == self.faction_filter;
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
                fill_rect(buf, r, st);
                let label = if hovered && !active {
                    format!("▸ {lbl}")
                } else {
                    (*lbl).to_string()
                };
                draw_centered_text(buf, r, r.y, &label, st);
                self.hits.faction_tabs.push((r, i));
            }
        }

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
            .split(outer[1]);

        let list_inner = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(&format!("Cards ({})", cards.len())),
            !self.focus_buttons,
            theme,
        );
        let vis = list_inner.height as usize;
        if vis > 0 {
            if self.cursor < self.scroll {
                self.scroll = self.cursor;
            } else if self.cursor >= self.scroll + vis {
                self.scroll = self.cursor + 1 - vis;
            }
            let buf = frame.buffer_mut();
            for row in 0..vis {
                let idx = self.scroll + row;
                let Some(&cid) = cards.get(idx) else {
                    break;
                };
                let Some(def) = data.catalog.get(cid) else {
                    continue;
                };
                let y = list_inner.y + row as u16;
                let r = Rect::new(list_inner.x, y, list_inner.width, 1);
                let sel = !self.focus_buttons && idx == self.cursor;
                let owned = career.inventory.count(cid);
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else if !free_mode && owned == 0 && def.max_copies > 0 {
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let prefix = if sel { "▸ " } else { "  " };
                let badge = if free_mode {
                    format!(
                        "[{}] {} {owned}/{}",
                        def.faction.code(),
                        pick4(locale, "自由·生涯", "自由·生涯", "Free·Car", "自由·進行"),
                        def.max_copies
                    )
                } else {
                    format!("[{}] {owned}/{}", def.faction.code(), def.max_copies)
                };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{}", data.card_name(locale, def)),
                    st,
                    &badge,
                    Style::default()
                        .fg(
                            if free_mode || (def.max_copies > 0 && owned >= def.max_copies) {
                                theme.buff_green
                            } else if owned > 0 {
                                theme.hero_gold
                            } else {
                                theme.text_dim
                            },
                        )
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.list_rows.push((r, idx));
            }
        }

        // Right: 32x40 original portrait + full card dossier + acquisition source
        let detail_inner = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "卡牌档案 (32x40)",
                "卡牌檔案 (32x40)",
                "Card Dossier (32x40)",
                "カード詳細 (32x40)",
            )),
            false,
            theme,
        );
        if let Some(&cid) = cards.get(self.cursor)
            && let Some(def) = data.catalog.get(cid)
        {
            let parts = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(10), Constraint::Length(8)])
                .split(detail_inner);
            let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
            render_portrait_box(
                frame.buffer_mut(),
                parts[0],
                sp,
                def.faction,
                &data.card_name(locale, def),
                if def.is_hero {
                    Some("HERO")
                } else {
                    Some(def.faction.code())
                },
                graphics_mode,
                theme,
            );
            let info = parts[1];
            let buf = frame.buffer_mut();
            let owned = career.inventory.count(cid);
            let mut y = info.y;
            let max_y = info.y + info.height;
            let meta = if free_mode {
                format!(
                    "{} | STR {} | {} {owned}/{} | {:?}",
                    data.faction_name(locale, def.faction),
                    def.base_strength,
                    pick4(
                        locale,
                        "自由可用 · 生涯",
                        "自由可用 · 生涯",
                        "Free Open · Career",
                        "フリー開放 · 進行"
                    ),
                    def.max_copies,
                    def.expansion
                )
            } else {
                format!(
                    "{} | STR {} | Own {owned}/{} | {:?}",
                    data.faction_name(locale, def.faction),
                    def.base_strength,
                    def.max_copies,
                    def.expansion
                )
            };
            if y < max_y {
                draw_text_clipped(
                    buf,
                    info,
                    info.x,
                    y,
                    &meta,
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
            }
            if y < max_y {
                let src = data.card_source_hint(cid, locale);
                draw_text_clipped(
                    buf,
                    info,
                    info.x,
                    y,
                    &truncate_ellipsis(&src, info.width as usize),
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
                y += 1;
            }
            let desc = data.card_ability_desc(locale, def);
            for line in wrap_text_width(&desc, info.width as usize) {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    info,
                    info.x,
                    y,
                    &line,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
                y += 1;
            }
        }

        let b0 = format!("[←/→] {kind_lbl}");
        let b1 = format!("[X] {}", self.ownership.label(locale));
        let b2 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(&b0, theme.accent),
            ButtonSpec::new(&b1, theme.hero_gold),
            ButtonSpec::new(b2, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            self.focus_buttons,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }
}
