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
    copy_to_clipboard, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    render_panel, render_panel_with_mode_pill, truncate_ellipsis, wrap_text_width,
};
use crossterm::event::{KeyCode, KeyEvent};
use gwt_core::{
    CardAbility, CardDef, CardDefId, CardKind, CareerState, CombatRow, DeckList, DeckValidator,
    Faction, MAX_DECK_SPECIALS, MIN_DECK_UNITS, NAMED_DECK_SLOTS, NamedDeckSlot, analyze_deck,
    decode_deck_code, encode_deck_code,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoolSortMode {
    #[default]
    Default,
    StrengthDesc,
    Name,
}

impl PoolSortMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Default => Self::StrengthDesc,
            Self::StrengthDesc => Self::Name,
            Self::Name => Self::Default,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Default => pick4(locale, "默认", "預設", "Default", "標準"),
            Self::StrengthDesc => pick4(locale, "战力↓", "戰力↓", "STR↓", "戦力↓"),
            Self::Name => pick4(locale, "名称", "名稱", "Name", "名前"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PoolFilterMode {
    #[default]
    All,
    Close,
    Ranged,
    Siege,
    Hero,
    Spy,
    Medic,
    Muster,
    TightBond,
    SpecialWeather,
}

impl PoolFilterMode {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Close,
            Self::Close => Self::Ranged,
            Self::Ranged => Self::Siege,
            Self::Siege => Self::Hero,
            Self::Hero => Self::Spy,
            Self::Spy => Self::Medic,
            Self::Medic => Self::Muster,
            Self::Muster => Self::TightBond,
            Self::TightBond => Self::SpecialWeather,
            Self::SpecialWeather => Self::All,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::All => pick4(locale, "全部", "全部", "All", "全種"),
            Self::Close => pick4(locale, "近战", "近戰", "Close", "近接"),
            Self::Ranged => pick4(locale, "远程", "遠程", "Ranged", "間接"),
            Self::Siege => pick4(locale, "攻城", "攻城", "Siege", "攻城"),
            Self::Hero => pick4(locale, "英雄", "英雄", "Hero", "英雄"),
            Self::Spy => pick4(locale, "间谍", "間諜", "Spy", "諜報"),
            Self::Medic => pick4(locale, "医官", "醫官", "Medic", "衛生兵"),
            Self::Muster => pick4(locale, "集结", "集結", "Muster", "招集"),
            Self::TightBond => pick4(locale, "同袍", "同袍", "Bond", "結束"),
            Self::SpecialWeather => pick4(locale, "特殊/天气", "特殊/天氣", "Sp/Wthr", "特殊/天候"),
        }
    }

    pub fn matches(self, def: &CardDef) -> bool {
        match self {
            Self::All => true,
            Self::Close => def.rows.contains(&CombatRow::Close),
            Self::Ranged => def.rows.contains(&CombatRow::Ranged),
            Self::Siege => def.rows.contains(&CombatRow::Siege),
            Self::Hero => def.is_hero,
            Self::Spy => def.has_spy(),
            Self::Medic => def.has_medic(),
            Self::Muster => def.muster_group().is_some() || def.muster_target_group.is_some(),
            Self::TightBond => def
                .abilities
                .iter()
                .any(|a| matches!(a, CardAbility::TightBond(_))),
            Self::SpecialWeather => def.is_special_or_weather(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeckTextInput {
    #[default]
    None,
    RenameSlot(String),
    ImportCode(String),
}

#[derive(Debug, Default, Clone)]
pub struct DeckBuilderHits {
    pub mode_pill: Option<HitRect>,
    pub faction_tabs: Vec<(HitRect, usize)>,
    pub slot_pills: Vec<(HitRect, usize)>,
    pub delete_slot_btn: Option<HitRect>,
    pub sort_btn: Option<HitRect>,
    pub filter_btn: Option<HitRect>,
    pub left_rows: Vec<(HitRect, usize)>,
    pub right_rows: Vec<(HitRect, usize)>,
    pub button_rects: Vec<HitRect>,
}

pub enum DeckBuilderEvent {
    SavedCareer,
    SaveFreeSlot {
        slot_idx: usize,
        slot: NamedDeckSlot,
    },
    DeleteFreeSlot(usize),
    ToggleFreeMode,
    Back,
}

#[derive(Debug)]
pub struct DeckBuilderState {
    pub faction_idx: usize,
    pub slot_idx: usize,
    pub slot_name: String,
    pub draft: DeckList,
    pub preset_clone_cursor: usize,
    pub sort_mode: PoolSortMode,
    pub filter_mode: PoolFilterMode,
    pub text_input: DeckTextInput,
    pub last_export_code: Option<String>,
    pub focus_right: bool,
    pub left_cursor: usize,
    pub left_scroll: usize,
    pub right_cursor: usize,
    pub right_scroll: usize,
    pub focus_buttons: bool,
    pub button_cursor: usize,
    pub hovered_tab: Option<usize>,
    pub hovered_slot: Option<usize>,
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
        let (slot_idx, slot_name, faction_idx, draft) = if free_mode {
            if let Some((idx, Some(named))) = progress
                .named_decks
                .iter()
                .enumerate()
                .find(|(_, s)| s.is_some())
            {
                let fidx = Faction::PLAYABLE
                    .iter()
                    .position(|&f| f == named.deck.faction)
                    .unwrap_or(0);
                (idx, named.name.clone(), fidx, named.deck.clone())
            } else {
                let initial_fac = progress
                    .free_decks
                    .keys()
                    .next()
                    .copied()
                    .unwrap_or(career.active_faction);
                let fidx = Faction::PLAYABLE
                    .iter()
                    .position(|&f| f == initial_fac)
                    .unwrap_or(0);
                let fac = Faction::PLAYABLE[fidx];
                let d = load_or_init_faction_deck(career, progress, true, data, fac);
                (0, default_slot_name(0, fac), fidx, d)
            }
        } else {
            let fidx = Faction::PLAYABLE
                .iter()
                .position(|&f| f == career.active_faction)
                .unwrap_or(0);
            let fac = Faction::PLAYABLE[fidx];
            let d = load_or_init_faction_deck(career, progress, false, data, fac);
            (0, default_slot_name(0, fac), fidx, d)
        };
        Self {
            faction_idx,
            slot_idx,
            slot_name,
            draft,
            preset_clone_cursor: 0,
            sort_mode: PoolSortMode::Default,
            filter_mode: PoolFilterMode::All,
            text_input: DeckTextInput::None,
            last_export_code: None,
            focus_right: false,
            left_cursor: 0,
            left_scroll: 0,
            right_cursor: 0,
            right_scroll: 0,
            focus_buttons: false,
            button_cursor: 0,
            hovered_tab: None,
            hovered_slot: None,
            hovered_mode_pill: false,
            notice: None,
            hits: DeckBuilderHits::default(),
        }
    }

    pub fn is_text_input_active(&self) -> bool {
        !matches!(self.text_input, DeckTextInput::None)
    }

    pub fn sync_for_mode(
        &mut self,
        career: &CareerState,
        progress: &ProgressRecord,
        free_mode: bool,
        data: &Data,
    ) {
        self.text_input = DeckTextInput::None;
        if free_mode {
            if let Some(Some(named)) = progress.named_decks.get(self.slot_idx)
                && named.deck.faction == self.faction()
            {
                self.slot_name = named.name.clone();
                self.draft = named.deck.clone();
            } else {
                self.slot_name = default_slot_name(self.slot_idx, self.faction());
                self.draft =
                    load_or_init_faction_deck(career, progress, true, data, self.faction());
            }
        } else {
            self.draft = load_or_init_faction_deck(career, progress, false, data, self.faction());
        }
        self.left_cursor = 0;
        self.left_scroll = 0;
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.notice = None;
    }

    pub fn select_named_slot(
        &mut self,
        slot_idx: usize,
        career: &CareerState,
        progress: &ProgressRecord,
        data: &Data,
    ) {
        self.slot_idx = slot_idx % NAMED_DECK_SLOTS;
        if let Some(Some(named)) = progress.named_decks.get(self.slot_idx) {
            self.faction_idx = Faction::PLAYABLE
                .iter()
                .position(|&f| f == named.deck.faction)
                .unwrap_or(0);
            self.slot_name = named.name.clone();
            self.draft = named.deck.clone();
        } else {
            let fac = self.faction();
            self.slot_name = default_slot_name(self.slot_idx, fac);
            self.draft = load_or_init_faction_deck(career, progress, true, data, fac);
        }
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
        let fac = self.faction();
        self.preset_clone_cursor = 0;
        self.draft = load_or_init_faction_deck(career, progress, free_mode, data, fac);
        if free_mode {
            self.slot_name = default_slot_name(self.slot_idx, fac);
        }
        self.left_cursor = 0;
        self.left_scroll = 0;
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.notice = None;
    }

    pub fn clone_next_preset(&mut self, data: &Data, locale: Locale) {
        let presets = data.presets_for_faction(self.faction());
        if presets.is_empty() {
            return;
        }
        let pi = presets[self.preset_clone_cursor % presets.len()];
        self.preset_clone_cursor = (self.preset_clone_cursor + 1) % presets.len();
        let preset = &data.presets[pi];
        self.draft = preset.deck.clone();
        self.left_cursor = 0;
        self.left_scroll = 0;
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.notice = Some(format!(
            "{}: {}",
            pick4(
                locale,
                "已克隆官方预设",
                "已複製官方預設",
                "Cloned Preset",
                "公式デッキ複製"
            ),
            data.tr(locale, &preset.name_key)
        ));
    }

    fn deck_counts(&self) -> BTreeMap<CardDefId, usize> {
        let mut m = BTreeMap::new();
        for &cid in &self.draft.cards {
            *m.entry(cid).or_insert(0) += 1;
        }
        m
    }

    /// Left pool entries: `(CardDefId, remaining_available, allowed_max)` with active filter & sort.
    pub(crate) fn available_pool(
        &self,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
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
            if !self.filter_mode.matches(def) {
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
        match self.sort_mode {
            PoolSortMode::Default => {}
            PoolSortMode::StrengthDesc => {
                out.sort_by(|a, b| {
                    let sa = data.catalog.get(a.0).map_or(0, |d| d.base_strength);
                    let sb = data.catalog.get(b.0).map_or(0, |d| d.base_strength);
                    sb.cmp(&sa).then_with(|| a.0.cmp(&b.0))
                });
            }
            PoolSortMode::Name => {
                out.sort_by(|a, b| {
                    let na = data.card_name_by_id(locale, a.0);
                    let nb = data.card_name_by_id(locale, b.0);
                    na.cmp(&nb).then_with(|| a.0.cmp(&b.0))
                });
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

    pub fn handle_raw_key(
        &mut self,
        key: KeyEvent,
        career: &CareerState,
        free_mode: bool,
        data: &Data,
        locale: Locale,
    ) -> Option<DeckBuilderEvent> {
        if !self.is_text_input_active() {
            return None;
        }
        match key.code {
            KeyCode::Esc => {
                self.text_input = DeckTextInput::None;
                None
            }
            KeyCode::Backspace => {
                match &mut self.text_input {
                    DeckTextInput::RenameSlot(buf) | DeckTextInput::ImportCode(buf) => {
                        buf.pop();
                    }
                    DeckTextInput::None => {}
                }
                None
            }
            KeyCode::Enter => {
                let current = std::mem::take(&mut self.text_input);
                match current {
                    DeckTextInput::RenameSlot(raw) => {
                        let trimmed = raw.trim();
                        self.slot_name = if trimmed.is_empty() {
                            default_slot_name(self.slot_idx, self.faction())
                        } else {
                            trimmed.chars().take(24).collect()
                        };
                        self.notice = Some(format!(
                            "{}: {}",
                            pick4(
                                locale,
                                "槽位已重命名",
                                "槽位已重命名",
                                "Renamed",
                                "名称変更"
                            ),
                            self.slot_name
                        ));
                        if free_mode
                            && DeckValidator::validate(&self.draft, &data.catalog, None).is_ok()
                        {
                            return Some(DeckBuilderEvent::SaveFreeSlot {
                                slot_idx: self.slot_idx,
                                slot: NamedDeckSlot {
                                    name: self.slot_name.clone(),
                                    deck: self.draft.clone(),
                                },
                            });
                        }
                        None
                    }
                    DeckTextInput::ImportCode(raw) => {
                        let code = raw.trim();
                        match decode_deck_code(code, &data.catalog) {
                            Ok(deck) => {
                                if !free_mode
                                    && DeckValidator::validate(
                                        &deck,
                                        &data.catalog,
                                        Some(&career.inventory),
                                    )
                                    .is_err()
                                {
                                    self.notice = Some(
                                        pick4(
                                            locale,
                                            "生涯收藏缺少该分享码中的部分卡牌，请按 [F] 切换自由模式再导入！",
                                            "生涯收藏缺少該分享碼中的部分卡牌，請按 [F] 切換自由模式再匯入！",
                                            "Missing cards in Career inventory — press [F] for Free Mode to import!",
                                            "キャリア所持不足のため、[F]でフリーモードに切替えて読込んでください！",
                                        )
                                        .to_string(),
                                    );
                                    return None;
                                }
                                self.faction_idx = Faction::PLAYABLE
                                    .iter()
                                    .position(|&f| f == deck.faction)
                                    .unwrap_or(0);
                                self.draft = deck;
                                self.left_cursor = 0;
                                self.left_scroll = 0;
                                self.right_cursor = 0;
                                self.right_scroll = 0;
                                self.notice = Some(
                                    pick4(
                                        locale,
                                        "已成功导入 gwd1: 卡组分享码 ✓",
                                        "已成功匯入 gwd1: 卡組分享碼 ✓",
                                        "Imported gwd1: deck code ✓",
                                        "gwd1: デッキコードを読込みました ✓",
                                    )
                                    .to_string(),
                                );
                            }
                            Err(err) => {
                                self.notice = Some(format!("gwd1 error: {err}"));
                            }
                        }
                        None
                    }
                    DeckTextInput::None => None,
                }
            }
            KeyCode::Char(c) if !c.is_control() => {
                match &mut self.text_input {
                    DeckTextInput::RenameSlot(buf) if buf.chars().count() < 24 => {
                        buf.push(c);
                    }
                    DeckTextInput::ImportCode(buf) if buf.len() < 512 => {
                        buf.push(c);
                    }
                    _ => {}
                }
                None
            }
            _ => None,
        }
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
        if self.is_text_input_active() {
            if action == InputAction::Cancel {
                self.text_input = DeckTextInput::None;
            }
            return None;
        }
        let pool = self.available_pool(career, free_mode, data, locale);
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
            InputAction::SelectSlot(idx) if free_mode && idx < NAMED_DECK_SLOTS => {
                self.select_named_slot(idx, career, progress, data);
            }
            InputAction::UseLeader => {
                self.cycle_leader(career, free_mode, data);
            }
            InputAction::QuickStart => {
                self.clone_next_preset(data, locale);
            }
            InputAction::GraveyardView => {
                self.sort_mode = self.sort_mode.next();
                self.left_cursor = 0;
                self.left_scroll = 0;
            }
            InputAction::Reset => {
                self.filter_mode = self.filter_mode.next();
                self.left_cursor = 0;
                self.left_scroll = 0;
            }
            InputAction::Undo if free_mode => {
                self.notice = Some(
                    pick4(
                        locale,
                        "已清空当前命名卡组槽位",
                        "已清空當前命名卡組槽位",
                        "Cleared current named deck slot",
                        "現在の名前付きスロットを削除しました",
                    )
                    .to_string(),
                );
                return Some(DeckBuilderEvent::DeleteFreeSlot(self.slot_idx));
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
                    self.button_cursor = (self.button_cursor + 6) % 7;
                } else {
                    self.focus_right = false;
                }
            }
            InputAction::MoveRight => {
                if self.focus_buttons {
                    self.button_cursor = (self.button_cursor + 1) % 7;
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
        if self.is_text_input_active() {
            return;
        }
        self.hovered_tab = None;
        self.hovered_slot = None;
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
        for &(r, idx) in &self.hits.slot_pills {
            if r.contains(pos) {
                self.hovered_slot = Some(idx);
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
        if self.is_text_input_active() {
            return None;
        }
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
        if free_mode
            && let Some(idx) = self
                .hits
                .slot_pills
                .iter()
                .find_map(|&(r, idx)| r.contains(pos).then_some(idx))
        {
            self.select_named_slot(idx, career, progress, data);
            return None;
        }
        if free_mode && self.hits.delete_slot_btn.is_some_and(|r| r.contains(pos)) {
            self.notice = Some(
                pick4(
                    locale,
                    "已清空当前命名卡组槽位",
                    "已清空當前命名卡組槽位",
                    "Cleared current named deck slot",
                    "現在の名前付きスロットを削除しました",
                )
                .to_string(),
            );
            return Some(DeckBuilderEvent::DeleteFreeSlot(self.slot_idx));
        }
        if self.hits.sort_btn.is_some_and(|r| r.contains(pos)) {
            self.sort_mode = self.sort_mode.next();
            self.left_cursor = 0;
            self.left_scroll = 0;
            return None;
        }
        if self.hits.filter_btn.is_some_and(|r| r.contains(pos)) {
            self.filter_mode = self.filter_mode.next();
            self.left_cursor = 0;
            self.left_scroll = 0;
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
            let pool = self.available_pool(career, free_mode, data, locale);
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
                            if self.slot_name.trim().is_empty() {
                                self.slot_name = default_slot_name(self.slot_idx, self.faction());
                            }
                            self.notice = Some(format!(
                                "{} [#{}: {}] ✓",
                                pick4(
                                    locale,
                                    "自由牌组已保存",
                                    "自由牌組已保存",
                                    "Free deck saved",
                                    "フリーデッキ保存"
                                ),
                                self.slot_idx + 1,
                                self.slot_name
                            ));
                            Some(DeckBuilderEvent::SaveFreeSlot {
                                slot_idx: self.slot_idx,
                                slot: NamedDeckSlot {
                                    name: self.slot_name.clone(),
                                    deck: self.draft.clone(),
                                },
                            })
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
            2 => {
                self.clone_next_preset(data, locale);
                None
            }
            3 => {
                match encode_deck_code(&self.draft, &data.catalog) {
                    Ok(code) => {
                        let _ = copy_to_clipboard(&code);
                        self.last_export_code = Some(code);
                        self.notice = Some(
                            pick4(
                                locale,
                                "已导出 gwd1: 分享码并复制至剪贴板 (OSC 52) ✓",
                                "已匯出 gwd1: 分享碼並複製至剪貼簿 (OSC 52) ✓",
                                "Exported gwd1: deck code & copied via OSC 52 ✓",
                                "gwd1: コードを出力しクリップボードへコピー ✓",
                            )
                            .to_string(),
                        );
                    }
                    Err(err) => {
                        self.notice = Some(format!("Export error: {err}"));
                    }
                }
                None
            }
            4 => {
                self.text_input = DeckTextInput::ImportCode(String::new());
                self.notice = Some(
                    pick4(
                        locale,
                        "请粘贴 gwd1: 分享码并按 Enter 导入（Esc 取消）",
                        "請貼上 gwd1: 分享碼並按 Enter 匯入（Esc 取消）",
                        "Paste gwd1: deck code & press Enter to import (Esc cancels)",
                        "gwd1: コードを貼付けてEnterで読込 (Escで中止)",
                    )
                    .to_string(),
                );
                None
            }
            5 => {
                if free_mode {
                    self.text_input = DeckTextInput::RenameSlot(self.slot_name.clone());
                } else {
                    self.notice = Some(
                        pick4(
                            locale,
                            "请按 [F] 切换自由模式以使用 8 槽位命名卡组",
                            "請按 [F] 切換自由模式以使用 8 槽位命名卡組",
                            "Press [F] for Free Mode to rename 8 custom deck slots",
                            "8枠の名前付きデッキは [F] フリーモードで利用できます",
                        )
                        .to_string(),
                    );
                }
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
        progress: &ProgressRecord,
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

        let top_h = if free_mode { 5 } else { 4 };
        let outer = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(top_h),
                Constraint::Min(11),
                Constraint::Length(3),
            ])
            .split(area);

        // Top Faction Tabs + Optional 8 Named Free Deck Slots + Real-time DeckValidator bar
        let header_title = if free_mode {
            pick4(
                locale,
                "双栏牌组构筑器 [自由模式 · 8槽/全185卡]",
                "雙欄牌組構築器 [自由模式 · 8槽/全185卡]",
                "Deck Builder [FREE · 8 Slots / All 185]",
                "デッキ構築 [フリー · 8枠/全185枚]",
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

            let status_y = if free_mode && top_inner.height >= 3 {
                // Row 1: 8 clickable named deck slot pills + delete-slot button
                let sy = top_inner.y + 1;
                let del_w = 5u16.min(top_inner.width);
                let slots_avail = top_inner.width.saturating_sub(del_w + 1);
                let sw = (slots_avail / (NAMED_DECK_SLOTS as u16)).max(4);
                for si in 0..NAMED_DECK_SLOTS {
                    let x = top_inner.x + (si as u16) * sw;
                    if x >= top_inner.x + slots_avail {
                        break;
                    }
                    let w = sw.min((top_inner.x + slots_avail).saturating_sub(x));
                    let r = Rect::new(x, sy, w, 1);
                    let occupied = progress.named_decks.get(si).and_then(|s| s.as_ref());
                    let active = si == self.slot_idx;
                    let hovered = self.hovered_slot == Some(si);
                    let st = if active {
                        Style::default()
                            .fg(theme.bg)
                            .bg(theme.hero_gold)
                            .add_modifier(Modifier::BOLD)
                    } else if hovered {
                        Style::default()
                            .fg(theme.hero_gold)
                            .bg(theme.panel_bg_alt)
                            .add_modifier(Modifier::BOLD)
                    } else if occupied.is_some() {
                        Style::default().fg(theme.buff_green).bg(theme.panel_bg)
                    } else {
                        Style::default().fg(theme.text_dim).bg(theme.panel_bg)
                    };
                    fill_rect(buf, r, st);
                    let lbl = if let Some(ns) = occupied {
                        if w >= 9 {
                            format!(
                                "{}:{}",
                                si + 1,
                                truncate_ellipsis(&ns.name, (w - 3) as usize)
                            )
                        } else {
                            format!("[{}★]", si + 1)
                        }
                    } else {
                        format!("[{}]", si + 1)
                    };
                    draw_centered_text(buf, r, sy, &lbl, st);
                    self.hits.slot_pills.push((r, si));
                }
                if del_w >= 3 {
                    let dx = top_inner.x + top_inner.width.saturating_sub(del_w);
                    let dr = Rect::new(dx, sy, del_w, 1);
                    let dst = Style::default()
                        .fg(theme.debuff_red)
                        .bg(theme.panel_bg_alt)
                        .add_modifier(Modifier::BOLD);
                    fill_rect(buf, dr, dst);
                    draw_centered_text(buf, dr, sy, "[×]", dst);
                    self.hits.delete_slot_btn = Some(dr);
                }
                top_inner.y + 2
            } else {
                top_inner.y + 1
            };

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
                status_y,
                self.notice.as_deref().unwrap_or(&status_line),
                Style::default()
                    .fg(status_col)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }

        // 3-column body: Left Available Pool | Middle Current Deck | Right Preview + Analytics
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(34),
                Constraint::Percentage(32),
                Constraint::Percentage(34),
            ])
            .split(outer[1]);

        let pool = self.available_pool(career, free_mode, data, locale);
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

        // Left: Available collection (or full Free Pool) + clickable Sort/Filter toolbar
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
            !self.focus_right && !self.focus_buttons && !self.is_text_input_active(),
            theme,
        );
        let list_area = if left_inner.height >= 3 {
            let buf = frame.buffer_mut();
            let bar_y = left_inner.y;
            let half = left_inner.width / 2;
            let sort_r = Rect::new(left_inner.x, bar_y, half.saturating_sub(1), 1);
            let filter_r = Rect::new(
                left_inner.x + half,
                bar_y,
                left_inner.width.saturating_sub(half),
                1,
            );
            let s_st = Style::default()
                .fg(theme.accent)
                .bg(theme.panel_bg_alt)
                .add_modifier(Modifier::BOLD);
            let f_st = Style::default()
                .fg(theme.hero_gold)
                .bg(theme.panel_bg_alt)
                .add_modifier(Modifier::BOLD);
            fill_rect(buf, sort_r, s_st);
            draw_centered_text(
                buf,
                sort_r,
                bar_y,
                &format!("[G]{}", self.sort_mode.label(locale)),
                s_st,
            );
            fill_rect(buf, filter_r, f_st);
            draw_centered_text(
                buf,
                filter_r,
                bar_y,
                &format!("[R]{}", self.filter_mode.label(locale)),
                f_st,
            );
            self.hits.sort_btn = Some(sort_r);
            self.hits.filter_btn = Some(filter_r);
            Rect::new(
                left_inner.x,
                left_inner.y + 1,
                left_inner.width,
                left_inner.height.saturating_sub(1),
            )
        } else {
            left_inner
        };

        let lvis = list_area.height as usize;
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
                let y = list_area.y + row as u16;
                let r = Rect::new(list_area.x, y, list_area.width, 1);
                let sel = !self.focus_right
                    && !self.focus_buttons
                    && !self.is_text_input_active()
                    && idx == self.left_cursor;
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
        let deck_panel_title = if free_mode {
            format!(
                "#{} {} ({})",
                self.slot_idx + 1,
                self.slot_name,
                self.draft.cards.len()
            )
        } else {
            format!(
                "{} ({})",
                pick4(
                    locale,
                    "当前牌组",
                    "當前牌組",
                    "Current Deck",
                    "構築中デッキ"
                ),
                self.draft.cards.len()
            )
        };
        let right_inner = render_panel(
            frame.buffer_mut(),
            cols[1],
            Some(&deck_panel_title),
            self.focus_right && !self.focus_buttons && !self.is_text_input_active(),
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
                let sel = self.focus_right
                    && !self.focus_buttons
                    && !self.is_text_input_active()
                    && idx == self.right_cursor;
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

        // Right: 32x40 Preview + Live DeckAnalytics tactical health report (or text input box)
        let focused_cid = if self.focus_right {
            deck_entries.get(self.right_cursor).map(|&(c, _)| c)
        } else {
            pool.get(self.left_cursor).map(|&(c, _, _)| c)
        }
        .unwrap_or(self.draft.leader);
        let prev_inner = render_panel(
            frame.buffer_mut(),
            cols[2],
            Some(if self.is_text_input_active() {
                pick4(
                    locale,
                    "文本输入 (Enter确认/Esc取消)",
                    "文字輸入 (Enter確認/Esc取消)",
                    "Text Input (Enter / Esc)",
                    "入力 (Enter確定/Esc中止)",
                )
            } else {
                pick4(
                    locale,
                    "立绘预览 & 战术体检",
                    "立繪預覽 & 戰術體檢",
                    "Preview & Deck Analytics",
                    "プレビュー・戦術診断",
                )
            }),
            self.is_text_input_active(),
            theme,
        );

        match &self.text_input {
            DeckTextInput::RenameSlot(buf_str) => {
                let buf = frame.buffer_mut();
                draw_text_clipped(
                    buf,
                    prev_inner,
                    prev_inner.x,
                    prev_inner.y,
                    pick4(
                        locale,
                        "输入卡组名称 (最多24字):",
                        "輸入卡組名稱 (最多24字):",
                        "Enter deck slot name (max 24 chars):",
                        "デッキ名を入力 (最大24文字):",
                    ),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                if prev_inner.height >= 3 {
                    let disp = format!("> {buf_str}_");
                    draw_text_clipped(
                        buf,
                        prev_inner,
                        prev_inner.x,
                        prev_inner.y + 2,
                        &disp,
                        Style::default()
                            .fg(theme.buff_green)
                            .bg(theme.select_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                }
            }
            DeckTextInput::ImportCode(buf_str) => {
                let buf = frame.buffer_mut();
                draw_text_clipped(
                    buf,
                    prev_inner,
                    prev_inner.x,
                    prev_inner.y,
                    pick4(
                        locale,
                        "粘贴 gwd1: 分享码 (Enter导入):",
                        "貼上 gwd1: 分享碼 (Enter匯入):",
                        "Paste gwd1: deck code (Enter):",
                        "gwd1: コード貼付 (Enter):",
                    ),
                    Style::default()
                        .fg(theme.hero_gold)
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                let disp = format!("> {buf_str}_");
                for (i, line) in wrap_text_width(&disp, prev_inner.width as usize)
                    .into_iter()
                    .enumerate()
                {
                    let y = prev_inner.y + 2 + i as u16;
                    if y >= prev_inner.y + prev_inner.height {
                        break;
                    }
                    draw_text_clipped(
                        buf,
                        prev_inner,
                        prev_inner.x,
                        y,
                        &line,
                        Style::default().fg(theme.buff_green).bg(theme.select_bg),
                    );
                }
            }
            DeckTextInput::None => {
                let analytics = analyze_deck(&self.draft, &data.catalog);
                let analytics_h = if prev_inner.height >= 16 { 8 } else { 5 };
                let p_split = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Min(6), Constraint::Length(analytics_h)])
                    .split(prev_inner);
                if let Some(def) = data.catalog.get(focused_cid) {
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
                }
                let info = p_split[1];
                let buf = frame.buffer_mut();
                let mut y = info.y;
                let max_y = info.y + info.height;
                let avg_whole = analytics.avg_unit_strength_x10 / 10;
                let avg_frac = analytics.avg_unit_strength_x10 % 10;
                if y < max_y {
                    draw_text_clipped(
                        buf,
                        info,
                        info.x,
                        y,
                        &format!(
                            "U:{} S:{} ★{} | Σ{} ({avg_whole}.{avg_frac})",
                            analytics.unit_count,
                            analytics.special_count,
                            analytics.hero_count,
                            analytics.total_base_strength,
                        ),
                        Style::default()
                            .fg(theme.hero_gold)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    y += 1;
                }
                if y < max_y {
                    let rows_line = if analytics.agile_units > 0 {
                        format!(
                            "C:{}({}) R:{}({}) S:{}({}) Ag:{}",
                            analytics.close_units,
                            analytics.close_strength,
                            analytics.ranged_units,
                            analytics.ranged_strength,
                            analytics.siege_units,
                            analytics.siege_strength,
                            analytics.agile_units,
                        )
                    } else {
                        format!(
                            "C:{}({}) R:{}({}) S:{}({})",
                            analytics.close_units,
                            analytics.close_strength,
                            analytics.ranged_units,
                            analytics.ranged_strength,
                            analytics.siege_units,
                            analytics.siege_strength,
                        )
                    };
                    draw_text_clipped(
                        buf,
                        info,
                        info.x,
                        y,
                        &rows_line,
                        Style::default().fg(theme.accent).bg(theme.panel_bg),
                    );
                    y += 1;
                }
                if y < max_y {
                    draw_text_clipped(
                        buf,
                        info,
                        info.x,
                        y,
                        &format!(
                            "Spy:{} Dec:{} Med:{} 2x:{} Sc:{} Wt:{}",
                            analytics.spy_count,
                            analytics.decoy_count,
                            analytics.medic_count,
                            analytics.horn_count,
                            analytics.scorch_count,
                            analytics.weather_count,
                        ),
                        Style::default().fg(theme.text).bg(theme.panel_bg),
                    );
                    y += 1;
                }
                if !analytics.muster_risks.is_empty() && y < max_y {
                    let groups: Vec<String> = analytics
                        .muster_risks
                        .iter()
                        .map(|r| format!("{}(x{})", r.group, r.copies_in_deck))
                        .collect();
                    let warn = format!(
                        "! {}: {}",
                        pick4(
                            locale,
                            "集结卡手风险",
                            "集結卡手風險",
                            "Muster Risk",
                            "招集事故注意"
                        ),
                        groups.join(", ")
                    );
                    draw_text_clipped(
                        buf,
                        info,
                        info.x,
                        y,
                        &warn,
                        Style::default()
                            .fg(theme.debuff_red)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                    y += 1;
                }
                if let Some(code) = &self.last_export_code
                    && y < max_y
                {
                    draw_text_clipped(
                        buf,
                        info,
                        info.x,
                        y,
                        code,
                        Style::default().fg(theme.buff_green).bg(theme.panel_bg),
                    );
                    y += 1;
                }
                if let Some(def) = data.catalog.get(focused_cid) {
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
                            Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                        );
                        y += 1;
                    }
                }
            }
        }

        let b0 = pick4(locale, "保存", "保存", "Save", "保存");
        let b1 = pick4(locale, "[X]领袖", "[X]領袖", "[X]Leader", "[X]領袖");
        let b2 = pick4(locale, "[F5]预设", "[F5]預設", "[F5]Preset", "[F5]雛形");
        let b3 = pick4(locale, "导gwd1", "匯gwd1", "Export", "出力");
        let b4 = pick4(locale, "入gwd1", "入gwd1", "Import", "読込");
        let b5 = pick4(locale, "改名", "改名", "Rename", "改名");
        let b6 = pick4(locale, "[Esc]返", "[Esc]返", "[Esc]Back", "[Esc]戻");
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.buff_green),
            ButtonSpec::new(b3, theme.accent),
            ButtonSpec::new(b4, theme.accent),
            ButtonSpec::new(b5, theme.border_focus).enabled(free_mode),
            ButtonSpec::new(b6, theme.border),
        ];
        self.hits.button_rects = render_button_bar(
            frame,
            outer[2],
            &specs,
            self.button_cursor,
            self.focus_buttons && !self.is_text_input_active(),
            ButtonOrientation::Horizontal,
            1,
            theme,
            glyphs,
        );
    }
}

fn default_slot_name(slot_idx: usize, faction: Faction) -> String {
    format!("Deck #{} ({})", slot_idx + 1, faction.code())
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
