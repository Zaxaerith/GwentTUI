// SPDX-License-Identifier: GPL-3.0-only
//! Non-blocking 30fps frame-clock match presentation state machine (`Presenter`)
//! and Pass 600ms hold-to-pass anti-misclick state machine (`PassHoldState`).
//!
//! Zero `thread::sleep` anywhere — all flashes, banners, and timers advance
//! strictly via `tick(dt)`.

use crate::data::{Data, Locale, pick4};
use crate::input::{AnimSpeed, PassConfirmMode};
use gwt_core::{CombatRow, MatchEvent, RoundWinner, Side, WeatherKind};
use std::collections::VecDeque;
use std::time::Duration;

pub const PASS_HOLD_TARGET_MS: u64 = 600;
const KEY_HOLD_RELEASE_GRACE_MS: u64 = 170;

/// Visual effect banner / highlight queued from `MatchEvent`s.
#[derive(Debug, Clone)]
pub enum AnimCue {
    CoinToss {
        starter: Side,
    },
    CardPlay {
        side: Side,
        row: Option<CombatRow>,
        label: String,
    },
    MusterWave {
        side: Side,
        count: usize,
        label: String,
    },
    ScorchFlash {
        rows: Vec<(Side, CombatRow)>,
        destroyed: usize,
    },
    WeatherTint {
        kind: Option<WeatherKind>,
        label: String,
    },
    BerserkerMorph {
        side: Side,
        row: CombatRow,
        label: String,
    },
    GemShatter {
        winner: RoundWinner,
        score_p1: u32,
        score_p2: u32,
        round: u8,
    },
}

#[derive(Debug, Clone)]
pub struct ActiveAnim {
    pub cue: AnimCue,
    pub elapsed_ms: u64,
    pub duration_ms: u64,
}

#[allow(dead_code)]
impl ActiveAnim {
    pub fn progress(&self) -> f32 {
        if self.duration_ms == 0 {
            1.0
        } else {
            (self.elapsed_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
        }
    }

    pub fn flash_on(&self) -> bool {
        (self.elapsed_ms / 90).is_multiple_of(2)
    }
}

#[derive(Debug, Default)]
pub struct Presenter {
    queue: VecDeque<(AnimCue, u64)>,
    pub active: Option<ActiveAnim>,
    pub pulse_ms: u64,
}

impl Presenter {
    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.queue.clear();
        self.active = None;
    }

    pub fn enqueue_events(
        &mut self,
        events: &[MatchEvent],
        speed: AnimSpeed,
        data: &Data,
        locale: Locale,
    ) {
        if speed == AnimSpeed::Instant {
            return;
        }
        for ev in events {
            match ev {
                MatchEvent::FirstTurnChosen { starter, .. } => {
                    self.push(AnimCue::CoinToss { starter: *starter }, speed.scale_ms(550));
                }
                MatchEvent::CardPlayed { side, card, row } => {
                    let name = data.card_name_by_id(locale, *card);
                    self.push(
                        AnimCue::CardPlay {
                            side: *side,
                            row: *row,
                            label: name,
                        },
                        speed.scale_ms(260),
                    );
                }
                MatchEvent::MusterTriggered {
                    side,
                    caller,
                    pulled,
                } if !pulled.is_empty() => {
                    let name = data.card_name_by_id(locale, *caller);
                    self.push(
                        AnimCue::MusterWave {
                            side: *side,
                            count: pulled.len(),
                            label: name,
                        },
                        speed.scale_ms(420),
                    );
                }
                MatchEvent::ScorchDestroyed { targets } if !targets.is_empty() => {
                    let rows = targets.iter().map(|&(s, r, _)| (s, r)).collect();
                    self.push(
                        AnimCue::ScorchFlash {
                            rows,
                            destroyed: targets.len(),
                        },
                        speed.scale_ms(520),
                    );
                }
                MatchEvent::WeatherApplied { kind, .. } => {
                    let label = data.weather_name(locale, *kind);
                    self.push(
                        AnimCue::WeatherTint {
                            kind: Some(*kind),
                            label,
                        },
                        speed.scale_ms(380),
                    );
                }
                MatchEvent::WeatherCleared { .. } => {
                    let label = data.weather_name(locale, WeatherKind::Clear);
                    self.push(
                        AnimCue::WeatherTint { kind: None, label },
                        speed.scale_ms(340),
                    );
                }
                MatchEvent::BerserkerTransformed { side, row, to, .. } => {
                    let label = data.card_name_by_id(locale, *to);
                    self.push(
                        AnimCue::BerserkerMorph {
                            side: *side,
                            row: *row,
                            label,
                        },
                        speed.scale_ms(480),
                    );
                }
                MatchEvent::RoundEnded { record } => {
                    self.push(
                        AnimCue::GemShatter {
                            winner: record.winner,
                            score_p1: record.score_p1,
                            score_p2: record.score_p2,
                            round: record.round,
                        },
                        speed.scale_ms(850),
                    );
                }
                _ => {}
            }
        }
    }

    fn push(&mut self, cue: AnimCue, duration_ms: u64) {
        if duration_ms == 0 {
            return;
        }
        if self.active.is_none() {
            self.active = Some(ActiveAnim {
                cue,
                elapsed_ms: 0,
                duration_ms,
            });
        } else {
            self.queue.push_back((cue, duration_ms));
        }
    }

    pub fn tick(&mut self, dt: Duration) {
        let dt_ms = dt.as_millis() as u64;
        self.pulse_ms = self.pulse_ms.wrapping_add(dt_ms);

        let mut finished = false;
        if let Some(anim) = &mut self.active {
            anim.elapsed_ms = anim.elapsed_ms.saturating_add(dt_ms);
            if anim.elapsed_ms >= anim.duration_ms {
                finished = true;
            }
        }
        if finished {
            self.active = self.queue.pop_front().map(|(cue, duration_ms)| ActiveAnim {
                cue,
                elapsed_ms: 0,
                duration_ms,
            });
        }
    }

    pub fn is_row_scorching(&self, side: Side, row: CombatRow) -> bool {
        matches!(
            &self.active,
            Some(anim)
                if anim.flash_on()
                    && matches!(&anim.cue, AnimCue::ScorchFlash { rows, .. } if rows.contains(&(side, row)))
        )
    }

    pub fn is_row_highlighted(&self, side: Side, row: CombatRow) -> bool {
        matches!(
            &self.active,
            Some(anim)
                if matches!(
                    &anim.cue,
                    AnimCue::CardPlay { side: s, row: Some(r), .. }
                    | AnimCue::BerserkerMorph { side: s, row: r, .. }
                        if *s == side && *r == row
                )
        )
    }

    pub fn banner_text(&self, locale: Locale) -> Option<String> {
        let anim = self.active.as_ref()?;
        let text = match &anim.cue {
            AnimCue::CoinToss { starter } => {
                let who = match starter {
                    Side::P1 => "P1",
                    Side::P2 => "P2",
                };
                format!(
                    "{}: {who}",
                    pick4(locale, "先手裁定", "先手裁定", "First Turn", "先攻決定")
                )
            }
            AnimCue::CardPlay { side, label, .. } => {
                let who = match side {
                    Side::P1 => "P1",
                    Side::P2 => "P2",
                };
                format!("{who} -> {label}")
            }
            AnimCue::MusterWave { side, count, label } => {
                let who = match side {
                    Side::P1 => "P1",
                    Side::P2 => "P2",
                };
                format!(
                    "{who} {} {label} (+{count})",
                    pick4(locale, "集结!", "集結!", "MUSTER!", "招集!")
                )
            }
            AnimCue::ScorchFlash { destroyed, .. } => format!(
                "{} (-{destroyed})",
                pick4(locale, "灼烧烈焰!", "灼燒烈焰!", "SCORCH!", "焦土!")
            ),
            AnimCue::WeatherTint { kind, label } => {
                let prefix = if kind.is_some() {
                    pick4(locale, "天气变化", "天氣變化", "Weather", "天候")
                } else {
                    pick4(
                        locale,
                        "天气放晴",
                        "天氣放晴",
                        "Weather Cleared",
                        "天候解除",
                    )
                };
                format!("{prefix}: {label}")
            }
            AnimCue::BerserkerMorph { label, .. } => format!(
                "{} -> {label}",
                pick4(locale, "狂战士变身!", "狂戰士變身!", "MORPH!", "変身!")
            ),
            AnimCue::GemShatter {
                winner,
                score_p1,
                score_p2,
                round,
            } => {
                let res = match winner {
                    RoundWinner::P1 => pick4(locale, "P1 胜", "P1 勝", "P1 Wins", "P1 勝利"),
                    RoundWinner::P2 => pick4(locale, "P2 胜", "P2 勝", "P2 Wins", "P2 勝利"),
                    RoundWinner::Draw => pick4(locale, "平局", "平局", "Draw", "引き分け"),
                };
                format!("R{round}: {score_p1} - {score_p2} ({res})")
            }
        };
        Some(text)
    }
}

/// Anti-misclick Pass guard supporting both 600ms hold-to-pass (`Space` / Gamepad `Y`)
/// and explicit `[P]` confirmation modal (`docs/06 §3`).
#[derive(Debug, Default, Clone)]
pub struct PassHoldState {
    pub held_ms: u64,
    key_grace_ms: u64,
    pub modal_open: bool,
    pub modal_cursor: usize,
    pub fired_this_hold: bool,
}

impl PassHoldState {
    pub fn reset(&mut self) {
        self.held_ms = 0;
        self.key_grace_ms = 0;
        self.modal_open = false;
        self.modal_cursor = 0;
        self.fired_this_hold = false;
    }

    /// Called when keyboard `Space` press/repeat event arrives while Pass is legal.
    pub fn on_hold_key_pulse(&mut self, mode: PassConfirmMode) {
        if !mode.allows_hold() {
            return;
        }
        self.key_grace_ms = KEY_HOLD_RELEASE_GRACE_MS;
    }

    /// Called when keyboard `Space` is explicitly released.
    pub fn on_hold_key_release(&mut self) {
        self.key_grace_ms = 0;
        self.held_ms = 0;
        self.fired_this_hold = false;
    }

    /// Called when `[P]` or Pass button is pressed.
    /// Returns `true` if modal opened (or prompts hold when `HoldOnly`).
    pub fn on_pass_button(&mut self, mode: PassConfirmMode) -> bool {
        if mode.allows_modal() {
            self.modal_open = true;
            self.modal_cursor = 0;
            true
        } else {
            false
        }
    }

    /// Advances the hold gauge by `dt` (pure frame-clock). Returns `true` the exact tick
    /// the 600ms charge completes.
    pub fn tick(&mut self, dt: Duration, gamepad_held: bool, mode: PassConfirmMode) -> bool {
        let dt_ms = dt.as_millis() as u64;
        if !mode.allows_hold() || self.modal_open {
            self.held_ms = 0;
            self.key_grace_ms = 0;
            self.fired_this_hold = false;
            return false;
        }

        let key_held = self.key_grace_ms > 0;
        if key_held {
            self.key_grace_ms = self.key_grace_ms.saturating_sub(dt_ms);
        }

        if key_held || gamepad_held {
            if self.fired_this_hold {
                return false;
            }
            self.held_ms = self.held_ms.saturating_add(dt_ms);
            if self.held_ms >= PASS_HOLD_TARGET_MS {
                self.held_ms = PASS_HOLD_TARGET_MS;
                self.fired_this_hold = true;
                return true;
            }
        } else {
            self.held_ms = 0;
            self.fired_this_hold = false;
        }
        false
    }
}
