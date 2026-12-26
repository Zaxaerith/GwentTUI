// SPDX-License-Identifier: GPL-3.0-only
//! Responsive L0-L3 6-row Witcher 3 Gwent tactical battlefield renderer (`docs/06 §2`).
//!
//! - L3 (`W >= 152 && H >= 44`): 28-col HUD, 4-line rows, 38-col right inspector (`32x40` Halfblock), 8-line hand
//! - L2 (`W >= 116 && H >= 36`): 22-col HUD, 3-line rows, 32-col right inspector (`16x20` Halfblock), 7-line hand
//! - L1 (`W >= 96 && H >= 28`): 18-col HUD, 2-line rows, 24-col text inspector, 5-line hand
//! - L0 (`W >= 80 && H >= 24`): 14-col HUD, 2-line rows, auto TextOnly degradation, 3-line hand
//! - TooSmall (`W < 80 || H < 24`): centered safe resize prompt
//!
//! Strict Contract 4 compliance: direct Buffer rendering over Halfblock, zero banned
//! drifting suit/star symbols or Emoji, all truncation via `unicode-width`, full `BattlefieldHitMap`.

use crate::data::{Data, Locale, pick4};
use crate::input::{PassConfirmMode, PromptGlyphs};
use crate::presenter::{
    AnimCue, CardLanding, PASS_HOLD_TARGET_MS, PassHoldState, Presenter, slot_label,
};
use crate::renderer::halfblock::{
    GraphicsMode, SpriteBackdrop, render_portrait_box, render_sprite_halfblock,
};
use crate::renderer::sprite_loader::Sprites;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::HitRect;
use crate::widgets::{
    centered_rect, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, truncate_ellipsis, wrap_text_width,
};
use gwt_core::{
    BoardStrengthSummary, CardAbility, CardDef, CardDefId, CardInstance, CardStrengthBreakdown,
    CombatRow, MatchState, PendingEffect, RowSlot, RowSlotKind, Side, WeatherKind,
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutTier {
    TooSmall,
    L0,
    L1,
    L2,
    L3,
}

impl LayoutTier {
    pub const fn classify(width: u16, height: u16) -> Self {
        if width < 80 || height < 24 {
            Self::TooSmall
        } else if width >= 152 && height >= 44 {
            Self::L3
        } else if width >= 116 && height >= 36 {
            Self::L2
        } else if width >= 96 && height >= 28 {
            Self::L1
        } else {
            Self::L0
        }
    }

    pub const fn graphics_mode(self, preferred: GraphicsMode) -> GraphicsMode {
        match self {
            Self::L0 | Self::TooSmall => GraphicsMode::TextOnly,
            _ => preferred,
        }
    }

    pub const fn hud_width(self) -> u16 {
        match self {
            Self::L3 => 28,
            Self::L2 => 22,
            Self::L1 => 18,
            Self::L0 => 14,
            Self::TooSmall => 0,
        }
    }

    pub const fn inspector_width(self) -> u16 {
        match self {
            Self::L3 => 38,
            Self::L2 => 32,
            Self::L1 => 24,
            Self::L0 | Self::TooSmall => 0,
        }
    }

    pub const fn hand_height(self) -> u16 {
        match self {
            Self::L3 => 8,
            Self::L2 => 7,
            Self::L1 => 5,
            Self::L0 => 3,
            Self::TooSmall => 0,
        }
    }

    pub const fn weather_height(self) -> u16 {
        match self {
            Self::L3 => 3,
            Self::L2 | Self::L1 | Self::L0 => 2,
            Self::TooSmall => 0,
        }
    }
}

/// Hover target inside the left tactical HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudHoverTarget {
    Leader,
    OppLeader,
    Pass,
    MyGraveyard,
    OppGraveyard,
}

/// All interactive clickable regions on the 6-row battlefield.
#[derive(Debug, Default, Clone)]
pub struct BattlefieldHitMap {
    pub hand_slots: Vec<(HitRect, usize)>,
    pub hand_pages: Vec<(HitRect, usize)>,
    pub row_rects: Vec<(HitRect, Side, CombatRow)>,
    pub unit_rects: Vec<(HitRect, Side, CombatRow, usize)>,
    pub leader_btn: Option<HitRect>,
    pub opp_leader_btn: Option<HitRect>,
    pub pass_btn: Option<HitRect>,
    pub my_graveyard_btn: Option<HitRect>,
    pub opp_graveyard_btn: Option<HitRect>,
}

/// Currently inspected card target for the right-hand Card Inspector panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectedCard {
    HandIndex(usize),
    BoardUnit {
        side: Side,
        row: CombatRow,
        slot: usize,
    },
    Leader(Side),
    PlayedLeader(Side),
    Played {
        card: CardDefId,
        landing: Option<CardLanding>,
    },
}

/// Optional inline targeting highlight context during `ChooseAgileRow`, `ChooseRowSlot`, or `ChooseDecoyTarget`.
#[derive(Debug, Clone, Default)]
pub struct InlineTargeting {
    pub highlighted_rows: Vec<(CombatRow, i32)>,
    pub focused_row: Option<CombatRow>,
    pub decoy_targets: Vec<(CombatRow, usize)>,
    pub focused_decoy: Option<(CombatRow, usize)>,
}

/// Render parameters bundled for the battlefield widget.
pub struct BattlefieldRenderCtx<'a> {
    pub state: &'a MatchState,
    pub scores: &'a BoardStrengthSummary,
    pub viewer: Side,
    pub data: &'a Data,
    pub sprites: &'a Sprites,
    pub locale: Locale,
    pub graphics_mode: GraphicsMode,
    pub glyphs: &'a PromptGlyphs,
    pub theme: &'a ThemePalette,
    pub hand_cursor: usize,
    pub hand_scroll: usize,
    pub pass_mode: PassConfirmMode,
    pub inspected: Option<InspectedCard>,
    pub hud_hover: Option<HudHoverTarget>,
    pub targeting: &'a InlineTargeting,
    pub presenter: &'a Presenter,
    pub pass_hold: &'a PassHoldState,
    pub ai_thinking_ms: Option<u64>,
    pub ai_move_ready: bool,
    pub battle_log: &'a [String],
    pub status_hint: Option<&'a str>,
}

pub fn render_battlefield(
    frame: &mut Frame,
    area: Rect,
    tier: LayoutTier,
    ctx: &BattlefieldRenderCtx<'_>,
) -> BattlefieldHitMap {
    let mut hits = BattlefieldHitMap::default();
    let buf = frame.buffer_mut();
    fill_rect(
        buf,
        area,
        Style::default().fg(ctx.theme.text).bg(ctx.theme.bg),
    );

    // Vertical split: main tactical workspace + bottom hand strip
    let hand_h = tier.hand_height();

    let main_and_hand = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(hand_h)])
        .split(area);

    // Horizontal split of main workspace: Left HUD | Center 6 Rows | Right Inspector (L1-L3)
    let hud_w = tier.hud_width();
    let insp_w = tier.inspector_width();
    let cols = if insp_w > 0 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(hud_w),
                Constraint::Min(38),
                Constraint::Length(insp_w),
            ])
            .split(main_and_hand[0])
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Length(hud_w), Constraint::Min(38)])
            .split(main_and_hand[0])
    };

    render_left_hud(buf, cols[0], ctx, tier, &mut hits);
    render_six_rows(buf, cols[1], ctx, tier, &mut hits);
    if insp_w > 0 && cols.len() >= 3 {
        render_right_inspector(buf, cols[2], ctx, tier, ctx.graphics_mode);
    }
    render_hand_bar(buf, main_and_hand[1], ctx, tier, &mut hits);

    hits
}

pub fn render_too_small_notice(buf: &mut Buffer, area: Rect, locale: Locale, theme: &ThemePalette) {
    fill_rect(buf, area, Style::default().fg(theme.text).bg(theme.bg));
    let box_w = area.width.min(54);
    let box_h = area.height.min(7);
    let rect = Rect::new(
        area.x + area.width.saturating_sub(box_w) / 2,
        area.y + area.height.saturating_sub(box_h) / 2,
        box_w,
        box_h,
    );
    let inner = render_panel(
        buf,
        rect,
        Some(pick4(
            locale,
            "终端尺寸过小",
            "終端尺寸過小",
            "Terminal Too Small",
            "画面サイズ不足",
        )),
        true,
        theme,
    );
    if inner.height >= 2 {
        draw_centered_text(
            buf,
            inner,
            inner.y,
            &format!(
                "{}: {}x{} (< 80x24)",
                pick4(locale, "当前", "當前", "Current", "現在"),
                area.width,
                area.height
            ),
            Style::default()
                .fg(theme.debuff_red)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        draw_centered_text(
            buf,
            inner,
            inner.y + 1,
            pick4(
                locale,
                "请拉伸窗口至 >= 80x24 或按 Q/Esc 退出",
                "請拉伸視窗至 >= 80x24 或按 Q/Esc 退出",
                "Resize to >= 80x24 or press Q/Esc to quit",
                "80x24以上に拡大、またはQ/Escで終了",
            ),
            Style::default().fg(theme.text).bg(theme.panel_bg),
        );
    }
}

fn render_left_hud(
    buf: &mut Buffer,
    area: Rect,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    hits: &mut BattlefieldHitMap,
) {
    let opp = ctx.viewer.opponent();
    let me = ctx.viewer;

    let halves = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
        .split(area);

    render_side_hud_box(buf, halves[0], opp, false, ctx, tier, hits);
    render_side_hud_box(buf, halves[1], me, true, ctx, tier, hits);
}

fn render_side_hud_box(
    buf: &mut Buffer,
    area: Rect,
    side: Side,
    is_viewer: bool,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    hits: &mut BattlefieldHitMap,
) {
    let player = ctx.state.player(side);
    let total = ctx.scores.side_total(side);
    let is_active = ctx.state.current_actor() == side;
    let accent = ctx.theme.faction_color(player.faction);
    let side_color = match side {
        Side::P1 => ctx.theme.p1_accent,
        Side::P2 => ctx.theme.p2_accent,
    };

    let side_tag = if is_viewer {
        match side {
            Side::P1 => "P1 [YOU]",
            Side::P2 => "P2 [YOU]",
        }
    } else {
        match side {
            Side::P1 => "P1 [OPP]",
            Side::P2 => "P2 [OPP]",
        }
    };

    let inner = render_panel_styled(
        buf,
        area,
        Some(side_tag),
        ctx.theme.panel_bg,
        if is_active {
            ctx.theme.border_focus
        } else {
            side_color
        },
        is_active,
        ctx.theme,
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let mut y = inner.y;
    let max_y = inner.bottom();

    // Line 1: Faction + total score badge
    if y < max_y {
        let fac_label = if tier == LayoutTier::L0 {
            player.faction.code().to_string()
        } else {
            ctx.data.faction_name(ctx.locale, player.faction)
        };
        let score_badge = format!("[{total}]");
        draw_row_with_right_badge(
            buf,
            Rect::new(inner.x, y, inner.width, 1),
            inner.x,
            &fac_label,
            Style::default()
                .fg(accent)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
            &score_badge,
            Style::default()
                .fg(ctx.theme.hero_gold)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        y += 1;
    }

    // Line 2: Rubies (gems) + Passed / Turn indicator
    if y < max_y {
        let shatter = ctx
            .presenter
            .active
            .as_ref()
            .and_then(|anim| match &anim.cue {
                AnimCue::RoundBanner { gems, .. } => Some((*gems, anim.flash_on())),
                _ => None,
            });
        let gem_count = shatter.map_or(player.gems, |(gems, _)| gems.remaining[side.index()]);
        let mut x = inner.x;
        for g in 0..2u8 {
            let alive = g < gem_count;
            let cracking =
                g == gem_count && shatter.is_some_and(|(gems, flash)| flash && gems.lost(side));
            let glyph = if cracking {
                "×"
            } else if alive {
                "●"
            } else {
                "○"
            };
            let sym = if tier == LayoutTier::L3 {
                format!("[{glyph}] ")
            } else {
                format!("{glyph} ")
            };
            let col = if alive || cracking {
                ctx.theme.ruby_alive
            } else {
                ctx.theme.ruby_lost
            };
            buf.set_string(x, y, sym, Style::default().fg(col).bg(ctx.theme.panel_bg));
            x += if tier == LayoutTier::L3 { 4 } else { 2 };
        }
        let status = if player.passed {
            pick4(ctx.locale, "[已放弃]", "[已放棄]", "[PASSED]", "[パス済]")
        } else if is_active {
            if !is_viewer && (ctx.ai_thinking_ms.is_some() || ctx.ai_move_ready) {
                pick4(ctx.locale, "思考中…", "思考中…", "THINKING…", "思考中…")
            } else {
                pick4(ctx.locale, "行动中", "行動中", "ACTIVE", "行動中")
            }
        } else {
            ""
        };
        let status_style = if player.passed {
            Style::default()
                .fg(ctx.theme.text)
                .bg(ctx.theme.debuff_red)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(ctx.theme.buff_green)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD)
        };
        draw_text_clipped(buf, inner, x, y, status, status_style);
        y += 1;
    }

    // Line 3: Counts (Hand / Deck / Graveyard — Graveyard clickable!)
    if y < max_y {
        let gy_hovered = if is_viewer {
            ctx.hud_hover == Some(HudHoverTarget::MyGraveyard)
        } else {
            ctx.hud_hover == Some(HudHoverTarget::OppGraveyard)
        };
        let gy_rect = Rect::new(inner.x, y, inner.width, 1);
        let gy_style = if gy_hovered {
            Style::default()
                .fg(ctx.theme.select_fg)
                .bg(ctx.theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(ctx.theme.text).bg(ctx.theme.panel_bg)
        };
        if gy_hovered {
            fill_rect(buf, gy_rect, gy_style);
        }
        let counts = format!(
            "{}H:{} D:{} G:{}",
            if gy_hovered { "▸ " } else { "" },
            player.hand.len(),
            player.deck.len(),
            player.graveyard.len()
        );
        draw_text_clipped(buf, inner, inner.x, y, &counts, gy_style);
        if is_viewer {
            hits.my_graveyard_btn = Some(gy_rect);
        } else {
            hits.opp_graveyard_btn = Some(gy_rect);
        }
        y += 1;
    }

    // Line 4-5: Leader name + status / clickable [X] Leader button
    if y < max_y {
        let leader_name = ctx.data.card_name_by_id(ctx.locale, player.leader);
        let reason = ctx.state.leader_unavailable_reason(side, &ctx.data.catalog);
        let can_use = is_viewer && reason.is_none();
        let leader_hovered = if is_viewer {
            ctx.hud_hover == Some(HudHoverTarget::Leader)
        } else {
            ctx.hud_hover == Some(HudHoverTarget::OppLeader)
        };
        let leader_line = if is_viewer {
            format!(
                "{}{} {leader_name}",
                if leader_hovered { "▸ " } else { "" },
                ctx.glyphs.leader()
            )
        } else {
            format!("{}L: {leader_name}", if leader_hovered { "▸ " } else { "" })
        };
        let l_style = if leader_hovered {
            Style::default()
                .fg(ctx.theme.bg)
                .bg(ctx.theme.hero_gold)
                .add_modifier(Modifier::BOLD)
        } else if can_use {
            Style::default()
                .fg(ctx.theme.hero_gold)
                .bg(ctx.theme.select_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default()
                .fg(ctx.theme.text_dim)
                .bg(ctx.theme.panel_bg)
        };
        let show_sprite = tier == LayoutTier::L3
            && ctx.graphics_mode == GraphicsMode::Halfblock
            && inner.width >= 16
            && max_y - y >= 6;
        let leader_width = inner.width.saturating_sub(if show_sprite { 9 } else { 0 });
        let leader_text = Rect::new(inner.x, y, leader_width, max_y - y);
        if show_sprite && let Some(def) = ctx.data.catalog.get(player.leader) {
            let (sprite, _) = ctx.sprites.card_or_fallback(&def.sprite_key, def.faction);
            let portrait = render_panel_styled(
                buf,
                Rect::new(inner.right() - 8, y, 8, 5),
                None,
                ctx.theme.faction_dark(def.faction),
                ctx.theme.hero_gold,
                leader_hovered,
                ctx.theme,
            );
            if let Some(sprite) = sprite {
                render_sprite_halfblock(
                    buf,
                    portrait,
                    sprite,
                    SpriteBackdrop::Faction(def.faction),
                    ctx.theme,
                    true,
                );
            }
        }
        if can_use || leader_hovered {
            for cx in inner.x..leader_text.right() {
                buf[(cx, y)].set_symbol(" ").set_style(l_style);
            }
        }
        draw_text_clipped(buf, leader_text, inner.x, y, &leader_line, l_style);
        let l_rect = Rect::new(inner.x, y, inner.width, if show_sprite { 5 } else { 1 });
        if is_viewer {
            hits.leader_btn = Some(l_rect);
        } else {
            hits.opp_leader_btn = Some(l_rect);
        }
        y += 1;

        if y < max_y {
            let l_status = match reason {
                None => pick4(
                    ctx.locale,
                    "领袖可用",
                    "領袖可用",
                    "Leader Ready",
                    "使用可能",
                ),
                Some(r) => ctx.data.leader_unavailable_text(ctx.locale, r),
            };
            draw_text_clipped(
                buf,
                leader_text,
                inner.x,
                y,
                l_status,
                Style::default()
                    .fg(if reason.is_none() {
                        ctx.theme.buff_green
                    } else {
                        ctx.theme.text_dim
                    })
                    .bg(ctx.theme.panel_bg),
            );
            y += 1;
        }
    }

    // Opponent box: show legally observed enemy hand cards (Emhyr reveal / decoyed cards)
    let known_inner = if tier == LayoutTier::L3
        && ctx.graphics_mode == GraphicsMode::Halfblock
        && inner.width >= 16
    {
        Rect::new(
            inner.x,
            inner.y,
            inner.width.saturating_sub(9),
            inner.height,
        )
    } else {
        inner
    };
    if !is_viewer && y < max_y {
        let viewer_known = &ctx.state.player(ctx.viewer).known_opponent_hand;
        if !viewer_known.is_empty() {
            draw_text_clipped(
                buf,
                known_inner,
                inner.x,
                y,
                pick4(
                    ctx.locale,
                    "已观测敌牌:",
                    "已觀測敵牌:",
                    "Revealed Hand:",
                    "公開済手札:",
                ),
                Style::default()
                    .fg(ctx.theme.accent)
                    .bg(ctx.theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            y += 1;
            for inst in viewer_known.iter().take((max_y - y) as usize) {
                let name = ctx.data.card_name_by_id(ctx.locale, inst.def_id);
                draw_text_clipped(
                    buf,
                    known_inner,
                    inner.x,
                    y,
                    &format!(" - {name}"),
                    Style::default()
                        .fg(ctx.theme.hero_gold)
                        .bg(ctx.theme.panel_bg),
                );
                y += 1;
            }
        }
    }

    // Viewer box: Pass button & hold charge bar at bottom of HUD box
    if is_viewer && max_y > inner.y + 1 {
        let pass_y = max_y - 1;
        let can_pass = ctx.state.pending_stack.is_empty()
            && ctx.state.current_actor() == side
            && !player.passed;
        let pass_rect = Rect::new(inner.x, pass_y, inner.width, 1);
        if ctx.pass_hold.held_ms > 0 {
            let slots = inner.width.saturating_sub(8).max(4) as usize;
            let bar = format_progress_bar(
                ctx.pass_hold.held_ms as usize,
                PASS_HOLD_TARGET_MS as usize,
                slots,
            );
            draw_text_clipped(
                buf,
                inner,
                inner.x,
                pass_y,
                &format!("PASS {bar}"),
                Style::default()
                    .fg(ctx.theme.hero_gold)
                    .bg(ctx.theme.select_bg)
                    .add_modifier(Modifier::BOLD),
            );
        } else {
            let pass_hovered = ctx.hud_hover == Some(HudHoverTarget::Pass);
            let pass = pick4(ctx.locale, "放弃", "放棄", "Pass", "パス");
            let marker = if pass_hovered && can_pass { "▸ " } else { "" };
            let hold_hint = if ctx.glyphs.is_gamepad() || tier == LayoutTier::L0 {
                ""
            } else {
                " [Space]"
            };
            let label = format!("{marker}{} {pass}{hold_hint}", ctx.glyphs.pass());
            let p_style = if pass_hovered && can_pass {
                Style::default()
                    .fg(ctx.theme.bg)
                    .bg(ctx.theme.hero_gold)
                    .add_modifier(Modifier::BOLD)
            } else if can_pass {
                Style::default()
                    .fg(ctx.theme.select_fg)
                    .bg(ctx.theme.panel_bg_alt)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(ctx.theme.text_dim)
                    .bg(ctx.theme.panel_bg)
            };
            for cx in pass_rect.x..(pass_rect.x + pass_rect.width) {
                buf[(cx, pass_y)].set_symbol(" ").set_style(p_style);
            }
            draw_centered_text(buf, pass_rect, pass_y, &label, p_style);
        }
        hits.pass_btn = Some(pass_rect);
    }
}

fn render_six_rows(
    buf: &mut Buffer,
    area: Rect,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    hits: &mut BattlefieldHitMap,
) {
    let weather_h = tier.weather_height();
    let rows_avail = area.height.saturating_sub(weather_h);
    let row_h = |index| rows_avail / 6 + u16::from(index < rows_avail % 6);

    let splits = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(row_h(0)),
            Constraint::Length(row_h(1)),
            Constraint::Length(row_h(2)),
            Constraint::Length(weather_h),
            Constraint::Length(row_h(3)),
            Constraint::Length(row_h(4)),
            Constraint::Length(row_h(5)),
        ])
        .split(area);

    let opp = ctx.viewer.opponent();
    let me = ctx.viewer;

    // Top 3 rows: Opponent Siege -> Ranged -> Close
    render_combat_row(buf, splits[0], opp, CombatRow::Siege, ctx, tier, hits);
    render_combat_row(buf, splits[1], opp, CombatRow::Ranged, ctx, tier, hits);
    render_combat_row(buf, splits[2], opp, CombatRow::Close, ctx, tier, hits);

    // Center Weather Zone & Round / Score Diff strip
    render_weather_and_banner(buf, splits[3], ctx);

    // Bottom 3 rows: Viewer Close -> Ranged -> Siege
    render_combat_row(buf, splits[4], me, CombatRow::Close, ctx, tier, hits);
    render_combat_row(buf, splits[5], me, CombatRow::Ranged, ctx, tier, hits);
    render_combat_row(buf, splits[6], me, CombatRow::Siege, ctx, tier, hits);

    render_event_banner(buf, area, ctx);
}

fn render_weather_and_banner(buf: &mut Buffer, area: Rect, ctx: &BattlefieldRenderCtx<'_>) {
    let bg = ctx.theme.panel_bg_alt;
    fill_rect(buf, area, Style::default().fg(ctx.theme.text).bg(bg));
    if area.width < 10 || area.height == 0 {
        return;
    }

    let me_score = ctx.scores.side_total(ctx.viewer) as i64;
    let opp_score = ctx.scores.side_total(ctx.viewer.opponent()) as i64;
    let diff = me_score - opp_score;
    let diff_str = if diff > 0 {
        format!("+{diff}")
    } else {
        format!("{diff}")
    };
    let diff_col = if diff > 0 {
        ctx.theme.buff_green
    } else if diff < 0 {
        ctx.theme.debuff_red
    } else {
        ctx.theme.text_dim
    };

    // Row 0: Round + Active Weather badges + Score diff
    let mut weather_tags = Vec::new();
    for w in &ctx.state.board.weather {
        let tag = match w.kind {
            WeatherKind::Frost => "[FROST]",
            WeatherKind::Fog => "[FOG]",
            WeatherKind::Rain => "[RAIN]",
            WeatherKind::SkelligeStorm => "[STORM]",
            WeatherKind::Clear => "[CLEAR]",
        };
        if !weather_tags.contains(&tag) {
            weather_tags.push(tag);
        }
    }
    let weather_line = if weather_tags.is_empty() {
        pick4(
            ctx.locale,
            "天气: 晴朗",
            "天氣: 晴朗",
            "Weather: Clear",
            "天候: 晴天",
        )
        .to_string()
    } else {
        format!(
            "{}: {}",
            pick4(ctx.locale, "天气", "天氣", "Weather", "天候"),
            weather_tags.join(" ")
        )
    };
    let header_left = format!(" R{} | {weather_line}", ctx.state.round);
    let header_right = format!(
        "{}: {me_score} vs {opp_score} ({diff_str}) ",
        pick4(ctx.locale, "分差", "分差", "Score", "点差")
    );
    let has_storm = ctx
        .state
        .board
        .weather
        .iter()
        .any(|w| w.kind == WeatherKind::SkelligeStorm);
    let weather_col = if let Some(tinted) = ctx.presenter.weather_tint() {
        weather_tint_color(tinted, ctx.theme)
    } else if weather_tags.is_empty() {
        ctx.theme.text
    } else if has_storm {
        ctx.theme.weather_storm
    } else {
        ctx.theme.weather_frost
    };
    draw_row_with_right_badge(
        buf,
        Rect::new(area.x, area.y, area.width, 1),
        area.x,
        &header_left,
        Style::default()
            .fg(weather_col)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
        &header_right,
        Style::default()
            .fg(diff_col)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    );

    // Row 1+: Presenter animation banner OR contextual prompt/hint
    if area.height >= 2 {
        let msg = ctx
            .presenter
            .active
            .as_ref()
            .map(|anim| anim.text.clone())
            .or_else(|| ctx.status_hint.map(ToOwned::to_owned))
            .unwrap_or_else(|| {
                if ctx.ai_move_ready {
                    pick4(
                        ctx.locale,
                        "对手即将行动",
                        "對手即將行動",
                        "Opponent is about to act",
                        "相手がもうすぐ行動",
                    )
                    .to_owned()
                } else if let Some(ms) = ctx.ai_thinking_ms {
                    format!(
                        "{} ({ms}ms)",
                        pick4(
                            ctx.locale,
                            "对手正在思考策略…",
                            "對手正在思考策略…",
                            "Opponent thinking…",
                            "相手が思考中…"
                        )
                    )
                } else {
                    let [select, play, inspect, pause] = match ctx.locale {
                        Locale::ZhCn => ["选牌", "打出", "检视", "暂停"],
                        Locale::ZhTw => ["選牌", "打出", "檢視", "暫停"],
                        Locale::En => ["Card", "Play", "Info", "Menu"],
                        Locale::Ja => ["選択", "出す", "詳細", "メニュー"],
                    };
                    let mut help = format!(
                        "{} {select} {} {play} {} {inspect} {} {pause}",
                        ctx.glyphs.dir_lr(),
                        ctx.glyphs.confirm(),
                        ctx.glyphs.inspect(),
                        ctx.glyphs.cancel()
                    );
                    if !ctx.glyphs.is_gamepad() {
                        help.push_str(pick4(
                            ctx.locale,
                            " [G] 墓地",
                            " [G] 墓地",
                            " [G] Grave",
                            " [G] 墓地",
                        ));
                    }
                    help
                }
            });
        draw_centered_text(
            buf,
            area,
            area.y + 1,
            &msg,
            Style::default()
                .fg(ctx.theme.accent)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
    }
}

fn render_combat_row(
    buf: &mut Buffer,
    area: Rect,
    side: Side,
    row: CombatRow,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    hits: &mut BattlefieldHitMap,
) {
    if area.width < 12 || area.height < 2 {
        return;
    }
    hits.row_rects.push((area, side, row));

    let row_state = ctx.state.board.row(side, row);
    let row_sum = ctx.scores.row(side, row);

    let is_viewer = side == ctx.viewer;
    let target_delta = if is_viewer {
        ctx.targeting
            .highlighted_rows
            .iter()
            .find(|&&(r, _)| r == row)
            .map(|&(_, d)| d)
    } else {
        None
    };
    let is_focused_target = is_viewer && ctx.targeting.focused_row == Some(row);
    let scorching = ctx.presenter.is_row_scorching(side, row);
    let anim_hl = ctx.presenter.is_row_highlighted(side, row);
    let slot_sweep = ctx.presenter.row_slot_sweep(side, row, area.width);

    let mat_bg = if scorching {
        Color::Rgb(0x68, 0x1E, 0x14)
    } else if is_focused_target {
        ctx.theme.select_bg
    } else if row_sum.weathered {
        match row {
            CombatRow::Close => Color::Rgb(0x16, 0x26, 0x38),
            CombatRow::Ranged => Color::Rgb(0x22, 0x28, 0x30),
            CombatRow::Siege => Color::Rgb(0x18, 0x22, 0x34),
        }
    } else if is_viewer {
        ctx.theme.board_mat
    } else {
        ctx.theme.board_mat_alt
    };

    let border_col = if scorching {
        ctx.theme.debuff_red
    } else if let Some((_, kind)) = slot_sweep {
        match kind {
            RowSlotKind::Horn => ctx.theme.hero_gold,
            RowSlotKind::Mardroeme => ctx.theme.buff_green,
        }
    } else if is_focused_target {
        ctx.theme.hero_gold
    } else if target_delta.is_some() {
        ctx.theme.border_focus
    } else if anim_hl {
        ctx.theme.buff_green
    } else if row_sum.weathered {
        match row {
            CombatRow::Close => ctx.theme.weather_frost,
            CombatRow::Ranged => ctx.theme.weather_fog,
            CombatRow::Siege => ctx.theme.weather_rain,
        }
    } else {
        ctx.theme.border_subtle
    };

    let row_code = match row {
        CombatRow::Close => pick4(ctx.locale, "近战", "近戰", "CLOSE", "近接"),
        CombatRow::Ranged => pick4(ctx.locale, "远程", "遠程", "RANGED", "間接"),
        CombatRow::Siege => pick4(ctx.locale, "攻城", "攻城", "SIEGE", "攻城"),
    };
    let title = if let Some(delta) = target_delta {
        let sign = if delta >= 0 { "+" } else { "" };
        format!(" {row_code} ({}) >> {sign}{delta} pts ", row_sum.total)
    } else {
        format!(" {row_code} [{}] ", row_sum.total)
    };

    // Compact 1-row top header + side frame (no redundant bottom border between adjacent rows),
    // giving every combat row +1 vertical line so unit cards show crisp Halfblock portraits in L2/L3!
    let double_row =
        is_focused_target || target_delta.is_some() || scorching || slot_sweep.is_some();
    let (tl, tr, hz, vt) = if double_row {
        ("╔", "╗", "═", "║")
    } else {
        ("┌", "┐", "─", "│")
    };
    let b_style = Style::default().fg(border_col).bg(mat_bg);
    fill_rect(buf, area, Style::default().fg(ctx.theme.text).bg(mat_bg));
    buf[(area.x, area.y)].set_symbol(tl).set_style(b_style);
    buf[(area.right() - 1, area.y)]
        .set_symbol(tr)
        .set_style(b_style);
    for hx in (area.x + 1)..(area.right() - 1) {
        buf[(hx, area.y)].set_symbol(hz).set_style(b_style);
    }
    for vy in (area.y + 1)..area.bottom() {
        buf[(area.x, vy)].set_symbol(vt).set_style(b_style);
        buf[(area.right() - 1, vy)]
            .set_symbol(vt)
            .set_style(b_style);
    }
    // Sweeping gold/emerald light beam across row header when Horn / Mardroeme is placed!
    if let Some((sweep_col, kind)) = slot_sweep {
        let sweep_fg = match kind {
            RowSlotKind::Horn => ctx.theme.hero_gold,
            RowSlotKind::Mardroeme => ctx.theme.buff_green,
        };
        let sweep_style = Style::default()
            .fg(ctx.theme.bg)
            .bg(sweep_fg)
            .add_modifier(Modifier::BOLD);
        let sx0 = area.x + sweep_col.saturating_sub(2);
        let sx1 = (area.x + sweep_col + 3).min(area.right());
        for sx in sx0..sx1 {
            buf[(sx, area.y)].set_symbol("═").set_style(sweep_style);
        }
    }
    let title_w = area.width.saturating_sub(4) as usize;
    let clipped_title = truncate_ellipsis(&title, title_w);
    buf.set_string(
        area.x + 2,
        area.y,
        clipped_title,
        Style::default()
            .fg(if is_focused_target || target_delta.is_some() {
                ctx.theme.hero_gold
            } else if scorching {
                ctx.theme.debuff_red
            } else {
                ctx.theme.accent
            })
            .bg(mat_bg)
            .add_modifier(Modifier::BOLD),
    );

    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    // Left Tactical Row Slot (Commander's Horn / Leader Horn / Mardroeme / Empty)
    let active_slot = row_state.slot.is_some() || row_sum.has_mardroeme;
    let slot_txt = row_state.slot.map_or_else(
        || {
            if row_sum.has_mardroeme {
                pick4(ctx.locale, "致幻菌", "致幻菌", "Mard.", "マード")
            } else {
                pick4(ctx.locale, "空槽", "空槽", "Slot", "空枠")
            }
        },
        |slot| slot_label(slot.kind(), matches!(slot, RowSlot::LeaderHorn), ctx.locale),
    );
    let slot_col = if row_sum.has_row_horn {
        ctx.theme.hero_gold
    } else if row_sum.has_mardroeme {
        ctx.theme.buff_green
    } else {
        ctx.theme.text_dim
    };
    let slot_w = if matches!(tier, LayoutTier::L0 | LayoutTier::L1) {
        7
    } else {
        9
    }
    .min(inner.width);
    let slot_rect = Rect::new(inner.x, inner.y, slot_w, inner.height);
    let slot_bg = if active_slot {
        ctx.theme.panel_bg_alt
    } else {
        mat_bg
    };
    if slot_rect.height >= 3 && slot_rect.width >= 6 {
        let slot_border = if slot_sweep.is_some() {
            ctx.theme.hero_gold
        } else if active_slot {
            slot_col
        } else {
            ctx.theme.border_subtle
        };
        let slot_inner = render_panel_styled(
            buf,
            slot_rect,
            None,
            slot_bg,
            slot_border,
            active_slot || slot_sweep.is_some(),
            ctx.theme,
        );
        let mid_y = slot_inner.y + slot_inner.height / 2;
        draw_centered_text(
            buf,
            slot_inner,
            mid_y,
            slot_txt,
            Style::default()
                .fg(slot_col)
                .bg(slot_bg)
                .add_modifier(Modifier::BOLD),
        );
    } else {
        fill_rect(buf, slot_rect, Style::default().fg(slot_col).bg(slot_bg));
        draw_centered_text(
            buf,
            slot_rect,
            slot_rect.y,
            &format!("[{slot_txt}]"),
            Style::default()
                .fg(slot_col)
                .bg(slot_bg)
                .add_modifier(Modifier::BOLD),
        );
    }

    let units_x = slot_rect.right().saturating_add(1).min(inner.right());
    let units_w = inner.right().saturating_sub(units_x);
    if units_w == 0 || row_sum.cards.is_empty() {
        return;
    }

    let count = row_sum.cards.len();
    let max_card_w: u16 = match tier {
        LayoutTier::L3 => 20,
        LayoutTier::L2 => 18,
        LayoutTier::L1 => 15,
        _ => 13,
    };
    let gap: u16 = if count > 1 && units_w >= (count as u16) * 10 {
        1
    } else {
        0
    };
    let avail_w = units_w.saturating_sub(gap * count.saturating_sub(1) as u16);
    let card_w = (avail_w / count as u16).min(max_card_w);
    let active_landing = ctx.presenter.active_landing();
    let mut x = units_x;
    for (slot_idx, brk) in row_sum.cards.iter().enumerate() {
        let remaining = inner.right().saturating_sub(x);
        if remaining < 5 {
            break;
        }
        let w = if card_w < 5 {
            remaining.min(5)
        } else {
            card_w.min(remaining)
        };
        let card_rect = Rect::new(x, inner.y, w, inner.height);
        hits.unit_rects.push((card_rect, side, row, slot_idx));
        let is_inspected = matches!(
            ctx.inspected,
            Some(InspectedCard::BoardUnit { side: s, row: r, slot })
                if s == side && r == row && slot == slot_idx
        );
        let is_decoy_cand = is_viewer && ctx.targeting.decoy_targets.contains(&(row, slot_idx));
        let is_decoy_focus = is_viewer && ctx.targeting.focused_decoy == Some((row, slot_idx));
        let landing_info = active_landing
            .filter(|(l, _)| l.id == brk.instance_id && l.side == side && l.row == row);
        let is_landing = landing_info.is_some();
        let landing_flash = landing_info.is_some_and(|(_, flash)| flash);
        let border = if landing_flash || brk.is_hero {
            ctx.theme.hero_gold
        } else if scorching {
            ctx.theme.debuff_red
        } else if is_decoy_cand || is_decoy_focus {
            ctx.theme.hero_gold
        } else if is_inspected {
            ctx.theme.border_focus
        } else if row_sum.weathered {
            ctx.theme.weather_frost
        } else if brk.final_strength > brk.base {
            ctx.theme.buff_green
        } else {
            ctx.theme.faction_color(ctx.state.player(side).faction)
        };
        let bg = if is_decoy_focus || is_inspected {
            ctx.theme.select_bg
        } else {
            ctx.theme.faction_dark(ctx.state.player(side).faction)
        };
        let double_card = is_landing || brk.is_hero || is_inspected || is_decoy_focus || scorching;
        render_unit_card(
            buf,
            card_rect,
            *brk,
            border,
            bg,
            double_card,
            landing_info.and_then(|(l, _)| l.power),
            ctx,
        );
        x = x.saturating_add(w + gap);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_unit_card(
    buf: &mut Buffer,
    area: Rect,
    brk: CardStrengthBreakdown,
    border: Color,
    bg: Color,
    double_border: bool,
    landing_power: Option<u16>,
    ctx: &BattlefieldRenderCtx<'_>,
) {
    if area.width < 5 || area.height == 0 {
        return;
    }
    let def = ctx.data.catalog.get(brk.def_id);
    let name = ctx.data.card_name_by_id(ctx.locale, brk.def_id);
    let short_tag = def.map(|d| card_ability_tag(d, ctx.locale)).unwrap_or("");
    let score_color = if brk.is_hero {
        ctx.theme.hero_gold
    } else if brk.final_strength > brk.base {
        ctx.theme.buff_green
    } else if brk.final_strength < brk.base {
        ctx.theme.debuff_red
    } else {
        ctx.theme.text
    };
    let str_pill = if brk.is_hero {
        format!("★{}", brk.final_strength)
    } else if brk.final_strength > brk.base {
        format!("{}↑", brk.final_strength)
    } else if brk.final_strength < brk.base {
        format!("{}↓", brk.final_strength)
    } else {
        brk.final_strength.to_string()
    };

    // Case 3: Ultra-compact 1–2 row chip (L0/L1 or very crowded row > 9 cards)
    if area.height <= 2 || area.width < 8 {
        fill_rect(buf, area, Style::default().fg(ctx.theme.text).bg(bg));
        for y in area.y..area.bottom() {
            buf[(area.x, y)]
                .set_symbol("▎")
                .set_style(Style::default().fg(border).bg(bg));
        }
        let body = Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(1),
            area.height,
        );
        let top_txt = if short_tag.is_empty() {
            str_pill
        } else {
            format!("{str_pill} {short_tag}")
        };
        draw_text_clipped(
            buf,
            body,
            body.x,
            body.y,
            &top_txt,
            Style::default()
                .fg(score_color)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        if body.height >= 2 {
            draw_text_clipped(
                buf,
                body,
                body.x,
                body.y + 1,
                &name,
                Style::default().fg(ctx.theme.text_dim).bg(bg),
            );
        }
        if let Some(power) = landing_power {
            let pop = format!("+{power}");
            let px = area.right().saturating_sub(pop.width() as u16);
            draw_text_clipped(
                buf,
                area,
                px,
                area.y,
                &pop,
                Style::default()
                    .fg(ctx.theme.bg)
                    .bg(ctx.theme.hero_gold)
                    .add_modifier(Modifier::BOLD),
            );
        }
        return;
    }

    // Framed tactile unit card (`height >= 3 && width >= 8`)
    let inner = render_panel_styled(buf, area, None, bg, border, double_border, ctx.theme);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    // Case 1: Spacious Portrait Unit Card (`inner.height >= 2 && inner.width >= 10 && Halfblock`)
    if inner.height >= 2
        && inner.width >= 10
        && ctx.graphics_mode == GraphicsMode::Halfblock
        && let Some(card_def) = def
    {
        let portrait_w = if inner.width >= 15 { 6 } else { 4 };
        let portrait = Rect::new(inner.x, inner.y, portrait_w, inner.height);
        let (sprite, _) = ctx
            .sprites
            .card_or_fallback(&card_def.sprite_key, card_def.faction);
        if let Some(sprite) = sprite {
            render_sprite_halfblock(
                buf,
                portrait,
                sprite,
                SpriteBackdrop::Faction(card_def.faction),
                ctx.theme,
                true,
            );
        }
        let dx = portrait.right().saturating_add(1).min(inner.right());
        let detail = Rect::new(dx, inner.y, inner.right().saturating_sub(dx), inner.height);
        if detail.width > 0 {
            draw_row_with_right_badge(
                buf,
                Rect::new(detail.x, detail.y, detail.width, 1),
                detail.x,
                &str_pill,
                Style::default()
                    .fg(score_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
                short_tag,
                Style::default()
                    .fg(ctx.theme.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            );
            if detail.height >= 2 {
                draw_text_clipped(
                    buf,
                    detail,
                    detail.x,
                    detail.y + 1,
                    &name,
                    Style::default().fg(ctx.theme.text).bg(bg),
                );
            }
            if detail.height >= 3 {
                let sub = if brk.is_hero {
                    "HERO".to_owned()
                } else if brk.final_strength != brk.base {
                    format!("{}→{}", brk.base, brk.final_strength)
                } else {
                    card_def.faction.code().to_owned()
                };
                draw_text_clipped(
                    buf,
                    detail,
                    detail.x,
                    detail.y + 2,
                    &sub,
                    Style::default().fg(ctx.theme.text_dim).bg(bg),
                );
            }
        }
    } else {
        // Case 2: Medium Framed Card (top border embeds strength shield + badge; interior shows name)
        let top_badge = format!(" {str_pill} ");
        let bw = top_badge.width() as u16;
        if area.width > bw + 2 {
            buf.set_string(
                area.x + 1,
                area.y,
                &top_badge,
                Style::default()
                    .fg(score_color)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
        if !short_tag.is_empty() {
            let tw = short_tag.width() as u16;
            if area.width > bw + tw + 3 {
                buf.set_string(
                    area.right().saturating_sub(tw + 1),
                    area.y,
                    short_tag,
                    Style::default()
                        .fg(ctx.theme.accent)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                );
            }
        }
        draw_centered_text(
            buf,
            inner,
            inner.y,
            &truncate_ellipsis(&name, inner.width as usize),
            Style::default().fg(ctx.theme.text).bg(bg),
        );
        if inner.height >= 2 && !short_tag.is_empty() {
            draw_centered_text(
                buf,
                inner,
                inner.y + 1,
                short_tag,
                Style::default().fg(ctx.theme.accent).bg(bg),
            );
        }
    }

    // Just-landed `+N` power burst badge on top-right corner of the card border!
    if let Some(power) = landing_power {
        let pop = format!("+{power}");
        let pw = pop.width() as u16;
        if area.width > pw + 2 {
            buf.set_string(
                area.right().saturating_sub(pw + 1),
                area.y,
                &pop,
                Style::default()
                    .fg(ctx.theme.bg)
                    .bg(ctx.theme.hero_gold)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
}

fn render_event_banner(buf: &mut Buffer, field: Rect, ctx: &BattlefieldRenderCtx<'_>) {
    let Some(anim) = &ctx.presenter.active else {
        return;
    };
    let is_round = matches!(&anim.cue, AnimCue::RoundBanner { .. });
    let extra_passives = match &anim.cue {
        AnimCue::RoundBanner { passives, .. } => passives.len().min(2) as u16,
        _ => 0,
    };
    let width = field.width.min(if is_round { 78 } else { 70 });
    let height = if is_round {
        (5 + extra_passives).min(field.height)
    } else {
        3.min(field.height)
    };
    if width < 16 || height < 2 {
        return;
    }
    let area = centered_rect(field, width, height);
    let border = match &anim.cue {
        AnimCue::OpponentPassed | AnimCue::PlayerPassed | AnimCue::ScorchFlash { .. } => {
            ctx.theme.debuff_red
        }
        AnimCue::RoundBanner { .. }
        | AnimCue::LeaderActivated
        | AnimCue::RowSlotPlaced {
            kind: RowSlotKind::Horn,
            ..
        } => ctx.theme.hero_gold,
        AnimCue::SpyDrawn | AnimCue::MedicRevived | AnimCue::RowSlotPlaced { .. } => {
            ctx.theme.buff_green
        }
        AnimCue::WeatherTint { kind } => weather_tint_color(*kind, ctx.theme),
        _ => ctx.theme.accent,
    };
    let inner = render_panel_styled(
        buf,
        area,
        None,
        ctx.theme.panel_bg_alt,
        border,
        true,
        ctx.theme,
    );
    let color = if anim.flash_on() && matches!(&anim.cue, AnimCue::ScorchFlash { .. }) {
        ctx.theme.debuff_red
    } else if matches!(&anim.cue, AnimCue::OpponentPassed | AnimCue::PlayerPassed) {
        if anim.flash_on() {
            ctx.theme.hero_gold
        } else {
            ctx.theme.debuff_red
        }
    } else {
        ctx.theme.hero_gold
    };
    draw_centered_text(
        buf,
        inner,
        inner.y,
        &anim.text,
        Style::default()
            .fg(color)
            .bg(ctx.theme.panel_bg_alt)
            .add_modifier(Modifier::BOLD),
    );
    if let AnimCue::RoundBanner { gems, passives } = &anim.cue {
        let mut cur_y = inner.y + 1;
        if cur_y < inner.bottom() {
            let p1_gems = format_ruby_pair(gems.remaining[0]);
            let p2_gems = format_ruby_pair(gems.remaining[1]);
            let gem_line = format!("P1 {p1_gems}   vs   {p2_gems} P2");
            draw_centered_text(
                buf,
                inner,
                cur_y,
                &gem_line,
                Style::default()
                    .fg(ctx.theme.ruby_alive)
                    .bg(ctx.theme.panel_bg_alt)
                    .add_modifier(Modifier::BOLD),
            );
            cur_y += 1;
        }
        let passive_limit = if inner.height > 2 {
            inner.bottom().saturating_sub(1)
        } else {
            inner.bottom()
        };
        for passive in passives {
            if cur_y >= passive_limit {
                break;
            }
            draw_centered_text(
                buf,
                inner,
                cur_y,
                passive,
                Style::default()
                    .fg(ctx.theme.buff_green)
                    .bg(ctx.theme.panel_bg_alt)
                    .add_modifier(Modifier::BOLD),
            );
            cur_y += 1;
        }
        let skip = pick4(
            ctx.locale,
            "[任意键 / 点击继续]",
            "[任意鍵 / 點擊繼續]",
            "[Any key / Click to continue]",
            "[キー / クリックで続行]",
        );
        if inner.height > 1 {
            draw_text_clipped(
                buf,
                inner,
                inner.right().saturating_sub(skip.width() as u16),
                inner.bottom().saturating_sub(1),
                skip,
                Style::default()
                    .fg(ctx.theme.text_dim)
                    .bg(ctx.theme.panel_bg_alt),
            );
        }
    }
}

fn format_ruby_pair(remaining: u8) -> &'static str {
    match remaining {
        2.. => "●●",
        1 => "●○",
        0 => "○○",
    }
}

const fn weather_tint_color(kind: Option<WeatherKind>, theme: &ThemePalette) -> Color {
    match kind {
        Some(WeatherKind::Frost) => theme.weather_frost,
        Some(WeatherKind::Fog) => theme.weather_fog,
        Some(WeatherKind::Rain) => theme.weather_rain,
        Some(WeatherKind::SkelligeStorm) => theme.weather_storm,
        Some(WeatherKind::Clear) | None => theme.buff_green,
    }
}

fn render_right_inspector(
    buf: &mut Buffer,
    area: Rect,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    graphics_mode: GraphicsMode,
) {
    let is_opp_play = matches!(
        ctx.inspected,
        Some(InspectedCard::Played { .. } | InspectedCard::PlayedLeader(_))
    );
    let insp_title = if is_opp_play {
        pick4(
            ctx.locale,
            "卡牌检视 [对手刚打出]",
            "卡牌檢視 [對手剛打出]",
            "Inspector [OPP PLAYED]",
            "カード詳細 [相手の出札]",
        )
    } else {
        pick4(
            ctx.locale,
            "卡牌检视器",
            "卡牌檢視器",
            "Card Inspector",
            "カード詳細",
        )
    };
    let inner = render_panel(buf, area, Some(insp_title), is_opp_play, ctx.theme);
    if inner.width == 0 || inner.height == 0 {
        return;
    }

    let (def_opt, breakdown_opt) = resolve_inspected_card(ctx);
    let show_portrait = matches!(tier, LayoutTier::L2 | LayoutTier::L3) && inner.height >= 16;
    let portrait_h = match tier {
        LayoutTier::L3 => 16.min(inner.height / 2),
        LayoutTier::L2 => 11.min(inner.height / 2),
        _ => 0,
    };
    let log_h = if inner.height >= 18 { 6 } else { 4 };

    let parts = if show_portrait {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(portrait_h),
                Constraint::Min(6),
                Constraint::Length(log_h),
            ])
            .split(inner)
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6), Constraint::Length(log_h)])
            .split(inner)
    };

    let (detail_rect, log_rect) = if show_portrait {
        if let Some(def) = def_opt {
            let (sp, is_fallback) = ctx.sprites.card_or_fallback(&def.sprite_key, def.faction);
            let name = ctx.data.card_name(ctx.locale, def);
            let badge = if def.is_hero {
                Some("HERO")
            } else if is_fallback {
                Some(def.faction.code())
            } else {
                None
            };
            render_portrait_box(
                buf,
                parts[0],
                sp,
                def.faction,
                &name,
                badge,
                graphics_mode,
                ctx.theme,
            );
        }
        (parts[1], parts[2])
    } else {
        (parts[0], parts[1])
    };

    // Details & 6-step strength pipeline breakdown
    render_card_details(buf, detail_rect, def_opt, breakdown_opt, ctx);

    // Recent battle log
    render_battle_log(buf, log_rect, ctx);
}

fn render_card_details(
    buf: &mut Buffer,
    area: Rect,
    def_opt: Option<&CardDef>,
    breakdown: Option<CardStrengthBreakdown>,
    ctx: &BattlefieldRenderCtx<'_>,
) {
    let mut y = area.y;
    let max_y = area.y + area.height;
    let bg = ctx.theme.panel_bg;

    let Some(def) = def_opt else {
        draw_text_clipped(
            buf,
            area,
            area.x,
            y,
            pick4(
                ctx.locale,
                "选择手牌或战场单位查看详情",
                "選擇手牌或戰場單位查看詳情",
                "Select a hand or board card",
                "手札または盤面のカードを選択",
            ),
            Style::default().fg(ctx.theme.text_dim).bg(bg),
        );
        return;
    };

    if y < max_y {
        let name = ctx.data.card_name(ctx.locale, def);
        draw_text_clipped(
            buf,
            area,
            area.x,
            y,
            &name,
            Style::default()
                .fg(if def.is_hero {
                    ctx.theme.hero_gold
                } else {
                    ctx.theme.accent
                })
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        );
        y += 1;
    }

    if y < max_y {
        let rows_str = if def.rows.is_empty() {
            format!("{:?}", def.kind)
        } else {
            def.rows
                .iter()
                .map(|&r| ctx.data.row_name(ctx.locale, r))
                .collect::<Vec<_>>()
                .join("/")
        };
        let meta = format!(
            "{} | {} | STR {}",
            ctx.data.faction_name(ctx.locale, def.faction),
            rows_str,
            def.base_strength
        );
        draw_text_clipped(
            buf,
            area,
            area.x,
            y,
            &meta,
            Style::default().fg(ctx.theme.text).bg(bg),
        );
        y += 1;
    }

    // 6-step strength pipeline breakdown if inspecting a board unit!
    if let Some(b) = breakdown
        && y < max_y
    {
        let formula = if b.is_hero {
            format!("Hero Immune: {} (fixed)", b.final_strength)
        } else if b.is_decoy {
            "Decoy Placeholder: 0".to_string()
        } else {
            let mut steps = vec![format!("Base {}", b.base)];
            if b.weathered && b.after_weather != b.base {
                if b.king_bran_halved {
                    steps.push(format!("Bran->{}", b.after_weather));
                } else {
                    steps.push(format!("Wthr->{}", b.after_weather));
                }
            }
            if b.spy_doubled {
                steps.push(format!("Spy*2={}", b.after_spy_double));
            }
            if b.bond_multiplier > 1 {
                steps.push(format!("Bond*{}={}", b.bond_multiplier, b.after_tight_bond));
            }
            if b.morale_bonus > 0 {
                steps.push(format!("Mor+{}={}", b.morale_bonus, b.after_morale));
            }
            if b.horn_doubled {
                steps.push(format!("Horn*2={}", b.final_strength));
            }
            format!("{} = {}", steps.join(" -> "), b.final_strength)
        };
        for line in wrap_text_width(&formula, area.width as usize) {
            if y >= max_y {
                break;
            }
            draw_text_clipped(
                buf,
                area,
                area.x,
                y,
                &line,
                Style::default()
                    .fg(ctx.theme.buff_green)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            );
            y += 1;
        }
    }

    // Wrapped ability text
    let desc = ctx.data.card_ability_desc(ctx.locale, def);
    for line in wrap_text_width(&desc, area.width as usize) {
        if y >= max_y {
            break;
        }
        draw_text_clipped(
            buf,
            area,
            area.x,
            y,
            &line,
            Style::default().fg(ctx.theme.text_dim).bg(bg),
        );
        y += 1;
    }
}

fn render_battle_log(buf: &mut Buffer, area: Rect, ctx: &BattlefieldRenderCtx<'_>) {
    if area.height < 2 {
        return;
    }
    let bg = ctx.theme.panel_bg_alt;
    fill_rect(buf, area, Style::default().fg(ctx.theme.text_dim).bg(bg));
    draw_text_clipped(
        buf,
        area,
        area.x,
        area.y,
        pick4(
            ctx.locale,
            "── 战报日志 ──",
            "── 戰報日誌 ──",
            "── Battle Log ──",
            "── 対戦ログ ──",
        ),
        Style::default()
            .fg(ctx.theme.accent)
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    );
    let max_lines = area.height.saturating_sub(1) as usize;
    let start = ctx.battle_log.len().saturating_sub(max_lines);
    for (i, entry) in ctx.battle_log[start..].iter().enumerate() {
        draw_text_clipped(
            buf,
            area,
            area.x,
            area.y + 1 + i as u16,
            entry,
            Style::default().fg(ctx.theme.text_dim).bg(bg),
        );
    }
}

fn render_hand_bar(
    buf: &mut Buffer,
    area: Rect,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    hits: &mut BattlefieldHitMap,
) {
    let hand = &ctx.state.player(ctx.viewer).hand;
    if area.width < 8 || area.height == 0 {
        return;
    }
    fill_rect(
        buf,
        area,
        Style::default().fg(ctx.theme.text).bg(ctx.theme.panel_bg),
    );
    let div_style = Style::default().fg(ctx.theme.border).bg(ctx.theme.panel_bg);
    for x in area.x..area.right() {
        buf[(x, area.y)].set_symbol("─").set_style(div_style);
    }
    let title = format!(
        " {} ({}) ",
        pick4(ctx.locale, "手牌", "手牌", "Hand", "手札"),
        hand.len()
    );
    draw_text_clipped(
        buf,
        area,
        area.x + 1,
        area.y,
        &title,
        Style::default()
            .fg(ctx.theme.hero_gold)
            .bg(ctx.theme.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    let inner = Rect::new(
        area.x + 1,
        area.y + 1,
        area.width.saturating_sub(2),
        area.height.saturating_sub(1),
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    if hand.is_empty() {
        let leader_ready = ctx
            .state
            .leader_unavailable_reason(ctx.viewer, &ctx.data.catalog)
            .is_none();
        let (line1, line2) = if leader_ready {
            (
                if ctx.pass_mode.allows_modal() {
                    pick4(
                        ctx.locale,
                        "手牌已空 — 按 [X] 发动领袖技能，或按 [P] / 长按 [Space] 结束本局",
                        "手牌已空 — 按 [X] 發動領袖技能，或按 [P] / 長按 [Space] 結束本局",
                        "Hand empty — press [X] for Leader ability, or [P] / hold [Space] to Pass",
                        "手札なし — [X] で指導者を発動、[P] / [Space] 長押しでパス",
                    )
                } else {
                    pick4(
                        ctx.locale,
                        "手牌已空 — 按 [X] 发动领袖技能，或长按 [Space] 结束本局",
                        "手牌已空 — 按 [X] 發動領袖技能，或長按 [Space] 結束本局",
                        "Hand empty — press [X] for Leader ability, or hold [Space] to Pass",
                        "手札なし — [X] で指導者を発動、[Space] 長押しでパス",
                    )
                },
                pick4(
                    ctx.locale,
                    "提示：也可直接点击左侧 HUD 的领袖按钮或放弃按钮",
                    "提示：也可直接點擊左側 HUD 的領袖按鈕或放棄按鈕",
                    "Tip: You can also click Leader or Pass directly on the left HUD",
                    "ヒント：左HUDの指導者ボタンまたはパスボタンからも実行可能",
                ),
            )
        } else {
            (
                pick4(
                    ctx.locale,
                    "手牌已空 — 领袖不可用，等待对手行动或小局结算",
                    "手牌已空 — 領袖不可用，等待對手行動或小局結算",
                    "Hand empty — Leader unavailable, awaiting opponent or round settlement",
                    "手札なし — 指導者使用不可、相手の行動または決着を待機中",
                ),
                "",
            )
        };
        let mid_y = inner.y + inner.height.saturating_sub(1) / 2;
        draw_centered_text(
            buf,
            inner,
            mid_y.saturating_sub(u16::from(!line2.is_empty() && inner.height >= 3)),
            line1,
            Style::default()
                .fg(if leader_ready {
                    ctx.theme.hero_gold
                } else {
                    ctx.theme.text_dim
                })
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
        if !line2.is_empty() && inner.height >= 2 {
            let sub_y = (mid_y + u16::from(inner.height < 3)).min(inner.bottom() - 1);
            draw_centered_text(
                buf,
                inner,
                sub_y,
                line2,
                Style::default()
                    .fg(ctx.theme.buff_green)
                    .bg(ctx.theme.panel_bg),
            );
        }
        return;
    }

    let slot_w: u16 = match tier {
        LayoutTier::L3 => 14,
        LayoutTier::L2 => 13,
        LayoutTier::L1 => 12,
        _ => 12,
    };
    let gap: u16 = if matches!(tier, LayoutTier::L2 | LayoutTier::L3) && inner.width >= 60 {
        1
    } else {
        0
    };
    let page_chrome = 5u16;
    let step_w = slot_w + gap;
    let visible = (inner.width.saturating_sub(page_chrome) / step_w).max(1) as usize;
    let page_count = hand.len().div_ceil(visible);
    let mut scroll = (ctx.hand_scroll / visible) * visible;
    scroll = scroll.min((page_count - 1) * visible);
    let clamped_cursor = ctx.hand_cursor.min(hand.len().saturating_sub(1));
    if clamped_cursor < scroll || clamped_cursor >= scroll + visible {
        scroll = (clamped_cursor / visible) * visible;
    }

    let page_badge = if page_count > 1 {
        format!(" ◄ {}/{} ► ", scroll / visible + 1, page_count)
    } else {
        format!(" {}/{} ", scroll / visible + 1, page_count)
    };
    let pb_w = page_badge.width() as u16;
    draw_text_clipped(
        buf,
        area,
        area.right().saturating_sub(pb_w + 1),
        area.y,
        &page_badge,
        Style::default()
            .fg(if page_count > 1 {
                ctx.theme.hero_gold
            } else {
                ctx.theme.text_dim
            })
            .bg(ctx.theme.panel_bg)
            .add_modifier(Modifier::BOLD),
    );

    if tier == LayoutTier::L0 {
        let cell_width = (inner.width.saturating_sub(4) / visible as u16).max(8);
        if scroll > 0 {
            let rect = Rect::new(inner.x, inner.y, 2, inner.height);
            hits.hand_pages.push((rect, scroll.saturating_sub(visible)));
            draw_centered_text(
                buf,
                rect,
                inner.y,
                "◄",
                Style::default()
                    .fg(ctx.theme.hero_gold)
                    .bg(ctx.theme.panel_bg),
            );
        }
        let mut x = inner.x + 2;
        for (index, instance) in hand.iter().enumerate().skip(scroll).take(visible) {
            let Some(def) = ctx.data.catalog.get(instance.def_id) else {
                continue;
            };
            let width = cell_width.min(inner.right().saturating_sub(x + 2));
            if width < 5 {
                break;
            }
            let rect = Rect::new(x, inner.y, width, inner.height);
            hits.hand_slots.push((rect, index));
            let selected = index == ctx.hand_cursor;
            let bg = if selected {
                ctx.theme.select_bg
            } else {
                ctx.theme.faction_dark(def.faction)
            };
            let fg = if selected {
                ctx.theme.hero_gold
            } else {
                ctx.theme.faction_color(def.faction)
            };
            fill_rect(buf, rect, Style::default().fg(ctx.theme.text).bg(bg));
            let top = format!(
                "{}{} {}",
                if selected { "▸" } else { " " },
                if def.is_hero {
                    format!("★{}", def.base_strength)
                } else {
                    def.base_strength.to_string()
                },
                card_hand_tag(def, ctx.locale)
            );
            draw_text_clipped(
                buf,
                rect,
                rect.x,
                rect.y,
                &top,
                Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
            );
            if rect.height >= 2 {
                draw_text_clipped(
                    buf,
                    rect,
                    rect.x + 1,
                    rect.y + 1,
                    &ctx.data.card_name(ctx.locale, def),
                    Style::default().fg(ctx.theme.text).bg(bg),
                );
            }
            x = x.saturating_add(width);
        }
        if scroll + visible < hand.len() {
            let rect = Rect::new(inner.right().saturating_sub(2), inner.y, 2, inner.height);
            hits.hand_pages.push((rect, scroll + visible));
            draw_centered_text(
                buf,
                rect,
                inner.y,
                "►",
                Style::default()
                    .fg(ctx.theme.hero_gold)
                    .bg(ctx.theme.panel_bg),
            );
        }
        return;
    }

    let previous = Rect::new(inner.x, inner.y, 2, inner.height);
    let next = Rect::new(inner.right().saturating_sub(2), inner.y, 2, inner.height);
    if scroll > 0 {
        hits.hand_pages
            .push((previous, scroll.saturating_sub(visible)));
        draw_centered_text(
            buf,
            previous,
            inner.y + inner.height / 2,
            "◄",
            Style::default()
                .fg(ctx.theme.hero_gold)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
    }

    let slice_count = hand.len().saturating_sub(scroll).min(visible);
    let total_cards_w =
        (slice_count as u16) * slot_w + (slice_count.saturating_sub(1) as u16) * gap;
    let usable_w = inner.width.saturating_sub(4);
    let start_x = inner.x + 2 + usable_w.saturating_sub(total_cards_w) / 2;
    let can_lift = inner.height >= 4;
    let card_h = if can_lift {
        inner.height - 1
    } else {
        inner.height
    };

    let is_mulligan = matches!(
        ctx.state.pending_stack.last(),
        Some(PendingEffect::Mulligan { side, .. }) if *side == ctx.viewer
    );

    let mut x = start_x;
    for (vis_idx, inst) in hand.iter().enumerate().skip(scroll).take(visible) {
        let w = slot_w.min(inner.right().saturating_sub(x + 2));
        if w < 7 {
            break;
        }
        let raised =
            vis_idx == ctx.hand_cursor || ctx.inspected == Some(InspectedCard::HandIndex(vis_idx));
        // Hit rect covers full vertical slot so lifting does not cause hover jitter
        let hit_rect = Rect::new(x, inner.y, w, inner.height);
        hits.hand_slots.push((hit_rect, vis_idx));

        let card_y = if can_lift && !raised {
            inner.y + 1
        } else {
            inner.y
        };
        let card_rect = Rect::new(x, card_y, w, card_h);
        let def = ctx.data.catalog.get(inst.def_id);
        let playable = is_hand_card_playable(ctx.state, ctx.viewer, inst, def, &ctx.data.catalog);

        render_hand_card(
            buf,
            card_rect,
            inst.def_id,
            playable,
            raised,
            tier != LayoutTier::L1,
            ctx,
        );

        // Tactile lift anchor tag directly underneath the raised card
        if can_lift && raised {
            let tag_y = card_rect.bottom();
            if tag_y < inner.bottom() {
                let (tag, col) = if is_mulligan {
                    (
                        pick4(ctx.locale, "▲ 点击换牌", "▲ 點擊換牌", "▲ Swap", "▲ 交換"),
                        ctx.theme.hero_gold,
                    )
                } else if playable {
                    (
                        pick4(ctx.locale, "▲ 选中", "▲ 選中", "▲ PLAY", "▲ 選択"),
                        ctx.theme.hero_gold,
                    )
                } else {
                    (
                        pick4(ctx.locale, "▲ 不可打", "▲ 不可打", "▲ LOCK", "▲ 不可"),
                        ctx.theme.debuff_red,
                    )
                };
                draw_centered_text(
                    buf,
                    Rect::new(x, tag_y, w, 1),
                    tag_y,
                    tag,
                    Style::default()
                        .fg(col)
                        .bg(ctx.theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
            }
        }
        x = x.saturating_add(w + gap);
    }

    if scroll + visible < hand.len() {
        hits.hand_pages.push((next, scroll + visible));
        draw_centered_text(
            buf,
            next,
            inner.y + inner.height / 2,
            "►",
            Style::default()
                .fg(ctx.theme.hero_gold)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_hand_card(
    buf: &mut Buffer,
    area: Rect,
    id: CardDefId,
    playable: bool,
    raised: bool,
    allow_portrait: bool,
    ctx: &BattlefieldRenderCtx<'_>,
) {
    if area.width < 7 || area.height < 3 {
        return;
    }
    let Some(def) = ctx.data.catalog.get(id) else {
        return;
    };
    let name = ctx.data.card_name(ctx.locale, def);
    let gold = def.is_hero;
    let border = if raised || gold {
        ctx.theme.hero_gold
    } else {
        ctx.theme.faction_color(def.faction)
    };
    let dark_bg = ctx.theme.faction_dark(def.faction);
    let card_bg = if raised { ctx.theme.select_bg } else { dark_bg };

    // Framed entity card: raised uses bright double-line `╔═╗║╚═╝`, unselected uses crisp `┌─┐│└─┘`
    let card = render_panel_styled(buf, area, None, card_bg, border, raised, ctx.theme);
    if card.width == 0 || card.height == 0 {
        return;
    }

    // Embed Strength Shield (left) + localized Row/Ability Tag (right) directly on the top border
    // so the ENTIRE interior belongs to the 16x20 Halfblock portrait + bottom dark nameplate!
    let (shield, shield_col) = if gold {
        (format!("★{}", def.base_strength), ctx.theme.hero_gold)
    } else if def.is_unit() {
        (
            format!("{}", def.base_strength),
            if playable {
                ctx.theme.text
            } else {
                ctx.theme.text_dim
            },
        )
    } else {
        (
            card_special_icon(def, ctx.locale).to_owned(),
            if playable {
                ctx.theme.accent
            } else {
                ctx.theme.text_dim
            },
        )
    };
    let shield_pill = format!(" {shield} ");
    let sw = shield_pill.width() as u16;
    if area.width > sw + 2 {
        buf.set_string(
            area.x + 1,
            area.y,
            &shield_pill,
            Style::default()
                .fg(shield_col)
                .bg(dark_bg)
                .add_modifier(Modifier::BOLD),
        );
    }
    let tag = card_hand_tag(def, ctx.locale);
    let tw = tag.width() as u16;
    if !tag.is_empty() && area.width > sw + tw + 2 {
        buf.set_string(
            area.right().saturating_sub(tw + 1),
            area.y,
            tag,
            Style::default()
                .fg(card_tag_color(def, ctx.theme))
                .bg(dark_bg)
                .add_modifier(Modifier::BOLD),
        );
    }

    // Center: 16x20 pixel portrait (3 full rows = 6px in L3, 2 full rows = 4px in L2!)
    if card.height >= 3 {
        let portrait = Rect::new(card.x, card.y, card.width, card.height - 1);
        if allow_portrait
            && ctx.graphics_mode == GraphicsMode::Halfblock
            && let Some(sprite) = ctx.sprites.card_or_fallback(&def.sprite_key, def.faction).0
        {
            render_sprite_halfblock(
                buf,
                portrait,
                sprite,
                SpriteBackdrop::Faction(def.faction),
                ctx.theme,
                true,
            );
        } else {
            let mid_y = portrait.y + portrait.height / 2;
            draw_centered_text(
                buf,
                portrait,
                mid_y,
                &format!("[{}]", def.faction.code()),
                Style::default()
                    .fg(ctx.theme.faction_color(def.faction))
                    .bg(card_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    // Bottom 1-row dark matte nameplate with centered card name (direct Buffer write, zero white bars!)
    let label_y = card.bottom().saturating_sub(1);
    let label_style = Style::default()
        .fg(if !playable {
            ctx.theme.text_dim
        } else if gold {
            ctx.theme.hero_gold
        } else {
            ctx.theme.text
        })
        .bg(dark_bg)
        .add_modifier(Modifier::BOLD);
    for x in card.x..card.right() {
        buf[(x, label_y)].set_symbol(" ").set_style(label_style);
    }
    draw_centered_text(
        buf,
        card,
        label_y,
        &truncate_ellipsis(&name, card.width as usize),
        label_style,
    );
}

fn resolve_inspected_card<'a>(
    ctx: &'a BattlefieldRenderCtx<'_>,
) -> (Option<&'a CardDef>, Option<CardStrengthBreakdown>) {
    match ctx.inspected {
        Some(InspectedCard::BoardUnit { side, row, slot }) => {
            let brk = ctx.scores.row(side, row).cards.get(slot).copied();
            let def = brk.and_then(|b| ctx.data.catalog.get(b.def_id));
            (def, brk)
        }
        Some(InspectedCard::HandIndex(idx)) => {
            let def = ctx
                .state
                .player(ctx.viewer)
                .hand
                .get(idx)
                .and_then(|c| ctx.data.catalog.get(c.def_id));
            (def, None)
        }
        Some(InspectedCard::Leader(side) | InspectedCard::PlayedLeader(side)) => {
            let lid = ctx.state.player(side).leader;
            (ctx.data.catalog.get(lid), None)
        }
        Some(InspectedCard::Played { card, landing }) => {
            let brk = landing.and_then(|l| {
                ctx.scores
                    .row(l.side, l.row)
                    .cards
                    .iter()
                    .find(|entry| entry.instance_id == l.id)
                    .copied()
            });
            (ctx.data.catalog.get(card), brk)
        }
        None => {
            let def = ctx
                .state
                .player(ctx.viewer)
                .hand
                .get(ctx.hand_cursor)
                .and_then(|c| ctx.data.catalog.get(c.def_id));
            (def, None)
        }
    }
}

fn is_hand_card_playable(
    state: &MatchState,
    viewer: Side,
    _inst: &CardInstance,
    def: Option<&CardDef>,
    catalog: &gwt_core::CardCatalog,
) -> bool {
    if matches!(
        state.pending_stack.last(),
        Some(PendingEffect::ChooseDiscardCards { side, .. } | PendingEffect::Mulligan { side, .. })
            if *side == viewer
    ) {
        return true;
    }
    if !state.pending_stack.is_empty()
        || state.current_actor() != viewer
        || state.player(viewer).passed
    {
        return false;
    }
    let Some(def) = def else {
        return false;
    };
    if def.is_decoy() {
        return state.has_decoy_target(viewer, catalog);
    }
    if def.has_row_horn() || def.has_row_mardroeme() {
        return CombatRow::ALL
            .iter()
            .any(|&r| state.board.row(viewer, r).slot.is_none());
    }
    true
}

fn card_ability_tag(def: &CardDef, locale: Locale) -> &'static str {
    let Some(ab) = def
        .abilities
        .iter()
        .find(|a| !matches!(a, CardAbility::Agile))
        .or_else(|| def.abilities.first())
    else {
        return "";
    };
    match ab {
        CardAbility::Spy => pick4(locale, "间谍", "間諜", "SPY", "密偵"),
        CardAbility::Medic => pick4(locale, "医", "醫", "MED", "医"),
        CardAbility::TightBond(_) => pick4(locale, "同袍", "同袍", "BND", "絆"),
        CardAbility::MoraleBoost => pick4(locale, "士气", "士氣", "MOR", "士気"),
        CardAbility::Muster(_) => pick4(locale, "集结", "集結", "MST", "招集"),
        CardAbility::ScorchGlobal | CardAbility::ScorchRow(_) => {
            pick4(locale, "灼烧", "灼燒", "SCR", "焦土")
        }
        CardAbility::UnitHorn | CardAbility::RowHorn => pick4(locale, "号角", "號角", "2×", "角笛"),
        CardAbility::UnitMardroeme | CardAbility::RowMardroeme => {
            pick4(locale, "菌", "菌", "MRD", "菌")
        }
        CardAbility::Decoy => pick4(locale, "诱饵", "誘餌", "DEC", "囮"),
        CardAbility::Avenger(_) => pick4(locale, "复仇", "復仇", "AVG", "復讐"),
        CardAbility::Berserker(_) => pick4(locale, "狂战", "狂戰", "BSK", "狂戦"),
        CardAbility::Weather(WeatherKind::Frost) => pick4(locale, "冰霜", "冰霜", "FRST", "霜"),
        CardAbility::Weather(WeatherKind::Fog) => pick4(locale, "浓雾", "濃霧", "FOG", "霧"),
        CardAbility::Weather(WeatherKind::Rain) => pick4(locale, "暴雨", "暴雨", "RAIN", "雨"),
        CardAbility::Weather(WeatherKind::SkelligeStorm) => {
            pick4(locale, "风暴", "風暴", "STRM", "嵐")
        }
        CardAbility::Weather(WeatherKind::Clear) => pick4(locale, "晴天", "晴天", "CLR", "晴"),
        CardAbility::Agile => pick4(locale, "灵", "靈", "AGL", "機"),
        CardAbility::Leader(_) => pick4(locale, "领袖", "領袖", "LDR", "指導"),
    }
}

pub(crate) fn card_hand_tag(def: &CardDef, locale: Locale) -> &'static str {
    let ab = card_ability_tag(def, locale);
    if !ab.is_empty() {
        return ab;
    }
    if def.is_agile() {
        return pick4(locale, "灵", "靈", "C/R", "機");
    }
    match def.rows.first() {
        Some(CombatRow::Close) => pick4(locale, "近", "近", "C", "近"),
        Some(CombatRow::Ranged) => pick4(locale, "远", "遠", "R", "間"),
        Some(CombatRow::Siege) => pick4(locale, "攻", "攻", "S", "攻"),
        None => pick4(locale, "特", "特", "SP", "特"),
    }
}

fn card_special_icon(def: &CardDef, locale: Locale) -> &'static str {
    for ab in &def.abilities {
        match ab {
            CardAbility::Weather(WeatherKind::Frost) => {
                return pick4(locale, "霜", "霜", "FR", "霜");
            }
            CardAbility::Weather(WeatherKind::Fog) => {
                return pick4(locale, "雾", "霧", "FG", "霧");
            }
            CardAbility::Weather(WeatherKind::Rain) => {
                return pick4(locale, "雨", "雨", "RN", "雨");
            }
            CardAbility::Weather(WeatherKind::SkelligeStorm) => {
                return pick4(locale, "岚", "嵐", "ST", "嵐");
            }
            CardAbility::Weather(WeatherKind::Clear) => {
                return pick4(locale, "晴", "晴", "CL", "晴");
            }
            CardAbility::RowHorn => return "2×",
            CardAbility::RowMardroeme => return pick4(locale, "菌", "菌", "MR", "菌"),
            CardAbility::ScorchGlobal => return pick4(locale, "焰", "焰", "SC", "炎"),
            CardAbility::Decoy => return pick4(locale, "饵", "餌", "DC", "囮"),
            _ => {}
        }
    }
    "SP"
}

pub(crate) fn card_tag_color(def: &CardDef, theme: &ThemePalette) -> Color {
    for ab in &def.abilities {
        match ab {
            CardAbility::Spy => return theme.hero_gold,
            CardAbility::Medic | CardAbility::UnitHorn | CardAbility::RowHorn => {
                return theme.buff_green;
            }
            CardAbility::ScorchGlobal | CardAbility::ScorchRow(_) => return theme.debuff_red,
            CardAbility::Weather(WeatherKind::Frost) => return theme.weather_frost,
            CardAbility::Weather(WeatherKind::Fog) => return theme.weather_fog,
            CardAbility::Weather(WeatherKind::Rain) => return theme.weather_rain,
            CardAbility::Weather(WeatherKind::SkelligeStorm) => return theme.weather_storm,
            CardAbility::Weather(WeatherKind::Clear) => return theme.buff_green,
            _ => {}
        }
    }
    theme.accent
}
