// SPDX-License-Identifier: GPL-3.0-only
//! Wave 6 Tavern Arena modes (`app/tavern_modes.rs`):
//! - Tavern Draft Arena (`DraftUiState` driving `gwt_core::DraftSession`: 3-of-1 Faction ->
//!   3-of-1 Leader -> 26-round 3-of-1 Card Pick w/ live `DeckAnalytics` -> 5W/3L Match Run &
//!   persistent breakpoint resume in `progress.v1.json`)
//! - Tavern Endless Gauntlet (`GauntletUiState` driving `gwt_core::GauntletSession`: any legal
//!   deck vs escalating Novice->Adept->Veteran->Master canonical NPCs, per-faction streak board,
//!   and abandon confirmation modal).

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
    centered_rect, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    format_progress_bar, render_panel, render_panel_styled, wrap_text_width,
};
use gwt_core::{
    CardDefId, CareerState, DeckList, DeckValidator, DraftMedal, DraftPhase, DraftSession, Faction,
    NpcDifficulty, analyze_deck,
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};

pub fn draft_medal_label(medal: DraftMedal, locale: Locale) -> &'static str {
    match medal {
        DraftMedal::None => pick4(locale, "无勋章", "無勳章", "No Medal", "勲章なし"),
        DraftMedal::Bronze => pick4(locale, "青铜勋章", "青銅勳章", "Bronze Medal", "銅勲章"),
        DraftMedal::Silver => pick4(locale, "白银勋章", "白銀勳章", "Silver Medal", "銀勲章"),
        DraftMedal::Gold => pick4(locale, "黄金勋章", "黃金勳章", "Gold Medal", "金勲章"),
        DraftMedal::Grandmaster => pick4(
            locale,
            "大宗师勋章 ★",
            "大宗師勳章 ★",
            "Grandmaster ★",
            "グランドマスター ★",
        ),
    }
}

fn npc_tier_label(tier: NpcDifficulty, locale: Locale) -> &'static str {
    match tier {
        NpcDifficulty::Novice => pick4(locale, "新手", "新手", "Novice", "初級"),
        NpcDifficulty::Adept => pick4(locale, "熟练", "熟練", "Adept", "中級"),
        NpcDifficulty::Veteran => pick4(locale, "老手", "老手", "Veteran", "上級"),
        NpcDifficulty::Master => pick4(locale, "大师", "大師", "Master", "達人"),
    }
}

// ---------------------------------------------------------------------------
// Tavern Draft Arena (`Screen::Draft`)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct DraftHits {
    pub choice_rects: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
    pub modal_buttons: Vec<HitRect>,
}

pub enum DraftUiEvent {
    StartNewRun,
    SaveProgress,
    LaunchDraftMatch,
    AbandonRun,
    Back,
}

#[derive(Debug, Default)]
pub struct DraftUiState {
    pub choice_cursor: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub confirm_abandon_open: bool,
    pub confirm_abandon_cursor: usize,
    pub notice: Option<String>,
    pub hits: DraftHits,
}

impl DraftUiState {
    fn choice_count(draft: Option<&DraftSession>) -> usize {
        let Some(d) = draft else {
            return 0;
        };
        match d.phase {
            DraftPhase::PickFaction => d.faction_choices.len(),
            DraftPhase::PickLeader => d.leader_choices.len(),
            DraftPhase::PickCard => d.card_choices.len(),
            _ => 0,
        }
    }

    fn button_count(draft: Option<&DraftSession>) -> usize {
        match draft.map(|d| d.phase) {
            None | Some(DraftPhase::Completed) => 2,
            _ => 3,
        }
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        progress: &mut ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<DraftUiEvent> {
        if self.confirm_abandon_open {
            match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.confirm_abandon_cursor = 1 - self.confirm_abandon_cursor;
                }
                InputAction::Confirm => {
                    let do_abandon = self.confirm_abandon_cursor == 1;
                    self.confirm_abandon_open = false;
                    if do_abandon {
                        self.choice_cursor = 0;
                        self.focus_buttons = false;
                        return Some(DraftUiEvent::AbandonRun);
                    }
                }
                InputAction::Cancel => self.confirm_abandon_open = false,
                _ => {}
            }
            return None;
        }

        let choices = Self::choice_count(progress.active_draft.as_ref());
        let btn_cnt = Self::button_count(progress.active_draft.as_ref());
        if self.button_cursor >= btn_cnt {
            self.button_cursor = btn_cnt - 1;
        }
        if choices == 0 {
            self.focus_buttons = true;
        }

        match action {
            InputAction::MoveLeft => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + btn_cnt - 1) % btn_cnt;
                } else if choices > 0 {
                    self.choice_cursor = (self.choice_cursor + choices - 1) % choices;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % btn_cnt;
                } else if choices > 0 {
                    self.choice_cursor = (self.choice_cursor + 1) % choices;
                }
            }
            InputAction::MoveUp => {
                if self.focus_buttons && choices > 0 {
                    self.focus_buttons = false;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    self.focus_buttons = true;
                }
            }
            InputAction::SelectSlot(idx) if choices > 0 && idx < choices => {
                self.choice_cursor = idx;
                self.focus_buttons = false;
            }
            InputAction::Confirm => {
                if !self.focus_buttons && choices > 0 {
                    return self.apply_pick(self.choice_cursor, progress, data, locale);
                }
                return self.trigger_button(self.button_cursor, progress, data, locale);
            }
            InputAction::Cancel | InputAction::Quit => return Some(DraftUiEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        if self.confirm_abandon_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_abandon_cursor = i;
            }
            return;
        }
        for &(r, idx) in &self.hits.choice_rects {
            if r.contains(pos) {
                self.choice_cursor = idx;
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
        progress: &mut ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<DraftUiEvent> {
        if self.confirm_abandon_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_abandon_cursor = i;
                return self.handle_action(InputAction::Confirm, progress, data, locale);
            }
            return None;
        }
        if let Some(idx) = self
            .hits
            .choice_rects
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            let already = !self.focus_buttons && self.choice_cursor == idx;
            self.choice_cursor = idx;
            self.focus_buttons = false;
            if already {
                return self.apply_pick(idx, progress, data, locale);
            }
            return None;
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            return self.trigger_button(i, progress, data, locale);
        }
        None
    }

    fn apply_pick(
        &mut self,
        idx: usize,
        progress: &mut ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<DraftUiEvent> {
        let draft = progress.active_draft.as_mut()?;
        let res = match draft.phase {
            DraftPhase::PickFaction => draft.choose_faction(idx, &data.catalog),
            DraftPhase::PickLeader => draft.choose_leader(idx, &data.catalog),
            DraftPhase::PickCard => draft.choose_card(idx, &data.catalog),
            _ => return None,
        };
        match res {
            Ok(()) => {
                self.choice_cursor = 0;
                if draft.phase == DraftPhase::ReadyForMatch && draft.current_opponent_id.is_none() {
                    let _ = draft.next_opponent(&data.world);
                    self.focus_buttons = true;
                    self.button_cursor = 0;
                    self.notice = Some(
                        pick4(
                            locale,
                            "26 张轮抽牌组已成型且校验合法！准备迎战原版 NPC",
                            "26 張輪抽牌組已成型且校驗合法！準備迎戰原版 NPC",
                            "26-card Draft deck complete & validated! Ready for battle.",
                            "26枚のドラフトデッキが完成！対戦準備完了。",
                        )
                        .to_string(),
                    );
                } else {
                    self.notice = None;
                }
                Some(DraftUiEvent::SaveProgress)
            }
            Err(err) => {
                self.notice = Some(format!("Draft error: {err}"));
                None
            }
        }
    }

    fn trigger_button(
        &mut self,
        idx: usize,
        progress: &mut ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<DraftUiEvent> {
        let phase = progress.active_draft.as_ref().map(|d| d.phase);
        match phase {
            None | Some(DraftPhase::Completed) => match idx {
                0 => {
                    self.choice_cursor = 0;
                    self.focus_buttons = false;
                    self.button_cursor = 0;
                    Some(DraftUiEvent::StartNewRun)
                }
                _ => Some(DraftUiEvent::Back),
            },
            Some(DraftPhase::PickFaction | DraftPhase::PickLeader | DraftPhase::PickCard) => {
                match idx {
                    0 => self.apply_pick(self.choice_cursor, progress, data, locale),
                    1 => {
                        self.confirm_abandon_open = true;
                        self.confirm_abandon_cursor = 0;
                        None
                    }
                    _ => Some(DraftUiEvent::Back),
                }
            }
            Some(DraftPhase::ReadyForMatch | DraftPhase::InMatch) => match idx {
                0 => Some(DraftUiEvent::LaunchDraftMatch),
                1 => {
                    self.confirm_abandon_open = true;
                    self.confirm_abandon_cursor = 0;
                    None
                }
                _ => Some(DraftUiEvent::Back),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        progress: &ProgressRecord,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = DraftHits::default();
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

        let stats = &progress.draft_stats;
        let header_title = format!(
            "{} | {}: {} | {}: {}/5 | W:{} L:{}",
            pick4(
                locale,
                "酒馆轮抽竞技场 (Tavern Draft)",
                "酒館輪抽競技場 (Tavern Draft)",
                "Tavern Draft Arena",
                "酒場ドラフト闘技場"
            ),
            pick4(locale, "通关", "通關", "Clears", "制覇"),
            stats.runs_cleared,
            pick4(locale, "最高", "最高", "Best", "最高"),
            stats.best_wins,
            stats.total_wins,
            stats.total_losses
        );
        let top_inner = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&header_title),
            false,
            theme,
        );

        let draft_opt = progress.active_draft.as_ref();
        let subtitle = if let Some(msg) = &self.notice {
            msg.clone()
        } else if let Some(d) = draft_opt {
            match d.phase {
                DraftPhase::PickFaction => pick4(
                    locale,
                    "第 1 步：从 3 个随机阵营中挑选 1 个核心阵营（含阵营被动）",
                    "第 1 步：從 3 個隨機陣營中挑選 1 個核心陣營（含陣營被動）",
                    "Step 1: Choose 1 of 3 Factions (with canonical faction passive)",
                    "ステップ1：3勢力から1つ選択",
                )
                .to_string(),
                DraftPhase::PickLeader => pick4(
                    locale,
                    "第 2 步：从 3 位原版领袖中挑选 1 位出战领袖",
                    "第 2 步：從 3 位原版領袖中挑選 1 位出戰領袖",
                    "Step 2: Choose 1 of 3 canonical Leaders",
                    "ステップ2：3名のリーダーから1名選択",
                )
                .to_string(),
                DraftPhase::PickCard => format!(
                    "{} {}/{} — {}",
                    pick4(locale, "第 3 步 选牌", "第 3 步 選牌", "Pick", "カード選択"),
                    usize::from(d.pick_round) + 1,
                    d.total_picks,
                    pick4(
                        locale,
                        "自动保底 >=22 单位 / <=10 特殊，不污染生涯存档",
                        "自動保底 >=22 單位 / <=10 特殊，不污染生涯存檔",
                        "Guaranteed legal W3 deck (>=22 units, <=10 specials)",
                        "合法デッキ保証（ユニット22以上・特殊10以下）"
                    )
                ),
                DraftPhase::ReadyForMatch | DraftPhase::InMatch => format!(
                    "{}: {}W - {}L (目标 {}W / {}L出局) | {}",
                    pick4(locale, "当前战绩", "當前戰績", "Run Record", "戦績"),
                    d.wins,
                    d.losses,
                    d.max_wins,
                    d.max_losses,
                    draft_medal_label(d.medal(), locale)
                ),
                DraftPhase::Completed => format!(
                    "{}: {}W - {}L | {}",
                    pick4(locale, "本轮完结", "本輪完結", "Run Completed", "結果"),
                    d.wins,
                    d.losses,
                    draft_medal_label(d.medal(), locale)
                ),
            }
        } else {
            pick4(
                locale,
                "3选1阵营 → 3选1领袖 → 26轮3选1构筑合法牌组 → 5胜封王 / 3败出局（支持断点续玩）",
                "3選1陣營 → 3選1領袖 → 26輪3選1構築合法牌組 → 5勝封王 / 3敗出局（支援斷點續玩）",
                "Draft 1-of-3 faction, leader & 26 cards -> Race to 5 wins before 3 losses (resumable)",
                "3択で勢力・リーダー・26枚を選び5勝を目指せ（3敗で終了・中断再開対応）",
            )
            .to_string()
        };
        draw_centered_text(
            frame.buffer_mut(),
            top_inner,
            top_inner.y,
            &subtitle,
            Style::default()
                .fg(theme.hero_gold)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );

        // Main body by phase
        match draft_opt {
            None => self.render_draft_lobby(frame, outer[1], progress, locale, theme),
            Some(d) => match d.phase {
                DraftPhase::PickFaction => self.render_pick_faction(
                    frame,
                    outer[1],
                    d,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                ),
                DraftPhase::PickLeader => self.render_pick_leader(
                    frame,
                    outer[1],
                    d,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                ),
                DraftPhase::PickCard => self.render_pick_card(
                    frame,
                    outer[1],
                    d,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                ),
                DraftPhase::ReadyForMatch | DraftPhase::InMatch => self.render_ready_match(
                    frame,
                    outer[1],
                    d,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                ),
                DraftPhase::Completed => self.render_completed(
                    frame,
                    outer[1],
                    d,
                    progress,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                ),
            },
        }

        // Bottom ButtonBar
        let focused_bar = self.focus_buttons && !self.confirm_abandon_open;
        let specs: Vec<ButtonSpec<'_>> = match draft_opt.map(|d| d.phase) {
            None | Some(DraftPhase::Completed) => vec![
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Enter] 开启新轮抽",
                        "[Enter] 開啟新輪抽",
                        "[Enter] New Draft Run",
                        "[Enter] 新規ドラフト開始",
                    ),
                    theme.hero_gold,
                ),
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Esc] 返回",
                        "[Esc] 返回",
                        "[Esc] Back",
                        "[Esc] 戻る",
                    ),
                    theme.border,
                ),
            ],
            Some(DraftPhase::PickFaction | DraftPhase::PickLeader | DraftPhase::PickCard) => vec![
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Enter] 确认选择",
                        "[Enter] 確認選擇",
                        "[Enter] Confirm Pick",
                        "[Enter] 選択確定",
                    ),
                    theme.hero_gold,
                ),
                ButtonSpec::new(
                    pick4(locale, "放弃本轮", "放棄本輪", "Abandon Run", "挑戦放棄"),
                    theme.debuff_red,
                ),
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Esc] 暂离保存",
                        "[Esc] 暫離保存",
                        "[Esc] Save & Back",
                        "[Esc] 保存して戻る",
                    ),
                    theme.border,
                ),
            ],
            Some(DraftPhase::ReadyForMatch | DraftPhase::InMatch) => vec![
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Enter] 开战本轮",
                        "[Enter] 開戰本輪",
                        "[Enter] Play Match",
                        "[Enter] 対戦開始",
                    ),
                    theme.hero_gold,
                ),
                ButtonSpec::new(
                    pick4(locale, "放弃本轮", "放棄本輪", "Abandon Run", "挑戦放棄"),
                    theme.debuff_red,
                ),
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Esc] 暂离保存",
                        "[Esc] 暫離保存",
                        "[Esc] Save & Back",
                        "[Esc] 保存して戻る",
                    ),
                    theme.border,
                ),
            ],
        };
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor.min(specs.len().saturating_sub(1)),
            focused_bar,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );

        if self.confirm_abandon_open {
            self.hits.modal_buttons = render_abandon_modal(
                frame,
                area,
                pick4(
                    locale,
                    "确认放弃当前轮抽进度?",
                    "確認放棄當前輪抽進度?",
                    "Abandon Current Draft Run?",
                    "現在のドラフトを放棄しますか?",
                ),
                self.confirm_abandon_cursor,
                locale,
                theme,
                glyphs,
            );
        }
    }

    fn render_draft_lobby(
        &self,
        frame: &mut Frame,
        area: Rect,
        progress: &ProgressRecord,
        locale: Locale,
        theme: &ThemePalette,
    ) {
        let inner = render_panel_styled(
            frame.buffer_mut(),
            area,
            Some(pick4(
                locale,
                "酒馆轮抽规则与战绩档案",
                "酒館輪抽規則與戰績檔案",
                "Draft Rules & Lifetime Record",
                "ドラフト規則・通算記録",
            )),
            theme.panel_bg,
            theme.border_focus,
            true,
            theme,
        );
        let s = &progress.draft_stats;
        let lines = [
            format!(
                "{}: {}  |  {}: {}  |  {}: {}/5",
                pick4(locale, "已开轮数", "已開輪數", "Runs Started", "挑戦回数"),
                s.runs_started,
                pick4(locale, "5胜通关", "5勝通關", "5-Win Clears", "5勝制覇"),
                s.runs_cleared,
                pick4(
                    locale,
                    "历史最高胜场",
                    "歷史最高勝場",
                    "Best Wins",
                    "最高勝利"
                ),
                s.best_wins
            ),
            format!(
                "{}: {}W / {}L",
                pick4(
                    locale,
                    "累计对局",
                    "累計對局",
                    "Lifetime Matches",
                    "通算戦績"
                ),
                s.total_wins,
                s.total_losses
            ),
            String::new(),
            pick4(
                locale,
                "· 阶段 1：3 选 1 确定阵营与原版阵营被动",
                "· 階段 1：3 選 1 確定陣營與原版陣營被動",
                "· Phase 1: Pick 1 of 3 playable factions with canonical passive",
                "· 段階1：3勢力から1つ選択（原作特性そのまま）",
            )
            .to_string(),
            pick4(
                locale,
                "· 阶段 2：3 选 1 确定原版领袖（32×40 FFRK 立绘展示）",
                "· 階段 2：3 選 1 確定原版領袖（32×40 FFRK 立繪展示）",
                "· Phase 2: Pick 1 of 3 faction leaders (32x40 FFRK portrait)",
                "· 段階2：3名のリーダーから1名選択",
            )
            .to_string(),
            pick4(
                locale,
                "· 阶段 3：26 轮 3 选 1 构筑绝对合法原版牌组（严守上限与 >=22 单位）",
                "· 階段 3：26 輪 3 選 1 構築絕對合法原版牌組（嚴守上限與 >=22 單位）",
                "· Phase 3: 26 rounds of 1-of-3 card picks guaranteed W3-legal",
                "· 段階3：26回の3択で合法デッキを構築",
            )
            .to_string(),
            pick4(
                locale,
                "· 阶段 4：迎战原版 NPC，达成 5 胜夺大宗师勋章，3 败结束（绝不污染生涯档案）",
                "· 階段 4：迎戰原版 NPC，達成 5 勝奪大宗師勳章，3 敗結束（絕不污染生涯檔案）",
                "· Phase 4: Battle canonical NPCs for 5W Grandmaster medal (career untouched)",
                "· 段階4：原作NPCと対戦、5勝で制覇・3敗で終了（キャリア未反映）",
            )
            .to_string(),
        ];
        let buf = frame.buffer_mut();
        for (i, line) in lines.iter().enumerate() {
            let y = inner.y + 1 + i as u16;
            if y >= inner.y + inner.height {
                break;
            }
            draw_text_clipped(
                buf,
                inner,
                inner.x + 2,
                y,
                line,
                Style::default()
                    .fg(if i < 2 { theme.hero_gold } else { theme.text })
                    .bg(theme.panel_bg)
                    .add_modifier(if i == 0 {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pick_faction(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        draft: &DraftSession,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let n = draft.faction_choices.len().max(1);
        let constraints = vec![Constraint::Ratio(1, n as u32); n];
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(constraints)
            .split(area);
        let sel_idx = self.choice_cursor.min(n - 1);
        for (i, &fac) in draft.faction_choices.iter().enumerate() {
            let sel = !self.focus_buttons && i == sel_idx;
            let title = format!("[{}] {}", i + 1, data.faction_name(locale, fac));
            let inner = render_panel_styled(
                frame.buffer_mut(),
                cols[i],
                Some(&title),
                if sel { theme.select_bg } else { theme.panel_bg },
                if sel {
                    theme.hero_gold
                } else {
                    theme.faction_color(fac)
                },
                sel,
                theme,
            );
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(6), Constraint::Length(5)])
                .split(inner);
            let sp = sprites.faction_emblem(fac);
            render_portrait_box(
                frame.buffer_mut(),
                split[0],
                sp,
                fac,
                &data.faction_name(locale, fac),
                Some(fac.code()),
                graphics_mode,
                theme,
            );
            let passive = data.faction_passive(locale, fac);
            let bg = if sel { theme.select_bg } else { theme.panel_bg };
            for (li, line) in wrap_text_width(&passive, split[1].width as usize)
                .into_iter()
                .enumerate()
            {
                if (li as u16) >= split[1].height {
                    break;
                }
                draw_text_clipped(
                    frame.buffer_mut(),
                    split[1],
                    split[1].x,
                    split[1].y + li as u16,
                    &line,
                    Style::default().fg(theme.text).bg(bg),
                );
            }
            self.hits.choice_rects.push((cols[i], i));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pick_leader(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        draft: &DraftSession,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let n = draft.leader_choices.len().max(1);
        let constraints = vec![Constraint::Ratio(1, n as u32); n];
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(constraints)
            .split(area);
        let sel_idx = self.choice_cursor.min(n - 1);
        let fac = draft.chosen_faction.unwrap_or(Faction::NorthernRealms);
        for (i, &lid) in draft.leader_choices.iter().enumerate() {
            let sel = !self.focus_buttons && i == sel_idx;
            let name = data.card_name_by_id(locale, lid);
            let inner = render_panel_styled(
                frame.buffer_mut(),
                cols[i],
                Some(&format!("[{}] {name}", i + 1)),
                if sel { theme.select_bg } else { theme.panel_bg },
                if sel {
                    theme.hero_gold
                } else {
                    theme.faction_color(fac)
                },
                sel,
                theme,
            );
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(6), Constraint::Length(5)])
                .split(inner);
            if let Some(def) = data.catalog.get(lid) {
                let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
                render_portrait_box(
                    frame.buffer_mut(),
                    split[0],
                    sp,
                    def.faction,
                    &name,
                    Some("LEADER"),
                    graphics_mode,
                    theme,
                );
                let ab = data.card_ability_desc(locale, def);
                let bg = if sel { theme.select_bg } else { theme.panel_bg };
                for (li, line) in wrap_text_width(&ab, split[1].width as usize)
                    .into_iter()
                    .enumerate()
                {
                    if (li as u16) >= split[1].height {
                        break;
                    }
                    draw_text_clipped(
                        frame.buffer_mut(),
                        split[1],
                        split[1].x,
                        split[1].y + li as u16,
                        &line,
                        Style::default().fg(theme.text).bg(bg),
                    );
                }
            }
            self.hits.choice_rects.push((cols[i], i));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pick_card(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        draft: &DraftSession,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let split_v = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(9), Constraint::Length(4)])
            .split(area);

        let n = draft.card_choices.len().max(1);
        let constraints = vec![Constraint::Ratio(1, n as u32); n];
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints(constraints)
            .split(split_v[0]);
        let sel_idx = self.choice_cursor.min(n - 1);
        for (i, &cid) in draft.card_choices.iter().enumerate() {
            let sel = !self.focus_buttons && i == sel_idx;
            let name = data.card_name_by_id(locale, cid);
            let def = data.catalog.get(cid);
            let card_fac = def.map_or(Faction::Neutral, |d| d.faction);
            let inner = render_panel_styled(
                frame.buffer_mut(),
                cols[i],
                Some(&format!("[{}] {name}", i + 1)),
                if sel { theme.select_bg } else { theme.panel_bg },
                if sel {
                    theme.hero_gold
                } else {
                    theme.faction_color(card_fac)
                },
                sel,
                theme,
            );
            let bg = if sel { theme.select_bg } else { theme.panel_bg };
            if let Some(d) = def {
                let c_split = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Min(5), Constraint::Length(4)])
                    .split(inner);
                let (sp, _) = sprites.card_or_fallback(&d.sprite_key, d.faction);
                render_portrait_box(
                    frame.buffer_mut(),
                    c_split[0],
                    sp,
                    d.faction,
                    &name,
                    if d.is_hero {
                        Some("HERO")
                    } else {
                        Some(d.faction.code())
                    },
                    graphics_mode,
                    theme,
                );
                let info = c_split[1];
                let rows_s = if d.rows.is_empty() {
                    format!("{:?}", d.kind)
                } else {
                    d.rows
                        .iter()
                        .map(|&r| data.row_name(locale, r))
                        .collect::<Vec<_>>()
                        .join("/")
                };
                draw_text_clipped(
                    frame.buffer_mut(),
                    info,
                    info.x,
                    info.y,
                    &format!("STR {} | {rows_s}", d.base_strength),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                );
                let desc = data.card_ability_desc(locale, d);
                for (li, line) in wrap_text_width(&desc, info.width as usize)
                    .into_iter()
                    .enumerate()
                {
                    let y = info.y + 1 + li as u16;
                    if y >= info.y + info.height {
                        break;
                    }
                    draw_text_clipped(
                        frame.buffer_mut(),
                        info,
                        info.x,
                        y,
                        &line,
                        Style::default().fg(theme.text).bg(bg),
                    );
                }
            }
            self.hits.choice_rects.push((cols[i], i));
        }

        // Bottom live DeckAnalytics strip for current drafted cards
        let fac = draft.chosen_faction.unwrap_or(Faction::NorthernRealms);
        let leader = draft.chosen_leader.unwrap_or(CardDefId(0));
        let partial_deck = DeckList {
            faction: fac,
            leader,
            cards: draft.picked_cards.clone(),
        };
        let analytics = analyze_deck(&partial_deck, &data.catalog);
        let bar = format_progress_bar(
            usize::from(draft.pick_round),
            usize::from(draft.total_picks.max(1)),
            16,
        );
        let prog_inner = render_panel(
            frame.buffer_mut(),
            split_v[1],
            Some(&format!(
                "{} {}/{} {bar}",
                pick4(
                    locale,
                    "已选牌组曲线",
                    "已選牌組曲線",
                    "Draft Curve",
                    "構築進捗"
                ),
                draft.picked_cards.len(),
                draft.total_picks
            )),
            false,
            theme,
        );
        if prog_inner.height >= 1 {
            let avg_w = analytics.avg_unit_strength_x10 / 10;
            let avg_f = analytics.avg_unit_strength_x10 % 10;
            let line1 = format!(
                "U:{}/22+ S:{}/10 ★{} | Σ{} (Avg {avg_w}.{avg_f}) | C:{} R:{} S:{} | Spy:{} Med:{} Dec:{} 2x:{}",
                analytics.unit_count,
                analytics.special_count,
                analytics.hero_count,
                analytics.total_base_strength,
                analytics.close_units,
                analytics.ranged_units,
                analytics.siege_units,
                analytics.spy_count,
                analytics.medic_count,
                analytics.decoy_count,
                analytics.horn_count,
            );
            draw_text_clipped(
                frame.buffer_mut(),
                prog_inner,
                prog_inner.x,
                prog_inner.y,
                &line1,
                Style::default().fg(theme.accent).bg(theme.panel_bg),
            );
        }
        if prog_inner.height >= 2 && !analytics.muster_risks.is_empty() {
            let groups: Vec<String> = analytics
                .muster_risks
                .iter()
                .map(|r| format!("{}(x{})", r.group, r.copies_in_deck))
                .collect();
            draw_text_clipped(
                frame.buffer_mut(),
                prog_inner,
                prog_inner.x,
                prog_inner.y + 1,
                &format!("! Muster Risk: {}", groups.join(", ")),
                Style::default()
                    .fg(theme.debuff_red)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_ready_match(
        &self,
        frame: &mut Frame,
        area: Rect,
        draft: &DraftSession,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(area);

        // Left: Run status + drafted deck analytics & card summary
        let left = render_panel(
            frame.buffer_mut(),
            cols[0],
            Some(&format!(
                "{}: {}W-{}L | {}",
                pick4(
                    locale,
                    "轮抽牌组",
                    "輪抽牌組",
                    "Draft Deck",
                    "ドラフトデッキ"
                ),
                draft.wins,
                draft.losses,
                draft_medal_label(draft.medal(), locale)
            )),
            false,
            theme,
        );
        let buf = frame.buffer_mut();
        let mut y = left.y;
        let max_y = left.y + left.height;
        if let Some(deck) = draft.deck() {
            let an = analyze_deck(&deck, &data.catalog);
            let summary = [
                format!(
                    "{}: {} | {}: {}",
                    pick4(locale, "阵营", "陣營", "Faction", "勢力"),
                    data.faction_name(locale, deck.faction),
                    pick4(locale, "领袖", "領袖", "Leader", "リーダー"),
                    data.card_name_by_id(locale, deck.leader)
                ),
                format!(
                    "U:{} S:{} ★{} | Σ{} (Avg {}.{})",
                    an.unit_count,
                    an.special_count,
                    an.hero_count,
                    an.total_base_strength,
                    an.avg_unit_strength_x10 / 10,
                    an.avg_unit_strength_x10 % 10
                ),
                format!(
                    "C:{}({}) R:{}({}) S:{}({}) | Spy:{} Med:{} Dec:{}",
                    an.close_units,
                    an.close_strength,
                    an.ranged_units,
                    an.ranged_strength,
                    an.siege_units,
                    an.siege_strength,
                    an.spy_count,
                    an.medic_count,
                    an.decoy_count
                ),
            ];
            for l in summary {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    left,
                    left.x,
                    y,
                    &l,
                    Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
                );
                y += 1;
            }
            y += 1;
            let mut counts = std::collections::BTreeMap::<CardDefId, usize>::new();
            for &cid in &deck.cards {
                *counts.entry(cid).or_insert(0) += 1;
            }
            for (cid, cnt) in counts {
                if y >= max_y {
                    break;
                }
                let name = data.card_name_by_id(locale, cid);
                let str_b = data
                    .catalog
                    .get(cid)
                    .map(|d| format!("{} x{cnt}", d.base_strength))
                    .unwrap_or_default();
                draw_row_with_right_badge(
                    buf,
                    Rect::new(left.x, y, left.width, 1),
                    left.x,
                    &format!(" · {name}"),
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                    &str_b,
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
                y += 1;
            }
        }

        // Right: Next canonical NPC Opponent Dossier
        render_npc_opponent_card(
            frame,
            cols[1],
            draft
                .current_opponent_id
                .as_deref()
                .and_then(|id| data.world.npc(id)),
            pick4(
                locale,
                "下一位轮抽对手",
                "下一位輪抽對手",
                "Next Draft Opponent",
                "次の対戦相手",
            ),
            data,
            sprites,
            locale,
            graphics_mode,
            theme,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_completed(
        &self,
        frame: &mut Frame,
        area: Rect,
        draft: &DraftSession,
        progress: &ProgressRecord,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(area);
        let left = render_panel_styled(
            frame.buffer_mut(),
            cols[0],
            Some(pick4(
                locale,
                "轮抽征程结算",
                "輪抽征程結算",
                "Draft Run Summary",
                "ドラフト結果",
            )),
            theme.panel_bg,
            theme.hero_gold,
            true,
            theme,
        );
        let s = &progress.draft_stats;
        let lines = [
            format!(
                "{}: {}W - {}L",
                pick4(locale, "最终战绩", "最終戰績", "Final Record", "最終成績"),
                draft.wins,
                draft.losses
            ),
            format!(
                "{}: {}",
                pick4(locale, "荣获勋章", "榮獲勳章", "Awarded Medal", "獲得勲章"),
                draft_medal_label(draft.medal(), locale)
            ),
            format!(
                "{}: {} | {}: {}/5 | W:{} L:{}",
                pick4(locale, "总通关", "總通關", "Clears", "制覇"),
                s.runs_cleared,
                pick4(locale, "最高", "最高", "Best", "最高"),
                s.best_wins,
                s.total_wins,
                s.total_losses
            ),
            pick4(
                locale,
                "按 Enter 开启新一轮酒馆轮抽竞技场！",
                "按 Enter 開啟新一輪酒館輪抽競技場！",
                "Press Enter to start a fresh Tavern Draft run!",
                "Enter で新しいドラフト挑戦を開始！",
            )
            .to_string(),
        ];
        let buf = frame.buffer_mut();
        for (i, line) in lines.iter().enumerate() {
            let y = left.y + 1 + (i as u16) * 2;
            if y >= left.y + left.height {
                break;
            }
            draw_text_clipped(
                buf,
                left,
                left.x + 1,
                y,
                line,
                Style::default()
                    .fg(if i <= 1 { theme.hero_gold } else { theme.text })
                    .bg(theme.panel_bg)
                    .add_modifier(if i <= 1 {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            );
        }

        let right = render_panel(
            frame.buffer_mut(),
            cols[1],
            Some(pick4(
                locale,
                "出战领袖",
                "出戰領袖",
                "Draft Leader",
                "使用リーダー",
            )),
            false,
            theme,
        );
        if let Some(lid) = draft.chosen_leader
            && let Some(ld) = data.catalog.get(lid)
        {
            let (sp, _) = sprites.card_or_fallback(&ld.sprite_key, ld.faction);
            render_portrait_box(
                frame.buffer_mut(),
                right,
                sp,
                ld.faction,
                &data.card_name(locale, ld),
                Some(draft_medal_label(draft.medal(), locale)),
                graphics_mode,
                theme,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Tavern Endless Gauntlet (`Screen::Gauntlet`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct GauntletDeckOption {
    pub label: String,
    pub deck: DeckList,
}

#[derive(Debug, Default, Clone)]
pub struct GauntletHits {
    pub deck_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
    pub modal_buttons: Vec<HitRect>,
}

pub enum GauntletUiEvent {
    StartRun(DeckList),
    LaunchNextMatch,
    AbandonRun,
    Back,
}

#[derive(Debug, Default)]
pub struct GauntletUiState {
    pub deck_cursor: usize,
    pub deck_scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub confirm_abandon_open: bool,
    pub confirm_abandon_cursor: usize,
    pub notice: Option<String>,
    pub hits: GauntletHits,
}

impl GauntletUiState {
    pub fn collect_legal_decks(
        career: &CareerState,
        progress: &ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Vec<GauntletDeckOption> {
        let mut out = Vec::new();
        // 1. Named Free Deck Slots (up to 8)
        for (idx, slot) in progress.named_decks.iter().enumerate() {
            if let Some(named) = slot
                && DeckValidator::validate(&named.deck, &data.catalog, None).is_ok()
            {
                out.push(GauntletDeckOption {
                    label: format!(
                        "★ #{} {} [{}]",
                        idx + 1,
                        named.name,
                        named.deck.faction.code()
                    ),
                    deck: named.deck.clone(),
                });
            }
        }
        // 2. Legacy free_decks (skip exact duplicates already listed in named slots)
        for (&fac, deck) in &progress.free_decks {
            if DeckValidator::validate(deck, &data.catalog, None).is_ok()
                && !out.iter().any(|e| &e.deck == deck)
            {
                out.push(GauntletDeckOption {
                    label: format!(
                        "★ {} [{}]",
                        pick4(locale, "自由牌组", "自由牌組", "Free Deck", "フリー"),
                        fac.code()
                    ),
                    deck: deck.clone(),
                });
            }
        }
        // 3. Legal Career Saved Decks
        for (&fac, deck) in &career.saved_decks {
            if DeckValidator::validate(deck, &data.catalog, None).is_ok() {
                out.push(GauntletDeckOption {
                    label: format!(
                        "{}: {} [{}]",
                        pick4(locale, "生涯", "生涯", "Career", "キャリア"),
                        data.faction_name(locale, fac),
                        fac.code()
                    ),
                    deck: deck.clone(),
                });
            }
        }
        // 4. All 10 Official Curated Presets
        for preset in &data.presets {
            out.push(GauntletDeckOption {
                label: format!(
                    "{} [{}]",
                    data.tr(locale, &preset.name_key),
                    preset.deck.faction.code()
                ),
                deck: preset.deck.clone(),
            });
        }
        out
    }

    fn has_active_run(progress: &ProgressRecord) -> bool {
        progress.active_gauntlet.as_ref().is_some_and(|g| g.active)
    }

    pub fn handle_action(
        &mut self,
        action: InputAction,
        career: &CareerState,
        progress: &ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<GauntletUiEvent> {
        if self.confirm_abandon_open {
            match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.confirm_abandon_cursor = 1 - self.confirm_abandon_cursor;
                }
                InputAction::Confirm => {
                    let do_abandon = self.confirm_abandon_cursor == 1;
                    self.confirm_abandon_open = false;
                    if do_abandon {
                        self.focus_buttons = false;
                        self.button_cursor = 0;
                        return Some(GauntletUiEvent::AbandonRun);
                    }
                }
                InputAction::Cancel => self.confirm_abandon_open = false,
                _ => {}
            }
            return None;
        }

        if Self::has_active_run(progress) {
            match action {
                InputAction::MoveLeft | InputAction::MoveUp => {
                    self.button_cursor = (self.button_cursor + 2) % 3;
                }
                InputAction::MoveRight | InputAction::MoveDown => {
                    self.button_cursor = (self.button_cursor + 1) % 3;
                }
                InputAction::Confirm => match self.button_cursor {
                    0 => return Some(GauntletUiEvent::LaunchNextMatch),
                    1 => {
                        self.confirm_abandon_open = true;
                        self.confirm_abandon_cursor = 0;
                    }
                    _ => return Some(GauntletUiEvent::Back),
                },
                InputAction::Cancel | InputAction::Quit => return Some(GauntletUiEvent::Back),
                _ => {}
            }
            return None;
        }

        let decks = Self::collect_legal_decks(career, progress, data, locale);
        let len = decks.len();
        self.button_cursor = self.button_cursor.min(1);
        match action {
            InputAction::MoveUp => {
                if self.focus_buttons {
                    self.focus_buttons = false;
                } else if len > 0 {
                    self.deck_cursor = (self.deck_cursor + len - 1) % len;
                }
            }
            InputAction::MoveDown => {
                if !self.focus_buttons {
                    if len > 0 && self.deck_cursor + 1 < len {
                        self.deck_cursor += 1;
                    } else {
                        self.focus_buttons = true;
                    }
                }
            }
            InputAction::PagePrev => {
                self.deck_cursor = self.deck_cursor.saturating_sub(6);
            }
            InputAction::PageNext if len > 0 => {
                self.deck_cursor = (self.deck_cursor + 6).min(len - 1);
            }
            InputAction::MoveLeft | InputAction::MoveRight if self.focus_buttons => {
                self.button_cursor = 1 - self.button_cursor;
            }
            InputAction::Confirm => {
                if self.focus_buttons && self.button_cursor == 1 {
                    return Some(GauntletUiEvent::Back);
                }
                if let Some(opt) = decks.get(self.deck_cursor) {
                    return Some(GauntletUiEvent::StartRun(opt.deck.clone()));
                }
            }
            InputAction::Cancel | InputAction::Quit => return Some(GauntletUiEvent::Back),
            _ => {}
        }
        None
    }

    pub fn handle_hover(&mut self, pos: Position) {
        if self.confirm_abandon_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_abandon_cursor = i;
            }
            return;
        }
        for &(r, idx) in &self.hits.deck_rows {
            if r.contains(pos) {
                self.deck_cursor = idx;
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
        career: &CareerState,
        progress: &ProgressRecord,
        data: &Data,
        locale: Locale,
    ) -> Option<GauntletUiEvent> {
        if self.confirm_abandon_open {
            if let Some(i) = hover_index(&self.hits.modal_buttons, pos) {
                self.confirm_abandon_cursor = i;
                return self.handle_action(InputAction::Confirm, career, progress, data, locale);
            }
            return None;
        }
        if let Some(idx) = self
            .hits
            .deck_rows
            .iter()
            .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            let already = !self.focus_buttons && self.deck_cursor == idx;
            self.deck_cursor = idx;
            self.focus_buttons = false;
            if already {
                let decks = Self::collect_legal_decks(career, progress, data, locale);
                if let Some(opt) = decks.get(idx) {
                    return Some(GauntletUiEvent::StartRun(opt.deck.clone()));
                }
            }
            return None;
        }
        if let Some(i) = hover_index(&self.hits.button_rects, pos) {
            self.button_cursor = i;
            self.focus_buttons = true;
            return self.handle_action(InputAction::Confirm, career, progress, data, locale);
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        career: &CareerState,
        progress: &ProgressRecord,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.hits = GauntletHits::default();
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

        let gstats = &progress.gauntlet_stats;
        let top = render_panel(
            frame.buffer_mut(),
            outer[0],
            Some(&format!(
                "{} | {}: {} | {}: {} | {}: {}",
                pick4(
                    locale,
                    "无尽连胜挑战 (Tavern Gauntlet)",
                    "無盡連勝挑戰 (Tavern Gauntlet)",
                    "Tavern Endless Gauntlet",
                    "エンドレス連勝挑戦"
                ),
                pick4(locale, "最高连胜", "最高連勝", "Best Streak", "最高連勝"),
                gstats.best_streak,
                pick4(locale, "累计胜场", "累計勝場", "Total Wins", "通算勝利"),
                gstats.total_wins,
                pick4(locale, "开局", "開局", "Runs", "挑戦"),
                gstats.runs_started
            )),
            false,
            theme,
        );
        let sub = self
            .notice
            .as_deref()
            .unwrap_or_else(|| {
                if let Some(g) = progress.active_gauntlet.as_ref() {
                    if g.active {
                        pick4(
                            locale,
                            "连胜进行中！一败即止，难度阶梯：新手 → 熟练 → 老手 → 大师（不计生涯存档）",
                            "連勝進行中！一敗即止，難度階梯：新手 → 熟練 → 老手 → 大師（不計生涯存檔）",
                            "Gauntlet LIVE! One loss ends the run · Tiers: Novice -> Adept -> Veteran -> Master",
                            "連勝挑戦中！1敗で終了 · 難易度階段：初級→中級→上級→達人",
                        )
                    } else {
                        pick4(
                            locale,
                            "上一轮无尽连胜已结束，请重新选择任意合法牌组再战！",
                            "上一輪無盡連勝已結束，請重新選擇任意合法牌組再戰！",
                            "Previous Gauntlet run ended — pick any legal deck to challenge again!",
                            "前回の挑戦が終了しました。デッキを選んで再挑戦してください！",
                        )
                    }
                } else {
                    pick4(
                        locale,
                        "挑选官方预设 / 命名自由卡组 / 生涯卡组开启无尽连胜挑战（绝不污染生涯）",
                        "挑選官方預設 / 命名自由卡組 / 生涯卡組開啟無盡連勝挑戰（絕不污染生涯）",
                        "Choose any Official Preset, Named Free Deck, or Career Deck to begin!",
                        "公式・名前付きフリー・キャリアデッキから選んで連勝挑戦を開始！",
                    )
                }
            });
        draw_centered_text(
            frame.buffer_mut(),
            top,
            top.y,
            sub,
            Style::default()
                .fg(theme.hero_gold)
                .bg(theme.panel_bg)
                .add_modifier(Modifier::BOLD),
        );

        let active_run = progress.active_gauntlet.as_ref().filter(|g| g.active);
        if let Some(g) = active_run {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
                .split(outer[1]);

            // Left: Live Streak + Difficulty Tier Ladder + Faction Leaderboard
            let left = render_panel_styled(
                frame.buffer_mut(),
                cols[0],
                Some(&format!(
                    "{}: {} | {}: {}",
                    pick4(locale, "当前连胜", "當前連勝", "Current Streak", "現在連勝"),
                    g.streak,
                    pick4(locale, "当前阶梯", "當前階梯", "Tier", "階級"),
                    npc_tier_label(g.current_tier(), locale)
                )),
                theme.panel_bg,
                theme.hero_gold,
                true,
                theme,
            );
            let buf = frame.buffer_mut();
            let mut y = left.y;
            let max_y = left.y + left.height;
            let cur_tier = g.current_tier();
            let ladder = [
                NpcDifficulty::Novice,
                NpcDifficulty::Adept,
                NpcDifficulty::Veteran,
                NpcDifficulty::Master,
            ]
            .iter()
            .map(|&t| {
                let lbl = npc_tier_label(t, locale);
                if t == cur_tier {
                    format!("[▸{lbl}]")
                } else {
                    lbl.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(" -> ");
            if y < max_y {
                draw_text_clipped(
                    buf,
                    left,
                    left.x,
                    y,
                    &ladder,
                    Style::default()
                        .fg(theme.buff_green)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 2;
            }
            let an = analyze_deck(&g.player_deck, &data.catalog);
            let deck_lines = [
                format!(
                    "{}: {} | {}",
                    pick4(locale, "出战阵营", "出戰陣營", "Faction", "勢力"),
                    data.faction_name(locale, g.player_deck.faction),
                    data.card_name_by_id(locale, g.player_deck.leader)
                ),
                format!(
                    "U:{} S:{} ★{} | Σ{} (Avg {}.{})",
                    an.unit_count,
                    an.special_count,
                    an.hero_count,
                    an.total_base_strength,
                    an.avg_unit_strength_x10 / 10,
                    an.avg_unit_strength_x10 % 10
                ),
            ];
            for dl in deck_lines {
                if y >= max_y {
                    break;
                }
                draw_text_clipped(
                    buf,
                    left,
                    left.x,
                    y,
                    &dl,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
                y += 1;
            }
            y += 1;
            if y < max_y {
                draw_text_clipped(
                    buf,
                    left,
                    left.x,
                    y,
                    pick4(
                        locale,
                        "── 各阵营历史最高连胜 ──",
                        "── 各陣營歷史最高連勝 ──",
                        "── Best Streak by Faction ──",
                        "── 勢力別最高連勝記録 ──",
                    ),
                    Style::default()
                        .fg(theme.accent)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                y += 1;
            }
            for &fac in &Faction::PLAYABLE {
                if y >= max_y {
                    break;
                }
                let best = gstats.best_by_faction.get(&fac).copied().unwrap_or(0);
                draw_row_with_right_badge(
                    buf,
                    Rect::new(left.x, y, left.width, 1),
                    left.x,
                    &format!(" {}", data.faction_name(locale, fac)),
                    Style::default()
                        .fg(theme.faction_color(fac))
                        .bg(theme.panel_bg),
                    &format!("{best}"),
                    Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
                );
                y += 1;
            }

            // Right: Next Canonical NPC Opponent
            render_npc_opponent_card(
                frame,
                cols[1],
                g.current_opponent_id
                    .as_deref()
                    .and_then(|id| data.world.npc(id)),
                pick4(
                    locale,
                    "下一位无尽对手",
                    "下一位無盡對手",
                    "Next Gauntlet Opponent",
                    "次の連勝対戦相手",
                ),
                data,
                sprites,
                locale,
                graphics_mode,
                theme,
            );

            let specs = [
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Enter] 出战下一场",
                        "[Enter] 出戰下一場",
                        "[Enter] Fight Next",
                        "[Enter] 次の対戦へ",
                    ),
                    theme.hero_gold,
                ),
                ButtonSpec::new(
                    pick4(locale, "放弃连胜", "放棄連勝", "Abandon Run", "挑戦放棄"),
                    theme.debuff_red,
                ),
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Esc] 暂离保存",
                        "[Esc] 暫離保存",
                        "[Esc] Save & Back",
                        "[Esc] 保存して戻る",
                    ),
                    theme.border,
                ),
            ];
            self.hits.button_rects = render_button_bar(
                frame,
                outer[2],
                &specs,
                self.button_cursor,
                !self.confirm_abandon_open,
                ButtonOrientation::Horizontal,
                2,
                theme,
                glyphs,
            );
        } else {
            // Deck Selection Lobby + Per-Faction Leaderboard
            let decks = Self::collect_legal_decks(career, progress, data, locale);
            if decks.is_empty() {
                self.deck_cursor = 0;
                self.deck_scroll = 0;
            } else if self.deck_cursor >= decks.len() {
                self.deck_cursor = decks.len() - 1;
            }

            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(48), Constraint::Percentage(52)])
                .split(outer[1]);

            let list_inner = render_panel(
                frame.buffer_mut(),
                cols[0],
                Some(&format!(
                    "{} ({})",
                    pick4(
                        locale,
                        "选择出战牌组",
                        "選擇出戰牌組",
                        "Select Legal Deck",
                        "出撃デッキ選択"
                    ),
                    decks.len()
                )),
                !self.focus_buttons,
                theme,
            );
            let vis = list_inner.height as usize;
            if vis > 0 && !decks.is_empty() {
                if self.deck_cursor < self.deck_scroll {
                    self.deck_scroll = self.deck_cursor;
                } else if self.deck_cursor >= self.deck_scroll + vis {
                    self.deck_scroll = self.deck_cursor + 1 - vis;
                }
                let buf = frame.buffer_mut();
                for row in 0..vis {
                    let idx = self.deck_scroll + row;
                    let Some(opt) = decks.get(idx) else {
                        break;
                    };
                    let y = list_inner.y + row as u16;
                    let r = Rect::new(list_inner.x, y, list_inner.width, 1);
                    let sel = !self.focus_buttons && idx == self.deck_cursor;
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
                    let badge = format!("{}c", opt.deck.cards.len());
                    draw_row_with_right_badge(
                        buf,
                        r,
                        r.x,
                        &format!("{prefix}{}", opt.label),
                        st,
                        &badge,
                        Style::default()
                            .fg(theme.faction_color(opt.deck.faction))
                            .bg(if sel { theme.select_bg } else { theme.panel_bg }),
                    );
                    self.hits.deck_rows.push((r, idx));
                }
            }

            let right = render_panel(
                frame.buffer_mut(),
                cols[1],
                Some(pick4(
                    locale,
                    "牌组预览 & 阵营连胜榜",
                    "牌組預覽 & 陣營連勝榜",
                    "Deck Preview & Streak Board",
                    "デッキ詳細・連勝ランキング",
                )),
                false,
                theme,
            );
            let rsplit = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(7), Constraint::Length(8)])
                .split(right);
            if let Some(opt) = decks.get(self.deck_cursor)
                && let Some(ld) = data.catalog.get(opt.deck.leader)
            {
                let (sp, _) = sprites.card_or_fallback(&ld.sprite_key, opt.deck.faction);
                render_portrait_box(
                    frame.buffer_mut(),
                    rsplit[0],
                    sp,
                    opt.deck.faction,
                    &data.card_name(locale, ld),
                    Some(opt.deck.faction.code()),
                    graphics_mode,
                    theme,
                );
            }
            let board = rsplit[1];
            let buf = frame.buffer_mut();
            let mut y = board.y;
            let max_y = board.y + board.height;
            if let Some(opt) = decks.get(self.deck_cursor) {
                let an = analyze_deck(&opt.deck, &data.catalog);
                if y < max_y {
                    draw_text_clipped(
                        buf,
                        board,
                        board.x,
                        y,
                        &format!(
                            "U:{} S:{} ★{} | Σ{} (Avg {}.{})",
                            an.unit_count,
                            an.special_count,
                            an.hero_count,
                            an.total_base_strength,
                            an.avg_unit_strength_x10 / 10,
                            an.avg_unit_strength_x10 % 10
                        ),
                        Style::default()
                            .fg(theme.hero_gold)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    y += 1;
                }
            }
            if y < max_y {
                draw_text_clipped(
                    buf,
                    board,
                    board.x,
                    y,
                    pick4(
                        locale,
                        "各阵营最高连胜纪录:",
                        "各陣營最高連勝紀錄:",
                        "Best Streak by Faction:",
                        "勢力別最高連勝:",
                    ),
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
                y += 1;
            }
            for &fac in &Faction::PLAYABLE {
                if y >= max_y {
                    break;
                }
                let best = gstats.best_by_faction.get(&fac).copied().unwrap_or(0);
                draw_row_with_right_badge(
                    buf,
                    Rect::new(board.x, y, board.width, 1),
                    board.x,
                    &format!(" {}", data.faction_name(locale, fac)),
                    Style::default()
                        .fg(theme.faction_color(fac))
                        .bg(theme.panel_bg),
                    &format!("{best}"),
                    Style::default().fg(theme.buff_green).bg(theme.panel_bg),
                );
                y += 1;
            }

            let specs = [
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Enter] 开启无尽连胜",
                        "[Enter] 開啟無盡連勝",
                        "[Enter] Start Gauntlet",
                        "[Enter] 連勝挑戦開始",
                    ),
                    theme.hero_gold,
                )
                .enabled(!decks.is_empty()),
                ButtonSpec::new(
                    pick4(
                        locale,
                        "[Esc] 返回",
                        "[Esc] 返回",
                        "[Esc] Back",
                        "[Esc] 戻る",
                    ),
                    theme.border,
                ),
            ];
            self.hits.button_rects = render_button_bar(
                frame,
                outer[2],
                &specs,
                self.button_cursor.min(1),
                self.focus_buttons,
                ButtonOrientation::Horizontal,
                2,
                theme,
                glyphs,
            );
        }

        if self.confirm_abandon_open {
            self.hits.modal_buttons = render_abandon_modal(
                frame,
                area,
                pick4(
                    locale,
                    "确认放弃当前无尽连胜?",
                    "確認放棄當前無盡連勝?",
                    "Abandon Current Gauntlet Streak?",
                    "現在の連勝挑戦を放棄しますか?",
                ),
                self.confirm_abandon_cursor,
                locale,
                theme,
                glyphs,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_npc_opponent_card(
    frame: &mut Frame,
    area: Rect,
    npc: Option<&gwt_core::NpcDef>,
    title: &str,
    data: &Data,
    sprites: &Sprites,
    locale: Locale,
    graphics_mode: GraphicsMode,
    theme: &ThemePalette,
) {
    let inner = render_panel(frame.buffer_mut(), area, Some(title), false, theme);
    let Some(npc) = npc else {
        draw_centered_text(
            frame.buffer_mut(),
            inner,
            inner.y + inner.height / 2,
            pick4(
                locale,
                "等待匹配原版对手…",
                "等待匹配原版對手…",
                "Matching canonical NPC opponent…",
                "対戦相手をマッチング中…",
            ),
            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
        );
        return;
    };
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(6), Constraint::Length(6)])
        .split(inner);
    let leader_def = data.catalog.get(npc.deck.leader);
    let leader_sp = leader_def
        .map(|d| sprites.card_or_fallback(&d.sprite_key, npc.faction).0)
        .unwrap_or_else(|| sprites.faction_emblem(npc.faction));
    render_portrait_box(
        frame.buffer_mut(),
        split[0],
        leader_sp,
        npc.faction,
        &data.card_name_by_id(locale, npc.deck.leader),
        Some(npc.faction.code()),
        graphics_mode,
        theme,
    );
    let info = split[1];
    let buf = frame.buffer_mut();
    let reg_name = data
        .world
        .region(&npc.region_id)
        .map(|r| data.tr(locale, &r.name_key))
        .unwrap_or(&npc.region_id);
    let lines = [
        format!(
            "{} ({})",
            data.tr(locale, &npc.name_key),
            npc_tier_label(npc.difficulty, locale)
        ),
        format!("{} | {reg_name}", data.faction_name(locale, npc.faction)),
        leader_def
            .map(|d| data.card_ability_desc(locale, d))
            .unwrap_or_default(),
    ];
    let mut y = info.y;
    let max_y = info.y + info.height;
    for (idx, line) in lines.iter().enumerate() {
        for wrapped in wrap_text_width(line, info.width as usize) {
            if y >= max_y {
                break;
            }
            draw_text_clipped(
                buf,
                info,
                info.x,
                y,
                &wrapped,
                Style::default()
                    .fg(if idx == 0 {
                        theme.hero_gold
                    } else if idx == 1 {
                        theme.accent
                    } else {
                        theme.text_dim
                    })
                    .bg(theme.panel_bg)
                    .add_modifier(if idx == 0 {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            );
            y += 1;
        }
    }
}

fn render_abandon_modal(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    cursor: usize,
    locale: Locale,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
) -> Vec<HitRect> {
    let modal = centered_rect(area, 54, 9);
    let minner = render_panel_styled(
        frame.buffer_mut(),
        modal,
        Some(title),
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
            "放弃将清空当前进行中的挑战进度（不影响生涯存档）",
            "放棄將清空當前進行中的挑戰進度（不影響生涯存檔）",
            "Abandoning ends this active run (your Career save is untouched)",
            "放棄すると進行中の挑戦が終了します（キャリアは保持されます）",
        ),
        Style::default()
            .fg(theme.debuff_red)
            .bg(theme.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    let specs = [
        ButtonSpec::new(
            pick4(
                locale,
                "[Esc] 继续挑战",
                "[Esc] 繼續挑戰",
                "[Esc] Keep Run",
                "[Esc] 続ける",
            ),
            theme.border,
        ),
        ButtonSpec::new(
            pick4(
                locale,
                "[Enter] 确认放弃",
                "[Enter] 確認放棄",
                "[Enter] Abandon",
                "[Enter] 放棄確定",
            ),
            theme.debuff_red,
        ),
    ];
    render_button_bar(
        frame,
        msplit[1],
        &specs,
        cursor,
        true,
        ButtonOrientation::Horizontal,
        2,
        theme,
        glyphs,
    )
}
