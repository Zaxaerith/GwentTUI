// SPDX-License-Identifier: GPL-3.0-only
//! Zero-white-bar 24-bit TrueColor Halfblock (`▀`) pixel renderer with faction
//! gradient compositing and crisp `TextOnly` degradation (`Contract 4`).
//!
//! ALL Halfblock drawing writes directly to `ratatui::buffer::Buffer`.
//! Never overlay `Paragraph` on top of Halfblock cells.

use crate::data::{Locale, pick4};
use crate::renderer::px3::{Grid, Sprite};
use crate::theme::{Rgb, ThemePalette};
use crate::widgets::{draw_centered_text, truncate_ellipsis};
use gwt_core::Faction;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsMode {
    #[default]
    Halfblock,
    TextOnly,
}

impl GraphicsMode {
    pub const fn toggle(self) -> Self {
        match self {
            Self::Halfblock => Self::TextOnly,
            Self::TextOnly => Self::Halfblock,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Halfblock => pick4(
                locale,
                "像素 Halfblock",
                "像素 Halfblock",
                "Pixel Halfblock",
                "ピクセル Halfblock",
            ),
            Self::TextOnly => pick4(
                locale,
                "纯字符 TextOnly",
                "純字元 TextOnly",
                "Text Only",
                "文字のみ TextOnly",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteBackdrop {
    Faction(Faction),
    /// Clamps out-of-bounds pixels to the nearest sprite border pixel, falling back
    /// to the provided color only when the border pixel itself is transparent.
    EdgeClamp(Color),
}

impl SpriteBackdrop {
    pub fn sample_color(self, py: usize, total_px_h: usize, theme: &ThemePalette) -> Color {
        match self {
            Self::Faction(f) => theme.faction_gradient(f).sample_color(py, total_px_h),
            Self::EdgeClamp(c) => c,
        }
    }

    pub const fn dark_backing(self, theme: &ThemePalette) -> Color {
        match self {
            Self::Faction(f) => theme.faction_dark(f),
            Self::EdgeClamp(c) => c,
        }
    }
}

/// Computes the exact terminal cell sub-rect occupied by the aspect-preserved sprite inside `area`.
pub fn compute_sprite_viewport(area: Rect, sprite: &Sprite, hd_trim: bool) -> Rect {
    if area.width == 0 || area.height == 0 {
        return area;
    }
    let grid = if hd_trim && area.height >= 8 {
        sprite.highest_grid()
    } else {
        sprite.grid(area.width, area.height)
    };
    let (_, _, crop_w, crop_h) = if hd_trim {
        trim_transparent_bounds(grid)
    } else {
        (0, 0, grid.width, grid.height)
    };
    if grid.width == 0 || grid.height == 0 || crop_w == 0 || crop_h == 0 {
        return area;
    }
    let area_px_w = usize::from(area.width);
    let area_px_h = usize::from(area.height) * 2;
    let (draw_px_w, draw_px_h) = if crop_w * area_px_h >= area_px_w * crop_h {
        let w = area_px_w;
        let h = (area_px_w * crop_h / crop_w).max(2);
        (w, h.min(area_px_h))
    } else {
        let h = area_px_h;
        let w = (area_px_h * crop_w / crop_h).max(1);
        (w.min(area_px_w), h)
    };
    let pad_x = (area_px_w - draw_px_w) / 2;
    let pad_y = (area_px_h - draw_px_h) / 2;
    Rect::new(
        area.x + pad_x as u16,
        area.y + (pad_y / 2) as u16,
        (draw_px_w as u16).max(1).min(area.width),
        draw_px_h.div_ceil(2).max(1).min(usize::from(area.height)) as u16,
    )
}

pub fn trim_transparent_bounds(grid: &Grid) -> (usize, usize, usize, usize) {
    if grid.width == 0 || grid.height == 0 {
        return (0, 0, 0, 0);
    }
    let mut min_x = grid.width;
    let mut min_y = grid.height;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut found = false;

    for y in 0..grid.height {
        let row_off = y * grid.width;
        for x in 0..grid.width {
            if grid.pixels[row_off + x].is_some() {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }

    if !found {
        return (0, 0, grid.width, grid.height);
    }

    let x0 = min_x.saturating_sub(1);
    let y0 = min_y.saturating_sub(1);
    let x1 = (max_x + 2).min(grid.width);
    let y1 = (max_y + 2).min(grid.height);
    (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

pub fn render_sprite_halfblock(
    buf: &mut Buffer,
    area: Rect,
    sprite: &Sprite,
    backdrop: SpriteBackdrop,
    theme: &ThemePalette,
    hd_trim: bool,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let grid = if hd_trim && area.height >= 8 {
        sprite.highest_grid()
    } else {
        sprite.grid(area.width, area.height)
    };
    let crop = if hd_trim {
        trim_transparent_bounds(grid)
    } else {
        (0, 0, grid.width, grid.height)
    };
    render_grid_halfblock_cropped(buf, area, grid, crop, backdrop, theme);
}

pub fn render_grid_halfblock_cropped(
    buf: &mut Buffer,
    area: Rect,
    grid: &Grid,
    crop: (usize, usize, usize, usize),
    backdrop: SpriteBackdrop,
    theme: &ThemePalette,
) {
    let (crop_x, crop_y, crop_w, crop_h) = crop;
    if area.width == 0
        || area.height == 0
        || grid.width == 0
        || grid.height == 0
        || crop_w == 0
        || crop_h == 0
    {
        return;
    }

    let area_px_w = usize::from(area.width);
    let area_px_h = usize::from(area.height) * 2;

    let (draw_px_w, draw_px_h) = if crop_w * area_px_h >= area_px_w * crop_h {
        let w = area_px_w;
        let h = (area_px_w * crop_h / crop_w).max(2);
        (w, h.min(area_px_h))
    } else {
        let h = area_px_h;
        let w = (area_px_h * crop_w / crop_h).max(1);
        (w.min(area_px_w), h)
    };

    let pad_x = (area_px_w - draw_px_w) / 2;
    let pad_y = (area_px_h - draw_px_h) / 2;

    let sample_px = |px: usize, py: usize| -> Color {
        let in_bounds =
            px >= pad_x && px < pad_x + draw_px_w && py >= pad_y && py < pad_y + draw_px_h;
        if !in_bounds {
            if let SpriteBackdrop::EdgeClamp(fallback) = backdrop {
                let cpx = px.clamp(pad_x, pad_x + draw_px_w - 1);
                let cpy = py.clamp(pad_y, pad_y + draw_px_h - 1);
                let sx = (crop_x + (cpx - pad_x) * crop_w / draw_px_w).min(grid.width - 1);
                let sy = (crop_y + (cpy - pad_y) * crop_h / draw_px_h).min(grid.height - 1);
                return match grid.pixels[sy * grid.width + sx] {
                    Some(Rgb(r, g, b)) => Color::Rgb(r, g, b),
                    None => fallback,
                };
            }
            return backdrop.sample_color(py, area_px_h, theme);
        }
        let sx = (crop_x + (px - pad_x) * crop_w / draw_px_w).min(grid.width - 1);
        let sy = (crop_y + (py - pad_y) * crop_h / draw_px_h).min(grid.height - 1);
        match grid.pixels[sy * grid.width + sx] {
            Some(Rgb(r, g, b)) => Color::Rgb(r, g, b),
            None => backdrop.sample_color(py, area_px_h, theme),
        }
    };

    for dy in 0..area.height {
        let py_top = usize::from(dy) * 2;
        let py_bot = py_top + 1;
        let y = area.y + dy;
        for dx in 0..area.width {
            let px = usize::from(dx);
            let top = sample_px(px, py_top);
            let bot = sample_px(px, py_bot);
            buf[(area.x + dx, y)]
                .set_symbol("▀")
                .set_style(Style::default().fg(top).bg(bot));
        }
    }
}

/// Render a framed portrait box directly into `buf`, cleanly degrading to an ASCII/Unicode
/// heraldic plate in `GraphicsMode::TextOnly` or when sprite is unavailable.
#[allow(clippy::too_many_arguments)]
pub fn render_portrait_box(
    buf: &mut Buffer,
    area: Rect,
    sprite: Option<&Sprite>,
    faction: Faction,
    caption: &str,
    badge: Option<&str>,
    graphics_mode: GraphicsMode,
    theme: &ThemePalette,
) {
    if area.width < 4 || area.height < 4 {
        return;
    }
    let backdrop = SpriteBackdrop::Faction(faction);
    let dark_bg = backdrop.dark_backing(theme);
    let border_fg = theme.faction_color(faction);
    let b_style = Style::default().fg(border_fg).bg(dark_bg);

    let x0 = area.x;
    let x1 = area.x + area.width - 1;
    let y0 = area.y;
    let y1 = area.y + area.height - 1;

    buf[(x0, y0)].set_symbol("╔").set_style(b_style);
    buf[(x1, y0)].set_symbol("╗").set_style(b_style);
    buf[(x0, y1)].set_symbol("╚").set_style(b_style);
    buf[(x1, y1)].set_symbol("╝").set_style(b_style);
    for x in (x0 + 1)..x1 {
        buf[(x, y0)].set_symbol("═").set_style(b_style);
        buf[(x, y1)].set_symbol("═").set_style(b_style);
    }
    for y in (y0 + 1)..y1 {
        buf[(x0, y)].set_symbol("║").set_style(b_style);
        buf[(x1, y)].set_symbol("║").set_style(b_style);
    }

    let inner = Rect::new(
        x0 + 1,
        y0 + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    if graphics_mode == GraphicsMode::Halfblock
        && let Some(sp) = sprite
    {
        render_sprite_halfblock(buf, inner, sp, backdrop, theme, true);
    } else {
        let total_px = usize::from(inner.height) * 2;
        for dy in 0..inner.height {
            let bg = backdrop.sample_color(usize::from(dy) * 2, total_px, theme);
            let fill = Style::default().fg(theme.text).bg(bg);
            for dx in 0..inner.width {
                buf[(inner.x + dx, inner.y + dy)]
                    .set_symbol(" ")
                    .set_style(fill);
            }
        }
        let mid_y = inner.y + inner.height / 2;
        let crest = format!("[ {} ]", faction.code());
        draw_centered_text(
            buf,
            inner,
            mid_y,
            &crest,
            Style::default()
                .fg(border_fg)
                .bg(dark_bg)
                .add_modifier(Modifier::BOLD),
        );
    }

    // Direct buffer footer plate (zero Paragraph over Halfblock!)
    if !caption.is_empty() && inner.height >= 2 {
        let fy = inner.y + inner.height - 1;
        let cap_style = Style::default()
            .fg(theme.text)
            .bg(dark_bg)
            .add_modifier(Modifier::BOLD);
        for x in inner.x..(inner.x + inner.width) {
            buf[(x, fy)].set_symbol(" ").set_style(cap_style);
        }
        let clipped = truncate_ellipsis(caption, inner.width as usize);
        draw_centered_text(buf, inner, fy, &clipped, cap_style);
    }

    if let Some(badge_str) = badge
        && inner.width >= 6
    {
        let badge_style = Style::default()
            .fg(theme.hero_gold)
            .bg(dark_bg)
            .add_modifier(Modifier::BOLD);
        let clipped = truncate_ellipsis(badge_str, inner.width as usize);
        buf.set_string(inner.x, inner.y, clipped, badge_style);
    }
}
