// SPDX-License-Identifier: GPL-3.0-only
//! Frame-clock match presentation and the 600ms hold-to-pass guard.

use crate::data::{Data, Locale, pick4};
use crate::input::{AnimSpeed, PassConfirmMode};
use gwt_core::{
    BoardStrengthSummary, CardInstanceId, CombatRow, MatchEvent, MatchState, RoundRecord,
    RoundWinner, RowSlotKind, Side, WeatherKind,
};
use std::collections::VecDeque;
use std::time::Duration;

pub const PASS_HOLD_TARGET_MS: u64 = 600;
const KEY_HOLD_RELEASE_GRACE_MS: u64 = 170;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardLanding {
    pub id: CardInstanceId,
    pub side: Side,
    pub row: CombatRow,
    pub power: Option<u16>,
}

#[derive(Debug, Clone)]
pub enum AnimCue {
    CoinToss,
    CardPlay {
        landing: Option<CardLanding>,
    },
    OpponentPassed,
    PlayerPassed,
    LeaderActivated,
    SpyDrawn,
    MedicRevived,
    DecoySwapped {
        side: Side,
        row: CombatRow,
    },
    RowSlotPlaced {
        side: Side,
        row: CombatRow,
        kind: RowSlotKind,
    },
    MusterWave {
        side: Side,
        rows: Vec<CombatRow>,
    },
    ScorchFlash {
        rows: Vec<(Side, CombatRow)>,
    },
    WeatherTint {
        kind: Option<WeatherKind>,
    },
    BerserkerMorph {
        side: Side,
        row: CombatRow,
    },
    RoundBanner {
        gems: GemShatter,
        passives: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct GemShatter {
    pub winner: RoundWinner,
    pub remaining: [u8; 2],
}

impl GemShatter {
    pub fn lost(self, side: Side) -> bool {
        self.winner.side() != Some(side)
    }
}

impl AnimCue {
    const fn duration_ms(&self) -> u64 {
        match self {
            Self::CoinToss => 550,
            Self::CardPlay { .. } => 650,
            Self::OpponentPassed | Self::PlayerPassed => 950,
            Self::LeaderActivated | Self::MusterWave { .. } | Self::BerserkerMorph { .. } => 850,
            Self::SpyDrawn | Self::MedicRevived | Self::WeatherTint { .. } => 750,
            Self::DecoySwapped { .. } | Self::RowSlotPlaced { .. } => 700,
            Self::ScorchFlash { .. } => 900,
            Self::RoundBanner { .. } => 1400,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ActiveAnim {
    pub cue: AnimCue,
    pub text: String,
    pub elapsed_ms: u64,
    pub duration_ms: u64,
}

impl ActiveAnim {
    pub fn flash_on(&self) -> bool {
        let dur = self.duration_ms.max(1);
        (self.elapsed_ms * 6 / dur).is_multiple_of(2)
    }

    pub fn sweep_column(&self, width: u16) -> u16 {
        let dur = self.duration_ms.max(1);
        ((self.elapsed_ms * u64::from(width)) / dur).min(u64::from(width)) as u16
    }
}

#[derive(Debug, Default)]
pub struct Presenter {
    queue: VecDeque<ActiveAnim>,
    pub active: Option<ActiveAnim>,
}

pub struct FeedbackState<'a> {
    pub state: &'a MatchState,
    pub scores: &'a BoardStrengthSummary,
    pub viewer: Side,
    pub landing: Option<CardLanding>,
    pub gems_before: [u8; 2],
    pub agile_play: Option<(Side, gwt_core::CardDefId)>,
}

impl Presenter {
    pub fn clear(&mut self) {
        self.queue.clear();
        self.active = None;
    }

    pub fn is_busy(&self) -> bool {
        self.active.is_some()
    }

    pub fn showing_round(&self) -> bool {
        matches!(
            self.active.as_ref().map(|anim| &anim.cue),
            Some(AnimCue::RoundBanner { .. })
        )
    }

    pub fn skip_round(&mut self) -> bool {
        if !self.showing_round() {
            return false;
        }
        self.active = self.queue.pop_front();
        true
    }

    pub fn is_row_scorching(&self, side: Side, row: CombatRow) -> bool {
        matches!(&self.active, Some(anim) if anim.flash_on() && matches!(&anim.cue, AnimCue::ScorchFlash { rows } if rows.contains(&(side, row))))
    }

    pub fn is_row_highlighted(&self, side: Side, row: CombatRow) -> bool {
        matches!(&self.active, Some(anim) if match &anim.cue {
            AnimCue::CardPlay {
                landing: Some(landing),
            } => landing.side == side && landing.row == row,
            AnimCue::BerserkerMorph { side: s, row: r }
            | AnimCue::DecoySwapped { side: s, row: r } => *s == side && *r == row,
            AnimCue::MusterWave { side: s, rows } => *s == side && rows.contains(&row),
            _ => false,
        })
    }

    pub fn row_slot_sweep(
        &self,
        side: Side,
        row: CombatRow,
        width: u16,
    ) -> Option<(u16, RowSlotKind)> {
        let anim = self.active.as_ref()?;
        match anim.cue {
            AnimCue::RowSlotPlaced {
                side: s,
                row: r,
                kind,
            } if s == side && r == row => Some((anim.sweep_column(width), kind)),
            _ => None,
        }
    }

    pub fn weather_tint(&self) -> Option<Option<WeatherKind>> {
        match self.active.as_ref()?.cue {
            AnimCue::WeatherTint { kind } => Some(kind),
            _ => None,
        }
    }

    pub fn active_landing(&self) -> Option<(CardLanding, bool)> {
        let anim = self.active.as_ref()?;
        match anim.cue {
            AnimCue::CardPlay {
                landing: Some(landing),
            } => Some((landing, anim.flash_on())),
            _ => None,
        }
    }

    pub fn enqueue_events(
        &mut self,
        events: &[MatchEvent],
        speed: AnimSpeed,
        data: &Data,
        locale: Locale,
        feedback: FeedbackState<'_>,
    ) -> Vec<String> {
        if speed == AnimSpeed::Instant {
            self.clear();
        }
        let mut log = Vec::new();
        let card_name = |id| data.card_name_by_id(locale, id);
        let row_name = |row| data.row_name(locale, row);
        let card_play = events.iter().find_map(|event| match event {
            MatchEvent::CardPlayed { side, card, row } => Some((*side, *card, *row)),
            _ => None,
        });
        let mut summary = Vec::new();
        if let Some((side, card, _)) = card_play {
            for event in events {
                match event {
                    MatchEvent::SpyDeployed {
                        actor,
                        card: id,
                        drawn,
                        ..
                    } if (*actor, *id) == (side, card) => {
                        summary.push(format!(
                            "{} {drawn}",
                            pick4(
                                locale,
                                "间谍 · 抽",
                                "間諜 · 抽",
                                "Spy · draw",
                                "密偵 · ドロー"
                            )
                        ));
                    }
                    MatchEvent::WeatherApplied { kind, .. } => {
                        let wn = data.weather_name(locale, *kind);
                        if wn == card_name(card) {
                            summary
                                .push(pick4(locale, "天气", "天氣", "Weather", "天候").to_owned());
                        } else {
                            summary.push(wn);
                        }
                    }
                    MatchEvent::WeatherCleared { .. } => {
                        let wn = data.weather_name(locale, WeatherKind::Clear);
                        if wn == card_name(card) {
                            summary.push(pick4(locale, "放晴", "放晴", "Clear", "晴天").to_owned());
                        } else {
                            summary.push(wn);
                        }
                    }
                    MatchEvent::RowSlotPlaced {
                        slot_kind,
                        from_leader: false,
                        ..
                    } => {
                        summary.push(slot_label(*slot_kind, false, locale).to_owned());
                    }
                    MatchEvent::MusterTriggered { caller, pulled, .. }
                        if *caller == card && !pulled.is_empty() =>
                    {
                        summary.push(format!(
                            "{} +{}",
                            pick4(locale, "集结", "集結", "Muster", "招集"),
                            pulled.len()
                        ));
                    }
                    _ => {}
                }
            }
            if summary.is_empty()
                && let Some(power) = feedback.landing.and_then(|l| l.power)
            {
                summary.push(format!("+{power}"));
            }
        }
        if let (Some((side, card)), Some(landing)) = (feedback.agile_play, feedback.landing) {
            self.push(
                AnimCue::CardPlay {
                    landing: Some(landing),
                },
                play_text(
                    locale,
                    side,
                    &card_name(card),
                    Some(&row_name(landing.row)),
                    landing.power,
                ),
                speed,
            );
        }
        let mut gems = feedback.gems_before;
        for (index, ev) in events.iter().enumerate() {
            let mut log_line = None;
            let (cue, text) = match ev {
                MatchEvent::FirstTurnChosen { starter, .. } => (
                    AnimCue::CoinToss,
                    format!(
                        "{}: {}",
                        pick4(locale, "先手裁定", "先手裁定", "First Turn", "先攻決定"),
                        side_tag(*starter)
                    ),
                ),
                MatchEvent::CardPlayed { side, card, row } => {
                    let name = card_name(*card);
                    let suffix = if summary.is_empty() {
                        String::new()
                    } else {
                        format!(" [{}]", summary.join(" · "))
                    };
                    log_line = Some(format!("{} ▶ {name}{suffix}", side_tag(*side)));
                    let landing = feedback.landing;
                    let played_row = landing.map(|l| l.row).or(*row).map(row_name);
                    (
                        AnimCue::CardPlay { landing },
                        play_text(
                            locale,
                            *side,
                            &name,
                            played_row.as_deref(),
                            landing.and_then(|l| l.power),
                        ),
                    )
                }
                MatchEvent::Passed { side } | MatchEvent::AutoPassed { side } => {
                    let round = events[index + 1..].iter().find_map(|event| match event {
                        MatchEvent::RoundEnded { record } => Some(record),
                        _ => None,
                    });
                    let [p1, p2] =
                        round.map_or(feedback.scores.totals, |r| [r.score_p1, r.score_p2]);
                    let [own, other] = if *side == Side::P1 {
                        [p1, p2]
                    } else {
                        [p2, p1]
                    };
                    let local = *side == feedback.viewer;
                    let title = if local {
                        pick4(
                            locale,
                            "你已放弃本局",
                            "你已放棄本局",
                            "You passed",
                            "あなたはパス",
                        )
                    } else {
                        pick4(
                            locale,
                            "对手已放弃本局",
                            "對手已放棄本局",
                            "Opponent passed",
                            "相手がパス",
                        )
                    };
                    let who = side_tag(*side);
                    let pass = pick4(locale, "放弃本局", "放棄本局", "Passed", "パス");
                    log_line = Some(format!("{who} ■ {pass} ({own} vs {other})"));
                    (
                        if local {
                            AnimCue::PlayerPassed
                        } else {
                            AnimCue::OpponentPassed
                        },
                        format!(
                            "══ {title} ({who} PASSED · {} {own} vs {other}) ══",
                            pick4(locale, "当前", "當前", "Score", "現在")
                        ),
                    )
                }
                MatchEvent::LeaderActivated { side, .. } => (
                    AnimCue::LeaderActivated,
                    format!(
                        "{} {} · {}",
                        side_tag(*side),
                        pick4(
                            locale,
                            "发动领袖",
                            "發動領袖",
                            "Leader activated",
                            "指導者発動"
                        ),
                        card_name(feedback.state.player(*side).leader)
                    ),
                ),
                MatchEvent::SpyDeployed { actor, drawn, .. } => (
                    AnimCue::SpyDrawn,
                    format!(
                        "{} {}",
                        side_tag(*actor),
                        match locale {
                            Locale::ZhCn => format!("间谍潜入敌阵 · 抽取 {drawn} 张牌!"),
                            Locale::ZhTw => format!("間諜潛入敵陣 · 抽取 {drawn} 張牌!"),
                            Locale::En => format!("Spy infiltrated · Drew {drawn} cards!"),
                            Locale::Ja => format!("密偵が敵陣に潜入 · {drawn} 枚ドロー!"),
                        }
                    ),
                ),
                MatchEvent::MedicRevived { side, card, .. } => (
                    AnimCue::MedicRevived,
                    format!(
                        "{} {} · {}",
                        side_tag(*side),
                        pick4(
                            locale,
                            "医官复活",
                            "醫官復活",
                            "Medic revived",
                            "医師が復活"
                        ),
                        card_name(*card)
                    ),
                ),
                MatchEvent::DecoySwapped {
                    side,
                    returned_card,
                    row,
                } => (
                    AnimCue::DecoySwapped {
                        side: *side,
                        row: *row,
                    },
                    format!(
                        "{} {} · {}",
                        side_tag(*side),
                        pick4(
                            locale,
                            "诱饵回收",
                            "誘餌回收",
                            "Decoy returned",
                            "囮で手札に戻す"
                        ),
                        card_name(*returned_card)
                    ),
                ),
                MatchEvent::RowSlotPlaced {
                    side,
                    row,
                    slot_kind,
                    from_leader,
                } => (
                    AnimCue::RowSlotPlaced {
                        side: *side,
                        row: *row,
                        kind: *slot_kind,
                    },
                    format!(
                        "{} {} · {}",
                        side_tag(*side),
                        row_name(*row),
                        slot_label(*slot_kind, *from_leader, locale)
                    ),
                ),
                MatchEvent::MusterTriggered {
                    side,
                    caller,
                    pulled,
                } if !pulled.is_empty() => (
                    AnimCue::MusterWave {
                        side: *side,
                        rows: pulled
                            .iter()
                            .filter_map(|id| data.catalog.get(*id)?.rows.first().copied())
                            .collect(),
                    },
                    format!(
                        "{} {} · {} (+{})",
                        side_tag(*side),
                        pick4(locale, "集结", "集結", "Muster", "招集"),
                        card_name(*caller),
                        pulled.len()
                    ),
                ),
                MatchEvent::ScorchDestroyed { targets } if !targets.is_empty() => (
                    AnimCue::ScorchFlash {
                        rows: targets.iter().map(|&(side, row, _)| (side, row)).collect(),
                    },
                    format!(
                        "{} (-{})",
                        pick4(locale, "灼烧烈焰", "灼燒烈焰", "Scorch", "焦土"),
                        targets.len()
                    ),
                ),
                MatchEvent::WeatherApplied { kind, .. } => (
                    AnimCue::WeatherTint { kind: Some(*kind) },
                    format!(
                        "{} · {}",
                        pick4(locale, "天气变化", "天氣變化", "Weather", "天候"),
                        data.weather_name(locale, *kind)
                    ),
                ),
                MatchEvent::WeatherCleared { .. } => (
                    AnimCue::WeatherTint { kind: None },
                    pick4(
                        locale,
                        "天气放晴",
                        "天氣放晴",
                        "Weather cleared",
                        "天候解除",
                    )
                    .to_owned(),
                ),
                MatchEvent::BerserkerTransformed { side, row, to, .. } => (
                    AnimCue::BerserkerMorph {
                        side: *side,
                        row: *row,
                    },
                    format!(
                        "{} {} → {}",
                        side_tag(*side),
                        pick4(
                            locale,
                            "狂战士变身",
                            "狂戰士變身",
                            "Berserker transformed",
                            "狂戦士が変身"
                        ),
                        card_name(*to)
                    ),
                ),
                MatchEvent::RoundEnded { record } => {
                    for side in Side::ALL {
                        if record.winner.side() != Some(side) {
                            gems[side.index()] = gems[side.index()].saturating_sub(1);
                        }
                    }
                    let passives: Vec<_> = events[index + 1..]
                        .iter()
                        .take_while(|ev| {
                            !matches!(
                                ev,
                                MatchEvent::Passed { .. }
                                    | MatchEvent::AutoPassed { .. }
                                    | MatchEvent::RoundEnded { .. }
                            )
                        })
                        .filter_map(|ev| passive_text(ev, data, locale))
                        .collect();
                    let winner = winner_text(record, locale);
                    let RoundRecord {
                        round,
                        score_p1,
                        score_p2,
                        ..
                    } = *record;
                    let round_end = pick4(locale, "结算", "結算", "settled", "決着");
                    log_line = Some(format!(
                        "R{round} {round_end}: {winner} ({score_p1}-{score_p2})"
                    ));
                    let round_heading = match locale {
                        Locale::ZhCn => format!(
                            "第 {round} 局结束 · P1 {score_p1} : {score_p2} P2 · {winner}！"
                        ),
                        Locale::ZhTw => format!(
                            "第 {round} 局結束 · P1 {score_p1} : {score_p2} P2 · {winner}！"
                        ),
                        Locale::En => format!(
                            "Round {round} Over · P1 {score_p1} : {score_p2} P2 · {winner}!"
                        ),
                        Locale::Ja => format!(
                            "第 {round} ラウンド終了 · P1 {score_p1} : {score_p2} P2 · {winner}！"
                        ),
                    };
                    (
                        AnimCue::RoundBanner {
                            gems: GemShatter {
                                winner: record.winner,
                                remaining: gems,
                            },
                            passives,
                        },
                        round_heading,
                    )
                }
                _ => continue,
            };
            let summarized = match ev {
                MatchEvent::WeatherApplied { .. } | MatchEvent::WeatherCleared { .. } => {
                    card_play.is_some()
                }
                MatchEvent::SpyDeployed { actor, card, .. } => {
                    card_play.is_some_and(|(s, id, _)| (s, id) == (*actor, *card))
                }
                MatchEvent::MusterTriggered { side, caller, .. } => {
                    card_play.is_some_and(|(s, id, _)| (s, id) == (*side, *caller))
                }
                MatchEvent::RowSlotPlaced {
                    from_leader: false, ..
                } => card_play.is_some(),
                _ => false,
            };
            if !summarized {
                log.push(log_line.unwrap_or_else(|| text.clone()));
            }
            if let AnimCue::RoundBanner { passives, .. } = &cue {
                log.extend(passives.iter().cloned());
            }
            self.push(cue, text, speed);
        }
        log
    }

    fn push(&mut self, cue: AnimCue, text: String, speed: AnimSpeed) {
        let duration_ms = speed.scale_ms(cue.duration_ms());
        if duration_ms == 0 {
            return;
        }
        let anim = ActiveAnim {
            cue,
            text,
            elapsed_ms: 0,
            duration_ms,
        };
        if self.active.is_none() {
            self.active = Some(anim);
        } else {
            self.queue.push_back(anim);
        }
    }

    pub fn tick(&mut self, dt: Duration) {
        let mut dt_ms = dt.as_millis() as u64;
        while let Some(anim) = &mut self.active {
            let remaining = anim.duration_ms - anim.elapsed_ms;
            if dt_ms < remaining {
                anim.elapsed_ms += dt_ms;
                break;
            }
            dt_ms -= remaining;
            self.active = self.queue.pop_front();
        }
    }
}

pub fn slot_label(kind: RowSlotKind, from_leader: bool, locale: Locale) -> &'static str {
    match kind {
        RowSlotKind::Horn if from_leader => pick4(locale, "2×领袖", "2×領袖", "2× LD", "2×指導"),
        RowSlotKind::Horn => pick4(locale, "2×号角", "2×號角", "2× Horn", "2×角笛"),
        RowSlotKind::Mardroeme => pick4(locale, "致幻菌", "致幻菌", "Mard.", "マード"),
    }
}

fn play_text(
    locale: Locale,
    side: Side,
    name: &str,
    row: Option<&str>,
    power: Option<u16>,
) -> String {
    let verb = pick4(locale, "打出", "打出", "played", "配置");
    let mut text = format!("{} {verb} {name}", side_tag(side));
    if let Some(row) = row {
        text.push_str(&format!(" → {row}"));
    }
    if let Some(power) = power {
        text.push_str(&format!(" (+{power})"));
    }
    text
}

fn winner_text(record: &RoundRecord, locale: Locale) -> String {
    match record.winner.side() {
        Some(side) => format!(
            "{} {}",
            side_tag(side),
            pick4(locale, "获胜", "獲勝", "wins", "勝利")
        ),
        None => pick4(locale, "平局", "平局", "Draw", "引き分け").to_owned(),
    }
}

fn passive_text(event: &MatchEvent, data: &Data, locale: Locale) -> Option<String> {
    Some(match event {
        MatchEvent::NorthernRealmsDraw { side } => format!(
            "{} · {}",
            side_tag(*side),
            pick4(
                locale,
                "北方领域：赢局额外抽 1 张牌",
                "北方領域：贏局額外抽 1 張牌",
                "Northern Realms: win draws 1 card",
                "北方諸国：勝利で1枚ドロー"
            )
        ),
        MatchEvent::MonstersKeptUnit { side, card, .. } => format!(
            "{} · {} {}",
            side_tag(*side),
            pick4(
                locale,
                "怪物保留",
                "怪物保留",
                "Monsters kept",
                "怪物が残す"
            ),
            data.card_name_by_id(locale, *card)
        ),
        MatchEvent::SkelligeRevived { side, cards } => format!(
            "{} · {} ×{}",
            side_tag(*side),
            pick4(
                locale,
                "史凯利杰 R3 复活战士",
                "史凱利傑 R3 復活戰士",
                "Skellige R3 revived units",
                "スケリッジ R3 復活"
            ),
            cards.len()
        ),
        _ => return None,
    })
}

pub const fn side_tag(side: Side) -> &'static str {
    match side {
        Side::P1 => "P1",
        Side::P2 => "P2",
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
