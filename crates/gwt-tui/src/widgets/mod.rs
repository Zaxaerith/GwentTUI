// SPDX-License-Identifier: GPL-3.0-only
//! Modular TUI widgets, CJK-safe (`unicode-width`) text helpers, medieval
//! beveled panels, progress bars, and Contract 4 banned-symbol guards.

pub mod battlefield;
pub mod button_bar;

use crate::data::{Locale, pick4};
use crate::theme::ThemePalette;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Characters banned by Contract 4 due to width drift in Windows Terminal.
pub const BANNED_SYMBOLS: [char; 6] = ['♦', '♠', '♥', '♣', '❖', '✦'];

pub fn is_safe_ui_char(ch: char) -> bool {
    !ch.is_control()
        && !BANNED_SYMBOLS.contains(&ch)
        && !matches!(ch,
            '\u{200d}' | '\u{20e3}' | '\u{fe0f}' | '\u{1f000}'..='\u{1faff}'
                | '⌚' | '⌛' | '⏩'..='⏬' | '⏰' | '⏳' | '◽' | '◾'
                | '☔' | '☕' | '♈'..='♓' | '♿' | '⚓' | '⚡' | '⚪' | '⚫' | '⚽' | '⚾'
                | '⛄' | '⛅' | '⛎' | '⛔' | '⛪' | '⛲' | '⛳' | '⛵' | '⛺' | '⛽'
                | '✅' | '✊' | '✋' | '❌' | '❎' | '❓'..='❕' | '❗' | '➕'..='➗'
                | '➰' | '➿' | '⬛' | '⬜' | '⭐' | '⭕' | '✨'
        )
}

pub fn truncate_width(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut width = 0;
    for ch in s.chars().filter(|&ch| is_safe_ui_char(ch)) {
        let cw = ch.width().unwrap_or(0);
        if width + cw > max_width {
            break;
        }
        out.push(ch);
        width += cw;
    }
    out
}

pub fn truncate_ellipsis(s: &str, max_width: usize) -> String {
    if !s.chars().all(is_safe_ui_char) {
        let filtered: String = s.chars().filter(|&ch| is_safe_ui_char(ch)).collect();
        return truncate_ellipsis(&filtered, max_width);
    }
    if s.width() <= max_width {
        return s.to_string();
    }
    if max_width <= 1 {
        return truncate_width(s, max_width);
    }
    let mut out = truncate_width(s, max_width - 1);
    out.push('…');
    out
}

pub fn wrap_text_width(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    for raw_line in text.lines() {
        if raw_line.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut cur_w = 0usize;
        for ch in raw_line.chars().filter(|&ch| is_safe_ui_char(ch)) {
            let cw = ch.width().unwrap_or(0);
            if cur_w + cw > max_width && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                cur_w = 0;
                if ch == ' ' {
                    continue;
                }
            }
            cur.push(ch);
            cur_w += cw;
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    lines
}

pub fn draw_centered_text(buf: &mut Buffer, area: Rect, y: u16, text: &str, style: Style) {
    if area.width == 0 || y < area.y || y >= area.y + area.height {
        return;
    }
    let clipped = truncate_width(text, area.width as usize);
    let text_w = clipped.width() as u16;
    let x = area.x + area.width.saturating_sub(text_w) / 2;
    buf.set_string(x, y, clipped, style);
}

pub fn draw_text_clipped(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) {
    if area.width == 0 || y < area.y || y >= area.y + area.height || x >= area.x + area.width {
        return;
    }
    let max_w = (area.x + area.width).saturating_sub(x) as usize;
    let clipped = truncate_ellipsis(text, max_w);
    buf.set_string(x, y, clipped, style);
}

#[allow(clippy::too_many_arguments)]
pub fn draw_row_with_right_badge(
    buf: &mut Buffer,
    row_rect: Rect,
    left_x: u16,
    left_text: &str,
    left_style: Style,
    badge: &str,
    badge_style: Style,
) {
    if row_rect.width == 0 || row_rect.height == 0 {
        return;
    }
    let badge = truncate_width(badge, row_rect.width as usize);
    let badge_w = badge.width() as u16;
    let right_margin = 1u16;
    let avail_total = (row_rect.x + row_rect.width).saturating_sub(left_x);
    if !badge.is_empty() && badge_w + right_margin + 3 < avail_total {
        let bx = (row_rect.x + row_rect.width).saturating_sub(badge_w + right_margin);
        let left_max = bx.saturating_sub(left_x + 1) as usize;
        buf.set_string(
            left_x,
            row_rect.y,
            truncate_ellipsis(left_text, left_max),
            left_style,
        );
        buf.set_string(bx, row_rect.y, badge, badge_style);
    } else {
        draw_text_clipped(buf, row_rect, left_x, row_rect.y, left_text, left_style);
    }
}

pub fn fill_rect(buf: &mut Buffer, area: Rect, style: Style) {
    for y in area.y..(area.y + area.height) {
        for x in area.x..(area.x + area.width) {
            buf[(x, y)].set_symbol(" ").set_style(style);
        }
    }
}

/// Draw a Witcher tavern oak/gilded panel directly into `buf` and return the inner `Rect`.
pub fn render_panel(
    buf: &mut Buffer,
    area: Rect,
    title: Option<&str>,
    focused: bool,
    theme: &ThemePalette,
) -> Rect {
    render_panel_styled(
        buf,
        area,
        title,
        theme.panel_bg,
        if focused {
            theme.border_focus
        } else {
            theme.border
        },
        focused,
        theme,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn render_panel_styled(
    buf: &mut Buffer,
    area: Rect,
    title: Option<&str>,
    bg_color: Color,
    border_color: Color,
    double_border: bool,
    theme: &ThemePalette,
) -> Rect {
    if area.width == 0 || area.height == 0 {
        return Rect::default();
    }
    fill_rect(buf, area, Style::default().fg(theme.text).bg(bg_color));
    if area.width < 2 || area.height < 2 {
        return area;
    }

    let x0 = area.x;
    let x1 = area.x + area.width - 1;
    let y0 = area.y;
    let y1 = area.y + area.height - 1;
    let b_style = Style::default().fg(border_color).bg(bg_color);

    let (tl, tr, bl, br, hz, vt) = if double_border {
        ("╔", "╗", "╚", "╝", "═", "║")
    } else {
        ("┌", "┐", "└", "┘", "─", "│")
    };

    buf[(x0, y0)].set_symbol(tl).set_style(b_style);
    buf[(x1, y0)].set_symbol(tr).set_style(b_style);
    buf[(x0, y1)].set_symbol(bl).set_style(b_style);
    buf[(x1, y1)].set_symbol(br).set_style(b_style);

    for x in (x0 + 1)..x1 {
        buf[(x, y0)].set_symbol(hz).set_style(b_style);
        buf[(x, y1)].set_symbol(hz).set_style(b_style);
    }
    for y in (y0 + 1)..y1 {
        buf[(x0, y)].set_symbol(vt).set_style(b_style);
        buf[(x1, y)].set_symbol(vt).set_style(b_style);
    }

    if let Some(title) = title
        && area.width > if double_border { 9 } else { 5 }
    {
        let title_width = usize::from(area.width - 3);
        let label = if double_border {
            format!(" ╡ {} ╞ ", truncate_ellipsis(title, title_width - 6))
        } else {
            format!(" {} ", truncate_ellipsis(title, title_width - 2))
        };
        buf.set_string(
            x0 + 2,
            y0,
            label,
            Style::default()
                .fg(if double_border {
                    theme.accent
                } else {
                    theme.text
                })
                .bg(bg_color)
                .add_modifier(Modifier::BOLD),
        );
    }

    Rect::new(
        x0 + 1,
        y0 + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(2),
    )
}

/// Localized label for the global Career / Free card pool pill.
pub const fn mode_pill_label(free_mode: bool, wide: bool, locale: Locale) -> &'static str {
    if free_mode {
        if wide {
            pick4(
                locale,
                "[F] 自由卡池(185全卡开放)",
                "[F] 自由卡池(185全卡開放)",
                "[F] FREE POOL(All 185 Open)",
                "[F] フリー(185全開放)",
            )
        } else {
            pick4(
                locale,
                "[F] 自由(185)",
                "[F] 自由(185)",
                "[F] FREE(185)",
                "[F] フリー(185)",
            )
        }
    } else if wide {
        pick4(
            locale,
            "[F] ★生涯卡池(收集锁)",
            "[F] ★生涯卡池(收集鎖)",
            "[F] ★CAREER POOL(Locked)",
            "[F] ★キャリア(収集制限)",
        )
    } else {
        pick4(
            locale,
            "[F] ★生涯(锁)",
            "[F] ★生涯(鎖)",
            "[F] ★CAREER",
            "[F] ★キャリア",
        )
    }
}

/// Renders a standard panel with a right-aligned clickable Career/Free mode pill
/// embedded cleanly into its top border (guaranteed zero CJK overlap with the left title).
#[allow(clippy::too_many_arguments)]
pub fn render_panel_with_mode_pill(
    buf: &mut Buffer,
    area: Rect,
    title: Option<&str>,
    free_mode: bool,
    pill_hovered: bool,
    locale: Locale,
    theme: &ThemePalette,
) -> (Rect, Option<Rect>) {
    let wide = area.width >= 104;
    let raw_pill = mode_pill_label(free_mode, wide, locale);
    let pill_text = format!(" {raw_pill} ");
    let pill_w = pill_text.width() as u16;
    let show_pill = area.width >= pill_w.saturating_add(12) && area.height >= 2;

    let left_title = if let Some(t) = title {
        if show_pill {
            let max_title_w = usize::from(area.width.saturating_sub(pill_w + 7));
            Some(truncate_ellipsis(t, max_title_w))
        } else {
            Some(t.to_string())
        }
    } else {
        None
    };

    let border_col = if free_mode {
        theme.buff_green
    } else {
        theme.border
    };
    let inner = render_panel_styled(
        buf,
        area,
        left_title.as_deref(),
        theme.panel_bg,
        border_col,
        false,
        theme,
    );

    if !show_pill {
        return (inner, None);
    }

    let px = area.x + area.width.saturating_sub(pill_w + 2);
    let py = area.y;
    let pill_style = if pill_hovered {
        Style::default()
            .fg(theme.bg)
            .bg(theme.hero_gold)
            .add_modifier(Modifier::BOLD)
    } else if free_mode {
        Style::default()
            .fg(theme.bg)
            .bg(theme.buff_green)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(theme.hero_gold)
            .bg(theme.select_bg)
            .add_modifier(Modifier::BOLD)
    };
    buf.set_string(px, py, pill_text, pill_style);
    (inner, Some(Rect::new(px, py, pill_w, 1)))
}

pub fn format_progress_bar(current: usize, total: usize, slots: usize) -> String {
    let slots = slots.max(1);
    let filled = (current.min(total) * slots + total / 2)
        .checked_div(total)
        .unwrap_or(0)
        .min(slots);
    format!(
        "[{}{}]",
        "█".repeat(filled),
        "░".repeat(slots.saturating_sub(filled))
    )
}

pub fn centered_rect(area: Rect, w: u16, h: u16) -> Rect {
    let cw = w.min(area.width);
    let ch = h.min(area.height);
    let x = area.x + area.width.saturating_sub(cw) / 2;
    let y = area.y + area.height.saturating_sub(ch) / 2;
    Rect::new(x, y, cw, ch)
}

/// Pure-Rust RFC 4648 Base64 encoder for OSC 52 terminal clipboard copy.
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        let n = (u32::from(b0) << 16) | (u32::from(b1) << 8) | u32::from(b2);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Format an ANSI OSC 52 clipboard write sequence (`\x1b]52;c;<base64>\x07`).
pub fn format_osc52_clipboard(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", encode_base64(text.as_bytes()))
}

/// Write `text` to the host terminal clipboard via OSC 52.
pub fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let seq = format_osc52_clipboard(text);
    let mut out = std::io::stdout();
    out.write_all(seq.as_bytes())?;
    out.flush()
}
