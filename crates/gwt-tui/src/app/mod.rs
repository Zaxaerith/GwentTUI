// SPDX-License-Identifier: GPL-3.0-only
//! Top-level Witcher 3 Gwent TUI (`App`) state machine, screen routing,
//! global hotkeys, mouse/gamepad dispatch, post-match settlement, and 30fps tick coordinator.

pub mod career;
pub mod deck_collection;
pub mod match_play;
pub mod modes;
pub mod replays;
pub mod screens;
pub mod tavern_modes;
#[cfg(test)]
mod tests;

use crate::app::career::{CareerEvent, CareerUiState};
use crate::app::deck_collection::{
    CollectionEvent, CollectionState, DeckBuilderEvent, DeckBuilderState,
};
use crate::app::match_play::{
    MatchContext, MatchControlFlow, MatchSession, MatchSettlement, MatchSubModal,
};
use crate::app::modes::{
    AchievementsState, DailyLobbyEvent, DailyLobbyState, LobbyChoice, PuzzlesLobbyState,
    TutorialsLobbyState, WorkshopEvent, WorkshopState,
};
use crate::app::replays::{ReplaysCoachState, ReplaysEvent};
use crate::app::screens::{
    OpponentKind, PlayHubState, QuickSetupState, ScreenHitMap, SettingsState, TitleState,
    apply_settings_delta, render_play_hub, render_quick_setup, render_settings_screen,
    render_title_stage,
};
use crate::app::tavern_modes::{
    DraftUiEvent, DraftUiState, GauntletUiEvent, GauntletUiState, draft_medal_label,
};
use crate::data::{Data, achievement_title, pick4};
use crate::input::{ActiveInputDevice, GamepadPromptStyle, InputAction, PromptGlyphs};
use crate::preview_stage::{PreviewEvent, PreviewStage};
use crate::renderer::sprite_loader::Sprites;
use crate::storage::{ProgressRecord, SettingsRecord, Storage};
use crate::widgets::battlefield::{LayoutTier, render_too_small_notice};
use crate::widgets::button_bar::hover_index;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use gwt_core::{
    AchievementId, CareerState, DailyChallenge, DailyScore, DeckList, DeckValidator, DraftPhase,
    DraftSession, Faction, GauntletSession, MatchOutcome, PuzzleDef, Side, TournamentId,
    TournamentRoundOutcome, TutorialLessonDef,
};
use ratatui::{Frame, layout::Position};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Title,
    PlayHub,
    QuickSetup,
    Match,
    Settings,
    Preview,
    Career,
    DeckBuilder,
    Collection,
    PuzzlesLobby,
    TutorialsLobby,
    DailyLobby,
    Draft,
    Gauntlet,
    Workshop,
    Achievements,
    ReplaysCoach,
}

pub struct App {
    pub data: Data,
    pub sprites: Sprites,
    pub storage: Storage,
    pub settings: SettingsRecord,
    pub career: CareerState,
    pub progress: ProgressRecord,
    pub screen: Screen,
    pub match_return_screen: Screen,
    pub sub_return_screen: Screen,
    pub should_quit: bool,
    pub external_engine_p2: Option<String>,
    pub active_device: ActiveInputDevice,
    pub detected_pad_style: GamepadPromptStyle,
    pub connected_gamepad: Option<String>,
    pub title: TitleState,
    pub play_hub: PlayHubState,
    pub quick_setup: QuickSetupState,
    pub settings_ui: SettingsState,
    pub preview: PreviewStage,
    pub career_ui: CareerUiState,
    pub deck_builder: DeckBuilderState,
    pub collection: CollectionState,
    pub puzzles_lobby: PuzzlesLobbyState,
    pub tutorials_lobby: TutorialsLobbyState,
    pub daily_lobby: DailyLobbyState,
    pub draft_ui: DraftUiState,
    pub gauntlet_ui: GauntletUiState,
    pub workshop: WorkshopState,
    pub achievements_ui: AchievementsState,
    pub replays_ui: ReplaysCoachState,
    pub active_match: Option<MatchSession>,
    pub screen_hits: ScreenHitMap,
    pub saved_replay_count: usize,
    pub active_free_faction: Faction,
    pub status_toast: Option<String>,
    viewport_too_small: bool,
}

impl App {
    pub fn new(
        data: Data,
        sprites: Sprites,
        storage: Storage,
        settings: SettingsRecord,
        external_engine_p2: Option<String>,
        start_preview: bool,
    ) -> Self {
        let (loaded_career, c_warn) = storage.load_career();
        let career = loaded_career.unwrap_or_else(|| data.build_starter_career(2026));
        let (progress, p_warn) = storage.load_progress();
        let saved_replay_count = storage.replay_files().map(|v| v.len()).unwrap_or(0);
        let status_toast = c_warn.or(p_warn);
        let quick_setup = QuickSetupState::new(external_engine_p2.is_some());
        let active_free_faction = progress
            .free_decks
            .keys()
            .next()
            .copied()
            .unwrap_or(career.active_faction);
        let deck_builder = DeckBuilderState::open(&career, &progress, settings.free_mode, &data);

        Self {
            data,
            sprites,
            storage,
            settings,
            career,
            progress,
            screen: if start_preview {
                Screen::Preview
            } else {
                Screen::Title
            },
            match_return_screen: Screen::Title,
            sub_return_screen: Screen::PlayHub,
            should_quit: false,
            external_engine_p2,
            active_device: ActiveInputDevice::KeyboardMouse,
            detected_pad_style: GamepadPromptStyle::Xbox,
            connected_gamepad: None,
            title: TitleState::default(),
            play_hub: PlayHubState::default(),
            quick_setup,
            settings_ui: SettingsState::default(),
            preview: PreviewStage::new(),
            career_ui: CareerUiState::default(),
            deck_builder,
            collection: CollectionState::default(),
            puzzles_lobby: PuzzlesLobbyState::default(),
            tutorials_lobby: TutorialsLobbyState::default(),
            daily_lobby: DailyLobbyState::default(),
            draft_ui: DraftUiState::default(),
            gauntlet_ui: GauntletUiState::default(),
            workshop: WorkshopState::new(),
            achievements_ui: AchievementsState::default(),
            replays_ui: ReplaysCoachState::default(),
            active_match: None,
            screen_hits: ScreenHitMap::default(),
            saved_replay_count,
            active_free_faction,
            status_toast,
            viewport_too_small: false,
        }
    }

    pub fn toggle_free_mode(&mut self) {
        self.settings.free_mode = !self.settings.free_mode;
        let _ = self.storage.save_settings(&self.settings);
        if self.screen == Screen::DeckBuilder {
            self.deck_builder.sync_for_mode(
                &self.career,
                &self.progress,
                self.settings.free_mode,
                &self.data,
            );
        }
        let msg = if self.settings.free_mode {
            pick4(
                self.settings.locale,
                "已切换至自由模式：185 全卡 & 全地区/全对手开放（不计生涯进度）",
                "已切換至自由模式：185 全卡 & 全地區/全對手開放（不計生涯進度）",
                "Free Mode ON: All 185 cards & all opponents open (career untouched)",
                "フリーモードON：全185枚＆全対戦相手開放（キャリア未反映）",
            )
        } else {
            pick4(
                self.settings.locale,
                "已切换至生涯模式：遵循收集锁与大陆解锁进度",
                "已切換至生涯模式：遵循收集鎖與大陸解鎖進度",
                "Career Mode ON: Collection lock & Continent progression active",
                "キャリアモードON：収集制限＆大陸進行が有効",
            )
        };
        self.status_toast = Some(msg.to_string());
        if self.screen == Screen::Career {
            self.career_ui.notice = Some(msg.to_string());
        }
    }

    pub fn tick(&mut self, dt: Duration, gamepad_pass_held: bool) {
        if self.screen == Screen::Match {
            if let Some(session) = &mut self.active_match {
                if self.viewport_too_small {
                    session.pass_hold.on_hold_key_release();
                }
                session.tick(
                    dt,
                    gamepad_pass_held && !self.viewport_too_small,
                    self.settings.pass_confirm_mode,
                    self.settings.anim_speed,
                    &self.data,
                    self.settings.locale,
                );
            }
            self.settle_match_if_needed();
        }
        self.workshop.tick(self.settings.locale);
        self.replays_ui.tick();
    }

    pub fn on_focus_lost(&mut self) {
        if let Some(session) = &mut self.active_match {
            session.on_focus_lost();
        }
    }

    pub fn handle_key_event(&mut self, key: KeyEvent) {
        self.active_device = ActiveInputDevice::KeyboardMouse;
        if self.viewport_too_small {
            if key.kind == KeyEventKind::Press
                && matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | 'Q'))
            {
                self.should_quit = true;
            }
            return;
        }

        if key.kind == KeyEventKind::Press
            && self.screen == Screen::Match
            && let Some(session) = &mut self.active_match
            && session.skip_round_banner()
        {
            return;
        }

        // Raw text input mode for Workshop gwz1: paste/import
        if self.screen == Screen::Workshop && self.workshop.import_mode {
            if key.kind == KeyEventKind::Press {
                self.workshop
                    .handle_raw_key(key, &self.data, self.settings.locale);
            }
            return;
        }

        // Raw text input mode for DeckBuilder rename slot / gwd1: paste import
        if self.screen == Screen::DeckBuilder && self.deck_builder.is_text_input_active() {
            if key.kind == KeyEventKind::Press
                && let Some(ev) = self.deck_builder.handle_raw_key(
                    key,
                    &self.career,
                    self.settings.free_mode,
                    &self.data,
                    self.settings.locale,
                )
            {
                self.apply_deck_builder_event(ev);
            }
            return;
        }

        // [W] launches Coach What-If practice branch directly from active Replay scrubber
        if key.kind == KeyEventKind::Press
            && self.screen == Screen::ReplaysCoach
            && self.replays_ui.active.is_some()
            && matches!(key.code, KeyCode::Char('w' | 'W'))
        {
            if let Some(ev) = self
                .replays_ui
                .build_what_if_event(&self.data, self.settings.locale)
            {
                self.apply_replays_event(ev);
            }
            return;
        }

        // [V] toggles 22-settlement dots on the Continent Map
        if key.kind == KeyEventKind::Press
            && self.screen == Screen::Career
            && !self.career_ui.confirm_reset_open
            && matches!(key.code, KeyCode::Char('v' | 'V'))
        {
            self.career_ui.toggle_settlements(self.settings.locale);
            return;
        }

        // AI vs AI Spectate direct playback controls ([Space] Pause/Play, [N] Step, [S] Speed, [V] View)
        if self.screen == Screen::Match
            && let Some(session) = &mut self.active_match
            && session.is_spectate()
            && !session.is_finished()
            && session.sub_modal == MatchSubModal::None
        {
            if key.kind == KeyEventKind::Press {
                match key.code {
                    KeyCode::Char(' ') => {
                        session.spectate_paused = !session.spectate_paused;
                        return;
                    }
                    KeyCode::Char('n' | 'N') => {
                        session.spectate_paused = true;
                        session.spectate_step_budget =
                            session.spectate_step_budget.saturating_add(1);
                        return;
                    }
                    KeyCode::Char('s' | 'S') => {
                        self.settings.anim_speed = self.settings.anim_speed.next();
                        let _ = self.storage.save_settings(&self.settings);
                        return;
                    }
                    KeyCode::Char('v' | 'V') => {
                        session.viewer = session.viewer.opponent();
                        session.hand_cursor = 0;
                        session.inspected = None;
                        return;
                    }
                    _ => {}
                }
            } else if key.code == KeyCode::Char(' ') {
                return;
            }
        }

        // Space hold-to-pass tracking in Match screen
        if self.screen == Screen::Match && key.code == KeyCode::Char(' ') {
            if let Some(session) = &mut self.active_match {
                match key.kind {
                    KeyEventKind::Press | KeyEventKind::Repeat => {
                        session.handle_space_hold(self.settings.pass_confirm_mode);
                    }
                    KeyEventKind::Release => {
                        session.pass_hold.on_hold_key_release();
                    }
                }
            }
            return;
        }

        if key.kind != KeyEventKind::Press {
            return;
        }

        // [H] toggles official hint banner during Puzzle sessions
        if self.screen == Screen::Match
            && matches!(key.code, KeyCode::Char('h' | 'H'))
            && let Some(session) = &mut self.active_match
            && session.is_puzzle()
        {
            session.toggle_puzzle_hint();
            return;
        }

        if let Some(action) = self.settings.controls.map_key_event(key) {
            self.handle_action(action);
        }
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        self.active_device = ActiveInputDevice::KeyboardMouse;
        if self.viewport_too_small {
            return;
        }
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Moved => self.handle_hover(pos),
            MouseEventKind::Down(MouseButton::Left) => self.handle_click(pos),
            MouseEventKind::ScrollUp => self.handle_action(InputAction::MoveUp),
            MouseEventKind::ScrollDown => self.handle_action(InputAction::MoveDown),
            _ => {}
        }
    }

    pub fn handle_hover(&mut self, pos: Position) {
        match self.screen {
            Screen::Title => {
                for &(r, idx) in &self.screen_hits.list_rects {
                    if r.contains(pos) {
                        self.title.cursor = idx;
                        self.title.focus_buttons = false;
                        return;
                    }
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.title.button_cursor = i;
                    self.title.focus_buttons = true;
                }
            }
            Screen::PlayHub => {
                self.play_hub.hovered_tab = None;
                self.play_hub.hovered_mode_pill =
                    self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos));
                if self.play_hub.hovered_mode_pill {
                    return;
                }
                for &(r, tab) in &self.screen_hits.tab_rects {
                    if r.contains(pos) {
                        self.play_hub.hovered_tab = Some(tab);
                        return;
                    }
                }
                for &(r, idx) in &self.screen_hits.list_rects {
                    if r.contains(pos) {
                        self.play_hub.cursor = idx;
                        self.play_hub.focus_buttons = false;
                        return;
                    }
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.play_hub.button_cursor = i;
                    self.play_hub.focus_buttons = true;
                }
            }
            Screen::QuickSetup => {
                self.quick_setup.hovered_mode_pill =
                    self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos));
                if self.quick_setup.hovered_mode_pill {
                    return;
                }
                for &(r, idx) in &self.screen_hits.list_rects {
                    if r.contains(pos) {
                        self.quick_setup.cursor = idx;
                        self.quick_setup.focus_buttons = false;
                        return;
                    }
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.quick_setup.button_cursor = i;
                    self.quick_setup.focus_buttons = true;
                }
            }
            Screen::Settings => {
                self.settings_ui.hovered_mode_pill = false;
                if self.settings_ui.confirm_reset_open {
                    if let Some(i) = hover_index(&self.screen_hits.modal_buttons, pos) {
                        self.settings_ui.confirm_reset_cursor = i;
                    }
                    return;
                }
                if self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos)) {
                    self.settings_ui.hovered_mode_pill = true;
                    return;
                }
                for &(r, idx) in &self.screen_hits.list_rects {
                    if r.contains(pos) {
                        self.settings_ui.cursor = idx;
                        self.settings_ui.focus_buttons = false;
                        return;
                    }
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.settings_ui.button_cursor = i;
                    self.settings_ui.focus_buttons = true;
                }
            }
            Screen::Preview => self.preview.handle_hover(pos),
            Screen::Match => {
                if let Some(session) = &mut self.active_match {
                    session.handle_hover(pos, &self.data);
                }
            }
            Screen::Career => self.career_ui.handle_hover(pos),
            Screen::DeckBuilder => self.deck_builder.handle_hover(pos),
            Screen::Collection => self.collection.handle_hover(pos),
            Screen::PuzzlesLobby => self.puzzles_lobby.handle_hover(pos),
            Screen::TutorialsLobby => self.tutorials_lobby.handle_hover(pos),
            Screen::DailyLobby => self.daily_lobby.handle_hover(pos),
            Screen::Draft => self.draft_ui.handle_hover(pos),
            Screen::Gauntlet => self.gauntlet_ui.handle_hover(pos),
            Screen::Workshop => self.workshop.handle_hover(pos),
            Screen::Achievements => self.achievements_ui.handle_hover(pos),
            Screen::ReplaysCoach => self.replays_ui.handle_hover(pos),
        }
    }

    pub fn handle_action(&mut self, action: InputAction) {
        if self.viewport_too_small {
            if matches!(action, InputAction::Cancel | InputAction::Quit) {
                self.should_quit = true;
            }
            return;
        }
        // Global hotkeys active on all screens
        match action {
            InputAction::HotReloadAssets => {
                self.hot_reload_sprites();
                return;
            }
            InputAction::NextTheme if self.screen != Screen::Settings => {
                self.settings.theme = self.settings.theme.next();
                let _ = self.storage.save_settings(&self.settings);
                self.status_toast = Some(format!(
                    "Theme: {}",
                    self.settings.theme.name(self.settings.locale)
                ));
                return;
            }
            InputAction::NextLocale if self.screen != Screen::Settings => {
                self.settings.locale = crate::data::locale_next(self.settings.locale);
                let _ = self.storage.save_settings(&self.settings);
                self.status_toast = Some(format!(
                    "Language: {}",
                    crate::data::locale_label(self.settings.locale)
                ));
                return;
            }
            InputAction::ToggleRenderMode => {
                self.settings.graphics_mode = self.settings.graphics_mode.toggle();
                let _ = self.storage.save_settings(&self.settings);
                return;
            }
            InputAction::ToggleFilter
                if matches!(
                    self.screen,
                    Screen::Title
                        | Screen::PlayHub
                        | Screen::QuickSetup
                        | Screen::Career
                        | Screen::DeckBuilder
                        | Screen::Collection
                        | Screen::Settings
                ) && !self.settings_ui.confirm_reset_open
                    && !self.career_ui.confirm_reset_open
                    && !(self.screen == Screen::DeckBuilder
                        && self.deck_builder.is_text_input_active()) =>
            {
                self.toggle_free_mode();
                return;
            }
            _ => {}
        }

        match self.screen {
            Screen::Title => self.handle_title_action(action),
            Screen::PlayHub => self.handle_hub_action(action),
            Screen::QuickSetup => self.handle_setup_action(action),
            Screen::Settings => self.handle_settings_action(action),
            Screen::Preview => {
                if let Some(ev) = self.preview.handle_action(action, &self.sprites) {
                    match ev {
                        PreviewEvent::ReloadSprites => self.hot_reload_sprites(),
                        PreviewEvent::Close => self.screen = Screen::Title,
                    }
                }
            }
            Screen::Match => self.handle_match_action(action),
            Screen::Career => {
                let ev = self.career_ui.handle_action(
                    action,
                    &mut self.career,
                    self.settings.free_mode,
                    &self.data,
                    self.settings.locale,
                );
                if let Some(ev) = ev {
                    self.apply_career_event(ev);
                }
            }
            Screen::DeckBuilder => {
                let ev = self.deck_builder.handle_action(
                    action,
                    &mut self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                    self.settings.locale,
                );
                if let Some(ev) = ev {
                    self.apply_deck_builder_event(ev);
                }
            }
            Screen::Collection => {
                if let Some(ev) = self
                    .collection
                    .handle_action(action, &self.career, &self.data)
                {
                    match ev {
                        CollectionEvent::ToggleFreeMode => self.toggle_free_mode(),
                        CollectionEvent::Back => self.screen = self.sub_return_screen,
                    }
                }
            }
            Screen::PuzzlesLobby => {
                let count = self.data.puzzles.len();
                if let Some(choice) = self.puzzles_lobby.handle_action(action, count) {
                    match choice {
                        LobbyChoice::Start(idx) => {
                            if let Some(def) = self.data.puzzles.get(idx).cloned() {
                                self.launch_puzzle(def, false, Screen::PuzzlesLobby);
                            }
                        }
                        LobbyChoice::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::TutorialsLobby => {
                let count = self.data.tutorials.len();
                if let Some(choice) = self.tutorials_lobby.handle_action(action, count) {
                    match choice {
                        LobbyChoice::Start(idx) => {
                            if let Some(lesson) = self.data.tutorials.get(idx).cloned() {
                                self.launch_tutorial(lesson);
                            }
                        }
                        LobbyChoice::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::DailyLobby => {
                if let Some(ev) = self.daily_lobby.handle_action(action, &self.data) {
                    match ev {
                        DailyLobbyEvent::Start(ch) => self.launch_daily_challenge(&ch),
                        DailyLobbyEvent::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::Draft => {
                if let Some(ev) = self.draft_ui.handle_action(
                    action,
                    &mut self.progress,
                    &self.data,
                    self.settings.locale,
                ) {
                    self.apply_draft_event(ev);
                }
            }
            Screen::Gauntlet => {
                if let Some(ev) = self.gauntlet_ui.handle_action(
                    action,
                    &self.career,
                    &self.progress,
                    &self.data,
                    self.settings.locale,
                ) {
                    self.apply_gauntlet_event(ev);
                }
            }
            Screen::Workshop => {
                if let Some(ev) =
                    self.workshop
                        .handle_action(action, &self.data, self.settings.locale)
                {
                    self.apply_workshop_event(ev);
                }
            }
            Screen::Achievements => {
                if self.achievements_ui.handle_action(action) {
                    self.screen = Screen::PlayHub;
                }
            }
            Screen::ReplaysCoach => {
                if let Some(ev) = self.replays_ui.handle_action(
                    action,
                    &self.data,
                    &self.storage,
                    self.settings.locale,
                ) {
                    self.apply_replays_event(ev);
                }
            }
        }
    }

    fn handle_click(&mut self, pos: Position) {
        match self.screen {
            Screen::Title => {
                if let Some(idx) = self
                    .screen_hits
                    .list_rects
                    .iter()
                    .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
                {
                    let already_focused = !self.title.focus_buttons && self.title.cursor == idx;
                    self.title.cursor = idx;
                    self.title.focus_buttons = false;
                    if already_focused {
                        self.activate_title_item(idx);
                    }
                    return;
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.title.button_cursor = i;
                    self.title.focus_buttons = true;
                    self.activate_title_button(i);
                }
            }
            Screen::PlayHub => {
                if self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos)) {
                    self.toggle_free_mode();
                    return;
                }
                for &(r, tab) in &self.screen_hits.tab_rects {
                    if r.contains(pos) {
                        self.play_hub.category = tab;
                        self.play_hub.cursor = 0;
                        self.play_hub.focus_buttons = false;
                        return;
                    }
                }
                if let Some(idx) = self
                    .screen_hits
                    .list_rects
                    .iter()
                    .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
                {
                    let already_focused =
                        !self.play_hub.focus_buttons && self.play_hub.cursor == idx;
                    self.play_hub.cursor = idx;
                    self.play_hub.focus_buttons = false;
                    if already_focused {
                        self.activate_hub_item();
                    }
                    return;
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.play_hub.button_cursor = i;
                    self.play_hub.focus_buttons = true;
                    match i {
                        0 => self.activate_hub_item(),
                        1 => {
                            self.play_hub.category = (self.play_hub.category + 1) % 3;
                            self.play_hub.cursor = 0;
                        }
                        _ => self.screen = Screen::Title,
                    }
                }
            }
            Screen::QuickSetup => {
                if self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos)) {
                    self.toggle_free_mode();
                    return;
                }
                if let Some(idx) = self
                    .screen_hits
                    .list_rects
                    .iter()
                    .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
                {
                    self.quick_setup.cursor = idx;
                    self.quick_setup.focus_buttons = false;
                    self.step_setup_row(idx, true);
                    return;
                }
                if let Some(i) = hover_index(&self.screen_hits.button_rects, pos) {
                    self.quick_setup.button_cursor = i;
                    self.quick_setup.focus_buttons = true;
                    match i {
                        0 => self.launch_quick_match(),
                        1 => self.randomize_seed(),
                        _ => self.screen = Screen::Title,
                    }
                }
            }
            Screen::Settings => {
                if self.settings_ui.confirm_reset_open {
                    if let Some(i) = hover_index(&self.screen_hits.modal_buttons, pos) {
                        self.settings_ui.confirm_reset_cursor = i;
                        self.handle_settings_action(InputAction::Confirm);
                    }
                    return;
                }
                if self.screen_hits.mode_pill.is_some_and(|r| r.contains(pos)) {
                    self.toggle_free_mode();
                    return;
                }
                if let Some(idx) = self
                    .screen_hits
                    .list_rects
                    .iter()
                    .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
                {
                    self.settings_ui.cursor = idx;
                    self.settings_ui.focus_buttons = false;
                    if idx == 8 {
                        self.hot_reload_sprites();
                    } else if idx == 9 {
                        self.settings_ui.confirm_reset_open = true;
                        self.settings_ui.confirm_reset_cursor = 0;
                    } else {
                        apply_settings_delta(&mut self.settings, idx, true);
                        let _ = self.storage.save_settings(&self.settings);
                    }
                    return;
                }
                if hover_index(&self.screen_hits.button_rects, pos) == Some(0) {
                    let _ = self.storage.save_settings(&self.settings);
                    self.screen = Screen::Title;
                }
            }
            Screen::Preview => {
                if let Some(ev) = self.preview.handle_click(pos) {
                    match ev {
                        PreviewEvent::ReloadSprites => self.hot_reload_sprites(),
                        PreviewEvent::Close => self.screen = Screen::Title,
                    }
                }
            }
            Screen::Match => {
                let flow = if let Some(session) = &mut self.active_match {
                    session.handle_click(
                        pos,
                        self.settings.pass_confirm_mode,
                        self.settings.anim_speed,
                        &self.data,
                        &self.storage,
                        self.settings.locale,
                    )
                } else {
                    MatchControlFlow::ExitToMenu
                };
                self.settle_match_if_needed();
                self.apply_match_flow(flow);
            }
            Screen::Career => {
                let ev = self.career_ui.handle_click(
                    pos,
                    &mut self.career,
                    self.settings.free_mode,
                    &self.data,
                    self.settings.locale,
                );
                if let Some(ev) = ev {
                    self.apply_career_event(ev);
                }
            }
            Screen::DeckBuilder => {
                let ev = self.deck_builder.handle_click(
                    pos,
                    &mut self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                    self.settings.locale,
                );
                if let Some(ev) = ev {
                    self.apply_deck_builder_event(ev);
                }
            }
            Screen::Collection => {
                if let Some(ev) = self.collection.handle_click(pos) {
                    match ev {
                        CollectionEvent::ToggleFreeMode => self.toggle_free_mode(),
                        CollectionEvent::Back => self.screen = self.sub_return_screen,
                    }
                }
            }
            Screen::PuzzlesLobby => {
                let count = self.data.puzzles.len();
                if let Some(choice) = self.puzzles_lobby.handle_click(pos, count) {
                    match choice {
                        LobbyChoice::Start(idx) => {
                            if let Some(def) = self.data.puzzles.get(idx).cloned() {
                                self.launch_puzzle(def, false, Screen::PuzzlesLobby);
                            }
                        }
                        LobbyChoice::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::TutorialsLobby => {
                let count = self.data.tutorials.len();
                if let Some(choice) = self.tutorials_lobby.handle_click(pos, count) {
                    match choice {
                        LobbyChoice::Start(idx) => {
                            if let Some(lesson) = self.data.tutorials.get(idx).cloned() {
                                self.launch_tutorial(lesson);
                            }
                        }
                        LobbyChoice::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::DailyLobby => {
                if let Some(ev) = self.daily_lobby.handle_click(pos, &self.data) {
                    match ev {
                        DailyLobbyEvent::Start(ch) => self.launch_daily_challenge(&ch),
                        DailyLobbyEvent::Back => self.screen = Screen::PlayHub,
                    }
                }
            }
            Screen::Draft => {
                if let Some(ev) = self.draft_ui.handle_click(
                    pos,
                    &mut self.progress,
                    &self.data,
                    self.settings.locale,
                ) {
                    self.apply_draft_event(ev);
                }
            }
            Screen::Gauntlet => {
                if let Some(ev) = self.gauntlet_ui.handle_click(
                    pos,
                    &self.career,
                    &self.progress,
                    &self.data,
                    self.settings.locale,
                ) {
                    self.apply_gauntlet_event(ev);
                }
            }
            Screen::Workshop => {
                if let Some(ev) = self
                    .workshop
                    .handle_click(pos, &self.data, self.settings.locale)
                {
                    self.apply_workshop_event(ev);
                }
            }
            Screen::Achievements => {
                if self.achievements_ui.handle_click(pos) {
                    self.screen = Screen::PlayHub;
                }
            }
            Screen::ReplaysCoach => {
                if let Some(ev) = self.replays_ui.handle_click(
                    pos,
                    &self.data,
                    &self.storage,
                    self.settings.locale,
                ) {
                    self.apply_replays_event(ev);
                }
            }
        }
    }

    fn apply_career_event(&mut self, ev: CareerEvent) {
        match ev {
            CareerEvent::LaunchNpcMatch(npc_id) => self.launch_career_npc_match(&npc_id),
            CareerEvent::LaunchFreeNpcMatch {
                npc_id,
                tournament_id,
            } => self.launch_free_npc_match(&npc_id, tournament_id),
            CareerEvent::LaunchTournamentRound {
                tournament_id,
                npc_id,
            } => self.launch_tournament_match(tournament_id, &npc_id),
            CareerEvent::OpenDeckBuilder => {
                self.deck_builder = DeckBuilderState::open(
                    &self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                );
                self.sub_return_screen = Screen::Career;
                self.screen = Screen::DeckBuilder;
            }
            CareerEvent::OpenCollection => {
                self.sub_return_screen = Screen::Career;
                self.screen = Screen::Collection;
            }
            CareerEvent::ToggleFreeMode => self.toggle_free_mode(),
            CareerEvent::SaveCareer => {
                let _ = self.storage.save_career(&self.career);
                self.evaluate_career_achievements();
            }
            CareerEvent::ResetCareer => {
                let seed = (crate::storage::timestamp() as u32) ^ 0x2026_0519;
                self.career = self.data.build_starter_career(seed);
                let _ = self.storage.save_career(&self.career);
                self.career_ui.notice = Some(
                    pick4(
                        self.settings.locale,
                        "已重置为全新白果园初始生涯档案！",
                        "已重置為全新白果園初始生涯檔案！",
                        "Career reset to a fresh White Orchard start!",
                        "キャリアをホワイト・オーチャード初期状態にリセットしました！",
                    )
                    .to_string(),
                );
            }
            CareerEvent::Back => self.screen = Screen::Title,
        }
    }

    fn apply_deck_builder_event(&mut self, ev: DeckBuilderEvent) {
        match ev {
            DeckBuilderEvent::SavedCareer => {
                let _ = self.storage.save_career(&self.career);
            }
            DeckBuilderEvent::SaveFreeSlot { slot_idx, slot } => {
                self.progress.ensure_named_slots();
                let fac = slot.deck.faction;
                self.progress.free_decks.insert(fac, slot.deck.clone());
                if let Some(cell) = self.progress.named_decks.get_mut(slot_idx) {
                    *cell = Some(slot);
                }
                self.active_free_faction = fac;
                let _ = self.storage.save_progress(&self.progress);
            }
            DeckBuilderEvent::DeleteFreeSlot(slot_idx) => {
                self.progress.ensure_named_slots();
                if let Some(cell) = self.progress.named_decks.get_mut(slot_idx) {
                    *cell = None;
                }
                let _ = self.storage.save_progress(&self.progress);
                self.deck_builder.select_named_slot(
                    slot_idx,
                    &self.career,
                    &self.progress,
                    &self.data,
                );
            }
            DeckBuilderEvent::ToggleFreeMode => self.toggle_free_mode(),
            DeckBuilderEvent::Back => {
                self.screen = self.sub_return_screen;
            }
        }
    }

    fn apply_draft_event(&mut self, ev: DraftUiEvent) {
        match ev {
            DraftUiEvent::StartNewRun => {
                let seed = (crate::storage::timestamp() as u32) ^ 0xD4AF_2026;
                self.progress.active_draft = Some(DraftSession::new(seed));
                self.progress.draft_stats.runs_started =
                    self.progress.draft_stats.runs_started.saturating_add(1);
                let _ = self.storage.save_progress(&self.progress);
                self.draft_ui.choice_cursor = 0;
                self.draft_ui.focus_buttons = false;
                self.draft_ui.notice = None;
            }
            DraftUiEvent::SaveProgress => {
                let _ = self.storage.save_progress(&self.progress);
            }
            DraftUiEvent::LaunchDraftMatch => {
                self.launch_draft_match();
            }
            DraftUiEvent::AbandonRun => {
                self.progress.active_draft = None;
                let _ = self.storage.save_progress(&self.progress);
                self.draft_ui.notice = Some(
                    pick4(
                        self.settings.locale,
                        "已放弃当前轮抽挑战",
                        "已放棄當前輪抽挑戰",
                        "Draft run abandoned",
                        "ドラフト挑戦を放棄しました",
                    )
                    .to_string(),
                );
            }
            DraftUiEvent::Back => {
                self.screen = Screen::PlayHub;
            }
        }
    }

    fn apply_gauntlet_event(&mut self, ev: GauntletUiEvent) {
        match ev {
            GauntletUiEvent::StartRun(deck) => {
                let seed = (crate::storage::timestamp() as u32) ^ 0x6A01_2026;
                match GauntletSession::start(seed, deck, &self.data.catalog) {
                    Ok(mut session) => {
                        let _ = session.next_opponent(&self.data.world);
                        self.progress.active_gauntlet = Some(session);
                        self.progress.gauntlet_stats.runs_started =
                            self.progress.gauntlet_stats.runs_started.saturating_add(1);
                        let _ = self.storage.save_progress(&self.progress);
                        self.gauntlet_ui.button_cursor = 0;
                        self.gauntlet_ui.notice = None;
                    }
                    Err(errs) => {
                        self.gauntlet_ui.notice = Some(format!("Invalid deck: {errs:?}"));
                    }
                }
            }
            GauntletUiEvent::LaunchNextMatch => {
                self.launch_gauntlet_match();
            }
            GauntletUiEvent::AbandonRun => {
                if let Some(g) = &mut self.progress.active_gauntlet {
                    g.active = false;
                }
                let _ = self.storage.save_progress(&self.progress);
                self.gauntlet_ui.notice = Some(
                    pick4(
                        self.settings.locale,
                        "已放弃当前无尽连胜挑战",
                        "已放棄當前無盡連勝挑戰",
                        "Gauntlet run abandoned",
                        "連勝挑戦を放棄しました",
                    )
                    .to_string(),
                );
            }
            GauntletUiEvent::Back => {
                self.screen = Screen::PlayHub;
            }
        }
    }

    fn apply_workshop_event(&mut self, ev: WorkshopEvent) {
        match ev {
            WorkshopEvent::PlayTest(def) => {
                self.launch_puzzle(def, true, Screen::Workshop);
            }
            WorkshopEvent::SaveDraft(cp) => {
                self.progress.workshop_puzzles.retain(|p| p.id != cp.id);
                self.progress.workshop_puzzles.push(cp);
                let _ = self.storage.save_progress(&self.progress);
                self.workshop.notice = Some(
                    pick4(
                        self.settings.locale,
                        "残局草稿已保存至 progress.v1.json ✓",
                        "殘局草稿已保存至 progress.v1.json ✓",
                        "Workshop draft saved to progress.v1.json ✓",
                        "パズル草稿を progress.v1.json に保存しました ✓",
                    )
                    .to_string(),
                );
            }
            WorkshopEvent::Back => {
                self.screen = Screen::PlayHub;
            }
        }
    }

    fn apply_replays_event(&mut self, ev: ReplaysEvent) {
        match ev {
            ReplaysEvent::Close => self.screen = Screen::PlayHub,
            ReplaysEvent::LaunchWhatIf {
                record,
                target_ply,
                override_action,
                action_label,
            } => {
                self.launch_what_if_practice(&record, target_ply, override_action, action_label);
            }
        }
    }

    pub fn launch_what_if_practice(
        &mut self,
        record: &gwt_core::ReplayRecord,
        target_ply: u32,
        override_action: Option<gwt_core::PlayerAction>,
        action_label: String,
    ) {
        match gwt_ai::build_coach_what_if_state(
            record,
            target_ply,
            override_action,
            &self.data.catalog,
        ) {
            Ok(branch) => {
                let session = MatchSession::start_from_state(
                    branch.branch_state,
                    branch.actor,
                    gwt_ai::AiDifficulty::Veteran,
                    MatchContext::WhatIfPractice {
                        ply: branch.ply,
                        action_label,
                    },
                );
                self.active_match = Some(session);
                self.match_return_screen = Screen::ReplaysCoach;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.replays_ui.notice = Some(format!("What-If branch failed: {err}"));
            }
        }
    }

    fn handle_title_action(&mut self, action: InputAction) {
        match action {
            InputAction::MoveUp => {
                if self.title.focus_buttons {
                    self.title.focus_buttons = false;
                } else {
                    self.title.cursor =
                        (self.title.cursor + TitleState::MENU_COUNT - 1) % TitleState::MENU_COUNT;
                }
            }
            InputAction::MoveDown => {
                if !self.title.focus_buttons {
                    if self.title.cursor + 1 < TitleState::MENU_COUNT {
                        self.title.cursor += 1;
                    } else {
                        self.title.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft if self.title.focus_buttons => {
                self.title.button_cursor = (self.title.button_cursor + 3) % 4;
            }
            InputAction::MoveRight if self.title.focus_buttons => {
                self.title.button_cursor = (self.title.button_cursor + 1) % 4;
            }
            InputAction::Confirm => {
                if self.title.focus_buttons {
                    self.activate_title_button(self.title.button_cursor);
                } else {
                    self.activate_title_item(self.title.cursor);
                }
            }
            InputAction::Quit => self.should_quit = true,
            _ => {}
        }
    }

    fn activate_title_item(&mut self, idx: usize) {
        match idx {
            0 => {
                self.career_ui.tab_idx = 0;
                self.screen = Screen::Career;
            }
            1 => self.screen = Screen::QuickSetup,
            2 => self.screen = Screen::PlayHub,
            3 => self.screen = Screen::Preview,
            4 => self.screen = Screen::Settings,
            _ => self.should_quit = true,
        }
    }

    fn activate_title_button(&mut self, idx: usize) {
        match idx {
            0 => self.activate_title_item(self.title.cursor),
            1 => {
                self.settings.theme = self.settings.theme.next();
                let _ = self.storage.save_settings(&self.settings);
            }
            2 => {
                self.settings.graphics_mode = self.settings.graphics_mode.toggle();
                let _ = self.storage.save_settings(&self.settings);
            }
            _ => self.should_quit = true,
        }
    }

    fn handle_hub_action(&mut self, action: InputAction) {
        let count = self.play_hub.items_in_category();
        match action {
            InputAction::PrevTab => {
                self.play_hub.category = (self.play_hub.category + 2) % 3;
                self.play_hub.cursor = 0;
                self.play_hub.focus_buttons = false;
            }
            InputAction::NextTab | InputAction::Inspect => {
                self.play_hub.category = (self.play_hub.category + 1) % 3;
                self.play_hub.cursor = 0;
                self.play_hub.focus_buttons = false;
            }
            InputAction::MoveUp => {
                if self.play_hub.focus_buttons {
                    self.play_hub.focus_buttons = false;
                } else {
                    self.play_hub.cursor = (self.play_hub.cursor + count - 1) % count;
                }
            }
            InputAction::MoveDown => {
                if !self.play_hub.focus_buttons {
                    if self.play_hub.cursor + 1 < count {
                        self.play_hub.cursor += 1;
                    } else {
                        self.play_hub.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft => {
                if self.play_hub.focus_buttons {
                    self.play_hub.button_cursor = (self.play_hub.button_cursor + 2) % 3;
                } else {
                    self.play_hub.category = (self.play_hub.category + 2) % 3;
                    self.play_hub.cursor = 0;
                }
            }
            InputAction::MoveRight => {
                if self.play_hub.focus_buttons {
                    self.play_hub.button_cursor = (self.play_hub.button_cursor + 1) % 3;
                } else {
                    self.play_hub.category = (self.play_hub.category + 1) % 3;
                    self.play_hub.cursor = 0;
                }
            }
            InputAction::Confirm => {
                if self.play_hub.focus_buttons {
                    match self.play_hub.button_cursor {
                        0 => self.activate_hub_item(),
                        1 => {
                            self.play_hub.category = (self.play_hub.category + 1) % 3;
                            self.play_hub.cursor = 0;
                        }
                        _ => self.screen = Screen::Title,
                    }
                } else {
                    self.activate_hub_item();
                }
            }
            InputAction::Cancel | InputAction::Quit => self.screen = Screen::Title,
            _ => {}
        }
    }

    fn activate_hub_item(&mut self) {
        match (self.play_hub.category, self.play_hub.cursor) {
            // Tab 0: Battle
            (0, 0) => {
                if matches!(self.quick_setup.opponent, OpponentKind::Local2P) {
                    self.quick_setup.opponent = OpponentKind::Ai(gwt_ai::AiDifficulty::Adept);
                }
                self.screen = Screen::QuickSetup;
            }
            (0, 1) => {
                self.quick_setup.opponent = OpponentKind::Local2P;
                self.screen = Screen::QuickSetup;
            }
            (0, 2) => {
                self.screen = Screen::DailyLobby;
            }
            (0, 3) => {
                if let Some(draft) = &mut self.progress.active_draft
                    && matches!(draft.phase, DraftPhase::ReadyForMatch | DraftPhase::InMatch)
                    && draft.current_opponent_id.is_none()
                {
                    let _ = draft.next_opponent(&self.data.world);
                    let _ = self.storage.save_progress(&self.progress);
                }
                self.draft_ui.notice = None;
                self.screen = Screen::Draft;
            }
            (0, 4) => {
                if let Some(g) = &mut self.progress.active_gauntlet
                    && g.active
                    && g.current_opponent_id.is_none()
                {
                    let _ = g.next_opponent(&self.data.world);
                    let _ = self.storage.save_progress(&self.progress);
                }
                self.gauntlet_ui.notice = None;
                self.screen = Screen::Gauntlet;
            }
            // Tab 1: Continent & Story
            (1, 0) => {
                self.career_ui.tab_idx = 0;
                self.screen = Screen::Career;
            }
            (1, 1) => {
                self.career_ui.tab_idx = 3; // Tournaments tab
                self.screen = Screen::Career;
            }
            (1, 2) => {
                self.screen = Screen::PuzzlesLobby;
            }
            (1, 3) => {
                self.screen = Screen::TutorialsLobby;
            }
            // Tab 2: Tools & Archive
            (2, 0) => {
                self.screen = Screen::Preview;
            }
            (2, 1) => {
                self.deck_builder = DeckBuilderState::open(
                    &self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                );
                self.sub_return_screen = Screen::PlayHub;
                self.screen = Screen::DeckBuilder;
            }
            (2, 2) => {
                self.sub_return_screen = Screen::PlayHub;
                self.screen = Screen::Collection;
            }
            (2, 3) => {
                self.replays_ui.refresh(&self.storage);
                self.screen = Screen::ReplaysCoach;
            }
            (2, 4) => {
                self.screen = Screen::Achievements;
            }
            (2, 5) => {
                self.screen = Screen::Workshop;
            }
            _ => {}
        }
    }

    fn handle_setup_action(&mut self, action: InputAction) {
        match action {
            InputAction::MoveUp => {
                if self.quick_setup.focus_buttons {
                    self.quick_setup.focus_buttons = false;
                } else {
                    self.quick_setup.cursor =
                        (self.quick_setup.cursor + QuickSetupState::ROW_COUNT - 1)
                            % QuickSetupState::ROW_COUNT;
                }
            }
            InputAction::MoveDown => {
                if !self.quick_setup.focus_buttons {
                    if self.quick_setup.cursor + 1 < QuickSetupState::ROW_COUNT {
                        self.quick_setup.cursor += 1;
                    } else {
                        self.quick_setup.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft => {
                if self.quick_setup.focus_buttons {
                    self.quick_setup.button_cursor = (self.quick_setup.button_cursor + 2) % 3;
                } else {
                    self.step_setup_row(self.quick_setup.cursor, false);
                }
            }
            InputAction::MoveRight => {
                if self.quick_setup.focus_buttons {
                    self.quick_setup.button_cursor = (self.quick_setup.button_cursor + 1) % 3;
                } else {
                    self.step_setup_row(self.quick_setup.cursor, true);
                }
            }
            InputAction::QuickStart => self.randomize_seed(),
            InputAction::Confirm => {
                if self.quick_setup.focus_buttons {
                    match self.quick_setup.button_cursor {
                        0 => self.launch_quick_match(),
                        1 => self.randomize_seed(),
                        _ => self.screen = Screen::Title,
                    }
                } else {
                    self.launch_quick_match();
                }
            }
            InputAction::Cancel | InputAction::Quit => self.screen = Screen::Title,
            _ => {}
        }
    }

    fn step_setup_row(&mut self, row: usize, forward: bool) {
        let f_len = Faction::PLAYABLE.len();
        let has_ext = self.external_engine_p2.is_some();
        match row {
            0 => {
                self.quick_setup.p1_faction_idx = if forward {
                    (self.quick_setup.p1_faction_idx + 1) % f_len
                } else {
                    (self.quick_setup.p1_faction_idx + f_len - 1) % f_len
                };
                self.quick_setup.p1_preset_idx = 0;
                self.quick_setup.p1_leader_idx = 0;
            }
            1 => {
                let n = self
                    .quick_setup
                    .deck_options(true, &self.data, &self.career, &self.progress)
                    .len()
                    .max(1);
                self.quick_setup.p1_preset_idx = if forward {
                    (self.quick_setup.p1_preset_idx + 1) % n
                } else {
                    (self.quick_setup.p1_preset_idx + n - 1) % n
                };
                if let Some(lidx) = self.quick_setup.selected_deck_default_leader_idx(
                    true,
                    &self.data,
                    &self.career,
                    &self.progress,
                ) {
                    self.quick_setup.p1_leader_idx = lidx;
                }
            }
            2 => {
                let n = self
                    .data
                    .catalog
                    .leaders_for_faction(self.quick_setup.p1_faction())
                    .len()
                    .max(1);
                self.quick_setup.p1_leader_idx = if forward {
                    (self.quick_setup.p1_leader_idx + 1) % n
                } else {
                    (self.quick_setup.p1_leader_idx + n - 1) % n
                };
            }
            3 => {
                self.quick_setup.opponent = if forward {
                    self.quick_setup.opponent.next(has_ext)
                } else {
                    self.quick_setup.opponent.prev(has_ext)
                };
            }
            4 => {
                if self.quick_setup.opponent == OpponentKind::ClassicNpc {
                    let n = self.data.world.all_npcs().len().max(1);
                    self.quick_setup.npc_idx = if forward {
                        (self.quick_setup.npc_idx + 1) % n
                    } else {
                        (self.quick_setup.npc_idx + n - 1) % n
                    };
                } else {
                    self.quick_setup.p2_faction_idx = if forward {
                        (self.quick_setup.p2_faction_idx + 1) % f_len
                    } else {
                        (self.quick_setup.p2_faction_idx + f_len - 1) % f_len
                    };
                    self.quick_setup.p2_preset_idx = 0;
                    self.quick_setup.p2_leader_idx = 0;
                }
            }
            5 => {
                if self.quick_setup.opponent == OpponentKind::ClassicNpc {
                    self.quick_setup.step_npc_region(&self.data, forward);
                } else {
                    let n = self
                        .quick_setup
                        .deck_options(false, &self.data, &self.career, &self.progress)
                        .len()
                        .max(1);
                    self.quick_setup.p2_preset_idx = if forward {
                        (self.quick_setup.p2_preset_idx + 1) % n
                    } else {
                        (self.quick_setup.p2_preset_idx + n - 1) % n
                    };
                    if let Some(lidx) = self.quick_setup.selected_deck_default_leader_idx(
                        false,
                        &self.data,
                        &self.career,
                        &self.progress,
                    ) {
                        self.quick_setup.p2_leader_idx = lidx;
                    }
                }
            }
            6 => {
                if self.quick_setup.opponent == OpponentKind::ClassicNpc {
                    let n = self.data.world.all_npcs().len().max(1);
                    self.quick_setup.npc_idx = if forward {
                        (self.quick_setup.npc_idx + 1) % n
                    } else {
                        (self.quick_setup.npc_idx + n - 1) % n
                    };
                } else {
                    let n = self
                        .data
                        .catalog
                        .leaders_for_faction(self.quick_setup.p2_faction())
                        .len()
                        .max(1);
                    self.quick_setup.p2_leader_idx = if forward {
                        (self.quick_setup.p2_leader_idx + 1) % n
                    } else {
                        (self.quick_setup.p2_leader_idx + n - 1) % n
                    };
                }
            }
            7 => {
                if self.quick_setup.opponent == OpponentKind::AiSpectate {
                    self.quick_setup.cycle_spectate_diffs(forward);
                } else {
                    self.quick_setup.seed = if forward {
                        self.quick_setup.seed.wrapping_add(1)
                    } else {
                        self.quick_setup.seed.wrapping_sub(1)
                    };
                }
            }
            _ => {}
        }
    }

    fn randomize_seed(&mut self) {
        self.quick_setup.seed = (crate::storage::timestamp() as u32) ^ 0x5A5A_1337;
    }

    fn resolve_career_player_deck(
        &self,
        forced_faction: Option<Faction>,
    ) -> Result<DeckList, String> {
        let target_fac = forced_faction.unwrap_or(self.career.active_faction);
        let deck = self
            .career
            .saved_decks
            .get(&target_fac)
            .cloned()
            .ok_or_else(|| {
                pick4(
                    self.settings.locale,
                    "当前阵营尚无已保存牌组，请先在牌组构筑器中保存！",
                    "當前陣營尚無已保存牌組，請先在牌組構築器中保存！",
                    "No saved deck for this faction yet — build & save one in Deck Builder!",
                    "この勢力の保存済デッキがありません。デッキ構築で作成してください！",
                )
                .to_string()
            })?;
        DeckValidator::validate(&deck, &self.data.catalog, Some(&self.career.inventory))
            .map_err(|errs| format!("Invalid career deck: {errs:?}"))?;
        Ok(deck)
    }

    fn resolve_free_player_deck(&self, forced_faction: Option<Faction>) -> DeckList {
        let target_fac = forced_faction.unwrap_or(self.active_free_faction);
        if let Some(deck) = self.progress.free_decks.get(&target_fac)
            && DeckValidator::validate(deck, &self.data.catalog, None).is_ok()
        {
            return deck.clone();
        }
        if let Some(deck) = self.career.saved_decks.get(&target_fac)
            && DeckValidator::validate(deck, &self.data.catalog, None).is_ok()
        {
            return deck.clone();
        }
        if let Some(&pi) = self.data.presets_for_faction(target_fac).first() {
            return self.data.presets[pi].deck.clone();
        }
        self.data.starter_deck.clone()
    }

    pub fn launch_quick_match(&mut self) {
        let p1_deck = self
            .quick_setup
            .build_deck(true, &self.data, &self.career, &self.progress);
        let (p2_deck, opp, opp_id) = if self.quick_setup.opponent == OpponentKind::ClassicNpc {
            if let Some(npc) = self.quick_setup.selected_npc(&self.data).cloned() {
                (
                    npc.deck,
                    OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty)),
                    Some(npc.id),
                )
            } else {
                (
                    self.quick_setup
                        .build_deck(false, &self.data, &self.career, &self.progress),
                    OpponentKind::Ai(gwt_ai::AiDifficulty::Adept),
                    None,
                )
            }
        } else {
            (
                self.quick_setup
                    .build_deck(false, &self.data, &self.career, &self.progress),
                self.quick_setup.opponent,
                None,
            )
        };
        match MatchSession::start_with_context(
            [p1_deck, p2_deck],
            self.quick_setup.seed,
            opp,
            self.external_engine_p2.clone(),
            MatchContext::QuickMatch,
            opp_id,
            &self.data,
        ) {
            Ok(mut session) => {
                if opp == OpponentKind::AiSpectate {
                    session.p1_ai_diff = self.quick_setup.p1_ai_diff;
                    session.p2_ai_diff = self.quick_setup.p2_ai_diff;
                }
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::QuickSetup;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.status_toast = Some(format!("Failed to start match: {err}"));
            }
        }
    }

    pub fn launch_free_npc_match(&mut self, npc_id: &str, tournament_id: Option<TournamentId>) {
        let Some(npc) = self.data.world.npc(npc_id).cloned() else {
            self.career_ui.notice = Some(format!("Unknown NPC: {npc_id}"));
            return;
        };
        let forced = tournament_id
            .and_then(|tid| self.data.world.tournament(tid))
            .and_then(|t| t.forced_faction);
        let p1_deck = self.resolve_free_player_deck(forced);
        let seed = (crate::storage::timestamp() as u32) ^ 0xF3EE_2026;
        let opp = OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty));
        match MatchSession::start_with_context(
            [p1_deck, npc.deck],
            seed,
            opp,
            None,
            MatchContext::FreeSparring {
                npc_id: npc.id.clone(),
                tournament_id,
            },
            Some(npc.id),
            &self.data,
        ) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::Career;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.career_ui.notice = Some(format!("Free match launch failed: {err}"));
            }
        }
    }

    pub fn launch_career_npc_match(&mut self, npc_id: &str) {
        let Some(npc) = self.data.world.npc(npc_id).cloned() else {
            self.career_ui.notice = Some(format!("Unknown NPC: {npc_id}"));
            return;
        };
        let p1_deck = match self.resolve_career_player_deck(None) {
            Ok(d) => d,
            Err(err) => {
                self.career_ui.notice = Some(err);
                return;
            }
        };
        let seed = (crate::storage::timestamp() as u32) ^ 0xC4EE_2026;
        let opp = OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty));
        match MatchSession::start_with_context(
            [p1_deck, npc.deck],
            seed,
            opp,
            None,
            MatchContext::CareerNpc {
                npc_id: npc.id.clone(),
            },
            Some(npc.id),
            &self.data,
        ) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::Career;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.career_ui.notice = Some(format!("Match launch failed: {err}"));
            }
        }
    }

    pub fn launch_tournament_match(&mut self, tournament_id: TournamentId, npc_id: &str) {
        let forced = self
            .data
            .world
            .tournament(tournament_id)
            .and_then(|t| t.forced_faction);
        let Some(npc) = self.data.world.npc(npc_id).cloned() else {
            self.career_ui.notice = Some(format!("Unknown tournament opponent: {npc_id}"));
            return;
        };
        let p1_deck = match self.resolve_career_player_deck(forced) {
            Ok(d) => d,
            Err(err) => {
                self.career_ui.notice = Some(err);
                return;
            }
        };
        let seed = (crate::storage::timestamp() as u32) ^ 0x7001_2026;
        let opp = OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty));
        match MatchSession::start_with_context(
            [p1_deck, npc.deck],
            seed,
            opp,
            None,
            MatchContext::CareerTournament { tournament_id },
            Some(npc.id),
            &self.data,
        ) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::Career;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.career_ui.notice = Some(format!("Tournament match failed: {err}"));
            }
        }
    }

    pub fn launch_draft_match(&mut self) {
        let Some(draft) = self.progress.active_draft.as_mut() else {
            return;
        };
        if !matches!(draft.phase, DraftPhase::ReadyForMatch | DraftPhase::InMatch) {
            return;
        }
        let Some(p1_deck) = draft.deck() else {
            self.draft_ui.notice = Some("Draft deck incomplete".into());
            return;
        };
        let npc = if let Some(id) = draft.current_opponent_id.clone()
            && let Some(n) = self.data.world.npc(&id).cloned()
        {
            n
        } else if let Some(n) = draft.next_opponent(&self.data.world).cloned() {
            n
        } else {
            self.draft_ui.notice = Some("No Draft opponent available".into());
            return;
        };
        let seed = draft
            .seed
            .wrapping_add(u32::from(draft.wins) * 31 + u32::from(draft.losses) * 97 + 1);
        draft.phase = DraftPhase::InMatch;
        let _ = self.storage.save_progress(&self.progress);
        let opp = OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty));
        match MatchSession::start_with_context(
            [p1_deck, npc.deck],
            seed,
            opp,
            None,
            MatchContext::DraftMatch,
            Some(npc.id),
            &self.data,
        ) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::Draft;
                self.screen = Screen::Match;
            }
            Err(err) => {
                if let Some(d) = self.progress.active_draft.as_mut() {
                    d.phase = DraftPhase::ReadyForMatch;
                }
                self.draft_ui.notice = Some(format!("Draft match launch failed: {err}"));
            }
        }
    }

    pub fn launch_gauntlet_match(&mut self) {
        let Some(g) = self.progress.active_gauntlet.as_mut() else {
            return;
        };
        if !g.active {
            return;
        }
        let p1_deck = g.player_deck.clone();
        let npc = if let Some(id) = g.current_opponent_id.clone()
            && let Some(n) = self.data.world.npc(&id).cloned()
        {
            n
        } else if let Some(n) = g.next_opponent(&self.data.world).cloned() {
            n
        } else {
            self.gauntlet_ui.notice = Some("No Gauntlet opponent available".into());
            return;
        };
        let seed = g.seed.wrapping_add(u32::from(g.streak) * 131 + 7);
        let _ = self.storage.save_progress(&self.progress);
        let opp = OpponentKind::Ai(gwt_ai::AiDifficulty::from(npc.difficulty));
        match MatchSession::start_with_context(
            [p1_deck, npc.deck],
            seed,
            opp,
            None,
            MatchContext::GauntletMatch,
            Some(npc.id),
            &self.data,
        ) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::Gauntlet;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.gauntlet_ui.notice = Some(format!("Gauntlet match launch failed: {err}"));
            }
        }
    }

    pub fn launch_daily_challenge(&mut self, challenge: &DailyChallenge) {
        match MatchSession::start_daily(challenge, &self.data) {
            Ok(mut session) => {
                session.inject_opening_banter(&self.data, self.settings.locale);
                self.active_match = Some(session);
                self.match_return_screen = Screen::DailyLobby;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.status_toast = Some(format!("Daily start failed: {err}"));
            }
        }
    }

    pub fn launch_puzzle(&mut self, def: PuzzleDef, is_workshop: bool, return_to: Screen) {
        match MatchSession::start_puzzle(def, is_workshop, &self.data) {
            Ok(session) => {
                self.active_match = Some(session);
                self.match_return_screen = return_to;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.status_toast = Some(format!("Puzzle start failed: {err}"));
            }
        }
    }

    pub fn launch_tutorial(&mut self, lesson: TutorialLessonDef) {
        match MatchSession::start_tutorial(lesson, &self.data) {
            Ok(session) => {
                self.active_match = Some(session);
                self.match_return_screen = Screen::TutorialsLobby;
                self.screen = Screen::Match;
            }
            Err(err) => {
                self.status_toast = Some(format!("Tutorial start failed: {err}"));
            }
        }
    }

    fn settle_match_if_needed(&mut self) {
        let Some(settlement) = self
            .active_match
            .as_mut()
            .and_then(MatchSession::take_settlement)
        else {
            return;
        };
        let locale = self.settings.locale;
        let mut unlocked: Vec<AchievementId> = Vec::new();
        let mut banner_parts: Vec<String> = Vec::new();
        let mut save_career = false;
        let mut save_progress = false;

        match settlement {
            MatchSettlement::QuickMatch { events } => {
                if let Some(session) = &self.active_match {
                    unlocked.extend(self.progress.achievements.evaluate_match(
                        Side::P1,
                        session.state(),
                        &events,
                    ));
                    save_progress = !unlocked.is_empty();
                }
            }
            MatchSettlement::CareerNpc {
                npc_id,
                won,
                events,
            } => {
                if let Some(session) = &self.active_match {
                    unlocked.extend(self.progress.achievements.evaluate_match(
                        Side::P1,
                        session.state(),
                        &events,
                    ));
                }
                if let Ok(rew) =
                    self.career
                        .record_npc_match(&npc_id, won, &self.data.world, &self.data.catalog)
                {
                    save_career = true;
                    if won {
                        let card_names: Vec<String> = rew
                            .awarded_cards
                            .iter()
                            .map(|&id| self.data.card_name_by_id(locale, id))
                            .collect();
                        if card_names.is_empty() {
                            banner_parts.push(format!("+{} Cr", rew.crowns_earned));
                        } else {
                            banner_parts.push(format!(
                                "+{} Cr | +{}",
                                rew.crowns_earned,
                                card_names.join(", ")
                            ));
                        }
                    }
                    unlocked.extend(self.progress.achievements.evaluate_career(
                        &self.career,
                        &self.data.catalog,
                        &self.data.world,
                    ));
                    save_progress = !unlocked.is_empty();
                }
            }
            MatchSettlement::CareerTournament {
                tournament_id,
                won,
                events,
            } => {
                if let Some(session) = &self.active_match {
                    unlocked.extend(self.progress.achievements.evaluate_match(
                        Side::P1,
                        session.state(),
                        &events,
                    ));
                }
                if let Ok((outcome, awarded)) = self.career.record_tournament_match(
                    tournament_id,
                    won,
                    &self.data.world,
                    &self.data.catalog,
                ) {
                    save_career = true;
                    let card_str: String = awarded
                        .iter()
                        .map(|&id| self.data.card_name_by_id(locale, id))
                        .collect::<Vec<_>>()
                        .join(", ");
                    match outcome {
                        TournamentRoundOutcome::Champion => {
                            banner_parts.push(
                                pick4(
                                    locale,
                                    "恭喜夺得锦标赛冠军！奖金与卡牌已入账",
                                    "恭喜奪得錦標賽冠軍！獎金與卡牌已入帳",
                                    "TOURNAMENT CHAMPION! Prize & reward card awarded!",
                                    "トーナメント優勝！賞金と報酬カードを獲得！",
                                )
                                .to_string(),
                            );
                        }
                        TournamentRoundOutcome::Advanced { next_round } => {
                            banner_parts.push(format!(
                                "Advanced to R{}{}",
                                next_round + 1,
                                if card_str.is_empty() {
                                    String::new()
                                } else {
                                    format!(" (+{card_str})")
                                }
                            ));
                        }
                        TournamentRoundOutcome::EliminatedAndReset => {
                            banner_parts.push(
                                pick4(
                                    locale,
                                    "锦标赛淘汰：4 轮连胜进度已清零",
                                    "錦標賽淘汰：4 輪連勝進度已清零",
                                    "Eliminated! Tournament streak reset to 0/4",
                                    "敗退：トーナメント連勝が 0/4 にリセット",
                                )
                                .to_string(),
                            );
                        }
                    }
                    unlocked.extend(self.progress.achievements.evaluate_career(
                        &self.career,
                        &self.data.catalog,
                        &self.data.world,
                    ));
                    save_progress = !unlocked.is_empty();
                }
            }
            MatchSettlement::FreeSparring => {
                banner_parts.push(
                    pick4(
                        locale,
                        "[自由切磋 · 不计生涯解锁/克朗/成就]",
                        "[自由切磋 · 不計生涯解鎖/克朗/成就]",
                        "[Free Sparring · Career & Achievements Untouched]",
                        "[フリー対戦 · キャリア・実績未反映]",
                    )
                    .to_string(),
                );
            }
            MatchSettlement::DraftMatch { won } => {
                if let Some(draft) = self.progress.active_draft.as_mut() {
                    let next_phase = draft.record_match_result(won);
                    if won {
                        self.progress.draft_stats.total_wins =
                            self.progress.draft_stats.total_wins.saturating_add(1);
                    } else {
                        self.progress.draft_stats.total_losses =
                            self.progress.draft_stats.total_losses.saturating_add(1);
                    }
                    self.progress.draft_stats.best_wins =
                        self.progress.draft_stats.best_wins.max(draft.wins);
                    if next_phase == DraftPhase::Completed && draft.wins >= draft.max_wins {
                        self.progress.draft_stats.runs_cleared =
                            self.progress.draft_stats.runs_cleared.saturating_add(1);
                    } else if next_phase == DraftPhase::ReadyForMatch {
                        let _ = draft.next_opponent(&self.data.world);
                    }
                    banner_parts.push(format!(
                        "Draft {}W-{}L | {}",
                        draft.wins,
                        draft.losses,
                        draft_medal_label(draft.medal(), locale)
                    ));
                    save_progress = true;
                }
            }
            MatchSettlement::GauntletMatch { won } => {
                if let Some(g) = self.progress.active_gauntlet.as_mut() {
                    let continues = g.record_match_result(won);
                    if won {
                        self.progress.gauntlet_stats.total_wins =
                            self.progress.gauntlet_stats.total_wins.saturating_add(1);
                        self.progress.gauntlet_stats.best_streak =
                            self.progress.gauntlet_stats.best_streak.max(g.streak);
                        let fac = g.player_deck.faction;
                        let entry = self
                            .progress
                            .gauntlet_stats
                            .best_by_faction
                            .entry(fac)
                            .or_insert(0);
                        *entry = (*entry).max(g.streak);
                        if continues {
                            let _ = g.next_opponent(&self.data.world);
                        }
                        banner_parts.push(format!(
                            "Gauntlet Streak: {} (Best {})",
                            g.streak, self.progress.gauntlet_stats.best_streak
                        ));
                    } else {
                        banner_parts.push(format!(
                            "Gauntlet Ended — Streak {} (Best {})",
                            g.streak, self.progress.gauntlet_stats.best_streak
                        ));
                    }
                    save_progress = true;
                }
            }
            MatchSettlement::WhatIfPractice => {
                banner_parts.push(
                    pick4(
                        locale,
                        "[What-If 假想试演结束 · 不计生涯/成就]",
                        "[What-If 假想試演結束 · 不計生涯/成就]",
                        "[What-If Practice Complete · Career Untouched]",
                        "[仮想試演終了 · キャリア未反映]",
                    )
                    .to_string(),
                );
            }
            MatchSettlement::Daily {
                date_key,
                score,
                events,
            } => {
                if let Some(session) = &self.active_match {
                    unlocked.extend(self.progress.achievements.evaluate_match(
                        Side::P1,
                        session.state(),
                        &events,
                    ));
                }
                let replace = self
                    .progress
                    .daily_scores
                    .get(&date_key)
                    .is_none_or(|prev| is_better_daily_score(score, *prev));
                if replace {
                    self.progress.daily_scores.insert(date_key, score);
                }
                if score.outcome == MatchOutcome::Winner(Side::P1) {
                    unlocked.extend(self.progress.achievements.record_daily_won());
                }
                banner_parts.push(format!(
                    "Daily Score: {} - {} ({} Rnds)",
                    score.p1_total_round_score, score.p2_total_round_score, score.rounds_won
                ));
                save_progress = true;
            }
            MatchSettlement::PuzzleSolved {
                puzzle_id,
                is_workshop,
            } => {
                if !is_workshop && self.progress.solved_puzzles.insert(puzzle_id) {
                    let total = u16::try_from(self.data.puzzles.len()).unwrap_or(18);
                    unlocked.extend(self.progress.achievements.record_puzzle_solved(total));
                    save_progress = true;
                }
                banner_parts.push(format!(
                    "{}: {}/{}",
                    pick4(
                        locale,
                        "已通关官方残局",
                        "已通關官方殘局",
                        "Solved Official Puzzles",
                        "クリア済パズル"
                    ),
                    self.progress.solved_puzzles.len(),
                    self.data.puzzles.len()
                ));
            }
            MatchSettlement::TutorialCompleted { lesson_id } => {
                if self.progress.completed_tutorials.insert(lesson_id) {
                    save_progress = true;
                }
                banner_parts.push(format!(
                    "{}: {}/{}",
                    pick4(
                        locale,
                        "教程进度",
                        "教程進度",
                        "Tutorial Progress",
                        "講座進捗"
                    ),
                    self.progress.completed_tutorials.len(),
                    self.data.tutorials.len()
                ));
            }
        }

        if !unlocked.is_empty() {
            let names: Vec<&str> = unlocked
                .iter()
                .map(|&id| achievement_title(id, locale))
                .collect();
            let toast = format!(
                "★ {}: {}",
                pick4(
                    locale,
                    "解锁成就",
                    "解鎖成就",
                    "Achievement Unlocked",
                    "実績解除"
                ),
                names.join(", ")
            );
            banner_parts.push(toast.clone());
            self.status_toast = Some(toast);
            save_progress = true;
        }

        if save_career {
            let _ = self.storage.save_career(&self.career);
        }
        if save_progress {
            let _ = self.storage.save_progress(&self.progress);
        }
        if !banner_parts.is_empty()
            && let Some(session) = &mut self.active_match
        {
            let msg = banner_parts.join("  |  ");
            session.settlement_banner = Some(msg.clone());
            self.career_ui.notice = Some(msg);
        }
    }

    fn evaluate_career_achievements(&mut self) {
        let newly = self.progress.achievements.evaluate_career(
            &self.career,
            &self.data.catalog,
            &self.data.world,
        );
        if !newly.is_empty() {
            let _ = self.storage.save_progress(&self.progress);
            let names: Vec<&str> = newly
                .iter()
                .map(|&id| achievement_title(id, self.settings.locale))
                .collect();
            let msg = format!(
                "★ {}: {}",
                pick4(
                    self.settings.locale,
                    "解锁成就",
                    "解鎖成就",
                    "Achievement Unlocked",
                    "実績解除"
                ),
                names.join(", ")
            );
            self.status_toast = Some(msg.clone());
            self.career_ui.notice = Some(msg);
        }
    }

    fn handle_settings_action(&mut self, action: InputAction) {
        if self.settings_ui.confirm_reset_open {
            match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.settings_ui.confirm_reset_cursor =
                        1 - self.settings_ui.confirm_reset_cursor;
                }
                InputAction::Confirm => {
                    let do_reset = self.settings_ui.confirm_reset_cursor == 1;
                    self.settings_ui.confirm_reset_open = false;
                    if do_reset {
                        let _ = self.storage.reset_all();
                        self.settings = SettingsRecord::default();
                        self.career = self.data.build_starter_career(2026);
                        self.progress = ProgressRecord::default();
                        self.active_free_faction = self.career.active_faction;
                        self.saved_replay_count = 0;
                        let _ = self.storage.save_settings(&self.settings);
                        self.status_toast = Some(
                            pick4(
                                self.settings.locale,
                                "全部存档已安全重置",
                                "全部存檔已安全重置",
                                "All local saves have been reset",
                                "全セーブデータを初期化しました",
                            )
                            .to_string(),
                        );
                    }
                }
                InputAction::Cancel => self.settings_ui.confirm_reset_open = false,
                _ => {}
            }
            return;
        }

        match action {
            InputAction::MoveUp => {
                if self.settings_ui.focus_buttons {
                    self.settings_ui.focus_buttons = false;
                } else {
                    self.settings_ui.cursor = (self.settings_ui.cursor + SettingsState::ROW_COUNT
                        - 1)
                        % SettingsState::ROW_COUNT;
                }
            }
            InputAction::MoveDown => {
                if !self.settings_ui.focus_buttons {
                    if self.settings_ui.cursor + 1 < SettingsState::ROW_COUNT {
                        self.settings_ui.cursor += 1;
                    } else {
                        self.settings_ui.focus_buttons = true;
                    }
                }
            }
            InputAction::MoveLeft if !self.settings_ui.focus_buttons => {
                if self.settings_ui.cursor <= 7 {
                    apply_settings_delta(&mut self.settings, self.settings_ui.cursor, false);
                    let _ = self.storage.save_settings(&self.settings);
                }
            }
            InputAction::MoveRight if !self.settings_ui.focus_buttons => {
                if self.settings_ui.cursor <= 7 {
                    apply_settings_delta(&mut self.settings, self.settings_ui.cursor, true);
                    let _ = self.storage.save_settings(&self.settings);
                }
            }
            InputAction::Confirm => {
                if self.settings_ui.focus_buttons {
                    let _ = self.storage.save_settings(&self.settings);
                    self.screen = Screen::Title;
                } else if self.settings_ui.cursor == 8 {
                    self.hot_reload_sprites();
                } else if self.settings_ui.cursor == 9 {
                    self.settings_ui.confirm_reset_open = true;
                    self.settings_ui.confirm_reset_cursor = 0;
                } else {
                    apply_settings_delta(&mut self.settings, self.settings_ui.cursor, true);
                    let _ = self.storage.save_settings(&self.settings);
                }
            }
            InputAction::Cancel | InputAction::Quit => {
                let _ = self.storage.save_settings(&self.settings);
                self.screen = Screen::Title;
            }
            _ => {}
        }
    }

    fn handle_match_action(&mut self, action: InputAction) {
        let flow = if let Some(session) = &mut self.active_match {
            session.handle_action(
                action,
                self.settings.pass_confirm_mode,
                self.settings.anim_speed,
                &self.data,
                &self.storage,
                self.settings.locale,
            )
        } else {
            MatchControlFlow::ExitToMenu
        };
        self.settle_match_if_needed();
        self.apply_match_flow(flow);
    }

    fn apply_match_flow(&mut self, flow: MatchControlFlow) {
        match flow {
            MatchControlFlow::Stay => {}
            MatchControlFlow::CycleAnimSpeed => {
                self.settings.anim_speed = self.settings.anim_speed.next();
                let _ = self.storage.save_settings(&self.settings);
            }
            MatchControlFlow::ExitToMenu => {
                self.saved_replay_count = self.storage.replay_files().map(|v| v.len()).unwrap_or(0);
                self.active_match = None;
                self.screen = self.match_return_screen;
            }
            MatchControlFlow::Rematch => {
                let ctx = self.active_match.as_ref().map(|s| s.context.clone());
                match ctx {
                    Some(MatchContext::CareerNpc { npc_id }) => {
                        self.launch_career_npc_match(&npc_id);
                    }
                    Some(MatchContext::FreeSparring {
                        npc_id,
                        tournament_id,
                    }) => {
                        self.launch_free_npc_match(&npc_id, tournament_id);
                    }
                    Some(MatchContext::Daily { .. }) => {
                        let date = self.daily_lobby.selected_date();
                        if let Ok(ch) = DailyChallenge::generate(date, None, &self.data.world) {
                            self.launch_daily_challenge(&ch);
                        } else {
                            self.active_match = None;
                            self.screen = Screen::DailyLobby;
                        }
                    }
                    Some(MatchContext::CareerTournament { .. }) => {
                        self.active_match = None;
                        self.career_ui.tab_idx = 3;
                        self.screen = Screen::Career;
                    }
                    Some(MatchContext::DraftMatch) => {
                        self.active_match = None;
                        self.screen = Screen::Draft;
                    }
                    Some(MatchContext::GauntletMatch) => {
                        self.active_match = None;
                        self.screen = Screen::Gauntlet;
                    }
                    Some(MatchContext::WhatIfPractice { .. }) => {
                        self.active_match = None;
                        self.screen = Screen::ReplaysCoach;
                    }
                    _ => {
                        self.randomize_seed();
                        self.launch_quick_match();
                    }
                }
            }
            MatchControlFlow::NextItem => {
                let ctx = self.active_match.as_ref().map(|s| s.context.clone());
                match ctx {
                    Some(MatchContext::Puzzle {
                        puzzle_id,
                        is_workshop: false,
                    }) => {
                        let next_idx = self
                            .data
                            .puzzles
                            .iter()
                            .position(|p| p.id == puzzle_id)
                            .map(|i| i + 1);
                        if let Some(ni) = next_idx
                            && let Some(next_def) = self.data.puzzles.get(ni).cloned()
                        {
                            self.puzzles_lobby.cursor = ni;
                            self.launch_puzzle(next_def, false, Screen::PuzzlesLobby);
                            return;
                        }
                        self.active_match = None;
                        self.screen = Screen::PuzzlesLobby;
                    }
                    Some(MatchContext::Tutorial { lesson_id }) => {
                        let next_idx = self
                            .data
                            .tutorials
                            .iter()
                            .position(|t| t.id == lesson_id)
                            .map(|i| i + 1);
                        if let Some(ni) = next_idx
                            && let Some(next_lesson) = self.data.tutorials.get(ni).cloned()
                        {
                            self.tutorials_lobby.cursor = ni;
                            self.launch_tutorial(next_lesson);
                            return;
                        }
                        self.active_match = None;
                        self.screen = Screen::TutorialsLobby;
                    }
                    _ => {
                        self.active_match = None;
                        self.screen = self.match_return_screen;
                    }
                }
            }
        }
    }

    fn hot_reload_sprites(&mut self) {
        match self.sprites.reload() {
            Ok(n) => {
                self.status_toast = Some(format!(
                    "{}: {n} .px v3",
                    pick4(
                        self.settings.locale,
                        "精灵已热重载",
                        "精靈已熱重載",
                        "Sprites hot-reloaded",
                        "スプライト再読込完了"
                    )
                ));
            }
            Err(err) => {
                self.status_toast = Some(format!("Hot reload failed: {err}"));
            }
        }
    }

    pub fn render(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let tier = LayoutTier::classify(area.width, area.height);
        let theme = self.settings.theme.palette();
        self.viewport_too_small = tier == LayoutTier::TooSmall;
        if self.viewport_too_small {
            render_too_small_notice(frame.buffer_mut(), area, self.settings.locale, &theme);
            return;
        }
        let graphics_mode = tier.graphics_mode(self.settings.graphics_mode);
        let glyphs = PromptGlyphs::resolve(
            self.active_device,
            &self.settings.controls,
            self.detected_pad_style,
            self.settings.locale,
        );

        match self.screen {
            Screen::Title => {
                self.screen_hits = render_title_stage(
                    frame,
                    area,
                    &self.title,
                    &self.data,
                    &self.sprites,
                    &self.settings,
                    graphics_mode,
                    &theme,
                    &glyphs,
                    self.status_toast.as_deref(),
                );
            }
            Screen::PlayHub => {
                self.screen_hits = render_play_hub(
                    frame,
                    area,
                    &self.play_hub,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    self.settings.free_mode,
                    graphics_mode,
                    self.career.crowns,
                    self.career.defeated_npcs.len(),
                    self.saved_replay_count,
                    self.progress.achievements.unlocked.len(),
                    &theme,
                    &glyphs,
                );
            }
            Screen::QuickSetup => {
                self.screen_hits = render_quick_setup(
                    frame,
                    area,
                    &self.quick_setup,
                    &self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    self.external_engine_p2.as_deref(),
                    &theme,
                    &glyphs,
                );
            }
            Screen::Settings => {
                self.screen_hits = render_settings_screen(
                    frame,
                    area,
                    &self.settings_ui,
                    &self.settings,
                    self.connected_gamepad.as_deref(),
                    self.detected_pad_style,
                    self.sprites.len(),
                    &theme,
                    &glyphs,
                );
            }
            Screen::Preview => {
                self.preview.render(
                    frame,
                    area,
                    &self.sprites,
                    &self.data,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Match => {
                if let Some(session) = &mut self.active_match {
                    session.render(
                        frame,
                        area,
                        &self.data,
                        &self.sprites,
                        self.settings.locale,
                        graphics_mode,
                        self.settings.pass_confirm_mode,
                        self.settings.anim_speed,
                        &theme,
                        &glyphs,
                    );
                }
            }
            Screen::Career => {
                self.career_ui.render(
                    frame,
                    area,
                    &self.career,
                    &self.progress,
                    self.active_free_faction,
                    self.settings.free_mode,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::DeckBuilder => {
                self.deck_builder.render(
                    frame,
                    area,
                    &self.career,
                    &self.progress,
                    self.settings.free_mode,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Collection => {
                self.collection.render(
                    frame,
                    area,
                    &self.career,
                    self.settings.free_mode,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::PuzzlesLobby => {
                self.puzzles_lobby.render(
                    frame,
                    area,
                    &self.data,
                    &self.sprites,
                    &self.progress,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::TutorialsLobby => {
                self.tutorials_lobby.render(
                    frame,
                    area,
                    &self.data,
                    &self.sprites,
                    &self.progress,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::DailyLobby => {
                self.daily_lobby.render(
                    frame,
                    area,
                    &self.data,
                    &self.sprites,
                    &self.progress,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Draft => {
                self.draft_ui.render(
                    frame,
                    area,
                    &self.progress,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Gauntlet => {
                self.gauntlet_ui.render(
                    frame,
                    area,
                    &self.career,
                    &self.progress,
                    &self.data,
                    &self.sprites,
                    self.settings.locale,
                    graphics_mode,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Workshop => {
                self.workshop.render(
                    frame,
                    area,
                    &self.data,
                    &self.progress,
                    self.settings.locale,
                    &theme,
                    &glyphs,
                );
            }
            Screen::Achievements => {
                self.achievements_ui.render(
                    frame,
                    area,
                    &self.progress,
                    self.settings.locale,
                    &theme,
                    &glyphs,
                );
            }
            Screen::ReplaysCoach => {
                self.replays_ui.render(
                    frame,
                    area,
                    &self.data,
                    self.settings.locale,
                    &theme,
                    &glyphs,
                );
            }
        }
    }
}

fn is_better_daily_score(new: DailyScore, old: DailyScore) -> bool {
    let rank = |o: MatchOutcome| match o {
        MatchOutcome::Winner(Side::P1) => 2u8,
        MatchOutcome::Draw => 1,
        MatchOutcome::Winner(Side::P2) => 0,
    };
    let nr = rank(new.outcome);
    let or = rank(old.outcome);
    nr > or || (nr == or && new.p1_total_round_score > old.p1_total_round_score)
}
