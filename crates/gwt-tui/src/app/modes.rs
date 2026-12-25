// SPDX-License-Identifier: GPL-3.0-only
//! Wave 3 mode lobbies & editors:
//! - ④ 18 Official Tactical Puzzles Lobby (`PuzzlesLobbyState`)
//! - ⑤ 5-Lesson / 16-Drill Interactive Tutorials Lobby (`TutorialsLobbyState`)
//! - ⑥ Deterministic Daily Challenge Lobby (`DailyLobbyState` + pure-stdlib UTC `today_daily_date`)
//! - ⑦ Custom Puzzle Workshop (`WorkshopState`: edit `CustomPuzzle`, background `verify_puzzle_solvable`,
//!   `gwz1:` export + OSC 52 clipboard + paste import, save drafts to `progress.v1.json`)
//! - ⑧ 15-Milestone Achievements Wall (`AchievementsState`)

use crate::data::{Data, Locale, achievement_desc, achievement_title, pick4};
use crate::gwi_client::WorkshopVerifyJob;
use crate::input::{InputAction, PromptGlyphs};
use crate::renderer::halfblock::{GraphicsMode, render_portrait_box};
use crate::renderer::sprite_loader::Sprites;
use crate::storage::ProgressRecord;
use crate::theme::ThemePalette;
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{
    copy_to_clipboard, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, truncate_ellipsis, wrap_text_width,
};
use crossterm::event::{KeyCode, KeyEvent};
use gwt_ai::PuzzleSolution;
use gwt_core::{
    AchievementId, CombatRow, CustomPuzzle, DailyChallenge, DailyDate, Faction, MatchOutcome,
    MatchState, PuzzleDef, PuzzleGoal, Side, WORKSHOP_SCHEMA_VERSION, WeatherCard, WeatherKind,
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};
use std::time::{SystemTime, UNIX_EPOCH};

/// Pure-stdlib UTC Gregorian date from UNIX timestamp (Howard Hinnant civil-from-days).
pub fn civil_from_days(days_since_epoch: i64) -> DailyDate {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = (y + i64::from(m <= 2)).clamp(1, 9999) as u16;
    DailyDate::new(year, m as u8, d as u8).unwrap_or(DailyDate {
        year: 2026,
        month: 12,
        day: 21,
    })
}

#[derive(Debug, Default, Clone)]
pub struct ListHits {
    pub list_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

// ---------------------------------------------------------------------------
// ④ 18-Puzzle Lobby
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct PuzzlesLobbyState {
    pub cursor: usize,
    pub scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hits: ListHits,
}

pub enum LobbyChoice {
    Start(usize),
    Back,
}

impl PuzzlesLobbyState {
    pub fn handle_action(&mut self, action: InputAction, count: usize) -> Option<LobbyChoice> {
        match action {
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if count > 0 {
                    self.cursor = (self.cursor + count - 1) % count;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if count > 0 && self.cursor + 1 < count {
                        self.cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft | InputAction::MoveRight if self.focus_buttons => {
                self.button_cursor = 1 - self.button_cursor;
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    if self.button_cursor == 0 && count > 0 {
                        return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
                    }
                    return Some(LobbyChoice::Back);
                }
                if count > 0 {
                    return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
                }
            }
            InputAction::Cancel | InputAction::Quit => return Some(LobbyChoice::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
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

    pub fn handle_click(&mut self, pos: Position, count: usize) -> Option<LobbyChoice> {
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                let already_focused = !self.focus_buttons && self.cursor == idx;
                self.cursor = idx;
                self.focus_buttons = false;
                if already_focused {
                    return Some(LobbyChoice::Start(idx));
                }
                return None;
            }
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            if i == 0 && count > 0 {
                return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
            }
            return Some(LobbyChoice::Back);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        sprites: &Sprites,
        progress: &ProgressRecord,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = ListHits::default();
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

        let solved = data
            .puzzles
            .iter()
            .filter(|p| progress.solved_puzzles.contains(&p.id))
            .count();
        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} ({solved}/{})",
                pick4(
                    locale,
                    "官方精编战术残局",
                    "官方精編戰術殘局",
                    "Official Tactical Puzzles",
                    "公式戦術パズル"
                ),
                data.puzzles.len()
            )),
            false,
            theme,
        );
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            pick4(
                locale,
                "全关卡经求解器 100% 验题必胜 · 局内支持 [U] 撤回 / [R] 重置 / [H] 提示",
                "全關卡經求解器 100% 驗題必勝 · 局內支援 [U] 撤回 / [R] 重置 / [H] 提示",
                "All puzzles solver-verified · Supports [U] Undo / [R] Reset / [H] Hint",
                "全ステージ解検証済 · [U]戻す / [R]リセット / [H]ヒント対応",
            ),
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
            .split(outer[1]);

        let list_inner = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(pick4(
                locale,
                "关卡列表",
                "關卡列表",
                "Puzzle List",
                "パズル一覧",
            )),
            !self.focus_buttons,
            theme,
        );
        let vis = list_inner.height as usize;
        if !data.puzzles.is_empty() && vis > 0 {
            if self.cursor >= data.puzzles.len() {
                self.cursor = data.puzzles.len() - 1;
            }
            if self.cursor < self.scroll {
                self.scroll = self.cursor;
            } else if self.cursor >= self.scroll + vis {
                self.scroll = self.cursor + 1 - vis;
            }
            let buf = frame.buffer_mut();
            for row in 0..vis {
                let idx = self.scroll + row;
                let Some(p) = data.puzzles.get(idx) else {
                    break;
                };
                let y = list_inner.y + row as u16;
                let r = Rect::new(list_inner.x, y, list_inner.width, 1);
                let sel = !self.focus_buttons && idx == self.cursor;
                let done = progress.solved_puzzles.contains(&p.id);
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let mark = if done { "✓" } else { "·" };
                let prefix = if sel { "▸" } else { " " };
                let stars = "★".repeat(usize::from(p.difficulty.clamp(1, 4)));
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!(
                        "{prefix}{mark} #{:02} {}",
                        idx + 1,
                        data.tr(locale, &p.title_key)
                    ),
                    st,
                    &stars,
                    Style::default()
                        .fg(if done {
                            theme.buff_green
                        } else {
                            theme.hero_gold
                        })
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.list_rows.push((r, idx));
            }
        }

        let right_inner = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "残局简报",
                "殘局簡報",
                "Puzzle Briefing",
                "パズル詳細",
            )),
            false,
            theme,
        );
        if let Some(p) = data.puzzles.get(self.cursor) {
            let parts = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(7), Constraint::Min(6)])
                .split(right_inner);
            let buf = frame.buffer_mut();
            let p1_fac = p.initial_state.player(Side::P1).faction;
            let goal_txt = format_puzzle_goal(p.goal, locale);
            let mut y = parts[0].y;
            let max_y = parts[0].y + parts[0].height;
            draw_text_clipped(
                buf,
                parts[0],
                parts[0].x,
                y,
                data.tr(locale, &p.title_key),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            y += 1;
            draw_text_clipped(
                buf,
                parts[0],
                parts[0].x,
                y,
                &format!(
                    "{}: {goal_txt} | {}: {}",
                    pick4(locale, "目标", "目標", "Goal", "目標"),
                    pick4(locale, "阵营", "陣營", "Faction", "勢力"),
                    data.faction_name(locale, p1_fac)
                ),
                Style::default().fg(theme.accent).bg(theme.panel_bg),
            );
            y += 1;
            let desc = data.tr(locale, &p.description_key);
            for line in wrap_text_width(desc, parts[0].width as usize) {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    parts[0],
                    parts[0].x,
                    y,
                    &line,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
                y += 1;
            }
            let leader = p.initial_state.player(Side::P1).leader;
            if let Some(ld) = data.catalog.get(leader) {
                let (sp, _) = sprites.card_or_fallback(&ld.sprite_key, p1_fac);
                render_portrait_box(
                    buf,
                    parts[1],
                    sp,
                    p1_fac,
                    &data.card_name(locale, ld),
                    Some(p1_fac.code()),
                    graphics_mode,
                    theme,
                );
            }
        }

        let b0 = pick4(
            locale,
            "[Enter] 挑战残局",
            "[Enter] 挑戰殘局",
            "[Enter] Start Puzzle",
            "[Enter] 挑戦",
        );
        let b1 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold).enabled(!data.puzzles.is_empty()),
            ButtonSpec::new(b1, theme.border),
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

pub fn format_puzzle_goal(goal: PuzzleGoal, locale: Locale) -> String {
    match goal {
        PuzzleGoal::WinMatch => pick4(
            locale,
            "赢得整场对局",
            "贏得整場對局",
            "Win Match",
            "試合に勝利",
        )
        .into(),
        PuzzleGoal::WinCurrentRound => pick4(
            locale,
            "赢下当前小局",
            "贏下當前小局",
            "Win Round",
            "ラウンド勝利",
        )
        .into(),
        PuzzleGoal::ReachScoreAtLeast { target } => format!(
            "{} >= {target}",
            pick4(locale, "达成战力", "達成戰力", "Reach Strength", "戦力到達")
        ),
        PuzzleGoal::WinWithinPlies { max_plies } => format!(
            "{max_plies} {}",
            pick4(
                locale,
                "步内取胜",
                "步內取勝",
                "plies to win",
                "手以内に勝利"
            )
        ),
    }
}

// ---------------------------------------------------------------------------
// ⑤ 5-Lesson / 16-Drill Interactive Tutorials Lobby
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct TutorialsLobbyState {
    pub cursor: usize,
    pub scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hits: ListHits,
}

impl TutorialsLobbyState {
    pub fn handle_action(&mut self, action: InputAction, count: usize) -> Option<LobbyChoice> {
        match action {
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if count > 0 {
                    self.cursor = (self.cursor + count - 1) % count;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if count > 0 && self.cursor + 1 < count {
                        self.cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft | InputAction::MoveRight if self.focus_buttons => {
                self.button_cursor = 1 - self.button_cursor;
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    if self.button_cursor == 0 && count > 0 {
                        return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
                    }
                    return Some(LobbyChoice::Back);
                }
                if count > 0 {
                    return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
                }
            }
            InputAction::Cancel | InputAction::Quit => return Some(LobbyChoice::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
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

    pub fn handle_click(&mut self, pos: Position, count: usize) -> Option<LobbyChoice> {
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                let already_focused = !self.focus_buttons && self.cursor == idx;
                self.cursor = idx;
                self.focus_buttons = false;
                if already_focused {
                    return Some(LobbyChoice::Start(idx));
                }
                return None;
            }
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            if i == 0 && count > 0 {
                return Some(LobbyChoice::Start(self.cursor.min(count - 1)));
            }
            return Some(LobbyChoice::Back);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        sprites: &Sprites,
        progress: &ProgressRecord,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = ListHits::default();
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

        let done = data
            .tutorials
            .iter()
            .filter(|t| progress.completed_tutorials.contains(&t.id))
            .count();
        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} ({} {} / {done}/{})",
                pick4(
                    locale,
                    "昆特学院互动教程",
                    "昆特學院互動教程",
                    "Gwent Academy Tutorials",
                    "グウェント学院チュートリアル"
                ),
                data.tutorial_chapters.len(),
                pick4(locale, "课", "課", "Chapters", "章"),
                data.tutorials.len()
            )),
            false,
            theme,
        );
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            pick4(
                locale,
                "手把手实战引导 · 错招即时提示纠正 · 自动执行对手教学应手",
                "手把手實戰引導 · 錯招即時提示糾正 · 自動執行對手教學應手",
                "Step-by-step guided drills with friendly correction & scripted opponent followups",
                "ステップ別の実践演習 · ミス時の親切ガイド＆自動応手付き",
            ),
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(outer[1]);

        let list_inner = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(pick4(
                locale,
                "互动练习列表",
                "互動練習列表",
                "Tutorial Drills",
                "演習一覧",
            )),
            !self.focus_buttons,
            theme,
        );
        let vis = list_inner.height as usize;
        if !data.tutorials.is_empty() && vis > 0 {
            if self.cursor >= data.tutorials.len() {
                self.cursor = data.tutorials.len() - 1;
            }
            if self.cursor < self.scroll {
                self.scroll = self.cursor;
            } else if self.cursor >= self.scroll + vis {
                self.scroll = self.cursor + 1 - vis;
            }
            let buf = frame.buffer_mut();
            for row in 0..vis {
                let idx = self.scroll + row;
                let Some(t) = data.tutorials.get(idx) else {
                    break;
                };
                let y = list_inner.y + row as u16;
                let r = Rect::new(list_inner.x, y, list_inner.width, 1);
                let sel = !self.focus_buttons && idx == self.cursor;
                let completed = progress.completed_tutorials.contains(&t.id);
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let mark = if completed { "✓" } else { "·" };
                let prefix = if sel { "▸" } else { " " };
                let badge = format!("C{} ({}st)", t.chapter, t.steps.len());
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &format!("{prefix}{mark} {}", data.tr(locale, &t.title_key)),
                    st,
                    &badge,
                    Style::default()
                        .fg(if completed {
                            theme.buff_green
                        } else {
                            theme.accent
                        })
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.list_rows.push((r, idx));
            }
        }

        let right_inner = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "课程导读",
                "課程導讀",
                "Lesson Overview",
                "レッスン概要",
            )),
            false,
            theme,
        );
        if let Some(drill) = data.tutorials.get(self.cursor) {
            let parts = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(8), Constraint::Min(6)])
                .split(right_inner);
            let buf = frame.buffer_mut();
            let chapter_meta = data
                .tutorial_chapters
                .iter()
                .find(|c| c.chapter == drill.chapter);
            let chapter_title = chapter_meta
                .map(|c| data.tr(locale, &c.title_key))
                .unwrap_or("");
            let chapter_summary = chapter_meta
                .map(|c| data.tr(locale, &c.summary_key))
                .unwrap_or("");
            let mut y = parts[0].y;
            let max_y = parts[0].y + parts[0].height;
            if y < max_y {
                draw_text_clipped(
                    buf,
                    parts[0],
                    parts[0].x,
                    y,
                    &format!("Ch.{}: {chapter_title}", drill.chapter),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
            }
            if !chapter_summary.is_empty() {
                for line in wrap_text_width(chapter_summary, parts[0].width as usize)
                    .into_iter()
                    .take(2)
                {
                    if y >= max_y {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        parts[0],
                        parts[0].x,
                        y,
                        &line,
                        Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                    );
                    y += 1;
                }
            }
            for line in wrap_text_width(data.tr(locale, &drill.title_key), parts[0].width as usize)
            {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    parts[0],
                    parts[0].x,
                    y,
                    &line,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
                y += 1;
            }
            for line in
                wrap_text_width(data.tr(locale, &drill.summary_key), parts[0].width as usize)
            {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    parts[0],
                    parts[0].x,
                    y,
                    &line,
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                );
                y += 1;
            }
            let p1_fac = drill.initial_state.player(Side::P1).faction;
            let sp = sprites.faction_emblem(p1_fac);
            render_portrait_box(
                buf,
                parts[1],
                sp,
                p1_fac,
                &data.faction_name(locale, p1_fac),
                Some(p1_fac.code()),
                graphics_mode,
                theme,
            );
        }

        let b0 = pick4(
            locale,
            "[Enter] 开始练习",
            "[Enter] 開始練習",
            "[Enter] Start Drill",
            "[Enter] 演習開始",
        );
        let b1 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold).enabled(!data.tutorials.is_empty()),
            ButtonSpec::new(b1, theme.border),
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

// ---------------------------------------------------------------------------
// ⑥ Deterministic Daily Challenge Lobby
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct DailyLobbyState {
    pub day_offset: i64,
    pub button_cursor: usize,
    pub hits: ListHits,
}

pub enum DailyLobbyEvent {
    Start(DailyChallenge),
    Back,
}

impl DailyLobbyState {
    pub fn selected_date(&self) -> DailyDate {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let today_days = secs.div_euclid(86_400);
        civil_from_days(today_days + self.day_offset)
    }

    pub fn handle_action(&mut self, action: InputAction, data: &Data) -> Option<DailyLobbyEvent> {
        match action {
            InputAction::MoveLeft => {
                self.button_cursor = (self.button_cursor + 3) % 4;
            }
            InputAction::MoveRight => {
                self.button_cursor = (self.button_cursor + 1) % 4;
            }
            InputAction::PrevTab => self.day_offset -= 1,
            InputAction::NextTab => self.day_offset = (self.day_offset + 1).min(0),
            InputAction::Confirm => match self.button_cursor {
                0 => {
                    let date = self.selected_date();
                    if let Ok(ch) = DailyChallenge::generate(date, None, &data.world) {
                        return Some(DailyLobbyEvent::Start(ch));
                    }
                }
                1 => self.day_offset -= 1,
                2 => self.day_offset = (self.day_offset + 1).min(0),
                _ => return Some(DailyLobbyEvent::Back),
            },
            InputAction::Cancel | InputAction::Quit => return Some(DailyLobbyEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
        }
    }

    pub fn handle_click(&mut self, pos: Position, data: &Data) -> Option<DailyLobbyEvent> {
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            return self.handle_action(InputAction::Confirm, data);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        sprites: &Sprites,
        progress: &ProgressRecord,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = ListHits::default();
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

        let date = self.selected_date();
        let date_str = date.to_string();
        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} — {date_str}",
                pick4(
                    locale,
                    "每日确定性挑战",
                    "每日確定性挑戰",
                    "Daily Seeded Challenge",
                    "デイリーチャレンジ"
                )
            )),
            false,
            theme,
        );
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            &format!("Seed #{} (Mulberry32)", date.seed()),
            Style::default().fg(theme.accent).bg(theme.panel_bg),
        );

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(54), Constraint::Percentage(46)])
            .split(outer[1]);

        let left = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(pick4(
                locale,
                "今日对阵简报",
                "今日對陣簡報",
                "Matchup Briefing",
                "対戦詳細",
            )),
            true,
            theme,
        );
        let right = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "历史挑战记录",
                "歷史挑戰記錄",
                "Daily Score History",
                "挑戦履歴",
            )),
            false,
            theme,
        );

        let buf = frame.buffer_mut();
        if let Ok(ch) = DailyChallenge::generate(date, None, &data.world) {
            let p1_fac = ch.setup.decks[0].faction;
            let p2_fac = ch.setup.decks[1].faction;
            let opp_name = data
                .world
                .npc(&ch.opponent_id)
                .map(|n| data.tr(locale, &n.name_key))
                .unwrap_or(&ch.opponent_id);
            let best_txt = match progress.daily_scores.get(&date_str) {
                Some(sc) => {
                    let res = match sc.outcome {
                        MatchOutcome::Winner(Side::P1) => "WIN ✓",
                        MatchOutcome::Winner(Side::P2) => "LOSS",
                        MatchOutcome::Draw => "DRAW",
                    };
                    format!(
                        "{}: {res} ({} - {}, {} Rnds)",
                        pick4(locale, "当日最佳", "當日最佳", "Best", "ベスト"),
                        sc.p1_total_round_score,
                        sc.p2_total_round_score,
                        sc.rounds_won
                    )
                }
                None => pick4(
                    locale,
                    "当日尚未挑战",
                    "當日尚未挑戰",
                    "Not attempted yet",
                    "未挑戦",
                )
                .to_string(),
            };
            let parts = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(7), Constraint::Min(6)])
                .split(left);
            let lines = [
                format!("Date: {date_str} | Match Seed: #{}", ch.setup.seed),
                format!(
                    "P1: {} ({})",
                    data.faction_name(locale, p1_fac),
                    data.card_name_by_id(locale, ch.setup.decks[0].leader)
                ),
                format!(
                    "P2: {opp_name} — {} ({})",
                    data.faction_name(locale, p2_fac),
                    data.card_name_by_id(locale, ch.setup.decks[1].leader)
                ),
                best_txt,
            ];
            for (i, l) in lines.iter().enumerate() {
                if (i as u16) < parts[0].height {
                    draw_text_clipped(
                        buf,
                        parts[0],
                        parts[0].x,
                        parts[0].y + i as u16,
                        l,
                        Style::default()
                            .fg(if i == 3 { theme.hero_gold } else { theme.text })
                            .bg(theme.panel_bg),
                    );
                }
            }
            if let Some(ld) = data.catalog.get(ch.setup.decks[1].leader) {
                let (sp, _) = sprites.card_or_fallback(&ld.sprite_key, p2_fac);
                render_portrait_box(
                    buf,
                    parts[1],
                    sp,
                    p2_fac,
                    opp_name,
                    Some(p2_fac.code()),
                    graphics_mode,
                    theme,
                );
            }
        }

        // Right: recent daily history
        let mut y = right.y;
        let max_y = right.y + right.height;
        if progress.daily_scores.is_empty() {
            draw_centered_text(
                buf,
                right,
                right.y + right.height / 2,
                pick4(
                    locale,
                    "暂无每日挑战记录",
                    "暫無每日挑戰記錄",
                    "No daily records yet",
                    "記録なし",
                ),
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
        } else {
            for (d, sc) in progress.daily_scores.iter().rev() {
                if y >= max_y {
                    break;
                }
                let tag = match sc.outcome {
                    MatchOutcome::Winner(Side::P1) => "WIN",
                    MatchOutcome::Winner(Side::P2) => "LOSS",
                    MatchOutcome::Draw => "DRAW",
                };
                draw_row_with_right_badge(
                    buf,
                    Rect::new(right.x, y, right.width, 1),
                    right.x,
                    d,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                    &format!(
                        "{tag} {}-{}",
                        sc.p1_total_round_score, sc.p2_total_round_score
                    ),
                    Style::default()
                        .fg(if matches!(sc.outcome, MatchOutcome::Winner(Side::P1)) {
                            theme.buff_green
                        } else {
                            theme.debuff_red
                        })
                        .bg(theme.panel_bg),
                );
                y += 1;
            }
        }

        let b0 = pick4(
            locale,
            "[Enter] 开始今日挑战",
            "[Enter] 開始今日挑戰",
            "[Enter] Play Daily",
            "[Enter] 挑戦開始",
        );
        let b1 = pick4(
            locale,
            "[[] 前一天",
            "[[] 前一天",
            "[[] Prev Day",
            "[[] 前日",
        );
        let b2 = pick4(
            locale,
            "[]] 后一天",
            "[]] 後一天",
            "[]] Next Day",
            "[]] 翌日",
        );
        let b3 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.accent).enabled(self.day_offset < 0),
            ButtonSpec::new(b3, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }
}

// ---------------------------------------------------------------------------
// ⑦ Custom Puzzle Workshop (`CustomPuzzle`, `gwz1:`, OSC 52, `verify_puzzle_solvable`)
// ---------------------------------------------------------------------------

pub enum WorkshopEvent {
    PlayTest(PuzzleDef),
    SaveDraft(CustomPuzzle),
    Back,
}

#[derive(Debug, Default, Clone)]
pub struct WorkshopHits {
    pub param_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

pub struct WorkshopState {
    pub title: String,
    pub goal_idx: usize,
    pub goal_target: u32,
    pub p1_faction_idx: usize,
    pub p2_faction_idx: usize,
    pub weather_idx: usize,
    pub p1_hand_slugs: Vec<String>,
    pub p1_close_slugs: Vec<String>,
    pub p2_close_slugs: Vec<String>,
    pub cursor: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub import_mode: bool,
    pub import_buffer: String,
    pub verify_job: Option<WorkshopVerifyJob>,
    pub last_solution: Option<PuzzleSolution>,
    pub last_export_code: Option<String>,
    pub notice: Option<String>,
    pub hits: WorkshopHits,
}

const WORKSHOP_CARD_PALETTE: &[&str] = &[
    "blue_stripes_commando",
    "commanders_horn",
    "clear_weather",
    "scorch",
    "decoy",
    "geralt_of_rivia",
    "catapult",
    "villentretenmerth",
    "yennefer_of_vengerberg",
    "fiend",
    "werewolf",
    "griffin",
];

impl Default for WorkshopState {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkshopState {
    pub const ROW_COUNT: usize = 8;

    pub fn new() -> Self {
        Self {
            title: "Tavern Horn Finisher".into(),
            goal_idx: 0,
            goal_target: 24,
            p1_faction_idx: 0,
            p2_faction_idx: 3,
            weather_idx: 1, // Frost
            p1_hand_slugs: vec!["clear_weather".into(), "commanders_horn".into()],
            p1_close_slugs: vec![
                "blue_stripes_commando".into(),
                "blue_stripes_commando".into(),
            ],
            p2_close_slugs: vec!["fiend".into(), "werewolf".into(), "griffin".into()],
            cursor: 0,
            focus_buttons: false,
            button_cursor: 0,
            import_mode: false,
            import_buffer: String::new(),
            verify_job: None,
            last_solution: None,
            last_export_code: None,
            notice: None,
            hits: WorkshopHits::default(),
        }
    }

    pub fn tick(&mut self, locale: Locale) {
        if let Some(job) = &self.verify_job
            && let Some(sol) = job.try_poll()
        {
            self.verify_job = None;
            if sol.solvable {
                self.notice = Some(format!(
                    "{} ({} {}, {} nodes)",
                    pick4(
                        locale,
                        "验题通过：存在必胜解 ✓",
                        "驗題通過：存在必勝解 ✓",
                        "VERIFIED SOLVABLE ✓",
                        "解検証OK ✓"
                    ),
                    sol.winning_line.len(),
                    pick4(locale, "步", "步", "steps", "手"),
                    sol.nodes_explored
                ));
            } else {
                self.notice = Some(format!(
                    "{} ({} nodes)",
                    pick4(
                        locale,
                        "未在搜索预算内找到必胜解",
                        "未在搜索預算內找到必勝解",
                        "No forced win found within budget",
                        "必勝解なし"
                    ),
                    sol.nodes_explored
                ));
            }
            self.last_solution = Some(sol);
        }
    }

    pub fn build_custom_puzzle(&self, data: &Data) -> Result<CustomPuzzle, String> {
        let p1_fac = Faction::PLAYABLE[self.p1_faction_idx % Faction::PLAYABLE.len()];
        let p2_fac = Faction::PLAYABLE[self.p2_faction_idx % Faction::PLAYABLE.len()];
        let p1_leader = data
            .catalog
            .leaders_for_faction(p1_fac)
            .first()
            .map(|l| l.id)
            .ok_or("missing p1 leader")?;
        let p2_leader = data
            .catalog
            .leaders_for_faction(p2_fac)
            .first()
            .map(|l| l.id)
            .ok_or("missing p2 leader")?;

        let mut state = MatchState::new_sandbox(
            &data.catalog,
            [p1_fac, p2_fac],
            [p1_leader, p2_leader],
            Side::P1,
            20261221,
        )
        .map_err(|e| e.to_string())?;
        state.round = 3;
        state.player_mut(Side::P1).gems = 1;
        state.player_mut(Side::P2).gems = 1;
        state.player_mut(Side::P1).leader_used = true;
        state.player_mut(Side::P2).leader_used = true;
        state.player_mut(Side::P2).passed = true;

        let weather_opt = match self.weather_idx % 5 {
            1 => Some(WeatherKind::Frost),
            2 => Some(WeatherKind::Fog),
            3 => Some(WeatherKind::Rain),
            4 => Some(WeatherKind::SkelligeStorm),
            _ => None,
        };
        if let Some(wk) = weather_opt
            && let Some(wdef) = data.catalog.find_weather(wk)
        {
            let inst = state.alloc_instance(wdef.id);
            state.board.weather.push(WeatherCard {
                instance: inst,
                owner: Side::P2,
                kind: wk,
            });
        }

        for slug in &self.p1_hand_slugs {
            if let Some(def) = data.catalog.get_by_slug(slug) {
                let inst = state.alloc_instance(def.id);
                state.player_mut(Side::P1).hand.push(inst);
            }
        }
        for slug in &self.p1_close_slugs {
            if let Some(def) = data.catalog.get_by_slug(slug) {
                let inst = state.alloc_instance(def.id);
                state
                    .board
                    .row_mut(Side::P1, CombatRow::Close)
                    .units
                    .push(inst);
            }
        }
        for slug in &self.p2_close_slugs {
            if let Some(def) = data.catalog.get_by_slug(slug) {
                let inst = state.alloc_instance(def.id);
                state
                    .board
                    .row_mut(Side::P2, CombatRow::Close)
                    .units
                    .push(inst);
            }
        }

        let goal = match self.goal_idx % 3 {
            0 => PuzzleGoal::WinCurrentRound,
            1 => PuzzleGoal::WinMatch,
            _ => PuzzleGoal::ReachScoreAtLeast {
                target: self.goal_target,
            },
        };
        let cp = CustomPuzzle {
            schema_version: WORKSHOP_SCHEMA_VERSION,
            id: format!("custom_{}", crate::storage::timestamp()),
            title: self.title.clone(),
            author: "Player".into(),
            description: "Workshop custom tactical puzzle".into(),
            goal,
            player_side: Side::P1,
            initial_state: state,
            verified_solution: self
                .last_solution
                .as_ref()
                .filter(|s| s.solvable)
                .map(|s| s.winning_line.clone()),
        };
        cp.validate(&data.catalog).map_err(|e| e.to_string())?;
        Ok(cp)
    }

    pub fn load_from_custom(&mut self, cp: &CustomPuzzle, data: &Data) {
        self.title = cp.title.clone();
        self.goal_idx = match cp.goal {
            PuzzleGoal::WinCurrentRound => 0,
            PuzzleGoal::WinMatch => 1,
            PuzzleGoal::ReachScoreAtLeast { target } => {
                self.goal_target = target;
                2
            }
            PuzzleGoal::WinWithinPlies { .. } => 1,
        };
        let p1f = cp.initial_state.player(Side::P1).faction;
        let p2f = cp.initial_state.player(Side::P2).faction;
        self.p1_faction_idx = Faction::PLAYABLE
            .iter()
            .position(|&f| f == p1f)
            .unwrap_or(0);
        self.p2_faction_idx = Faction::PLAYABLE
            .iter()
            .position(|&f| f == p2f)
            .unwrap_or(3);
        self.weather_idx = match cp.initial_state.board.weather.first().map(|w| w.kind) {
            Some(WeatherKind::Frost) => 1,
            Some(WeatherKind::Fog) => 2,
            Some(WeatherKind::Rain) => 3,
            Some(WeatherKind::SkelligeStorm) => 4,
            _ => 0,
        };
        let slugs_of = |list: &[gwt_core::CardInstance]| -> Vec<String> {
            list.iter()
                .filter_map(|c| data.catalog.get(c.def_id).map(|d| d.slug.clone()))
                .collect()
        };
        self.p1_hand_slugs = slugs_of(&cp.initial_state.player(Side::P1).hand);
        self.p1_close_slugs =
            slugs_of(&cp.initial_state.board.row(Side::P1, CombatRow::Close).units);
        self.p2_close_slugs =
            slugs_of(&cp.initial_state.board.row(Side::P2, CombatRow::Close).units);
        self.last_solution = None;
    }

    pub fn handle_raw_key(&mut self, key: KeyEvent, data: &Data, locale: Locale) -> bool {
        if !self.import_mode {
            return false;
        }
        match key.code {
            KeyCode::Esc => {
                self.import_mode = false;
                self.import_buffer.clear();
            }
            KeyCode::Backspace => {
                self.import_buffer.pop();
            }
            KeyCode::Enter => {
                let code = self.import_buffer.trim().to_string();
                self.import_mode = false;
                self.import_buffer.clear();
                match CustomPuzzle::import_code(&code, &data.catalog) {
                    Ok(cp) => {
                        self.load_from_custom(&cp, data);
                        self.notice = Some(format!(
                            "{}: {}",
                            pick4(
                                locale,
                                "已导入 gwz1 残局",
                                "已匯入 gwz1 殘局",
                                "Imported gwz1 puzzle",
                                "gwz1インポート完了"
                            ),
                            cp.title
                        ));
                    }
                    Err(err) => {
                        self.notice = Some(format!("Import error: {err}"));
                    }
                }
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.import_buffer.push(c);
            }
            _ => {}
        }
        true
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        data: &Data,
        locale: Locale,
    ) -> Option<WorkshopEvent> {
        if self.import_mode {
            if action == InputAction::Cancel {
                self.import_mode = false;
                self.import_buffer.clear();
            }
            return None;
        }
        match action {
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else {
                    self.cursor = (self.cursor + Self::ROW_COUNT - 1) % Self::ROW_COUNT;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if self.cursor + 1 < Self::ROW_COUNT {
                        self.cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 5) % 6;
                } else {
                    self.step_row(self.cursor, false);
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 6;
                } else {
                    self.step_row(self.cursor, true);
                }
            }
            InputAction::Confirm => {
                if self.focus_buttons {
                    return self.trigger_button(self.button_cursor, data, locale);
                }
                self.step_row(self.cursor, true);
            }
            InputAction::Cancel | InputAction::Quit => return Some(WorkshopEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        if self.import_mode {
            return;
        }
        for &(r, idx) in &self.hits.param_rows {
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
        locale: Locale,
    ) -> Option<WorkshopEvent> {
        if self.import_mode {
            return None;
        }
        if let Some(idx) = self
            .hits
            .param_rows
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            self.cursor = idx;
            self.focus_buttons = false;
            self.step_row(idx, true);
            return None;
        }
        if let Some(i) = self.hits.button_rects.iter().position(|r| r.contains(pos)) {
            self.button_cursor = i;
            return self.trigger_button(i, data, locale);
        }
        None
    }

    fn step_row(&mut self, row: usize, forward: bool) {
        self.last_solution = None;
        let f_len = Faction::PLAYABLE.len();
        match row {
            0 => {
                let titles = [
                    "Tavern Horn Finisher",
                    "Scorch Trap R3",
                    "Frost Clear Rally",
                    "Witcher Final Stand",
                ];
                let pos = titles.iter().position(|&t| t == self.title).unwrap_or(0);
                let next = if forward {
                    (pos + 1) % titles.len()
                } else {
                    (pos + titles.len() - 1) % titles.len()
                };
                self.title = titles[next].to_string();
            }
            1 => {
                self.goal_idx = if forward {
                    (self.goal_idx + 1) % 3
                } else {
                    (self.goal_idx + 2) % 3
                };
            }
            2 => {
                self.p1_faction_idx = if forward {
                    (self.p1_faction_idx + 1) % f_len
                } else {
                    (self.p1_faction_idx + f_len - 1) % f_len
                };
            }
            3 => {
                self.p2_faction_idx = if forward {
                    (self.p2_faction_idx + 1) % f_len
                } else {
                    (self.p2_faction_idx + f_len - 1) % f_len
                };
            }
            4 => {
                self.weather_idx = if forward {
                    (self.weather_idx + 1) % 5
                } else {
                    (self.weather_idx + 4) % 5
                };
            }
            5 => {
                if forward && self.p1_hand_slugs.len() < 6 {
                    let pick = WORKSHOP_CARD_PALETTE
                        [self.p1_hand_slugs.len() % WORKSHOP_CARD_PALETTE.len()];
                    self.p1_hand_slugs.push(pick.to_string());
                } else if !forward && !self.p1_hand_slugs.is_empty() {
                    self.p1_hand_slugs.pop();
                }
            }
            6 => {
                if forward && self.p1_close_slugs.len() < 6 {
                    let pick = WORKSHOP_CARD_PALETTE
                        [(self.p1_close_slugs.len() + 5) % WORKSHOP_CARD_PALETTE.len()];
                    self.p1_close_slugs.push(pick.to_string());
                } else if !forward && !self.p1_close_slugs.is_empty() {
                    self.p1_close_slugs.pop();
                }
            }
            7 => {
                if forward && self.p2_close_slugs.len() < 6 {
                    let pick = WORKSHOP_CARD_PALETTE
                        [(self.p2_close_slugs.len() + 9) % WORKSHOP_CARD_PALETTE.len()];
                    self.p2_close_slugs.push(pick.to_string());
                } else if !forward && !self.p2_close_slugs.is_empty() {
                    self.p2_close_slugs.pop();
                }
            }
            _ => {}
        }
    }

    fn trigger_button(&mut self, idx: usize, data: &Data, locale: Locale) -> Option<WorkshopEvent> {
        match idx {
            0 => {
                // Async verify_puzzle_solvable on background thread
                match self.build_custom_puzzle(data) {
                    Ok(cp) => {
                        self.verify_job = Some(WorkshopVerifyJob::spawn(
                            cp.into_puzzle_def(),
                            data.catalog.clone(),
                            50_000,
                        ));
                        self.notice = Some(
                            pick4(
                                locale,
                                "后台验题求解中…",
                                "後台驗題求解中…",
                                "Verifying puzzle on background thread…",
                                "バックグラウンドで検証中…",
                            )
                            .to_string(),
                        );
                    }
                    Err(e) => self.notice = Some(e),
                }
                None
            }
            1 => {
                // Play-test in 6-row PuzzleSession
                match self.build_custom_puzzle(data) {
                    Ok(cp) => Some(WorkshopEvent::PlayTest(cp.into_puzzle_def())),
                    Err(e) => {
                        self.notice = Some(e);
                        None
                    }
                }
            }
            2 => {
                // Export gwz1: share code + OSC 52 clipboard
                match self
                    .build_custom_puzzle(data)
                    .and_then(|cp| cp.export_code().map_err(|e| e.to_string()))
                {
                    Ok(code) => {
                        let _ = copy_to_clipboard(&code);
                        self.last_export_code = Some(code);
                        self.notice = Some(
                            pick4(
                                locale,
                                "已导出 gwz1: 分享码并写入 OSC 52 剪贴板！",
                                "已匯出 gwz1: 分享碼並寫入 OSC 52 剪貼簿！",
                                "Exported gwz1: share code & copied via OSC 52 clipboard!",
                                "gwz1:コードを出力しクリップボードへコピーしました！",
                            )
                            .to_string(),
                        );
                    }
                    Err(e) => self.notice = Some(e),
                }
                None
            }
            3 => {
                // Open paste-import input bar
                self.import_mode = true;
                self.import_buffer.clear();
                self.notice = Some(
                    pick4(
                        locale,
                        "请粘贴 gwz1: 分享码并按 Enter 导入（Esc 取消）",
                        "請貼上 gwz1: 分享碼並按 Enter 匯入（Esc 取消）",
                        "Paste gwz1: share code and press Enter to import (Esc cancels)",
                        "gwz1:コードを貼り付けてEnterで読込 (Escで中止)",
                    )
                    .to_string(),
                );
                None
            }
            4 => {
                // Save draft into progress.v1.json
                match self.build_custom_puzzle(data) {
                    Ok(cp) => {
                        self.notice = Some(
                            pick4(
                                locale,
                                "残局草稿已保存至 progress.v1.json",
                                "殘局草稿已保存至 progress.v1.json",
                                "Draft saved to progress.v1.json",
                                "草稿をprogress.v1.jsonに保存しました",
                            )
                            .to_string(),
                        );
                        Some(WorkshopEvent::SaveDraft(cp))
                    }
                    Err(e) => {
                        self.notice = Some(e);
                        None
                    }
                }
            }
            _ => Some(WorkshopEvent::Back),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        progress: &ProgressRecord,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = WorkshopHits::default();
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

        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} ({} {})",
                pick4(
                    locale,
                    "残局工坊 (Workshop · gwz1:)",
                    "殘局工坊 (Workshop · gwz1:)",
                    "Puzzle Workshop (gwz1:)",
                    "パズル工房 (gwz1:)"
                ),
                progress.workshop_puzzles.len(),
                pick4(locale, "已存草稿", "已存草稿", "drafts saved", "草稿保存済")
            )),
            false,
            theme,
        );
        let top_msg = if let Some(job) = &self.verify_job {
            format!("Solver running ({}ms)…", job.elapsed_ms())
        } else {
            self.notice
                .as_deref()
                .unwrap_or(pick4(
                    locale,
                    "[←/→] 增减卡牌/切换参数  ·  支持后台验题、试玩、gwz1: 导入导出与保存草稿",
                    "[←/→] 增減卡牌/切換參數  ·  支援後台驗題、試玩、gwz1: 匯入匯出與保存草稿",
                    "[Lt/Rt] Edit cards & parameters · Async verify, play-test, gwz1: import/export",
                    "[←/→]カード・条件編集 · 非同期解検証・試遊・gwz1:入出力対応",
                ))
                .to_string()
        };
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            &top_msg,
            Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
        );

        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(outer[1]);

        let left = render_panel(
            frame.buffer_mut(),
            body[0],
            Some(pick4(
                locale,
                "残局参数编辑器",
                "殘局參數編輯器",
                "Puzzle Editor",
                "パズル設定",
            )),
            !self.focus_buttons && !self.import_mode,
            theme,
        );
        let p1_fac = Faction::PLAYABLE[self.p1_faction_idx % Faction::PLAYABLE.len()];
        let p2_fac = Faction::PLAYABLE[self.p2_faction_idx % Faction::PLAYABLE.len()];
        let weather_lbl = match self.weather_idx % 5 {
            1 => "Frost",
            2 => "Fog",
            3 => "Rain",
            4 => "Skellige Storm",
            _ => "Clear",
        };
        let goal_lbl = match self.goal_idx % 3 {
            0 => "WinRound".to_string(),
            1 => "WinMatch".to_string(),
            _ => format!("ReachScoreAtLeast({})", self.goal_target),
        };
        let rows: [(&str, String); Self::ROW_COUNT] = [
            (
                pick4(locale, "标题", "標題", "Title", "タイトル"),
                self.title.clone(),
            ),
            (pick4(locale, "目标", "目標", "Goal", "目標"), goal_lbl),
            ("P1 Faction", data.faction_name(locale, p1_fac)),
            ("P2 Faction", data.faction_name(locale, p2_fac)),
            (
                pick4(locale, "天气", "天氣", "Weather", "天候"),
                weather_lbl.to_string(),
            ),
            ("P1 Hand (-/+)", self.p1_hand_slugs.join(", ")),
            ("P1 Close (-/+)", self.p1_close_slugs.join(", ")),
            ("P2 Close (-/+)", self.p2_close_slugs.join(", ")),
        ];
        let stride: u16 = if left.height >= (Self::ROW_COUNT as u16) * 2 - 1 {
            2
        } else {
            1
        };
        let buf = frame.buffer_mut();
        for (i, (k, v)) in rows.iter().enumerate() {
            let y = left.y + (i as u16) * stride;
            if y >= left.y + left.height {
                break;
            }
            let r = Rect::new(left.x, y, left.width, 1);
            let sel = !self.focus_buttons && !self.import_mode && self.cursor == i;
            let st = if sel {
                Style::default()
                    .fg(theme.select_fg)
                    .bg(theme.select_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text).bg(theme.panel_bg)
            };
            fill_rect(buf, r, st);
            let prefix = if sel { "▸ " } else { "  " };
            draw_row_with_right_badge(
                buf,
                r,
                r.x,
                &format!("{prefix}{k}"),
                st,
                &truncate_ellipsis(v, (left.width as usize / 2).max(16)),
                Style::default()
                    .fg(if sel { theme.hero_gold } else { theme.accent })
                    .bg(if sel { theme.select_bg } else { theme.panel_bg }),
            );
            self.hits.param_rows.push((r, i));
        }

        // Right: Solver result, gwz1: share code preview / paste box, and saved drafts
        let right = render_panel(
            frame.buffer_mut(),
            body[1],
            Some(pick4(
                locale,
                "验题报告与 gwz1: 分享码",
                "驗題報告與 gwz1: 分享碼",
                "Verification & gwz1: Code",
                "検証結果・gwz1:コード",
            )),
            self.import_mode,
            theme,
        );
        let buf = frame.buffer_mut();
        let mut y = right.y;
        let max_y = right.y + right.height;

        if self.import_mode {
            draw_text_clipped(
                buf,
                right,
                right.x,
                y,
                pick4(
                    locale,
                    "粘贴 gwz1: 分享码 (Enter 确认 / Esc 取消):",
                    "貼上 gwz1: 分享碼 (Enter 確認 / Esc 取消):",
                    "Paste gwz1: code (Enter / Esc):",
                    "gwz1:コード入力 (Enter/Esc):",
                ),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            y += 1;
            let disp = format!("> {}_", self.import_buffer);
            for line in wrap_text_width(&disp, right.width as usize) {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    right,
                    right.x,
                    y,
                    &line,
                    Style::default().fg(theme.buff_green).bg(theme.select_bg),
                );
                y += 1;
            }
        } else {
            if let Some(sol) = &self.last_solution {
                let verdict = if sol.solvable {
                    format!(
                        "SOLVABLE ✓ ({} steps, {} nodes)",
                        sol.winning_line.len(),
                        sol.nodes_explored
                    )
                } else {
                    format!("UNSOLVED ({} nodes)", sol.nodes_explored)
                };
                draw_text_clipped(
                    buf,
                    right,
                    right.x,
                    y,
                    &verdict,
                    Style::default()
                        .fg(if sol.solvable {
                            theme.buff_green
                        } else {
                            theme.debuff_red
                        })
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 2;
            }
            if let Some(code) = &self.last_export_code {
                draw_text_clipped(
                    buf,
                    right,
                    right.x,
                    y,
                    "gwz1: Export Preview (copied via OSC 52):",
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
                y += 1;
                for line in wrap_text_width(&truncate_ellipsis(code, 160), right.width as usize) {
                    if y >= max_y {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        right,
                        right.x,
                        y,
                        &line,
                        Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                    );
                    y += 1;
                }
                y += 1;
            }
            if y < max_y {
                draw_text_clipped(
                    buf,
                    right,
                    right.x,
                    y,
                    &format!("Saved Drafts ({}):", progress.workshop_puzzles.len()),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
                for d in progress.workshop_puzzles.iter().rev() {
                    if y >= max_y {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        right,
                        right.x,
                        y,
                        &format!(" · {}", d.title),
                        Style::default().fg(theme.text).bg(theme.panel_bg),
                    );
                    y += 1;
                }
            }
        }

        let b0 = pick4(locale, "一键验题", "一鍵驗題", "Verify", "解検証");
        let b1 = pick4(locale, "试玩残局", "試玩殘局", "Play Test", "試遊");
        let b2 = pick4(locale, "导出gwz1", "匯出gwz1", "Export", "出力");
        let b3 = pick4(locale, "导入gwz1", "匯入gwz1", "Import", "読込");
        let b4 = pick4(locale, "保存草稿", "保存草稿", "Save", "保存");
        let b5 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [
            ButtonSpec::new(b0, theme.buff_green),
            ButtonSpec::new(b1, theme.hero_gold),
            ButtonSpec::new(b2, theme.accent),
            ButtonSpec::new(b3, theme.accent),
            ButtonSpec::new(b4, theme.border_focus),
            ButtonSpec::new(b5, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            self.focus_buttons && !self.import_mode,
            ButtonOrientation::Horizontal,
            1,
            theme,
            glyphs,
        );
    }
}

// ---------------------------------------------------------------------------
// ⑧ Achievements Wall (All 15 AchievementId)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct AchievementsState {
    pub cursor: usize,
    pub scroll: usize,
    pub focus_buttons: bool,
    pub hits: ListHits,
}

impl AchievementsState {
    pub fn handle_action(&mut self, action: InputAction) -> bool {
        let len = AchievementId::ALL.len();
        match action {
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else {
                    self.cursor = (self.cursor + len - 1) % len;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if self.cursor + 1 < len {
                        self.cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::Confirm if self.focus_buttons => return true,
            InputAction::Cancel | InputAction::Quit => return true,
            _ => {}
        }
        false
    }

    pub fn handle_hover(&mut self, pos: Position) {
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                self.cursor = idx;
                self.focus_buttons = false;
                return;
            }
        }
        if hover_index(&self.hits.button_rects, pos).is_some() {
            self.focus_buttons = true;
        }
    }

    pub fn handle_click(&mut self, pos: Position) -> bool {
        for &(r, idx) in &self.hits.list_rows {
            if r.contains(pos) {
                self.cursor = idx;
                self.focus_buttons = false;
                return false;
            }
        }
        self.hits
            .button_rects
            .first()
            .is_some_and(|r| r.contains(pos))
    }

    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        progress: &ProgressRecord,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = ListHits::default();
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

        let unlocked = progress.achievements.unlocked.len();
        let total = AchievementId::ALL.len();
        let bar = format_progress_bar(unlocked, total, 20);
        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} ({unlocked}/{total}) {bar}",
                pick4(
                    locale,
                    "成就荣誉墙",
                    "成就榮譽牆",
                    "Achievements Hall",
                    "実績殿堂"
                )
            )),
            false,
            theme,
        );
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            &format!(
                "Puzzles Solved: {} | Dailies Won: {}",
                progress.achievements.puzzles_solved, progress.achievements.dailies_won
            ),
            Style::default().fg(theme.accent).bg(theme.panel_bg),
        );

        let inner = render_panel_styled(
            frame.buffer_mut(),
            outer[1],
            Some(pick4(
                locale,
                "全部 15 项里程碑",
                "全部 15 項里程碑",
                "All 15 Milestones",
                "全15実績",
            )),
            theme.panel_bg,
            theme.border_focus,
            true,
            theme,
        );
        let buf = frame.buffer_mut();
        let vis = inner.height as usize;
        if vis > 0 {
            if self.cursor >= AchievementId::ALL.len() {
                self.cursor = AchievementId::ALL.len().saturating_sub(1);
            }
            if self.cursor < self.scroll {
                self.scroll = self.cursor;
            } else if self.cursor >= self.scroll + vis {
                self.scroll = self.cursor + 1 - vis;
            }
            for row in 0..vis {
                let i = self.scroll + row;
                let Some(&id) = AchievementId::ALL.get(i) else {
                    break;
                };
                let y = inner.y + row as u16;
                let r = Rect::new(inner.x, y, inner.width, 1);
                let done = progress.achievements.is_unlocked(id);
                let sel = !self.focus_buttons && i == self.cursor;
                let st = if sel {
                    Style::default()
                        .fg(theme.select_fg)
                        .bg(theme.select_bg)
                        .add_modifier(Modifier::BOLD)
                } else if done {
                    Style::default().fg(theme.hero_gold).bg(theme.panel_bg)
                } else {
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg)
                };
                fill_rect(buf, r, st);
                let mark = if done { "★" } else { "○" };
                let prefix = if sel { "▸ " } else { "  " };
                let left = format!(
                    "{prefix}{mark} {} — {}",
                    achievement_title(id, locale),
                    achievement_desc(id, locale)
                );
                let badge = if done {
                    pick4(locale, "已解锁", "已解鎖", "UNLOCKED", "解除済")
                } else {
                    pick4(locale, "未解锁", "未解鎖", "LOCKED", "未解除")
                };
                draw_row_with_right_badge(
                    buf,
                    r,
                    r.x,
                    &left,
                    st,
                    badge,
                    Style::default()
                        .fg(if done {
                            theme.buff_green
                        } else {
                            theme.text_dim
                        })
                        .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                );
                self.hits.list_rows.push((r, i));
            }
        }

        let b0 = pick4(
            locale,
            "[Esc] 返回",
            "[Esc] 返回",
            "[Esc] Back",
            "[Esc] 戻る",
        );
        let specs = [ButtonSpec::new(b0, theme.hero_gold)];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            0,
            self.focus_buttons,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }
}
