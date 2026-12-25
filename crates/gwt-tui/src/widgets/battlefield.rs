// SPDX-License-Identifier: GPL-3.0-only
//! Responsive L0-L3 6-row Witcher 3 Gwent tactical battlefield renderer (`docs/06 §2`).
//!
//! - L3 (`W >= 152 && H >= 44`): 28-col HUD, 4-line rows, 38-col right inspector (`32x40` Halfblock), 6-line hand
//! - L2 (`W >= 116 && H >= 36`): 22-col HUD, 3-line rows, 32-col right inspector (`16x20` Halfblock), 5-line hand
//! - L1 (`W >= 96 && H >= 28`): 18-col HUD, 2-line rows, 24-col text inspector, 4-line hand
//! - L0 (`W >= 80 && H >= 24`): 14-col HUD, 2-line rows, auto TextOnly degradation, 3-line hand
//! - TooSmall (`W < 80 || H < 24`): centered safe resize prompt
//!
//! Strict Contract 4 compliance: direct Buffer rendering over Halfblock, zero banned
//! drifting suit/star symbols or Emoji, all truncation via `unicode-width`, full `BattlefieldHitMap`.

use crate::data::{Data, Locale, pick4};
use crate::input::PromptGlyphs;
use crate::presenter::{PASS_HOLD_TARGET_MS, PassHoldState, Presenter};
use crate::renderer::halfblock::{GraphicsMode, render_portrait_box};
use crate::renderer::sprite_loader::Sprites;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::HitRect;
use crate::widgets::{
    draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, truncate_ellipsis, wrap_text_width,
};
use gwt_core::{
    BoardStrengthSummary, CardAbility, CardDef, CardInstance, CardStrengthBreakdown, CombatRow,
    MatchState, PendingEffect, RowSlot, RowSlotKind, Side, WeatherKind,
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
};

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
            Self::L3 => 6,
            Self::L2 => 5,
            Self::L1 => 4,
            Self::L0 => 3,
            Self::TooSmall => 0,
        }
    }

    pub const fn weather_height(self) -> u16 {
        match self {
            Self::L3 | Self::L2 => 3,
            Self::L1 | Self::L0 => 2,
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
    pub inspected: Option<InspectedCard>,
    pub hud_hover: Option<HudHoverTarget>,
    pub targeting: &'a InlineTargeting,
    pub presenter: &'a Presenter,
    pub pass_hold: &'a PassHoldState,
    pub ai_thinking_ms: Option<u64>,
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
    let hand_h = if ctx
        .state
        .pending_stack
        .last()
        .is_some_and(|p| matches!(p, PendingEffect::ChooseDiscardCards { .. }))
    {
        tier.hand_height().max(4)
    } else {
        tier.hand_height()
    };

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
    render_hand_bar(buf, main_and_hand[1], ctx, &mut hits);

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
    let max_y = inner.y + inner.height;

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
        let mut x = inner.x;
        for g in 0..2u8 {
            let alive = g < player.gems;
            let sym = if alive { "● " } else { "○ " };
            let col = if alive {
                ctx.theme.ruby_alive
            } else {
                ctx.theme.ruby_lost
            };
            buf.set_string(x, y, sym, Style::default().fg(col).bg(ctx.theme.panel_bg));
            x += 2;
        }
        let status = if player.passed {
            pick4(ctx.locale, "已放弃", "已放棄", "PASSED", "パス済")
        } else if is_active {
            if !is_viewer && ctx.ai_thinking_ms.is_some() {
                pick4(ctx.locale, "思考中…", "思考中…", "THINKING…", "思考中…")
            } else {
                pick4(ctx.locale, "行动中", "行動中", "ACTIVE", "行動中")
            }
        } else {
            ""
        };
        let status_color = if player.passed {
            ctx.theme.debuff_red
        } else {
            ctx.theme.buff_green
        };
        draw_text_clipped(
            buf,
            inner,
            x,
            y,
            status,
            Style::default()
                .fg(status_color)
                .bg(ctx.theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );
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
        if can_use || leader_hovered {
            for cx in inner.x..(inner.x + inner.width) {
                buf[(cx, y)].set_symbol(" ").set_style(l_style);
            }
        }
        draw_text_clipped(buf, inner, inner.x, y, &leader_line, l_style);
        let l_rect = Rect::new(inner.x, y, inner.width, 1);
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
                inner,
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
    if !is_viewer && y < max_y {
        let viewer_known = &ctx.state.player(ctx.viewer).known_opponent_hand;
        if !viewer_known.is_empty() {
            draw_text_clipped(
                buf,
                inner,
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
                    inner,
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
    let per_row = (rows_avail / 6).max(2);

    let splits = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(per_row),
            Constraint::Length(per_row),
            Constraint::Length(per_row),
            Constraint::Length(weather_h),
            Constraint::Length(per_row),
            Constraint::Length(per_row),
            Constraint::Min(per_row),
        ])
        .split(area);

    let opp = ctx.viewer.opponent();
    let me = ctx.viewer;

    // Top 3 rows: Opponent Siege -> Ranged -> Close
    render_combat_row(buf, splits[0], opp, CombatRow::Siege, false, ctx, hits);
    render_combat_row(buf, splits[1], opp, CombatRow::Ranged, false, ctx, hits);
    render_combat_row(buf, splits[2], opp, CombatRow::Close, false, ctx, hits);

    // Center Weather Zone & Round / Score Diff strip
    render_weather_and_banner(buf, splits[3], ctx);

    // Bottom 3 rows: Viewer Close -> Ranged -> Siege
    render_combat_row(buf, splits[4], me, CombatRow::Close, true, ctx, hits);
    render_combat_row(buf, splits[5], me, CombatRow::Ranged, true, ctx, hits);
    render_combat_row(buf, splits[6], me, CombatRow::Siege, true, ctx, hits);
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
    let weather_col = if weather_tags.is_empty() {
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
            .banner_text(ctx.locale)
            .or_else(|| ctx.status_hint.map(ToOwned::to_owned))
            .unwrap_or_else(|| {
                if let Some(ms) = ctx.ai_thinking_ms {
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
    is_viewer: bool,
    ctx: &BattlefieldRenderCtx<'_>,
    hits: &mut BattlefieldHitMap,
) {
    if area.width < 12 || area.height < 2 {
        return;
    }
    hits.row_rects.push((area, side, row));

    let row_state = ctx.state.board.row(side, row);
    let row_sum = ctx.scores.row(side, row);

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
        format!("{row_code} ({}) >> {sign}{delta} pts", row_sum.total)
    } else {
        format!("{row_code} [{}]", row_sum.total)
    };

    let inner = render_panel_styled(
        buf,
        area,
        Some(&title),
        mat_bg,
        border_col,
        is_focused_target || target_delta.is_some(),
        ctx.theme,
    );
    if inner.width < 8 || inner.height == 0 {
        return;
    }

    // Left fixed Special Slot badge (7 cols): [HORN] / [MARD] / [ -- ]
    let slot_w = 7u16.min(inner.width);
    let slot_label = match row_state.slot {
        Some(RowSlot::LeaderHorn) => "[L-2x]",
        Some(RowSlot::Card {
            slot_kind: RowSlotKind::Horn,
            ..
        }) => "[HORN]",
        Some(RowSlot::Card {
            slot_kind: RowSlotKind::Mardroeme,
            ..
        }) => "[MARD]",
        None if row_sum.has_mardroeme => "[ERM!]",
        None => "[ -- ]",
    };
    let slot_col = if row_sum.has_row_horn {
        ctx.theme.hero_gold
    } else if row_sum.has_mardroeme {
        ctx.theme.buff_green
    } else {
        ctx.theme.text_dim
    };
    draw_text_clipped(
        buf,
        inner,
        inner.x,
        inner.y,
        slot_label,
        Style::default()
            .fg(slot_col)
            .bg(mat_bg)
            .add_modifier(Modifier::BOLD),
    );

    // Remaining width: horizontal unit chips
    let units_x = inner.x + slot_w + 1;
    let units_w = inner.width.saturating_sub(slot_w + 1);
    if units_w < 4 || row_sum.cards.is_empty() {
        return;
    }

    let n = row_sum.cards.len();
    let chip_w = (units_w / (n as u16)).clamp(7, 15);
    let mut cx = units_x;
    for (slot_idx, brk) in row_sum.cards.iter().enumerate() {
        if cx + 4 > units_x + units_w {
            break;
        }
        let w = chip_w.min((units_x + units_w).saturating_sub(cx));
        let chip_rect = Rect::new(cx, inner.y, w, inner.height);
        hits.unit_rects.push((chip_rect, side, row, slot_idx));

        let is_inspected = matches!(
            ctx.inspected,
            Some(InspectedCard::BoardUnit {
                side: s,
                row: r,
                slot
            }) if s == side && r == row && slot == slot_idx
        );
        let is_decoy_cand = is_viewer && ctx.targeting.decoy_targets.contains(&(row, slot_idx));
        let is_decoy_focus = is_viewer && ctx.targeting.focused_decoy == Some((row, slot_idx));

        let chip_bg = if is_decoy_focus {
            ctx.theme.hero_gold
        } else if is_decoy_cand || is_inspected {
            ctx.theme.select_bg
        } else {
            ctx.theme.panel_bg
        };

        let str_color = if is_decoy_focus {
            ctx.theme.bg
        } else if brk.is_hero {
            ctx.theme.hero_gold
        } else if brk.final_strength > brk.base {
            ctx.theme.buff_green
        } else if brk.final_strength < brk.base {
            ctx.theme.debuff_red
        } else {
            ctx.theme.text
        };

        let def = ctx.data.catalog.get(brk.def_id);
        let name = ctx.data.card_name_by_id(ctx.locale, brk.def_id);
        let badge = def.map(ability_short_badge).unwrap_or("");

        // Clear chip background
        for dy in 0..chip_rect.height {
            for dx in 0..chip_rect.width {
                buf[(chip_rect.x + dx, chip_rect.y + dy)]
                    .set_symbol(" ")
                    .set_style(Style::default().fg(ctx.theme.text).bg(chip_bg));
            }
        }

        // Top line of chip: strength + badge (+ inline short name if 1-line row)
        let header = if brk.is_hero {
            format!("★{}{badge}", brk.final_strength)
        } else if brk.is_decoy {
            "DEC".to_string()
        } else {
            format!("{}{badge}", brk.final_strength)
        };
        if chip_rect.height >= 2 {
            draw_text_clipped(
                buf,
                chip_rect,
                chip_rect.x,
                chip_rect.y,
                &header,
                Style::default()
                    .fg(str_color)
                    .bg(chip_bg)
                    .add_modifier(Modifier::BOLD),
            );
            draw_text_clipped(
                buf,
                chip_rect,
                chip_rect.x,
                chip_rect.y + 1,
                &name,
                Style::default()
                    .fg(if is_decoy_focus {
                        ctx.theme.bg
                    } else {
                        ctx.theme.text_dim
                    })
                    .bg(chip_bg),
            );
        } else {
            let compact = format!("{header} {name}");
            draw_text_clipped(
                buf,
                chip_rect,
                chip_rect.x,
                chip_rect.y,
                &compact,
                Style::default()
                    .fg(str_color)
                    .bg(chip_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }

        cx = cx.saturating_add(w + 1);
    }
}

fn render_right_inspector(
    buf: &mut Buffer,
    area: Rect,
    ctx: &BattlefieldRenderCtx<'_>,
    tier: LayoutTier,
    graphics_mode: GraphicsMode,
) {
    let inner = render_panel(
        buf,
        area,
        Some(pick4(
            ctx.locale,
            "卡牌检视器",
            "卡牌檢視器",
            "Card Inspector",
            "カード詳細",
        )),
        false,
        ctx.theme,
    );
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
    hits: &mut BattlefieldHitMap,
) {
    let hand = &ctx.state.player(ctx.viewer).hand;
    let title = format!(
        "{} ({})  {}",
        pick4(ctx.locale, "手牌", "手牌", "Hand", "手札"),
        hand.len(),
        if let Some(PendingEffect::ChooseDiscardCards { remaining, .. }) =
            ctx.state.pending_stack.last()
        {
            format!(
                "[{} {remaining}]",
                pick4(ctx.locale, "选择弃牌", "選擇棄牌", "Discard", "捨札選択")
            )
        } else {
            String::new()
        }
    );

    let inner = render_panel(buf, area, Some(&title), true, ctx.theme);
    if inner.width < 8 || inner.height == 0 {
        return;
    }
    if hand.is_empty() {
        draw_centered_text(
            buf,
            inner,
            inner.y,
            pick4(
                ctx.locale,
                "手牌已空",
                "手牌已空",
                "No cards in hand",
                "手札なし",
            ),
            Style::default()
                .fg(ctx.theme.text_dim)
                .bg(ctx.theme.panel_bg),
        );
        return;
    }

    let slot_w = if inner.width >= 120 { 16u16 } else { 13u16 };
    let visible = ((inner.width + 1) / (slot_w + 1)).max(1) as usize;
    let mut scroll = ctx.hand_scroll.min(hand.len().saturating_sub(visible));
    let clamped_cursor = ctx.hand_cursor.min(hand.len().saturating_sub(1));
    if clamped_cursor < scroll {
        scroll = clamped_cursor;
    } else if clamped_cursor >= scroll + visible {
        scroll = (clamped_cursor + 1).saturating_sub(visible);
    }

    let mut x = inner.x;
    for (vis_idx, inst) in hand.iter().enumerate().skip(scroll).take(visible) {
        if x + 6 > inner.x + inner.width {
            break;
        }
        let w = slot_w.min((inner.x + inner.width).saturating_sub(x));
        let card_rect = Rect::new(x, inner.y, w, inner.height);
        hits.hand_slots.push((card_rect, vis_idx));

        let selected = vis_idx == ctx.hand_cursor;
        let def = ctx.data.catalog.get(inst.def_id);
        let playable = is_hand_card_playable(ctx.state, ctx.viewer, inst, def, &ctx.data.catalog);

        let bg = if selected {
            ctx.theme.select_bg
        } else {
            ctx.theme.panel_bg_alt
        };
        let fg = if !playable {
            ctx.theme.text_dim
        } else if def.is_some_and(|d| d.is_hero) {
            ctx.theme.hero_gold
        } else if selected {
            ctx.theme.select_fg
        } else {
            ctx.theme.text
        };

        fill_rect(buf, card_rect, Style::default().fg(fg).bg(bg));

        let name = ctx.data.card_name_by_id(ctx.locale, inst.def_id);
        let top = match def {
            Some(d) if d.is_hero => format!("★{} {}", d.base_strength, row_short(d)),
            Some(d) if d.is_unit() => {
                format!(
                    "{}{} {}",
                    d.base_strength,
                    ability_short_badge(d),
                    row_short(d)
                )
            }
            Some(d) => format!("[{}]", ability_short_badge(d)),
            None => "?".into(),
        };

        let marker = if selected { "▸" } else { " " };
        if card_rect.height >= 2 {
            draw_text_clipped(
                buf,
                card_rect,
                card_rect.x,
                card_rect.y,
                &format!("{marker}{top}"),
                Style::default().fg(fg).bg(bg).add_modifier(Modifier::BOLD),
            );
            draw_text_clipped(
                buf,
                card_rect,
                card_rect.x + 1,
                card_rect.y + 1,
                &truncate_ellipsis(&name, card_rect.width.saturating_sub(1) as usize),
                Style::default().fg(fg).bg(bg),
            );
            if card_rect.height >= 3 && !playable {
                draw_text_clipped(
                    buf,
                    card_rect,
                    card_rect.x + 1,
                    card_rect.y + 2,
                    pick4(ctx.locale, "不可打出", "不可打出", "Locked", "使用不可"),
                    Style::default().fg(ctx.theme.debuff_red).bg(bg),
                );
            }
        } else {
            draw_text_clipped(
                buf,
                card_rect,
                card_rect.x,
                card_rect.y,
                &format!("{marker}{top} {name}"),
                Style::default().fg(fg).bg(bg),
            );
        }

        x = x.saturating_add(w + 1);
    }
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
        Some(InspectedCard::Leader(side)) => {
            let lid = ctx.state.player(side).leader;
            (ctx.data.catalog.get(lid), None)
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
        Some(PendingEffect::ChooseDiscardCards { side, .. }) if *side == viewer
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

fn row_short(def: &CardDef) -> &'static str {
    if def.is_agile() {
        "C/R"
    } else {
        match def.rows.first() {
            Some(CombatRow::Close) => "C",
            Some(CombatRow::Ranged) => "R",
            Some(CombatRow::Siege) => "S",
            None => "SP",
        }
    }
}

pub fn ability_short_badge(def: &CardDef) -> &'static str {
    let Some(ab) = def
        .abilities
        .iter()
        .find(|a| !matches!(a, CardAbility::Agile))
        .or_else(|| def.abilities.first())
    else {
        return "";
    };
    match ab {
        CardAbility::Spy => "[S]",
        CardAbility::Medic => "[M]",
        CardAbility::TightBond(_) => "[B]",
        CardAbility::MoraleBoost => "[+]",
        CardAbility::Muster(_) => "[»]",
        CardAbility::ScorchGlobal | CardAbility::ScorchRow(_) => "[!]",
        CardAbility::UnitHorn | CardAbility::RowHorn => "[2x]",
        CardAbility::UnitMardroeme | CardAbility::RowMardroeme => "[MR]",
        CardAbility::Decoy => "[DC]",
        CardAbility::Avenger(_) => "[AV]",
        CardAbility::Berserker(_) => "[BK]",
        CardAbility::Weather(_) => "[WT]",
        CardAbility::Agile => "[AG]",
        CardAbility::Leader(_) => "[LD]",
    }
}
