// SPDX-License-Identifier: GPL-3.0-only
//! ⑨ Replays Library & Graphical Post-Match Macro Coach (`app/replays.rs`):
//! - Loads all `replays/*.json` via `Storage::load_all_replays`
//! - Interactive `gwt_core::ReplayPlayer` scrubber syncing the 6-row battlefield & both hands per ply
//! - Non-blocking background `CoachScanJob` (`gwt_ai::scan_decisions_coach_with_progress`) w/ live progress bar
//! - Displays Win-Probability sparkline curve (`▁▂▃▄▅▆▇█`), P1/P2 Accuracy, localized Best..Blunder ratings,
//!   ΔWP / ΔCA, Actual vs Recommended move, Top-K `multi_pv` candidates, and all 6 Gwent macro blunder tags
//!   (STRICTLY ZERO `{:#?}` debug dumps!).

use crate::data::{Data, Locale, coach_rating_label, coach_tag_label, pick4};
use crate::gwi_client::CoachScanJob;
use crate::input::{InputAction, PromptGlyphs};
use crate::storage::Storage;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{
    draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, truncate_ellipsis, wrap_text_width,
};
use gwt_ai::{CoachMoveFeedback, CoachRating, CoachReport};
use gwt_core::{CombatRow, MatchOutcome, PlayerAction, ReplayPlayer, ReplayRecord, Side};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
};

#[derive(Debug, Default, Clone)]
pub struct ReplaysHits {
    pub list_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
    pub timeline_rect: Option<HitRect>,
}

pub enum ReplaysEvent {
    Close,
    LaunchWhatIf {
        record: Box<ReplayRecord>,
        target_ply: u32,
        override_action: Option<PlayerAction>,
        action_label: String,
    },
}

pub struct ActiveReplayView {
    pub file_rel: String,
    pub player: ReplayPlayer,
    pub scan_job: Option<CoachScanJob>,
    pub report: Option<CoachReport>,
    pub scan_error: Option<String>,
}

#[derive(Default)]
pub struct ReplaysCoachState {
    pub entries: Vec<(String, ReplayRecord)>,
    pub cursor: usize,
    pub scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub active: Option<ActiveReplayView>,
    pub notice: Option<String>,
    pub hits: ReplaysHits,
}

impl ReplaysCoachState {
    pub fn refresh(&mut self, storage: &Storage) {
        self.entries = storage.load_all_replays();
        if self.entries.is_empty() {
            self.cursor = 0;
            self.scroll = 0;
        } else if self.cursor >= self.entries.len() {
            self.cursor = self.entries.len() - 1;
        }
    }

    pub fn tick(&mut self) {
        if let Some(view) = &mut self.active
            && let Some(job) = &view.scan_job
            && let Some(res) = job.try_poll()
        {
            view.scan_job = None;
            match res {
                Ok(report) => {
                    view.report = Some(report);
                    view.scan_error = None;
                }
                Err(err) => {
                    view.scan_error = Some(err);
                }
            }
        }
    }

    fn open_selected(&mut self, data: &Data) {
        let Some((rel, rec)) = self.entries.get(self.cursor).cloned() else {
            return;
        };
        match ReplayPlayer::new(rec.clone(), &data.catalog) {
            Ok(player) => {
                let job = CoachScanJob::spawn(rec, data.catalog.clone(), 2026);
                self.active = Some(ActiveReplayView {
                    file_rel: rel,
                    player,
                    scan_job: Some(job),
                    report: None,
                    scan_error: None,
                });
                self.button_cursor = 0;
                self.notice = None;
            }
            Err(err) => {
                self.notice = Some(format!("Replay verify failed: {err}"));
            }
        }
    }

    pub fn build_what_if_event(&self, data: &Data, locale: Locale) -> Option<ReplaysEvent> {
        let view = self.active.as_ref()?;
        let steps = &view.player.record().steps;
        if steps.is_empty() {
            return None;
        }
        let cur = view.player.cursor();
        let state = view.player.state();
        if let Some(report) = &view.report
            && let Some(fb) = report
                .moves
                .iter()
                .find(|m| m.ply as usize == cur)
                .or_else(|| report.moves.get(cur.saturating_sub(1)))
        {
            let label = data.format_action(fb.recommended_action, state, locale);
            return Some(ReplaysEvent::LaunchWhatIf {
                record: Box::new(view.player.record().clone()),
                target_ply: fb.ply,
                override_action: Some(fb.recommended_action),
                action_label: label,
            });
        }
        let step = steps.get(cur).or_else(|| steps.last())?;
        Some(ReplaysEvent::LaunchWhatIf {
            record: Box::new(view.player.record().clone()),
            target_ply: step.ply,
            override_action: None,
            action_label: pick4(locale, "自由接管", "自由接管", "Take Over", "自由操作").to_owned(),
        })
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        data: &Data,
        storage: &Storage,
        locale: Locale,
    ) -> Option<ReplaysEvent> {
        if let Some(view) = &mut self.active {
            let total = view.player.total_steps();
            match action {
                InputAction::MoveLeft => {
                    let prev = view.player.cursor().saturating_sub(1);
                    let _ = view.player.seek(prev, &data.catalog);
                }
                InputAction::MoveRight => {
                    let next = (view.player.cursor() + 1).min(total);
                    let _ = view.player.seek(next, &data.catalog);
                }
                InputAction::PagePrev => {
                    let prev = view.player.cursor().saturating_sub(5);
                    let _ = view.player.seek(prev, &data.catalog);
                }
                InputAction::PageNext => {
                    let next = (view.player.cursor() + 5).min(total);
                    let _ = view.player.seek(next, &data.catalog);
                }
                InputAction::MoveUp => {
                    self.button_cursor = (self.button_cursor + 4) % 5;
                }
                InputAction::MoveDown => {
                    self.button_cursor = (self.button_cursor + 1) % 5;
                }
                InputAction::Confirm => match self.button_cursor {
                    0 => {
                        let prev = view.player.cursor().saturating_sub(1);
                        let _ = view.player.seek(prev, &data.catalog);
                    }
                    1 => {
                        let next = (view.player.cursor() + 1).min(total);
                        let _ = view.player.seek(next, &data.catalog);
                    }
                    2 => {
                        return self.build_what_if_event(data, locale);
                    }
                    3 => {
                        let _ = view.player.seek(0, &data.catalog);
                    }
                    _ => {
                        if let Some(job) = &view.scan_job {
                            job.cancel();
                        }
                        self.active = None;
                    }
                },
                InputAction::Cancel | InputAction::Quit => {
                    if let Some(job) = &view.scan_job {
                        job.cancel();
                    }
                    self.active = None;
                }
                _ => {}
            }
            return None;
        }

        let len = self.entries.len();
        match action {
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
            InputAction::PagePrev => {
                self.cursor = self.cursor.saturating_sub(8);
            }
            InputAction::PageNext => {
                if len > 0 {
                    self.cursor = (self.cursor + 8).min(len - 1);
                }
            }
            InputAction::MoveLeft if self.focus_buttons => {
                self.button_cursor = (self.button_cursor + 2) % 3;
            }
            InputAction::MoveRight if self.focus_buttons => {
                self.button_cursor = (self.button_cursor + 1) % 3;
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    match self.button_cursor {
                        0 => self.open_selected(data),
                        1 => self.refresh(storage),
                        _ => return Some(ReplaysEvent::Close),
                    }
                } else {
                    self.open_selected(data);
                }
            }
            InputAction::Cancel | InputAction::Quit => return Some(ReplaysEvent::Close),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        if self.active.is_some() {
            if let Some(i) = hover_index(&self.hits.button_rects, pos) {
                self.button_cursor = i;
            }
            return;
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

    pub fn handle_click(
        &mut self,
        pos: Position,
        data: &Data,
        storage: &Storage,
        locale: Locale,
    ) -> Option<ReplaysEvent> {
        if let Some(view) = &mut self.active {
            if let Some(tr) = self.hits.timeline_rect
                && tr.contains(pos)
                && tr.width > 1
            {
                let total = view.player.total_steps();
                let rel = usize::from(pos.x.saturating_sub(tr.x));
                let target = (rel * total) / usize::from(tr.width - 1);
                let _ = view.player.seek(target.min(total), &data.catalog);
                return None;
            }
            if let Some(i) = hover_index(&self.hits.button_rects, pos) {
                self.button_cursor = i;
                return self.handle_action(InputAction::Confirm, data, storage, locale);
            }
            return None;
        }
        if let Some(idx) = self
            .hits
            .list_rows
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            let already_focused = !self.focus_buttons && self.cursor == idx;
            self.cursor = idx;
            self.focus_buttons = false;
            if already_focused {
                self.open_selected(data);
            }
            return None;
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            match i {
                0 => self.open_selected(data),
                1 => self.refresh(storage),
                _ => return Some(ReplaysEvent::Close),
            }
        }
        None
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = ReplaysHits::default();
        fill_rect(
            frame.buffer_mut(),
            area,
            Style::default().fg(theme.text).bg(theme.bg),
        );

        if self.active.is_some() {
            self.render_coach_scrubber(frame, area, data, locale, theme, glyphs);
        } else {
            self.render_library(frame, area, locale, theme, glyphs);
        }
    }

    fn render_library(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(12),
                Constraint::Length(3),
            ])
            .split(area);

        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} ({})",
                pick4(
                    locale,
                    "录像馆与赛后宏观 Coach",
                    "錄像館與賽後宏觀 Coach",
                    "Replays & Post-Match Coach",
                    "リプレイ＆試合後コーチ"
                ),
                self.entries.len()
            )),
            false,
            theme,
        );
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            self.notice.as_deref().unwrap_or(pick4(
                locale,
                "选择任意录像进入逐手复盘 + 后台宏观 Coach 胜率曲线与 6 大失误诊断",
                "選擇任意錄像進入逐手復盤 + 後台宏觀 Coach 勝率曲線與 6 大失誤診斷",
                "Select a saved replay for ply-by-ply board scrub + async Macro Coach analysis",
                "リプレイを選択して盤面再生＆非同期マクロコーチ分析を開始",
            )),
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );

        let inner = render_panel(
            frame.buffer_mut(),
            outer[1],
            Some("replays/*.json"),
            !self.focus_buttons,
            theme,
        );
        let vis = inner.height as usize;
        let buf = frame.buffer_mut();
        if self.entries.is_empty() {
            draw_centered_text(
                buf,
                inner,
                inner.y + inner.height / 2,
                pick4(
                    locale,
                    "暂无已保存录像 — 请先完成一场对局并在暂停/结算菜单点击「保存录像」",
                    "暫無已保存錄像 — 請先完成一場對局並在暫停/結算選單點擊「保存錄像」",
                    "No replays saved yet — save any match from Pause or Match Result",
                    "保存済みリプレイがありません — 対局中または終了画面から保存してください",
                ),
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
        } else if vis > 0 {
            if self.cursor >= self.entries.len() {
                self.cursor = self.entries.len() - 1;
            }
            if self.cursor < self.scroll {
                self.scroll = self.cursor;
            } else if self.cursor >= self.scroll + vis {
                self.scroll = self.cursor + 1 - vis;
            }
            for row in 0..vis {
                let idx = self.scroll + row;
                let Some((rel, rec)) = self.entries.get(idx) else {
                    break;
                };
                let y = inner.y + row as u16;
                let r = Rect::new(inner.x, y, inner.width, 1);
                let sel = !self.focus_buttons && idx == self.cursor;
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let out_lbl = match rec.final_outcome {
                    Some(MatchOutcome::Winner(Side::P1)) => "P1 WIN",
                    Some(MatchOutcome::Winner(Side::P2)) => "P2 WIN",
                    Some(MatchOutcome::Draw) => "DRAW",
                    None => "IN-PROG",
                };
                let prefix = if sel { "▸ " } else { "  " };
                let label = if rec.metadata.label.is_empty() {
                    rel.as_str()
                } else {
                    rec.metadata.label.as_str()
                };
                let left = format!(
                    "{prefix}{label} [{}] ({} plies)",
                    rec.metadata.mode,
                    rec.steps.len()
                );
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &left,
                    st,
                    out_lbl,
                    Style::default().fg(theme.hero_gold).bg(if sel {
                        theme.select_bg
                    } else {
                        theme.panel_bg
                    }),
                );
                self.hits.list_rows.push((r, idx));
            }
        }

        let b0 = pick4(
            locale,
            "[Enter] 打开复盘 & Coach",
            "[Enter] 打開復盤 & Coach",
            "[Enter] Open & Coach",
            "[Enter] 分析開始",
        );
        let b1 = pick4(locale, "刷新列表", "刷新列表", "Refresh", "更新");
        let b2 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold).enabled(!self.entries.is_empty()),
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

    fn render_coach_scrubber(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let Some(view) = &self.active else {
            return;
        };

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(14),
                Constraint::Length(3),
            ])
            .split(area);

        let cur = view.player.cursor();
        let total = view.player.total_steps();
        let state = view.player.state();
        let scores = state.scores(&data.catalog);

        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} — Ply {cur}/{total} | R{} | P1 {} vs {} P2",
                view.file_rel,
                state.round,
                scores.side_total(Side::P1),
                scores.side_total(Side::P2)
            )),
            false,
            theme,
        );
        let prog_bar = format_progress_bar(cur, total.max(1), 24);
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            &format!("[←/→] Step  [PgUp/PgDn] +/-5  {prog_bar}"),
            Style::default().fg(theme.accent).bg(theme.panel_bg),
        );
        self.hits.timeline_rect = Some(Rect::new(top.x, top.y, top.width, 1));

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(outer[1]);

        // Left: Live synchronized 6-row battlefield + both hands (replay view shows both hands legally!)
        let left_inner = render_panel(
            frame.buffer_mut(),
            cols[0],
            Some(pick4(
                locale,
                "同步 6 排棋盘与双方手牌",
                "同步 6 排棋盤與雙方手牌",
                "Synced 6-Row Board & Hands",
                "同期6列盤面・双方手札",
            )),
            false,
            theme,
        );
        let buf = frame.buffer_mut();
        let mut y = left_inner.y;
        let max_y = left_inner.y + left_inner.height;

        // P2 hand summary
        if y < max_y {
            let p2_hand: Vec<String> = state
                .player(Side::P2)
                .hand
                .iter()
                .map(|c| data.card_name_by_id(locale, c.def_id))
                .collect();
            draw_text_clipped(
                buf,
                left_inner,
                left_inner.x,
                y,
                &format!("P2 Hand ({}): {}", p2_hand.len(), p2_hand.join(", ")),
                Style::default().fg(theme.p2_accent).bg(theme.panel_bg),
            );
            y += 1;
        }

        // 6 symmetric combat rows
        let rows_order = [
            (Side::P2, CombatRow::Siege, "P2 S"),
            (Side::P2, CombatRow::Ranged, "P2 R"),
            (Side::P2, CombatRow::Close, "P2 C"),
            (Side::P1, CombatRow::Close, "P1 C"),
            (Side::P1, CombatRow::Ranged, "P1 R"),
            (Side::P1, CombatRow::Siege, "P1 S"),
        ];
        for (idx, (side, row, tag)) in rows_order.iter().enumerate() {
            if idx == 3 && y < max_y {
                let w_str: Vec<String> = state
                    .board
                    .weather
                    .iter()
                    .map(|w| data.weather_name(locale, w.kind))
                    .collect();
                let w_line = if w_str.is_empty() {
                    "─── Weather: Clear ───".to_string()
                } else {
                    format!("─── Weather: {} ───", w_str.join(" / "))
                };
                draw_centered_text(
                    buf,
                    left_inner,
                    y,
                    &w_line,
                    Style::default()
                        .fg(theme.weather_frost)
                        .bg(theme.panel_bg_alt),
                );
                y += 1;
            }
            if y >= max_y.saturating_sub(2) {
                break;
            }
            let rsum = scores.row(*side, *row);
            let units_txt: Vec<String> = rsum
                .cards
                .iter()
                .map(|b| {
                    format!(
                        "{}({})",
                        truncate_ellipsis(&data.card_name_by_id(locale, b.def_id), 10),
                        b.final_strength
                    )
                })
                .collect();
            let line = format!("[{tag} {:>3}] {}", rsum.total, units_txt.join(" "));
            draw_text_clipped(
                buf,
                left_inner,
                left_inner.x,
                y,
                &line,
                Style::default()
                    .fg(if *side == Side::P1 {
                        theme.p1_accent
                    } else {
                        theme.p2_accent
                    })
                    .bg(if idx % 2 == 0 {
                        theme.board_mat
                    } else {
                        theme.board_mat_alt
                    }),
            );
            y += 1;
        }

        // P1 hand summary
        if y < max_y {
            let p1_hand: Vec<String> = state
                .player(Side::P1)
                .hand
                .iter()
                .map(|c| data.card_name_by_id(locale, c.def_id))
                .collect();
            draw_text_clipped(
                buf,
                left_inner,
                left_inner.x,
                y,
                &format!("P1 Hand ({}): {}", p1_hand.len(), p1_hand.join(", ")),
                Style::default().fg(theme.p1_accent).bg(theme.panel_bg),
            );
            y += 1;
        }

        // Current ply played move summary (never Debug `{:#?}`!)
        if y < max_y {
            let move_line = if let Some(step) = view.player.record().steps.get(cur) {
                format!(
                    "Next Ply #{}: {:?} -> {}",
                    step.ply,
                    step.actor,
                    data.format_action(step.action, state, locale)
                )
            } else {
                pick4(
                    locale,
                    "已抵达终局状态",
                    "已抵達終局狀態",
                    "End of replay reached",
                    "リプレイ終端",
                )
                .to_string()
            };
            draw_text_clipped(
                buf,
                left_inner,
                left_inner.x,
                y,
                &move_line,
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }

        // Right: Graphical Macro Coach Report
        let right_inner = render_panel_styled(
            frame.buffer_mut(),
            cols[1],
            Some(pick4(
                locale,
                "宏观 Coach 复盘分析",
                "宏觀 Coach 復盤分析",
                "Graphical Macro Coach",
                "マクロコーチ分析",
            )),
            theme.panel_bg,
            theme.border_focus,
            true,
            theme,
        );
        let buf = frame.buffer_mut();
        let mut cy = right_inner.y;
        let cmax = right_inner.y + right_inner.height;

        if let Some(job) = &view.scan_job {
            let (done, tot) = job.progress();
            let bar = format_progress_bar(done, tot.max(1), 22);
            draw_centered_text(
                buf,
                right_inner,
                cy + 2,
                &format!(
                    "{} {done}/{tot}  {bar}",
                    pick4(
                        locale,
                        "后台宏观扫描中",
                        "後台宏觀掃描中",
                        "Coach Scanning",
                        "コーチ分析中"
                    )
                ),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        } else if let Some(err) = &view.scan_error {
            draw_text_clipped(
                buf,
                right_inner,
                right_inner.x,
                cy,
                &format!("Coach error: {err}"),
                Style::default().fg(theme.debuff_red).bg(theme.panel_bg),
            );
        } else if let Some(report) = &view.report {
            // 1. P1 / P2 accuracy header
            if cy < cmax {
                draw_text_clipped(
                    buf,
                    right_inner,
                    right_inner.x,
                    cy,
                    &format!(
                        "Accuracy: P1 {:.1}% | P2 {:.1}% ({} moves)",
                        report.p1_accuracy,
                        report.p2_accuracy,
                        report.moves.len()
                    ),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                cy += 1;
            }
            // 2. Win-probability sparkline curve (`▁▂▃▄▅▆▇█`)
            if cy < cmax {
                let curve =
                    build_wp_sparkline(&report.moves, right_inner.width.saturating_sub(6) as usize);
                draw_text_clipped(
                    buf,
                    right_inner,
                    right_inner.x,
                    cy,
                    &format!("WP: {curve}"),
                    Style::default().fg(theme.buff_green).bg(theme.panel_bg),
                );
                cy += 2;
            }
            // 3. Current ply Coach feedback
            let ply_feedback = report
                .moves
                .iter()
                .find(|m| m.ply as usize == cur)
                .or_else(|| report.moves.get(cur.saturating_sub(1)));
            if let Some(fb) = ply_feedback {
                let r_col = rating_color(fb.rating, theme);
                let rating_txt = coach_rating_label(fb.rating, locale);
                if cy < cmax {
                    draw_text_clipped(
                        buf,
                        right_inner,
                        right_inner.x,
                        cy,
                        &format!(
                            "Ply #{} ({:?} R{}) — {rating_txt}",
                            fb.ply, fb.side, fb.round
                        ),
                        Style::default()
                            .fg(r_col)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    cy += 1;
                }
                if cy < cmax {
                    draw_text_clipped(
                        buf,
                        right_inner,
                        right_inner.x,
                        cy,
                        &format!(
                            "WP: {:.1}% -> Best {:.1}% (ΔWP -{:.1}%, ΔCA {:+.2})",
                            fb.played_win_prob * 100.0,
                            fb.best_win_prob * 100.0,
                            fb.wp_loss * 100.0,
                            -fb.ca_loss
                        ),
                        Style::default().fg(theme.text).bg(theme.panel_bg),
                    );
                    cy += 1;
                }
                if cy < cmax {
                    draw_text_clipped(
                        buf,
                        right_inner,
                        right_inner.x,
                        cy,
                        &format!(
                            "{}: {}",
                            pick4(locale, "实战着法", "實戰著法", "Played", "実戦手"),
                            data.format_action(fb.played_action, state, locale)
                        ),
                        Style::default().fg(theme.text).bg(theme.panel_bg),
                    );
                    cy += 1;
                }
                if cy < cmax {
                    draw_text_clipped(
                        buf,
                        right_inner,
                        right_inner.x,
                        cy,
                        &format!(
                            "{}: {}",
                            pick4(locale, "Coach 推荐", "Coach 推薦", "Recommended", "推奨手"),
                            data.format_action(fb.recommended_action, state, locale)
                        ),
                        Style::default()
                            .fg(theme.buff_green)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    cy += 1;
                }
                // 6 Gwent macro blunder diagnosis tags
                if !fb.tags.is_empty() && cy < cmax {
                    let tags_str: Vec<&str> = fb
                        .tags
                        .iter()
                        .map(|&t| coach_tag_label(t, locale))
                        .collect();
                    for line in wrap_text_width(
                        &format!(
                            "{}: {}",
                            pick4(locale, "宏观诊断", "宏觀診斷", "Tags", "診断"),
                            tags_str.join(" | ")
                        ),
                        right_inner.width as usize,
                    ) {
                        if cy >= cmax {
                            break;
                        }
                        draw_text_clipped(
                            buf,
                            right_inner,
                            right_inner.x,
                            cy,
                            &line,
                            Style::default().fg(theme.debuff_red).bg(theme.panel_bg),
                        );
                        cy += 1;
                    }
                }
                // Top-K Multi-PV candidates
                if !fb.top_candidates.is_empty() && cy + 1 < cmax {
                    cy += 1;
                    draw_text_clipped(
                        buf,
                        right_inner,
                        right_inner.x,
                        cy,
                        "Top-K Multi-PV:",
                        Style::default()
                            .fg(theme.accent)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    cy += 1;
                    for (ci, cand) in fb.top_candidates.iter().take(4).enumerate() {
                        if cy >= cmax {
                            break;
                        }
                        draw_text_clipped(
                            buf,
                            right_inner,
                            right_inner.x,
                            cy,
                            &format!(
                                " #{}: {} ({:.0}% WP, CA {:+.1})",
                                ci + 1,
                                data.format_action(cand.action, state, locale),
                                cand.win_prob * 100.0,
                                cand.expected_ca
                            ),
                            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                        );
                        cy += 1;
                    }
                }
            }
        }

        let b0 = pick4(locale, "[←] 上手", "[←] 上手", "[←] Prev", "[←] 前手");
        let b1 = pick4(locale, "[→] 下手", "[→] 下手", "[→] Next", "[→] 次手");
        let b2 = pick4(
            locale,
            "[W] 试演推荐手",
            "[W] 試演推薦手",
            "[W] What-If",
            "[W] 推奨手試演",
        );
        let b3 = pick4(locale, "回开局", "回開局", "Ply 0", "最初");
        let b4 = pick4(
            locale,
            "[Esc] 列表",
            "[Esc] 列表",
            "[Esc] List",
            "[Esc] 一覧",
        );
        let specs = [
            ButtonSpec::new(b0, theme.accent),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.buff_green).enabled(total > 0),
            ButtonSpec::new(b3, theme.hero_gold),
            ButtonSpec::new(b4, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor.min(4),
            true,
            ButtonOrientation::Horizontal,
            1,
            theme,
            glyphs,
        );
    }
}

fn build_wp_sparkline(moves: &[CoachMoveFeedback], max_cols: usize) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if moves.is_empty() || max_cols == 0 {
        return "-".into();
    }
    let step = (moves.len() / max_cols).max(1);
    let mut out = String::new();
    for fb in moves.iter().step_by(step).take(max_cols) {
        let p1_wp = match fb.side {
            Side::P1 => fb.played_win_prob,
            Side::P2 => 1.0 - fb.played_win_prob,
        };
        let idx = ((p1_wp.clamp(0.0, 1.0) * 7.0).round() as usize).min(7);
        out.push(BARS[idx]);
    }
    out
}

const fn rating_color(rating: CoachRating, theme: &ThemePalette) -> Color {
    match rating {
        CoachRating::Best => theme.buff_green,
        CoachRating::Good => theme.accent,
        CoachRating::Inaccuracy => theme.hero_gold,
        CoachRating::Mistake | CoachRating::Blunder => theme.debuff_red,
    }
}
