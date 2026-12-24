// SPDX-License-Identifier: GPL-3.0-only
//! Unified semantic input layer (`InputAction`), keyboard/gamepad bindings,
//! animation speed presets (`AnimSpeed`), Pass misclick protection (`PassConfirmMode`),
//! and multi-protocol gamepad drivers (`gilrs 0.11` + Windows `winmm.dll`).

pub mod gamepad;
pub mod prompts;
#[cfg(windows)]
mod winmm;

pub use prompts::{ActiveInputDevice, PromptGlyphs};

use crate::data::{Locale, pick4};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Semantic gameplay & navigation actions decoupled from physical input hardware.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum InputAction {
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    Confirm,
    Cancel,
    UseLeader,
    PassTrigger,
    Inspect,
    GraveyardView,
    ToggleRenderMode,
    NextTab,
    PrevTab,
    NextTheme,
    NextLocale,
    HotReloadAssets,
    Help,
    Quit,
    QuickStart,
    ToggleFilter,
    Undo,
    Reset,
    PagePrev,
    PageNext,
    SelectSlot(usize),
}

/// Core actions exposed in System Settings for keyboard & gamepad binding labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RebindableAction {
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    Confirm,
    Cancel,
    UseLeader,
    Pass,
    Inspect,
    ToggleRenderMode,
    Help,
}

impl RebindableAction {
    pub const ALL: [RebindableAction; 11] = [
        RebindableAction::MoveUp,
        RebindableAction::MoveDown,
        RebindableAction::MoveLeft,
        RebindableAction::MoveRight,
        RebindableAction::Confirm,
        RebindableAction::Cancel,
        RebindableAction::UseLeader,
        RebindableAction::Pass,
        RebindableAction::Inspect,
        RebindableAction::ToggleRenderMode,
        RebindableAction::Help,
    ];

    pub const fn to_input_action(self) -> InputAction {
        match self {
            Self::MoveUp => InputAction::MoveUp,
            Self::MoveDown => InputAction::MoveDown,
            Self::MoveLeft => InputAction::MoveLeft,
            Self::MoveRight => InputAction::MoveRight,
            Self::Confirm => InputAction::Confirm,
            Self::Cancel => InputAction::Cancel,
            Self::UseLeader => InputAction::UseLeader,
            Self::Pass => InputAction::PassTrigger,
            Self::Inspect => InputAction::Inspect,
            Self::ToggleRenderMode => InputAction::ToggleRenderMode,
            Self::Help => InputAction::Help,
        }
    }
}

/// Pass anti-misclick guard configuration (`docs/05 §4.1`, `docs/06 §3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassConfirmMode {
    HoldOnly,
    ConfirmModal,
    #[default]
    Both,
}

impl PassConfirmMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Both => Self::HoldOnly,
            Self::HoldOnly => Self::ConfirmModal,
            Self::ConfirmModal => Self::Both,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Both => Self::ConfirmModal,
            Self::HoldOnly => Self::Both,
            Self::ConfirmModal => Self::HoldOnly,
        }
    }

    pub const fn allows_hold(self) -> bool {
        matches!(self, Self::HoldOnly | Self::Both)
    }

    pub const fn allows_modal(self) -> bool {
        matches!(self, Self::ConfirmModal | Self::Both)
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Both => pick4(
                locale,
                "长按蓄力 + [P]二次确认",
                "長按蓄力 + [P]二次確認",
                "Hold (600ms) + [P] Modal",
                "長押し + [P]確認ダイアログ",
            ),
            Self::HoldOnly => pick4(
                locale,
                "仅长按蓄力 (600ms)",
                "僅長按蓄力 (600ms)",
                "Hold Only (600ms)",
                "長押しのみ (600ms)",
            ),
            Self::ConfirmModal => pick4(
                locale,
                "仅 [P] 弹窗确认",
                "僅 [P] 彈窗確認",
                "[P] Confirm Modal Only",
                "[P] 確認ダイアログのみ",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "val", rename_all = "snake_case")]
pub enum KeyToken {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Esc,
    Backspace,
    Tab,
    F(u8),
    Char(char),
}

impl KeyToken {
    pub fn from_key_code(code: KeyCode) -> Option<Self> {
        match code {
            KeyCode::Up => Some(Self::Up),
            KeyCode::Down => Some(Self::Down),
            KeyCode::Left => Some(Self::Left),
            KeyCode::Right => Some(Self::Right),
            KeyCode::Enter => Some(Self::Enter),
            KeyCode::Char(' ') => Some(Self::Space),
            KeyCode::Esc => Some(Self::Esc),
            KeyCode::Backspace => Some(Self::Backspace),
            KeyCode::Tab => Some(Self::Tab),
            KeyCode::F(n) if (1..=12).contains(&n) => Some(Self::F(n)),
            KeyCode::Char(c) if !c.is_control() => Some(Self::Char(c.to_ascii_lowercase())),
            _ => None,
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Up => "↑".into(),
            Self::Down => "↓".into(),
            Self::Left => "←".into(),
            Self::Right => "→".into(),
            Self::Enter => "Enter".into(),
            Self::Space => "Space".into(),
            Self::Esc => "Esc".into(),
            Self::Backspace => "Bksp".into(),
            Self::Tab => "Tab".into(),
            Self::F(n) => format!("F{n}"),
            Self::Char(c) => c.to_ascii_uppercase().to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadButtonToken {
    South,
    East,
    West,
    North,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    LeftBumper,
    RightBumper,
    Start,
    Select,
}

impl GamepadButtonToken {
    pub const fn label(self, style: GamepadPromptStyle) -> &'static str {
        let resolved = match style {
            GamepadPromptStyle::Auto => GamepadPromptStyle::Xbox,
            other => other,
        };
        match (resolved, self) {
            (GamepadPromptStyle::PlayStation, Self::South) => "×",
            (GamepadPromptStyle::PlayStation, Self::East) => "○",
            (GamepadPromptStyle::PlayStation, Self::West) => "□",
            (GamepadPromptStyle::PlayStation, Self::North) => "△",
            (GamepadPromptStyle::PlayStation, Self::LeftBumper) => "L1",
            (GamepadPromptStyle::PlayStation, Self::RightBumper) => "R1",
            (GamepadPromptStyle::PlayStation, Self::Start) => "Opt",
            (GamepadPromptStyle::PlayStation, Self::Select) => "Share",
            (GamepadPromptStyle::Switch, Self::South) => "B",
            (GamepadPromptStyle::Switch, Self::East) => "A",
            (GamepadPromptStyle::Switch, Self::West) => "Y",
            (GamepadPromptStyle::Switch, Self::North) => "X",
            (GamepadPromptStyle::Switch, Self::LeftBumper) => "L",
            (GamepadPromptStyle::Switch, Self::RightBumper) => "R",
            (GamepadPromptStyle::Switch, Self::Start) => "+",
            (GamepadPromptStyle::Switch, Self::Select) => "-",
            (_, Self::South) => "A",
            (_, Self::East) => "B",
            (_, Self::West) => "X",
            (_, Self::North) => "Y",
            (_, Self::LeftBumper) => "LB",
            (_, Self::RightBumper) => "RB",
            (_, Self::Start) => "Menu",
            (_, Self::Select) => "View",
            (_, Self::DPadUp) => "D-Up",
            (_, Self::DPadDown) => "D-Dn",
            (_, Self::DPadLeft) => "D-Lt",
            (_, Self::DPadRight) => "D-Rt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GamepadPromptStyle {
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Switch,
}

impl GamepadPromptStyle {
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Xbox,
            Self::Xbox => Self::PlayStation,
            Self::PlayStation => Self::Switch,
            Self::Switch => Self::Auto,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Auto => Self::Switch,
            Self::Xbox => Self::Auto,
            Self::PlayStation => Self::Xbox,
            Self::Switch => Self::PlayStation,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Auto => pick4(locale, "自动检测", "自動偵測", "Auto", "自動検出"),
            Self::Xbox => "Xbox (A/B/X/Y)",
            Self::PlayStation => "PlayStation (×/○/□/△)",
            Self::Switch => "Switch (B/A/Y/X)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimSpeed {
    #[default]
    Normal,
    Fast,
    Instant,
}

impl AnimSpeed {
    pub const fn next(self) -> Self {
        match self {
            Self::Normal => Self::Fast,
            Self::Fast => Self::Instant,
            Self::Instant => Self::Normal,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Normal => Self::Instant,
            Self::Fast => Self::Normal,
            Self::Instant => Self::Fast,
        }
    }

    pub const fn scale_ms(self, base_ms: u64) -> u64 {
        match self {
            Self::Normal => base_ms,
            Self::Fast => base_ms / 2,
            Self::Instant => 0,
        }
    }

    pub const fn label(self, locale: Locale) -> &'static str {
        match self {
            Self::Normal => pick4(locale, "标准 Normal", "標準 Normal", "Normal", "標準"),
            Self::Fast => pick4(locale, "快速 Fast", "快速 Fast", "Fast", "高速"),
            Self::Instant => pick4(locale, "瞬时 Instant", "瞬時 Instant", "Instant", "即時"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlConfig {
    pub key_bindings: BTreeMap<RebindableAction, Vec<KeyToken>>,
    pub gamepad_bindings: BTreeMap<RebindableAction, GamepadButtonToken>,
    pub prompt_style: GamepadPromptStyle,
    pub swap_confirm_cancel: bool,
}

impl Default for ControlConfig {
    fn default() -> Self {
        let mut key_bindings = BTreeMap::new();
        key_bindings.insert(
            RebindableAction::MoveUp,
            vec![KeyToken::Up, KeyToken::Char('w'), KeyToken::Char('k')],
        );
        key_bindings.insert(
            RebindableAction::MoveDown,
            vec![KeyToken::Down, KeyToken::Char('s'), KeyToken::Char('j')],
        );
        key_bindings.insert(
            RebindableAction::MoveLeft,
            vec![KeyToken::Left, KeyToken::Char('a'), KeyToken::Char('h')],
        );
        key_bindings.insert(
            RebindableAction::MoveRight,
            vec![KeyToken::Right, KeyToken::Char('d'), KeyToken::Char('l')],
        );
        key_bindings.insert(
            RebindableAction::Confirm,
            vec![KeyToken::Enter, KeyToken::Char('z')],
        );
        key_bindings.insert(
            RebindableAction::Cancel,
            vec![KeyToken::Esc, KeyToken::Backspace],
        );
        key_bindings.insert(RebindableAction::UseLeader, vec![KeyToken::Char('x')]);
        key_bindings.insert(RebindableAction::Pass, vec![KeyToken::Char('p')]);
        key_bindings.insert(
            RebindableAction::Inspect,
            vec![KeyToken::Char('i'), KeyToken::Tab],
        );
        key_bindings.insert(
            RebindableAction::ToggleRenderMode,
            vec![KeyToken::Char('m')],
        );
        key_bindings.insert(
            RebindableAction::Help,
            vec![KeyToken::Char('?'), KeyToken::F(1)],
        );

        let mut gamepad_bindings = BTreeMap::new();
        gamepad_bindings.insert(RebindableAction::MoveUp, GamepadButtonToken::DPadUp);
        gamepad_bindings.insert(RebindableAction::MoveDown, GamepadButtonToken::DPadDown);
        gamepad_bindings.insert(RebindableAction::MoveLeft, GamepadButtonToken::DPadLeft);
        gamepad_bindings.insert(RebindableAction::MoveRight, GamepadButtonToken::DPadRight);
        gamepad_bindings.insert(RebindableAction::Confirm, GamepadButtonToken::South);
        gamepad_bindings.insert(RebindableAction::Cancel, GamepadButtonToken::East);
        gamepad_bindings.insert(RebindableAction::UseLeader, GamepadButtonToken::West);
        gamepad_bindings.insert(RebindableAction::Pass, GamepadButtonToken::North);
        gamepad_bindings.insert(RebindableAction::Inspect, GamepadButtonToken::Select);
        gamepad_bindings.insert(RebindableAction::Help, GamepadButtonToken::Start);
        gamepad_bindings.insert(
            RebindableAction::ToggleRenderMode,
            GamepadButtonToken::Select,
        );

        Self {
            key_bindings,
            gamepad_bindings,
            prompt_style: GamepadPromptStyle::Auto,
            swap_confirm_cancel: false,
        }
    }
}

impl ControlConfig {
    pub fn first_key_label(&self, action: RebindableAction) -> String {
        self.key_bindings
            .get(&action)
            .and_then(|v| v.first())
            .map(|k| k.label())
            .unwrap_or_else(|| "?".into())
    }

    pub fn effective_gamepad_button(&self, action: RebindableAction) -> GamepadButtonToken {
        let base = self
            .gamepad_bindings
            .get(&action)
            .copied()
            .unwrap_or(GamepadButtonToken::South);
        if self.swap_confirm_cancel {
            match action {
                RebindableAction::Confirm => self
                    .gamepad_bindings
                    .get(&RebindableAction::Cancel)
                    .copied()
                    .unwrap_or(GamepadButtonToken::East),
                RebindableAction::Cancel => self
                    .gamepad_bindings
                    .get(&RebindableAction::Confirm)
                    .copied()
                    .unwrap_or(GamepadButtonToken::South),
                _ => base,
            }
        } else {
            base
        }
    }

    pub fn gamepad_label(
        &self,
        action: RebindableAction,
        style: GamepadPromptStyle,
    ) -> &'static str {
        self.effective_gamepad_button(action).label(style)
    }

    pub fn map_key_event(&self, ev: KeyEvent) -> Option<InputAction> {
        if ev.modifiers.contains(KeyModifiers::CONTROL) {
            match ev.code {
                KeyCode::Char('c') | KeyCode::Char('C') => return Some(InputAction::Quit),
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    return Some(InputAction::HotReloadAssets);
                }
                _ => {}
            }
        }

        match ev.code {
            KeyCode::Char('1') => return Some(InputAction::SelectSlot(0)),
            KeyCode::Char('2') => return Some(InputAction::SelectSlot(1)),
            KeyCode::Char('3') => return Some(InputAction::SelectSlot(2)),
            KeyCode::Char('4') => return Some(InputAction::SelectSlot(3)),
            KeyCode::Char('5') => return Some(InputAction::SelectSlot(4)),
            KeyCode::Char('6') => return Some(InputAction::SelectSlot(5)),
            KeyCode::Char('7') => return Some(InputAction::SelectSlot(6)),
            KeyCode::Char('8') => return Some(InputAction::SelectSlot(7)),
            KeyCode::Char('9') => return Some(InputAction::SelectSlot(8)),
            KeyCode::Char('[') => return Some(InputAction::PrevTab),
            KeyCode::Char(']') => return Some(InputAction::NextTab),
            KeyCode::PageUp => return Some(InputAction::PagePrev),
            KeyCode::PageDown => return Some(InputAction::PageNext),
            KeyCode::F(5) => return Some(InputAction::QuickStart),
            KeyCode::Char('t') | KeyCode::Char('T') => return Some(InputAction::NextTheme),
            KeyCode::Char('g') | KeyCode::Char('G') => return Some(InputAction::GraveyardView),
            KeyCode::Char('f') | KeyCode::Char('F') => return Some(InputAction::ToggleFilter),
            KeyCode::Char('u') | KeyCode::Char('U') => return Some(InputAction::Undo),
            KeyCode::Char('r') | KeyCode::Char('R') => return Some(InputAction::Reset),
            KeyCode::Char('o') | KeyCode::Char('O') => return Some(InputAction::NextLocale),
            KeyCode::Char('q') | KeyCode::Char('Q') => return Some(InputAction::Quit),
            _ => {}
        }

        let token = KeyToken::from_key_code(ev.code)?;
        for (&action, keys) in &self.key_bindings {
            if keys.contains(&token) {
                return Some(action.to_input_action());
            }
        }
        None
    }

    pub fn map_gamepad_button(&self, tok: GamepadButtonToken) -> Option<InputAction> {
        match tok {
            GamepadButtonToken::LeftBumper => return Some(InputAction::PrevTab),
            GamepadButtonToken::RightBumper => return Some(InputAction::NextTab),
            _ => {}
        }
        for &action in &RebindableAction::ALL {
            if self.effective_gamepad_button(action) == tok {
                return Some(action.to_input_action());
            }
        }
        None
    }
}
