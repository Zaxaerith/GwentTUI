// SPDX-License-Identifier: GPL-3.0-only
//! Dynamic multi-device input prompt glyph resolver (`input/prompts.rs`).

use super::{ControlConfig, GamepadButtonToken, GamepadPromptStyle, RebindableAction};
use crate::data::{Locale, pick4};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ActiveInputDevice {
    #[default]
    KeyboardMouse,
    Gamepad,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptGlyphs {
    device: ActiveInputDevice,
    style: GamepadPromptStyle,
    confirm: String,
    cancel: String,
    leader: String,
    pass: String,
    inspect: String,
    prev_next_tab: String,
    dir_ud: String,
    dir_lr: String,
    dir_all: String,
}

#[allow(dead_code)]
impl PromptGlyphs {
    pub fn resolve(
        device: ActiveInputDevice,
        controls: &ControlConfig,
        detected_style: GamepadPromptStyle,
        locale: Locale,
    ) -> Self {
        let style = match controls.prompt_style {
            GamepadPromptStyle::Auto => match detected_style {
                GamepadPromptStyle::Auto => GamepadPromptStyle::Xbox,
                other => other,
            },
            explicit => explicit,
        };

        match device {
            ActiveInputDevice::KeyboardMouse => Self {
                device,
                style,
                confirm: format!("[{}]", controls.first_key_label(RebindableAction::Confirm)),
                cancel: format!("[{}]", controls.first_key_label(RebindableAction::Cancel)),
                leader: format!(
                    "[{}]",
                    controls.first_key_label(RebindableAction::UseLeader)
                ),
                pass: format!("[{}]", controls.first_key_label(RebindableAction::Pass)),
                inspect: format!("[{}]", controls.first_key_label(RebindableAction::Inspect)),
                prev_next_tab: "[ [/] ]".into(),
                dir_ud: "[↑/↓]".into(),
                dir_lr: "[←/→]".into(),
                dir_all: pick4(locale, "[方向键]", "[方向鍵]", "[Arrows]", "[矢印]").into(),
            },
            ActiveInputDevice::Gamepad => {
                let lb = GamepadButtonToken::LeftBumper.label(style);
                let rb = GamepadButtonToken::RightBumper.label(style);
                Self {
                    device,
                    style,
                    confirm: format!(
                        "[{}]",
                        controls.gamepad_label(RebindableAction::Confirm, style)
                    ),
                    cancel: format!(
                        "[{}]",
                        controls.gamepad_label(RebindableAction::Cancel, style)
                    ),
                    leader: format!(
                        "[{}]",
                        controls.gamepad_label(RebindableAction::UseLeader, style)
                    ),
                    pass: format!(
                        "[{}]",
                        controls.gamepad_label(RebindableAction::Pass, style)
                    ),
                    inspect: format!(
                        "[{}]",
                        controls.gamepad_label(RebindableAction::Inspect, style)
                    ),
                    prev_next_tab: format!("[{lb}/{rb}]"),
                    dir_ud: "[↕]".into(),
                    dir_lr: "[↔]".into(),
                    dir_all: pick4(locale, "[十字键]", "[十字鍵]", "[D-Pad]", "[十字キー]").into(),
                }
            }
        }
    }

    pub const fn is_gamepad(&self) -> bool {
        matches!(self.device, ActiveInputDevice::Gamepad)
    }

    pub const fn style(&self) -> GamepadPromptStyle {
        self.style
    }

    pub fn confirm(&self) -> &str {
        &self.confirm
    }

    pub fn cancel(&self) -> &str {
        &self.cancel
    }

    pub fn leader(&self) -> &str {
        &self.leader
    }

    pub fn pass(&self) -> &str {
        &self.pass
    }

    pub fn inspect(&self) -> &str {
        &self.inspect
    }

    pub fn prev_next_tab(&self) -> &str {
        &self.prev_next_tab
    }

    pub fn dir_ud(&self) -> &str {
        &self.dir_ud
    }

    pub fn dir_lr(&self) -> &str {
        &self.dir_lr
    }

    pub fn dir_all(&self) -> &str {
        &self.dir_all
    }
}
