// SPDX-License-Identifier: GPL-3.0-only
//! Standalone `.px v3` Pixel Gallery (`gwt --preview` and menu entry) with
//! category filtering, faction backdrop cycling, and full `ButtonBar` + `UiHitMap` support.

use crate::data::{Data, Locale, pick4};
use crate::input::{InputAction, PromptGlyphs};
use crate::renderer::halfblock::{GraphicsMode, SpriteBackdrop, render_sprite_halfblock};
use crate::renderer::sprite_loader::Sprites;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{draw_centered_text, draw_text_clipped, render_panel, truncate_ellipsis};
use gwt_core::Faction;
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GalleryCategory {
    All,
    Leaders,
    Cards,
    Factions,
    Ui,
}

impl GalleryCategory {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Leaders,
        Self::Cards,
        Self::Factions,
        Self::Ui,
    ];

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::All => pick4(locale, "全部", "全部", "All", "すべて"),
            Self::Leaders => pick4(locale, "领袖", "領袖", "Leaders", "リーダー"),
            Self::Cards => pick4(locale, "卡牌", "卡牌", "Cards", "カード"),
            Self::Factions => pick4(locale, "阵营", "陣營", "Factions", "勢力"),
            Self::Ui => pick4(locale, "界面", "介面", "UI", "UI"),
        }
    }

    pub fn matches(self, key: &str) -> bool {
        match self {
            Self::All => true,
            Self::Leaders => key.starts_with("leaders/"),
            Self::Cards => key.starts_with("cards/"),
            Self::Factions => key.starts_with("factions/"),
            Self::Ui => key.starts_with("ui/") || key.starts_with("maps/"),
        }
    }
}

#[derive(Debug, Default)]
pub struct PreviewHitMap {
    pub tab_rects: Vec<HitRect>,
    pub list_rects: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

pub struct PreviewStage {
    pub category_idx: usize,
    pub selected: usize,
    pub scroll: usize,
    pub backdrop_faction_idx: usize,
    pub button_cursor: usize,
    pub focus_buttons: bool,
    pub hovered_tab: Option<usize>,
    pub hit_map: PreviewHitMap,
}

impl Default for PreviewStage {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewStage {
    pub fn new() -> Self {
        Self {
            category_idx: 0,
            selected: 0,
            scroll: 0,
            backdrop_faction_idx: 0,
            button_cursor: 0,
            focus_buttons: false,
            hovered_tab: None,
            hit_map: PreviewHitMap::default(),
        }
    }

    pub fn category(&self) -> GalleryCategory {
        GalleryCategory::ALL[self.category_idx % GalleryCategory::ALL.len()]
    }

    pub fn backdrop_faction(&self) -> Faction {
        Faction::ALL[self.backdrop_faction_idx % Faction::ALL.len()]
    }

    pub fn filtered_keys(&self, sprites: &Sprites) -> Vec<String> {
        let cat = self.category();
        sprites
            .keys()
            .into_iter()
            .filter(|k| cat.matches(k))
            .collect()
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        sprites: &Sprites,
    ) -> Option<PreviewEvent> {
        let keys = self.filtered_keys(sprites);
        let len = keys.len();
        if len > 0 && self.selected >= len {
            self.selected = len - 1;
        }

        match action {
            InputAction::PrevTab => {
                self.category_idx = (self.category_idx + GalleryCategory::ALL.len() - 1)
                    % GalleryCategory::ALL.len();
                self.selected = 0;
                self.scroll = 0;
            }
            InputAction::NextTab | InputAction::Inspect => {
                self.category_idx = (self.category_idx + 1) % GalleryCategory::ALL.len();
                self.selected = 0;
                self.scroll = 0;
            }
            InputAction::ToggleFilter => {
                self.backdrop_faction_idx = (self.backdrop_faction_idx + 1) % Faction::ALL.len();
            }
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if len > 0 {
                    self.selected = (self.selected + len - 1) % len;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if len > 0 && self.selected + 1 < len {
                        self.selected += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::PagePrev => {
                self.selected = self.selected.saturating_sub(8);
            }
            InputAction::PageNext => {
                if len > 0 {
                    self.selected = (self.selected + 8).min(len - 1);
                }
            }
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 2) % 3;
                } else {
                    self.category_idx = (self.category_idx + GalleryCategory::ALL.len() - 1)
                        % GalleryCategory::ALL.len();
                    self.selected = 0;
                    self.scroll = 0;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 3;
                } else {
                    self.category_idx = (self.category_idx + 1) % GalleryCategory::ALL.len();
                    self.selected = 0;
                    self.scroll = 0;
                }
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    return self.trigger_button(self.button_cursor);
                }
                self.backdrop_faction_idx = (self.backdrop_faction_idx + 1) % Faction::ALL.len();
            }
            InputAction::Cancel | InputAction::Quit => return Some(PreviewEvent::Close),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        self.hovered_tab = None;
        if let Some(i) = hover_index(&self.hit_map.tab_rects, pos) {
            self.hovered_tab = Some(i);
            return;
        }
        for &(r, idx) in &self.hit_map.list_rects {
            if r.contains(pos) {
                self.selected = idx;
                self.focus_buttons = false;
                return;
            }
        }
        if let Some(i) = hover_index(&self.hit_map.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
        }
    }

    pub fn handle_click(&mut self, pos: Position) -> Option<PreviewEvent> {
        if let Some(i) = hover_index(&self.hit_map.tab_rects, pos) {
            self.category_idx = i;
            self.selected = 0;
            self.scroll = 0;
            self.focus_buttons = false;
            return None;
        }
        for &(r, idx) in &self.hit_map.list_rects {
            if r.contains(pos) {
                self.selected = idx;
                self.focus_buttons = false;
                return None;
            }
        }
        if let Some(i) = hover_index(&self.hit_map.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            return self.trigger_button(i);
        }
        None
    }

    fn trigger_button(&mut self, idx: usize) -> Option<PreviewEvent> {
        match idx {
            0 => {
                self.backdrop_faction_idx = (self.backdrop_faction_idx + 1) % Faction::ALL.len();
                None
            }
            1 => Some(PreviewEvent::ReloadSprites),
            _ => Some(PreviewEvent::Close),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        sprites: &Sprites,
        data: &Data,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hit_map = PreviewHitMap::default();
        let keys = self.filtered_keys(sprites);
        if !keys.is_empty() && self.selected >= keys.len() {
            self.selected = keys.len() - 1;
        }

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(10),
                Constraint::Length(3),
            ])
            .split(area);

        // Category tab bar
        let tab_inner = render_panel(
            frame.buffer_mut(),
            chunks[0],
            Some(&format!(
                "{} ({} .px v3)",
                pick4(
                    locale,
                    "像素画廊 .px v3",
                    "像素畫廊 .px v3",
                    "Pixel Gallery .px v3",
                    "ピクセルギャラリー .px v3"
                ),
                sprites.len()
            )),
            false,
            theme,
        );
        if tab_inner.width > 0 && tab_inner.height > 0 {
            let tab_w = (tab_inner.width / GalleryCategory::ALL.len() as u16).max(6);
            for (i, cat) in GalleryCategory::ALL.iter().enumerate() {
                let x = tab_inner.x + (i as u16) * tab_w;
                if x >= tab_inner.x + tab_inner.width {
                    break;
                }
                let w = tab_w.min((tab_inner.x + tab_inner.width).saturating_sub(x));
                let r = Rect::new(x, tab_inner.y, w, 1);
                let active = i == self.category_idx;
                let hovered = self.hovered_tab == Some(i);
                let style = if active {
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
                for cx in r.x..(r.x + r.width) {
                    frame.buffer_mut()[(cx, r.y)]
                        .set_symbol(" ")
                        .set_style(style);
                }
                let label = if hovered && !active {
                    format!("▸ {}", cat.label(locale))
                } else {
                    cat.label(locale).to_string()
                };
                draw_centered_text(frame.buffer_mut(), r, r.y, &label, style);
                self.hit_map.tab_rects.push(r);
            }
        }

        // Body: left sprite list + right portrait canvas & metadata
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
            .split(chunks[1]);

        let list_inner = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(&format!(
                "{} ({})",
                self.category().label(locale),
                keys.len()
            )),
            !self.focus_buttons,
            theme,
        );
        let visible_rows = list_inner.height as usize;
        if visible_rows > 0 {
            if self.selected < self.scroll {
                self.scroll = self.selected;
            } else if self.selected >= self.scroll + visible_rows {
                self.scroll = self.selected + 1 - visible_rows;
            }
            for row in 0..visible_rows {
                let idx = self.scroll + row;
                let Some(key) = keys.get(idx) else {
                    break;
                };
                let y = list_inner.y + row as u16;
                let r = Rect::new(list_inner.x, y, list_inner.width, 1);
                let sel = idx == self.selected;
                let style = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                for x in r.x..(r.x + r.width) {
                    frame.buffer_mut()[(x, y)].set_symbol(" ").set_style(style);
                }
                let prefix = if sel { "▸ " } else { "  " };
                draw_text_clipped(
                    frame.buffer_mut(),
                    r,
                    r.x,
                    y,
                    &format!("{prefix}{key}"),
                    style,
                );
                self.hit_map.list_rects.push((r, idx));
            }
        }

        let preview_inner = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "精灵预览 (32x40 / 16x20)",
                "精靈預覽 (32x40 / 16x20)",
                "Sprite Preview (32x40 / 16x20)",
                "スプライトプレビュー",
            )),
            false,
            theme,
        );

        let faction = self.backdrop_faction();
        if let Some(key) = keys.get(self.selected)
            && let Some(sp) = sprites.get(key)
        {
            let right_split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(8), Constraint::Length(5)])
                .split(preview_inner);

            if graphics_mode == GraphicsMode::Halfblock {
                let is_map = key.starts_with("maps/");
                let (canvas_rect, backdrop) = if is_map {
                    (right_split[0], SpriteBackdrop::EdgeClamp(theme.board_mat))
                } else {
                    let canvas_w = right_split[0].width.min(36);
                    let canvas_h = right_split[0].height.min(20);
                    let cx = right_split[0].x + right_split[0].width.saturating_sub(canvas_w) / 2;
                    let cy = right_split[0].y + right_split[0].height.saturating_sub(canvas_h) / 2;
                    (
                        Rect::new(cx, cy, canvas_w, canvas_h),
                        SpriteBackdrop::Faction(faction),
                    )
                };
                render_sprite_halfblock(
                    frame.buffer_mut(),
                    canvas_rect,
                    sp,
                    backdrop,
                    theme,
                    false,
                );
            } else {
                draw_centered_text(
                    frame.buffer_mut(),
                    right_split[0],
                    right_split[0].y + right_split[0].height / 2,
                    pick4(
                        locale,
                        "[纯字符模式 — 按 M 切换 Halfblock 像素预览]",
                        "[純字元模式 — 按 M 切換 Halfblock 像素預覽]",
                        "[TextOnly Mode — Press M for Halfblock preview]",
                        "[文字モード — MでHalfblock表示]",
                    ),
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
            }

            let info = right_split[1];
            let dims = sp
                .grid_dims()
                .into_iter()
                .map(|(w, h)| format!("{w}x{h}"))
                .collect::<Vec<_>>()
                .join(", ");
            let lines = [
                format!("Key: {key}"),
                format!("Source: {} | Grids: {dims}", sp.source),
                format!(
                    "Style: {}",
                    if sp.style.is_empty() { "-" } else { &sp.style }
                ),
                format!(
                    "{}: {}",
                    pick4(locale, "底色阵营", "底色陣營", "Backdrop", "背景勢力"),
                    data.faction_name(locale, faction)
                ),
            ];
            for (i, line) in lines.iter().enumerate() {
                if (i as u16) < info.height {
                    draw_text_clipped(
                        frame.buffer_mut(),
                        info,
                        info.x,
                        info.y + i as u16,
                        &truncate_ellipsis(line, info.width as usize),
                        Style::default().fg(theme.text).bg(theme.panel_bg),
                    );
                }
            }
        } else if preview_inner.height > 0 {
            draw_centered_text(
                frame.buffer_mut(),
                preview_inner,
                preview_inner.y + preview_inner.height / 2,
                pick4(
                    locale,
                    "当前分类暂无 .px v3 精灵",
                    "當前分類暫無 .px v3 精靈",
                    "No .px v3 sprites in this category",
                    "このカテゴリにスプライトがありません",
                ),
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
        }

        // Bottom ButtonBar
        let b0 = format!(
            "[F] {}: {}",
            pick4(locale, "切换底色", "切換底色", "Backdrop", "背景切替"),
            faction.code()
        );
        let b1 = format!(
            "[Ctrl+R] {}",
            pick4(locale, "热重载", "熱重載", "Hot Reload", "再読込")
        );
        let b2 = format!("[Esc] {}", pick4(locale, "返回", "返回", "Back", "戻る"));
        let specs = [
            ButtonSpec::new(&b0, theme.faction_color(faction)),
            ButtonSpec::new(&b1, theme.accent),
            ButtonSpec::new(&b2, theme.border),
        ];
        self.hit_map.button_rects = render_button_bar(
            frame,
            chunks[2],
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewEvent {
    ReloadSprites,
    Close,
}
