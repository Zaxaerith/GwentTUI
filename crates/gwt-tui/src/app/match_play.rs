// SPDX-License-Identifier: GPL-3.0-only
//! Live Witcher 3 Gwent match controller (`app/match_play.rs`):
//! - Drives `gwt_core::MatchState` + `ReplayRecorder` + `Presenter` + async `AiMoveJob`
//! - Implements all 11 `PendingEffect` interactive UIs (Mulligan w/ duplicate Muster hint,
//!   inline Agile & RowSlot targeting w/ deterministic strength-delta previews, direct board
//!   Decoy targeting, Medic chain carousel, Graveyard-to-Hand carousel, Discard selector,
//!   Deck & Deck-Weather pickers, Emhyr 3-card reveal modal, Scoia'tael first-turn chooser)
//! - Pass double guard (600ms hold gauge + `[P]` confirmation modal)
//! - Local 2P hotseat privacy curtain (zero accidental hand peeking)
//! - Pause/Quit confirmation modal, Graveyard viewer, Card Inspect overlay, Match Result overlay.

use crate::app::modes::format_puzzle_goal;
use crate::app::screens::OpponentKind;
use crate::data::{Data, Locale, pick4};
use crate::gwi_client::{AiMoveJob, AiMoveOutcome};
use crate::input::{AnimSpeed, InputAction, PassConfirmMode, PromptGlyphs};
use crate::presenter::{CardLanding, FeedbackState, PassHoldState, Presenter, side_tag};
use crate::renderer::halfblock::{
    GraphicsMode, SpriteBackdrop, render_portrait_box, render_sprite_halfblock,
};
use crate::renderer::sprite_loader::Sprites;
use crate::storage::Storage;
use crate::theme::ThemePalette;
use crate::widgets::battlefield::{
    BattlefieldHitMap, BattlefieldRenderCtx, HudHoverTarget, InlineTargeting, InspectedCard,
    LayoutTier, card_hand_tag, card_tag_color, render_battlefield,
};
use crate::widgets::button_bar::{
    ButtonOrientation, ButtonSpec, HitRect, hover_index, render_button_bar,
};
use crate::widgets::{
    centered_rect, draw_centered_text, draw_row_with_right_badge, draw_text_clipped, fill_rect,
    render_panel_styled, truncate_ellipsis, wrap_text_width,
};
use gwt_core::{
    CardDefId, CardInstance, CombatRow, DailyChallenge, DailyScore, DailySession, DeckList,
    MatchEvent, MatchOutcome, MatchPhase, MatchState, PendingEffect, PlayerAction, PuzzleDef,
    PuzzleSession, PuzzleStatus, ReplayMetadata, ReplayRecord, ReplayRecorder, RoundWinner,
    RowSlotKind, Side, TournamentId, TutorialError, TutorialLessonDef, TutorialSession,
};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Modifier, Style},
};
use std::collections::BTreeMap;
use std::time::Duration;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Default, Clone)]
pub struct MatchOverlayHits {
    pub modal_buttons: Vec<HitRect>,
    pub modal_items: Vec<(HitRect, usize)>,
    pub modal_pages: Vec<(HitRect, usize)>,
    pub top_bar_buttons: Vec<HitRect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchSubModal {
    None,
    Pause,
    Graveyard(Side),
    InspectCard(CardDefId),
}

pub enum MatchControlFlow {
    Stay,
    ExitToMenu,
    Rematch,
    NextItem,
    CycleAnimSpeed,
}

#[derive(Debug, Clone)]
pub enum MatchContext {
    QuickMatch,
    CareerNpc {
        npc_id: String,
    },
    CareerTournament {
        tournament_id: TournamentId,
    },
    FreeSparring {
        npc_id: String,
        tournament_id: Option<TournamentId>,
    },
    DraftMatch,
    GauntletMatch,
    WhatIfPractice {
        ply: u32,
        action_label: String,
    },
    Daily {
        date_key: String,
    },
    Puzzle {
        puzzle_id: String,
        is_workshop: bool,
    },
    Tutorial {
        lesson_id: String,
    },
}

#[derive(Debug, Clone)]
pub enum MatchSettlement {
    QuickMatch {
        events: Vec<MatchEvent>,
    },
    CareerNpc {
        npc_id: String,
        won: bool,
        events: Vec<MatchEvent>,
    },
    CareerTournament {
        tournament_id: TournamentId,
        won: bool,
        events: Vec<MatchEvent>,
    },
    FreeSparring,
    DraftMatch {
        won: bool,
    },
    GauntletMatch {
        won: bool,
    },
    WhatIfPractice,
    Daily {
        date_key: String,
        score: DailyScore,
        events: Vec<MatchEvent>,
    },
    PuzzleSolved {
        puzzle_id: String,
        is_workshop: bool,
    },
    TutorialCompleted {
        lesson_id: String,
    },
}

pub enum MatchEngine {
    Standard(ReplayRecorder),
    Practice(MatchState),
    Daily {
        session: DailySession,
    },
    Puzzle {
        session: PuzzleSession,
        show_hint: bool,
    },
    Tutorial {
        session: TutorialSession,
        wrong_move_tip: Option<String>,
    },
}

pub struct MatchSession {
    pub engine: MatchEngine,
    pub context: MatchContext,
    pub opponent: OpponentKind,
    pub opponent_npc_id: Option<String>,
    pub p1_ai_diff: gwt_ai::AiDifficulty,
    pub p2_ai_diff: gwt_ai::AiDifficulty,
    pub spectate_paused: bool,
    pub spectate_step_budget: u8,
    pub external_engine_cmd: Option<String>,
    pub seed: u32,
    pub viewer: Side,
    pub hand_cursor: usize,
    pub inspected: Option<InspectedCard>,
    pub hud_hover: Option<HudHoverTarget>,
    pub top_bar_hover: Option<usize>,
    pub modal_cursor: usize,
    pub modal_btn_cursor: usize,
    pub row_target_cursor: usize,
    pub decoy_target_cursor: usize,
    pub sub_modal: MatchSubModal,
    pub graveyard_scroll: usize,
    pub pause_cursor: usize,
    pub result_cursor: usize,
    pub hotseat_curtain_for: Option<Side>,
    pub pass_hold: PassHoldState,
    pub presenter: Presenter,
    pub ai_job: Option<AiMoveJob>,
    ai_ready: Option<AiMoveOutcome>,
    ai_beat: Duration,
    pub battle_log: Vec<String>,
    pub all_events: Vec<MatchEvent>,
    pub puzzle_status: PuzzleStatus,
    pub settled: bool,
    pub settlement_banner: Option<String>,
    pub status_hint: Option<String>,
    pub replay_saved: bool,
    pub field_hits: BattlefieldHitMap,
    pub overlay_hits: MatchOverlayHits,
    ai_rng_step: u64,
}

impl MatchSession {
    pub fn start_with_context(
        decks: [DeckList; 2],
        seed: u32,
        opponent: OpponentKind,
        external_engine_cmd: Option<String>,
        context: MatchContext,
        opponent_id: Option<String>,
        data: &Data,
    ) -> Result<Self, String> {
        let mode_str = match &context {
            MatchContext::CareerNpc { .. } => "career_npc".to_string(),
            MatchContext::CareerTournament { .. } => "career_tournament".to_string(),
            MatchContext::FreeSparring { .. } => "free_sparring".to_string(),
            MatchContext::DraftMatch => "tavern_draft".to_string(),
            MatchContext::GauntletMatch => "tavern_gauntlet".to_string(),
            _ => match opponent {
                OpponentKind::Ai(d) => format!("quick_ai_{}", d.as_str().to_ascii_lowercase()),
                OpponentKind::ClassicNpc => "classic_npc".into(),
                OpponentKind::Local2P => "local_2p".into(),
                OpponentKind::AiSpectate => "ai_spectate".into(),
                OpponentKind::ExternalGwi => "external_gwi".into(),
            },
        };
        let label = format!("{}_vs_{}", decks[0].faction.code(), decks[1].faction.code());
        let npc_id_copy = opponent_id.clone();
        let record = ReplayRecord::new(
            seed,
            decks,
            ReplayMetadata {
                label,
                mode: mode_str,
                opponent_id,
                date: None,
            },
        );
        let recorder = ReplayRecorder::new(record, &data.catalog).map_err(|e| e.to_string())?;
        let first_actor = recorder.state().current_actor();
        let initial_viewer = match opponent {
            OpponentKind::Local2P => first_actor,
            _ => Side::P1,
        };
        let hotseat_curtain_for = if opponent == OpponentKind::Local2P {
            Some(first_actor)
        } else {
            None
        };
        let default_diff = match opponent {
            OpponentKind::Ai(d) => d,
            _ => gwt_ai::AiDifficulty::Veteran,
        };

        Ok(Self {
            engine: MatchEngine::Standard(recorder),
            context,
            opponent,
            opponent_npc_id: npc_id_copy,
            p1_ai_diff: default_diff,
            p2_ai_diff: default_diff,
            spectate_paused: false,
            spectate_step_budget: 0,
            external_engine_cmd,
            seed,
            viewer: initial_viewer,
            hand_cursor: 0,
            inspected: None,
            hud_hover: None,
            top_bar_hover: None,
            modal_cursor: 0,
            modal_btn_cursor: 0,
            row_target_cursor: 0,
            decoy_target_cursor: 0,
            sub_modal: MatchSubModal::None,
            graveyard_scroll: 0,
            pause_cursor: 0,
            result_cursor: 0,
            hotseat_curtain_for,
            pass_hold: PassHoldState::default(),
            presenter: Presenter::default(),
            ai_job: None,
            ai_ready: None,
            ai_beat: Duration::ZERO,
            battle_log: Vec::new(),
            all_events: Vec::new(),
            puzzle_status: PuzzleStatus::InProgress,
            settled: false,
            settlement_banner: None,
            status_hint: None,
            replay_saved: false,
            field_hits: BattlefieldHitMap::default(),
            overlay_hits: MatchOverlayHits::default(),
            ai_rng_step: 1,
        })
    }

    pub fn start_from_state(
        state: MatchState,
        viewer: Side,
        ai_diff: gwt_ai::AiDifficulty,
        context: MatchContext,
    ) -> Self {
        Self {
            engine: MatchEngine::Practice(state),
            context,
            opponent: OpponentKind::Ai(ai_diff),
            opponent_npc_id: None,
            p1_ai_diff: ai_diff,
            p2_ai_diff: ai_diff,
            spectate_paused: false,
            spectate_step_budget: 0,
            external_engine_cmd: None,
            seed: 20261226,
            viewer,
            hand_cursor: 0,
            inspected: None,
            hud_hover: None,
            top_bar_hover: None,
            modal_cursor: 0,
            modal_btn_cursor: 0,
            row_target_cursor: 0,
            decoy_target_cursor: 0,
            sub_modal: MatchSubModal::None,
            graveyard_scroll: 0,
            pause_cursor: 0,
            result_cursor: 0,
            hotseat_curtain_for: None,
            pass_hold: PassHoldState::default(),
            presenter: Presenter::default(),
            ai_job: None,
            ai_ready: None,
            ai_beat: Duration::ZERO,
            battle_log: Vec::new(),
            all_events: Vec::new(),
            puzzle_status: PuzzleStatus::InProgress,
            settled: false,
            settlement_banner: None,
            status_hint: None,
            replay_saved: false,
            field_hits: BattlefieldHitMap::default(),
            overlay_hits: MatchOverlayHits::default(),
            ai_rng_step: 1,
        }
    }

    pub fn inject_opening_banter(&mut self, data: &Data, locale: Locale) {
        let Some(npc_id) = self.opponent_npc_id.as_deref() else {
            return;
        };
        let Some(banter) = data.npc_banter(locale, npc_id) else {
            return;
        };
        let line = format!("「{}：{}」", banter.npc_name, banter.opening);
        self.battle_log.push(line.clone());
        self.status_hint = Some(line);
    }

    pub fn is_spectate(&self) -> bool {
        self.opponent == OpponentKind::AiSpectate
    }

    pub fn start_daily(challenge: &DailyChallenge, data: &Data) -> Result<Self, String> {
        let session = challenge.start(&data.catalog).map_err(|e| e.to_string())?;
        let ai_diff = data
            .world
            .npc(&challenge.opponent_id)
            .map(|n| gwt_ai::AiDifficulty::from(n.difficulty))
            .unwrap_or(gwt_ai::AiDifficulty::Adept);
        Ok(Self {
            engine: MatchEngine::Daily { session },
            context: MatchContext::Daily {
                date_key: challenge.date.to_string(),
            },
            opponent: OpponentKind::Ai(ai_diff),
            opponent_npc_id: Some(challenge.opponent_id.clone()),
            p1_ai_diff: ai_diff,
            p2_ai_diff: ai_diff,
            spectate_paused: false,
            spectate_step_budget: 0,
            external_engine_cmd: None,
            seed: challenge.setup.seed,
            viewer: Side::P1,
            hand_cursor: 0,
            inspected: None,
            hud_hover: None,
            top_bar_hover: None,
            modal_cursor: 0,
            modal_btn_cursor: 0,
            row_target_cursor: 0,
            decoy_target_cursor: 0,
            sub_modal: MatchSubModal::None,
            graveyard_scroll: 0,
            pause_cursor: 0,
            result_cursor: 0,
            hotseat_curtain_for: None,
            pass_hold: PassHoldState::default(),
            presenter: Presenter::default(),
            ai_job: None,
            ai_ready: None,
            ai_beat: Duration::ZERO,
            battle_log: Vec::new(),
            all_events: Vec::new(),
            puzzle_status: PuzzleStatus::InProgress,
            settled: false,
            settlement_banner: None,
            status_hint: None,
            replay_saved: false,
            field_hits: BattlefieldHitMap::default(),
            overlay_hits: MatchOverlayHits::default(),
            ai_rng_step: 1,
        })
    }

    pub fn start_puzzle(def: PuzzleDef, is_workshop: bool, data: &Data) -> Result<Self, String> {
        let puzzle_id = def.id.clone();
        let viewer = def.player_side;
        let session = PuzzleSession::new(def, &data.catalog).map_err(|e| e.to_string())?;
        let puzzle_status = session.status(&data.catalog);
        Ok(Self {
            engine: MatchEngine::Puzzle {
                session,
                show_hint: false,
            },
            context: MatchContext::Puzzle {
                puzzle_id,
                is_workshop,
            },
            opponent: OpponentKind::Ai(gwt_ai::AiDifficulty::Master),
            opponent_npc_id: None,
            p1_ai_diff: gwt_ai::AiDifficulty::Master,
            p2_ai_diff: gwt_ai::AiDifficulty::Master,
            spectate_paused: false,
            spectate_step_budget: 0,
            external_engine_cmd: None,
            seed: 20261221,
            viewer,
            hand_cursor: 0,
            inspected: None,
            hud_hover: None,
            top_bar_hover: None,
            modal_cursor: 0,
            modal_btn_cursor: 0,
            row_target_cursor: 0,
            decoy_target_cursor: 0,
            sub_modal: MatchSubModal::None,
            graveyard_scroll: 0,
            pause_cursor: 0,
            result_cursor: 0,
            hotseat_curtain_for: None,
            pass_hold: PassHoldState::default(),
            presenter: Presenter::default(),
            ai_job: None,
            ai_ready: None,
            ai_beat: Duration::ZERO,
            battle_log: Vec::new(),
            all_events: Vec::new(),
            puzzle_status,
            settled: false,
            settlement_banner: None,
            status_hint: None,
            replay_saved: false,
            field_hits: BattlefieldHitMap::default(),
            overlay_hits: MatchOverlayHits::default(),
            ai_rng_step: 1,
        })
    }

    pub fn start_tutorial(lesson: TutorialLessonDef, data: &Data) -> Result<Self, String> {
        let lesson_id = lesson.id.clone();
        let session = TutorialSession::new(lesson, &data.catalog).map_err(|e| e.to_string())?;
        Ok(Self {
            engine: MatchEngine::Tutorial {
                session,
                wrong_move_tip: None,
            },
            context: MatchContext::Tutorial { lesson_id },
            opponent: OpponentKind::Ai(gwt_ai::AiDifficulty::Novice),
            opponent_npc_id: None,
            p1_ai_diff: gwt_ai::AiDifficulty::Novice,
            p2_ai_diff: gwt_ai::AiDifficulty::Novice,
            spectate_paused: false,
            spectate_step_budget: 0,
            external_engine_cmd: None,
            seed: 20261221,
            viewer: Side::P1,
            hand_cursor: 0,
            inspected: None,
            hud_hover: None,
            top_bar_hover: None,
            modal_cursor: 0,
            modal_btn_cursor: 0,
            row_target_cursor: 0,
            decoy_target_cursor: 0,
            sub_modal: MatchSubModal::None,
            graveyard_scroll: 0,
            pause_cursor: 0,
            result_cursor: 0,
            hotseat_curtain_for: None,
            pass_hold: PassHoldState::default(),
            presenter: Presenter::default(),
            ai_job: None,
            ai_ready: None,
            ai_beat: Duration::ZERO,
            battle_log: Vec::new(),
            all_events: Vec::new(),
            puzzle_status: PuzzleStatus::InProgress,
            settled: false,
            settlement_banner: None,
            status_hint: None,
            replay_saved: false,
            field_hits: BattlefieldHitMap::default(),
            overlay_hits: MatchOverlayHits::default(),
            ai_rng_step: 1,
        })
    }

    pub fn state(&self) -> &MatchState {
        match &self.engine {
            MatchEngine::Standard(rec) => rec.state(),
            MatchEngine::Practice(state) => state,
            MatchEngine::Daily { session } => session.state(),
            MatchEngine::Puzzle { session, .. } => session.state(),
            MatchEngine::Tutorial { session, .. } => session.state(),
        }
    }

    pub fn is_human_side(&self, side: Side) -> bool {
        match &self.engine {
            MatchEngine::Practice(_) => side == self.viewer,
            MatchEngine::Puzzle { session, .. } => side == session.def().player_side,
            MatchEngine::Tutorial { .. } => side == Side::P1,
            _ => match self.opponent {
                OpponentKind::Local2P => true,
                OpponentKind::AiSpectate => false,
                OpponentKind::Ai(_) | OpponentKind::ClassicNpc | OpponentKind::ExternalGwi => {
                    side == Side::P1
                }
            },
        }
    }

    pub fn is_finished(&self) -> bool {
        match &self.engine {
            MatchEngine::Standard(_) | MatchEngine::Practice(_) | MatchEngine::Daily { .. } => {
                matches!(self.state().phase, MatchPhase::Finished(_))
            }
            MatchEngine::Puzzle { .. } => self.puzzle_status != PuzzleStatus::InProgress,
            MatchEngine::Tutorial { session, .. } => session.is_completed(),
        }
    }

    pub fn is_puzzle(&self) -> bool {
        matches!(self.engine, MatchEngine::Puzzle { .. })
    }

    pub fn toggle_puzzle_hint(&mut self) {
        if let MatchEngine::Puzzle { show_hint, .. } = &mut self.engine {
            *show_hint = !*show_hint;
        }
    }

    pub fn on_focus_lost(&mut self) {
        self.pass_hold.on_hold_key_release();
    }

    pub fn take_settlement(&mut self) -> Option<MatchSettlement> {
        if self.settled || self.presenter.is_busy() {
            return None;
        }
        match &self.engine {
            MatchEngine::Standard(_) => {
                let MatchPhase::Finished(outcome) = self.state().phase else {
                    return None;
                };
                self.settled = true;
                let won = outcome == MatchOutcome::Winner(Side::P1);
                let events = self.all_events.clone();
                match &self.context {
                    MatchContext::CareerNpc { npc_id } => Some(MatchSettlement::CareerNpc {
                        npc_id: npc_id.clone(),
                        won,
                        events,
                    }),
                    MatchContext::CareerTournament { tournament_id } => {
                        Some(MatchSettlement::CareerTournament {
                            tournament_id: *tournament_id,
                            won,
                            events,
                        })
                    }
                    MatchContext::FreeSparring { .. } => Some(MatchSettlement::FreeSparring),
                    MatchContext::DraftMatch => Some(MatchSettlement::DraftMatch { won }),
                    MatchContext::GauntletMatch => Some(MatchSettlement::GauntletMatch { won }),
                    _ => Some(MatchSettlement::QuickMatch { events }),
                }
            }
            MatchEngine::Practice(state) => {
                if !matches!(state.phase, MatchPhase::Finished(_)) {
                    return None;
                }
                self.settled = true;
                Some(MatchSettlement::WhatIfPractice)
            }
            MatchEngine::Daily { session } => {
                let score = session.score()?;
                self.settled = true;
                let date_key = match &self.context {
                    MatchContext::Daily { date_key } => date_key.clone(),
                    _ => String::new(),
                };
                Some(MatchSettlement::Daily {
                    date_key,
                    score,
                    events: self.all_events.clone(),
                })
            }
            MatchEngine::Puzzle { .. } => {
                if self.puzzle_status != PuzzleStatus::Solved {
                    return None;
                }
                self.settled = true;
                match &self.context {
                    MatchContext::Puzzle {
                        puzzle_id,
                        is_workshop,
                    } => Some(MatchSettlement::PuzzleSolved {
                        puzzle_id: puzzle_id.clone(),
                        is_workshop: *is_workshop,
                    }),
                    _ => None,
                }
            }
            MatchEngine::Tutorial { session, .. } => {
                if !session.is_completed() {
                    return None;
                }
                self.settled = true;
                match &self.context {
                    MatchContext::Tutorial { lesson_id } => {
                        Some(MatchSettlement::TutorialCompleted {
                            lesson_id: lesson_id.clone(),
                        })
                    }
                    _ => None,
                }
            }
        }
    }

    fn undo_puzzle(&mut self, data: &Data, locale: Locale) {
        if let MatchEngine::Puzzle { session, .. } = &mut self.engine {
            if let Some(job) = &self.ai_job {
                job.cancel();
            }
            self.ai_job = None;
            self.ai_ready = None;
            self.ai_beat = Duration::ZERO;
            if session.undo() {
                self.presenter.clear();
                self.inspected = None;
                self.puzzle_status = session.status(&data.catalog);
                self.pass_hold.reset();
                self.modal_cursor = 0;
                self.row_target_cursor = 0;
                self.decoy_target_cursor = 0;
                self.status_hint = Some(
                    pick4(
                        locale,
                        "已撤回上一步",
                        "已撤回上一步",
                        "Undid last move",
                        "一手戻しました",
                    )
                    .to_string(),
                );
                let hlen = session.state().player(self.viewer).hand.len();
                if hlen == 0 {
                    self.hand_cursor = 0;
                } else if self.hand_cursor >= hlen {
                    self.hand_cursor = hlen - 1;
                }
            }
        }
    }

    fn reset_special_session(&mut self, data: &Data, locale: Locale) {
        if let Some(job) = &self.ai_job {
            job.cancel();
        }
        self.ai_job = None;
        self.pass_hold.reset();
        self.modal_cursor = 0;
        self.row_target_cursor = 0;
        self.decoy_target_cursor = 0;
        self.hand_cursor = 0;
        self.inspected = None;
        self.battle_log.clear();
        self.ai_ready = None;
        self.ai_beat = Duration::ZERO;
        self.presenter.clear();
        self.result_cursor = 0;
        match &mut self.engine {
            MatchEngine::Puzzle { session, .. } => {
                session.reset();
                self.puzzle_status = session.status(&data.catalog);
                self.status_hint = Some(
                    pick4(
                        locale,
                        "残局已重置",
                        "殘局已重置",
                        "Puzzle reset",
                        "パズルをリセットしました",
                    )
                    .to_string(),
                );
            }
            MatchEngine::Tutorial {
                session,
                wrong_move_tip,
            } => {
                session.reset();
                *wrong_move_tip = None;
                self.status_hint = Some(
                    pick4(
                        locale,
                        "教程练习已重置",
                        "教程練習已重置",
                        "Tutorial drill reset",
                        "チュートリアルをリセットしました",
                    )
                    .to_string(),
                );
            }
            _ => {}
        }
    }

    pub fn tick(
        &mut self,
        dt: Duration,
        gamepad_pass_held: bool,
        pass_mode: PassConfirmMode,
        anim_speed: AnimSpeed,
        data: &Data,
        locale: Locale,
    ) {
        let was_busy = self.presenter.is_busy();
        if self.hotseat_curtain_for.is_none() && self.sub_modal == MatchSubModal::None {
            if anim_speed == AnimSpeed::Instant {
                self.presenter.clear();
            } else {
                self.presenter.tick(dt);
            }
        }

        if self.is_finished() || self.sub_modal != MatchSubModal::None {
            self.pass_hold.on_hold_key_release();
            return;
        }

        // Handle Pass hold gauge for active human player
        let actor = self.state().current_actor();
        let can_pass_now = !self.presenter.is_busy()
            && self.hotseat_curtain_for.is_none()
            && self.is_human_side(actor)
            && self.state().pending_stack.is_empty()
            && !self.state().player(actor).passed;
        if can_pass_now {
            if self.pass_hold.tick(dt, gamepad_pass_held, pass_mode) {
                self.submit_action(PlayerAction::Pass, anim_speed, data, locale);
                return;
            }
        } else {
            self.pass_hold.on_hold_key_release();
        }

        // Poll or launch non-blocking background AI / GWI move job when it's AI's turn
        if !self.is_human_side(actor) {
            let mut became_ready = false;
            if let Some(outcome) = self.ai_job.as_ref().and_then(AiMoveJob::try_poll) {
                self.ai_job = None;
                self.ai_ready = Some(outcome);
                self.ai_beat = Duration::ZERO;
                became_ready = true;
            }
            if self.ai_ready.is_some() {
                if self.is_spectate() && self.spectate_paused && self.spectate_step_budget == 0 {
                    return;
                }
                if self.presenter.is_busy() {
                    self.ai_beat = Duration::ZERO;
                    return;
                }
                if !became_ready && !was_busy {
                    self.ai_beat += dt;
                }
                let step_override = self.is_spectate() && self.spectate_step_budget > 0;
                if (step_override
                    || self.ai_beat >= Duration::from_millis(anim_speed.scale_ms(300)))
                    && let Some(outcome) = self.ai_ready.take()
                {
                    if self.spectate_step_budget > 0 {
                        self.spectate_step_budget -= 1;
                    }
                    self.submit_action(outcome.action, anim_speed, data, locale);
                    if let Some(warning) = outcome.warning {
                        self.status_hint = Some(warning);
                    } else if outcome.source_label.starts_with("GWI") {
                        self.status_hint = Some(outcome.source_label);
                    }
                }
            } else if self.ai_job.is_none() {
                if self.is_spectate() && self.spectate_paused && self.spectate_step_budget == 0 {
                    return;
                }
                let view = self.state().bot_view(actor, &data.catalog);
                if !view.legal_actions.is_empty() {
                    self.ai_rng_step = self.ai_rng_step.wrapping_add(1);
                    let job_seed = u64::from(self.seed).wrapping_add(self.ai_rng_step * 997);
                    let job = match self.opponent {
                        OpponentKind::Ai(diff) => {
                            AiMoveJob::spawn_builtin(view, data.catalog.clone(), diff, job_seed)
                        }
                        OpponentKind::ClassicNpc => AiMoveJob::spawn_builtin(
                            view,
                            data.catalog.clone(),
                            gwt_ai::AiDifficulty::Adept,
                            job_seed,
                        ),
                        OpponentKind::AiSpectate => {
                            if actor == Side::P2
                                && let Some(cmd) = &self.external_engine_cmd
                            {
                                AiMoveJob::spawn_external(
                                    cmd.clone(),
                                    view,
                                    data.catalog.clone(),
                                    self.p2_ai_diff,
                                    job_seed,
                                )
                            } else {
                                let diff = if actor == Side::P1 {
                                    self.p1_ai_diff
                                } else {
                                    self.p2_ai_diff
                                };
                                AiMoveJob::spawn_builtin(view, data.catalog.clone(), diff, job_seed)
                            }
                        }
                        OpponentKind::ExternalGwi => {
                            if let Some(cmd) = &self.external_engine_cmd {
                                AiMoveJob::spawn_external(
                                    cmd.clone(),
                                    view,
                                    data.catalog.clone(),
                                    gwt_ai::AiDifficulty::Adept,
                                    job_seed,
                                )
                            } else {
                                AiMoveJob::spawn_builtin(
                                    view,
                                    data.catalog.clone(),
                                    gwt_ai::AiDifficulty::Adept,
                                    job_seed,
                                )
                            }
                        }
                        OpponentKind::Local2P => return,
                    };
                    self.ai_job = Some(job);
                }
            }
        }
    }

    pub fn submit_action(
        &mut self,
        action: PlayerAction,
        anim_speed: AnimSpeed,
        data: &Data,
        locale: Locale,
    ) {
        let prev_actor = self.state().current_actor();
        let before = self.state();
        let gems_before = Side::ALL.map(|side| before.player(side).gems);
        let (played, agile_play) = match (action, before.pending_stack.last()) {
            (PlayerAction::PlayCard { hand_index, row }, _) => {
                let played = before
                    .player(prev_actor)
                    .hand
                    .get(hand_index)
                    .and_then(|&card| {
                        let def = data.catalog.get(card.def_id)?;
                        let row = if def.is_agile() {
                            row
                        } else {
                            def.rows.first().copied()
                        }?;
                        Some((card, def.has_spy(), row))
                    });
                (played, None)
            }
            (
                PlayerAction::PickRow { row },
                Some(PendingEffect::ChooseAgileRow {
                    side,
                    card,
                    trigger_abilities,
                    end_turn_on_complete,
                }),
            ) if *end_turn_on_complete => {
                let spy = *trigger_abilities
                    && data.catalog.get(card.def_id).expect("agile card").has_spy();
                (Some((*card, spy, row)), Some((*side, card.def_id)))
            }
            _ => (None, None),
        };
        let events_res: Result<Vec<MatchEvent>, String> = match &mut self.engine {
            MatchEngine::Standard(rec) => rec
                .apply_action(action, &data.catalog)
                .map(|(_step, events)| events)
                .map_err(|e| e.to_string()),
            MatchEngine::Practice(state) => state
                .apply_action(action, &data.catalog)
                .map_err(|e| e.to_string()),
            MatchEngine::Daily { session } => session
                .apply_action(action, &data.catalog)
                .map(|(_step, events)| events)
                .map_err(|e| e.to_string()),
            MatchEngine::Puzzle { session, .. } => {
                let res = session
                    .apply_action(action, &data.catalog)
                    .map_err(|e| e.to_string());
                self.puzzle_status = session.status(&data.catalog);
                res
            }
            MatchEngine::Tutorial {
                session,
                wrong_move_tip,
            } => match session.apply_action(action, &data.catalog) {
                Ok(events) => {
                    *wrong_move_tip = None;
                    Ok(events)
                }
                Err(TutorialError::UnexpectedTutorialAction) => {
                    let tip = session
                        .current_step()
                        .map(|st| {
                            let h = data.tr(locale, &st.hint_key);
                            if let Some(exp) = st.expected_actions.first() {
                                format!(
                                    "{h} ({})",
                                    data.format_action(*exp, session.state(), locale)
                                )
                            } else {
                                h.to_string()
                            }
                        })
                        .unwrap_or_else(|| {
                            pick4(
                                locale,
                                "请按顶部引导步骤操作！",
                                "請按頂部引導步驟操作！",
                                "Follow the guided step instruction above!",
                                "上部のガイド手順に沿って操作してください！",
                            )
                            .to_string()
                        });
                    *wrong_move_tip = Some(tip.clone());
                    self.status_hint = Some(tip);
                    return;
                }
                Err(err) => Err(err.to_string()),
            },
        };

        match events_res {
            Ok(events) => {
                self.pass_hold.reset();
                self.modal_cursor = 0;
                self.modal_btn_cursor = 0;
                self.row_target_cursor = 0;
                self.decoy_target_cursor = 0;
                self.status_hint = None;
                self.all_events.extend(events.iter().cloned());
                let state = match &self.engine {
                    MatchEngine::Standard(rec) => rec.state(),
                    MatchEngine::Practice(state) => state,
                    MatchEngine::Daily { session } => session.state(),
                    MatchEngine::Puzzle { session, .. } => session.state(),
                    MatchEngine::Tutorial { session, .. } => session.state(),
                };
                let scores = state.scores(&data.catalog);
                let landing = played.map(|(CardInstance { id, .. }, spy, row)| {
                    let side = if spy {
                        prev_actor.opponent()
                    } else {
                        prev_actor
                    };
                    CardLanding {
                        id,
                        side,
                        row,
                        power: scores.instance_strength(side, row, id),
                    }
                });
                self.battle_log.extend(self.presenter.enqueue_events(
                    &events,
                    anim_speed,
                    data,
                    locale,
                    FeedbackState {
                        state,
                        scores: &scores,
                        viewer: self.viewer,
                        landing,
                        gems_before,
                        agile_play,
                    },
                ));
                let excess = self.battle_log.len().saturating_sub(32);
                self.battle_log.drain(..excess);
                if !self.is_human_side(prev_actor)
                    && let Some(target) = events
                        .iter()
                        .find_map(|event| match event {
                            MatchEvent::CardPlayed { card, .. } => Some(InspectedCard::Played {
                                card: *card,
                                landing,
                            }),
                            MatchEvent::LeaderActivated { side, .. } => {
                                Some(InspectedCard::PlayedLeader(*side))
                            }
                            _ => None,
                        })
                        .or_else(|| {
                            agile_play.map(|(_, card)| InspectedCard::Played { card, landing })
                        })
                {
                    self.inspected = Some(target);
                }

                // Clamp hand cursor
                let new_actor = self.state().current_actor();
                if matches!(self.engine, MatchEngine::Standard(_))
                    && self.opponent == OpponentKind::Local2P
                    && !self.is_finished()
                {
                    if new_actor != prev_actor {
                        self.viewer = new_actor;
                        self.hotseat_curtain_for = Some(new_actor);
                        self.hand_cursor = 0;
                        self.inspected = None;
                    }
                } else if matches!(self.engine, MatchEngine::Practice(_)) || self.is_spectate() {
                    // Keep chosen viewer perspective in What-If Practice and AI Spectate
                } else if let MatchEngine::Puzzle { session, .. } = &self.engine {
                    self.viewer = session.def().player_side;
                } else {
                    self.viewer = Side::P1;
                }
                let hlen = self.state().player(self.viewer).hand.len();
                if hlen == 0 {
                    self.hand_cursor = 0;
                } else if self.hand_cursor >= hlen {
                    self.hand_cursor = hlen - 1;
                }
                // Clear stale inspected board/hand reference if the card moved or disappeared
                let stale_inspected = match self.inspected {
                    Some(InspectedCard::BoardUnit { side, row, slot }) => {
                        slot >= self.state().board.row(side, row).units.len()
                    }
                    Some(InspectedCard::HandIndex(idx)) => idx >= hlen,
                    _ => false,
                };
                if stale_inspected {
                    self.inspected = None;
                }
            }
            Err(err) => {
                self.status_hint = Some(format!("Action rejected: {err}"));
            }
        }
    }

    pub fn skip_round_banner(&mut self) -> bool {
        self.hotseat_curtain_for.is_none() && self.presenter.skip_round()
    }

    pub fn handle_space_hold(&mut self, pass_mode: PassConfirmMode) {
        if self.hotseat_curtain_for.is_some()
            || self.is_finished()
            || self.sub_modal != MatchSubModal::None
            || self.pass_hold.modal_open
            || self.presenter.is_busy()
        {
            return;
        }
        let actor = self.state().current_actor();
        if self.is_human_side(actor)
            && self.state().pending_stack.is_empty()
            && !self.state().player(actor).passed
        {
            self.pass_hold.on_hold_key_pulse(pass_mode);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_action(
        &mut self,
        action: InputAction,
        pass_mode: PassConfirmMode,
        anim_speed: AnimSpeed,
        data: &Data,
        storage: &Storage,
        locale: Locale,
    ) -> MatchControlFlow {
        // 1. Local 2P Privacy Curtain intercepts confirm/cancel
        if self.hotseat_curtain_for.is_some() {
            match action {
                InputAction::Confirm => {
                    self.hotseat_curtain_for = None;
                }
                InputAction::Cancel | InputAction::Quit => {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                }
                _ => {}
            }
            return MatchControlFlow::Stay;
        }

        if self.skip_round_banner() {
            return MatchControlFlow::Stay;
        }

        // 2. Match / Puzzle / Tutorial Result overlay
        if self.is_finished() {
            if self.presenter.is_busy() {
                return MatchControlFlow::Stay;
            }
            match action {
                InputAction::MoveLeft | InputAction::MoveUp => {
                    self.result_cursor = (self.result_cursor + 2) % 3;
                }
                InputAction::MoveRight | InputAction::MoveDown => {
                    self.result_cursor = (self.result_cursor + 1) % 3;
                }
                InputAction::Undo if self.is_puzzle() => {
                    self.undo_puzzle(data, locale);
                }
                InputAction::Reset
                    if matches!(
                        self.engine,
                        MatchEngine::Puzzle { .. } | MatchEngine::Tutorial { .. }
                    ) =>
                {
                    self.reset_special_session(data, locale);
                }
                InputAction::Confirm => match &self.engine {
                    MatchEngine::Puzzle { .. } => {
                        if self.puzzle_status == PuzzleStatus::Solved {
                            match self.result_cursor {
                                0 => return MatchControlFlow::NextItem,
                                1 => self.reset_special_session(data, locale),
                                _ => return MatchControlFlow::ExitToMenu,
                            }
                        } else {
                            match self.result_cursor {
                                0 => self.reset_special_session(data, locale),
                                1 => self.undo_puzzle(data, locale),
                                _ => return MatchControlFlow::ExitToMenu,
                            }
                        }
                    }
                    MatchEngine::Tutorial { .. } => match self.result_cursor {
                        0 => return MatchControlFlow::NextItem,
                        1 => self.reset_special_session(data, locale),
                        _ => return MatchControlFlow::ExitToMenu,
                    },
                    _ => match self.result_cursor {
                        0 => return MatchControlFlow::Rematch,
                        1 => {
                            self.try_save_replay(storage, locale);
                        }
                        _ => return MatchControlFlow::ExitToMenu,
                    },
                },
                InputAction::Cancel | InputAction::Quit => return MatchControlFlow::ExitToMenu,
                _ => {}
            }
            return MatchControlFlow::Stay;
        }

        // 3. Sub-modals (Pause / Graveyard / Card Inspect)
        match self.sub_modal {
            MatchSubModal::Pause => {
                match action {
                    InputAction::MoveUp | InputAction::MoveLeft => {
                        self.pause_cursor = (self.pause_cursor + 2) % 3;
                    }
                    InputAction::MoveDown | InputAction::MoveRight => {
                        self.pause_cursor = (self.pause_cursor + 1) % 3;
                    }
                    InputAction::Confirm => match self.pause_cursor {
                        0 => self.sub_modal = MatchSubModal::None,
                        1 => {
                            self.try_save_replay(storage, locale);
                        }
                        _ => {
                            if let Some(job) = &self.ai_job {
                                job.cancel();
                            }
                            return MatchControlFlow::ExitToMenu;
                        }
                    },
                    InputAction::Cancel => self.sub_modal = MatchSubModal::None,
                    _ => {}
                }
                return MatchControlFlow::Stay;
            }
            MatchSubModal::Graveyard(side) => {
                match action {
                    InputAction::MoveUp => {
                        self.graveyard_scroll = self.graveyard_scroll.saturating_sub(1);
                    }
                    InputAction::MoveDown => {
                        let max_scroll =
                            self.state().player(side).graveyard.len().saturating_sub(1);
                        self.graveyard_scroll = (self.graveyard_scroll + 1).min(max_scroll);
                    }
                    InputAction::MoveLeft
                    | InputAction::MoveRight
                    | InputAction::NextTab
                    | InputAction::PrevTab => {
                        self.sub_modal = MatchSubModal::Graveyard(side.opponent());
                        self.graveyard_scroll = 0;
                    }
                    InputAction::Cancel | InputAction::Confirm | InputAction::GraveyardView => {
                        self.sub_modal = MatchSubModal::None;
                        self.graveyard_scroll = 0;
                    }
                    _ => {}
                }
                return MatchControlFlow::Stay;
            }
            MatchSubModal::InspectCard(_) => {
                if matches!(
                    action,
                    InputAction::Cancel | InputAction::Confirm | InputAction::Inspect
                ) {
                    self.sub_modal = MatchSubModal::None;
                }
                return MatchControlFlow::Stay;
            }
            MatchSubModal::None => {}
        }

        // 4. Pass confirmation modal
        if self.pass_hold.modal_open {
            match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.pass_hold.modal_cursor = 1 - self.pass_hold.modal_cursor;
                }
                InputAction::Confirm => {
                    let confirm_pass = self.pass_hold.modal_cursor == 1;
                    self.pass_hold.modal_open = false;
                    if confirm_pass {
                        self.submit_action(PlayerAction::Pass, anim_speed, data, locale);
                    }
                }
                InputAction::Cancel => {
                    self.pass_hold.modal_open = false;
                }
                _ => {}
            }
            return MatchControlFlow::Stay;
        }

        // Global non-blocking overlays & Puzzle/Tutorial quick keys during match
        match action {
            InputAction::Undo if self.is_puzzle() => {
                self.undo_puzzle(data, locale);
                return MatchControlFlow::Stay;
            }
            InputAction::Reset
                if matches!(
                    self.engine,
                    MatchEngine::Puzzle { .. } | MatchEngine::Tutorial { .. }
                ) =>
            {
                self.reset_special_session(data, locale);
                return MatchControlFlow::Stay;
            }
            InputAction::Quit => {
                self.pass_hold.on_hold_key_release();
                self.sub_modal = MatchSubModal::Pause;
                self.pause_cursor = 0;
                return MatchControlFlow::Stay;
            }
            InputAction::GraveyardView => {
                self.pass_hold.on_hold_key_release();
                self.graveyard_scroll = 0;
                self.sub_modal = MatchSubModal::Graveyard(self.viewer);
                return MatchControlFlow::Stay;
            }
            InputAction::Inspect => {
                if let Some(def_id) = self.current_inspected_def_id() {
                    self.pass_hold.on_hold_key_release();
                    self.sub_modal = MatchSubModal::InspectCard(def_id);
                }
                return MatchControlFlow::Stay;
            }
            _ => {}
        }

        let actor = self.state().current_actor();
        if !self.is_human_side(actor) {
            if action == InputAction::Cancel {
                self.pass_hold.on_hold_key_release();
                self.sub_modal = MatchSubModal::Pause;
                self.pause_cursor = 0;
            }
            return MatchControlFlow::Stay;
        }

        if self.presenter.is_busy()
            && self.state().pending_stack.is_empty()
            && matches!(
                action,
                InputAction::Confirm | InputAction::UseLeader | InputAction::PassTrigger
            )
        {
            return MatchControlFlow::Stay;
        }

        // 5. All 11 PendingEffects interactive dispatch
        if let Some(pending) = self.state().pending_stack.last().cloned() {
            self.handle_pending_action(pending, action, anim_speed, data, locale);
            return MatchControlFlow::Stay;
        }

        // 6. Standard Playing turn actions
        let hand_len = self.state().player(self.viewer).hand.len();
        match action {
            InputAction::MoveLeft => {
                if hand_len > 0 {
                    self.hand_cursor = (self.hand_cursor + hand_len - 1) % hand_len;
                    self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                }
            }
            InputAction::MoveRight => {
                if hand_len > 0 {
                    self.hand_cursor = (self.hand_cursor + 1) % hand_len;
                    self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                }
            }
            InputAction::SelectSlot(idx) => {
                if idx < hand_len {
                    self.hand_cursor = idx;
                    self.inspected = Some(InspectedCard::HandIndex(idx));
                }
            }
            InputAction::Confirm => {
                self.try_play_selected_hand_card(anim_speed, data, locale);
            }
            InputAction::UseLeader => {
                match self
                    .state()
                    .leader_unavailable_reason(self.viewer, &data.catalog)
                {
                    None => self.submit_action(PlayerAction::UseLeader, anim_speed, data, locale),
                    Some(reason) => {
                        self.status_hint =
                            Some(data.leader_unavailable_text(locale, reason).to_string());
                    }
                }
            }
            InputAction::PassTrigger => {
                if self.state().player(actor).passed {
                    return MatchControlFlow::Stay;
                }
                self.pass_hold.on_hold_key_release();
                if !self.pass_hold.on_pass_button(pass_mode) {
                    self.status_hint = Some(
                        pick4(
                            locale,
                            "当前设置为仅长按蓄力：请按住 Space / Y 600ms 放弃本局",
                            "當前設置為僅長按蓄力：請按住 Space / Y 600ms 放棄本局",
                            "Hold-Only mode: hold Space / Y for 600ms to Pass",
                            "長押し専用設定：Space / Y を600ms長押ししてパス",
                        )
                        .to_string(),
                    );
                }
            }
            InputAction::Cancel => {
                self.pass_hold.on_hold_key_release();
                self.sub_modal = MatchSubModal::Pause;
                self.pause_cursor = 0;
            }
            _ => {}
        }

        MatchControlFlow::Stay
    }

    fn handle_pending_action(
        &mut self,
        pending: PendingEffect,
        action: InputAction,
        anim_speed: AnimSpeed,
        data: &Data,
        locale: Locale,
    ) {
        match pending {
            PendingEffect::ScoiaTaelFirstTurn { chooser } => match action {
                InputAction::MoveLeft
                | InputAction::MoveRight
                | InputAction::MoveUp
                | InputAction::MoveDown => {
                    self.modal_cursor = 1 - self.modal_cursor;
                }
                InputAction::Confirm => {
                    let starter = if self.modal_cursor == 0 {
                        chooser
                    } else {
                        chooser.opponent()
                    };
                    self.submit_action(
                        PlayerAction::ChooseFirstTurn { starter },
                        anim_speed,
                        data,
                        locale,
                    );
                }
                InputAction::Cancel => {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                }
                _ => {}
            },
            PendingEffect::Mulligan {
                side, remaining, ..
            } => {
                let hlen = self.state().player(side).hand.len();
                match action {
                    InputAction::MoveLeft | InputAction::MoveUp => {
                        if hlen > 0 {
                            self.modal_cursor = (self.modal_cursor + hlen - 1) % hlen;
                            self.hand_cursor = self.modal_cursor;
                            self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                            self.modal_btn_cursor = 0;
                        }
                    }
                    InputAction::MoveRight | InputAction::MoveDown => {
                        if hlen > 0 {
                            self.modal_cursor = (self.modal_cursor + 1) % hlen;
                            self.hand_cursor = self.modal_cursor;
                            self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                            self.modal_btn_cursor = 0;
                        }
                    }
                    InputAction::PagePrev => {
                        if hlen > 0 {
                            self.modal_cursor = self.modal_cursor.saturating_sub(5);
                            self.hand_cursor = self.modal_cursor;
                            self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                        }
                    }
                    InputAction::PageNext => {
                        if hlen > 0 {
                            self.modal_cursor = (self.modal_cursor + 5).min(hlen - 1);
                            self.hand_cursor = self.modal_cursor;
                            self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                        }
                    }
                    InputAction::Confirm => {
                        if remaining > 0 && self.modal_cursor < hlen {
                            self.submit_action(
                                PlayerAction::MulliganCard {
                                    hand_index: self.modal_cursor,
                                },
                                anim_speed,
                                data,
                                locale,
                            );
                        } else {
                            self.submit_action(
                                PlayerAction::FinishMulligan,
                                anim_speed,
                                data,
                                locale,
                            );
                        }
                    }
                    InputAction::Cancel => {
                        self.submit_action(PlayerAction::FinishMulligan, anim_speed, data, locale);
                    }
                    _ => {}
                }
            }
            PendingEffect::ChooseAgileRow { .. } | PendingEffect::ChooseRowSlot { .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let rows = self.legal_pick_rows(data);
                if rows.is_empty() {
                    return;
                }
                let len = rows.len();
                match action {
                    InputAction::MoveUp | InputAction::MoveLeft => {
                        self.row_target_cursor = (self.row_target_cursor + len - 1) % len;
                    }
                    InputAction::MoveDown | InputAction::MoveRight => {
                        self.row_target_cursor = (self.row_target_cursor + 1) % len;
                    }
                    InputAction::Confirm => {
                        let row = rows[self.row_target_cursor % len];
                        self.submit_action(PlayerAction::PickRow { row }, anim_speed, data, locale);
                    }
                    _ => {}
                }
            }
            PendingEffect::ChooseDecoyTarget { side, .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let targets = self.legal_decoy_targets(side, data);
                if targets.is_empty() {
                    return;
                }
                let len = targets.len();
                match action {
                    InputAction::MoveLeft | InputAction::MoveUp => {
                        self.decoy_target_cursor = (self.decoy_target_cursor + len - 1) % len;
                        let (r, s) = targets[self.decoy_target_cursor];
                        self.inspected = Some(InspectedCard::BoardUnit {
                            side,
                            row: r,
                            slot: s,
                        });
                    }
                    InputAction::MoveRight | InputAction::MoveDown => {
                        self.decoy_target_cursor = (self.decoy_target_cursor + 1) % len;
                        let (r, s) = targets[self.decoy_target_cursor];
                        self.inspected = Some(InspectedCard::BoardUnit {
                            side,
                            row: r,
                            slot: s,
                        });
                    }
                    InputAction::Confirm => {
                        let (row, slot) = targets[self.decoy_target_cursor % len];
                        self.submit_action(
                            PlayerAction::PickBoardTarget {
                                owner: side,
                                row,
                                slot,
                            },
                            anim_speed,
                            data,
                            locale,
                        );
                    }
                    _ => {}
                }
            }
            PendingEffect::ChooseMedicTarget { side, .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let indices = self.state().medic_candidate_indices(side, &data.catalog);
                self.handle_graveyard_picker_input(&indices, action, anim_speed, data, locale);
            }
            PendingEffect::ChooseGraveyardToHand { source_side, .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let indices = self
                    .state()
                    .medic_candidate_indices(source_side, &data.catalog);
                self.handle_graveyard_picker_input(&indices, action, anim_speed, data, locale);
            }
            PendingEffect::ChooseDiscardCards { side, .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let hlen = self.state().player(side).hand.len();
                if hlen == 0 {
                    return;
                }
                match action {
                    InputAction::MoveLeft | InputAction::MoveUp => {
                        self.hand_cursor = (self.hand_cursor + hlen - 1) % hlen;
                        self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                    }
                    InputAction::MoveRight | InputAction::MoveDown => {
                        self.hand_cursor = (self.hand_cursor + 1) % hlen;
                        self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                    }
                    InputAction::Confirm => {
                        self.submit_action(
                            PlayerAction::PickDiscard {
                                hand_index: self.hand_cursor % hlen,
                            },
                            anim_speed,
                            data,
                            locale,
                        );
                    }
                    _ => {}
                }
            }
            PendingEffect::ChooseDeckCard { .. } | PendingEffect::ChooseDeckWeather { .. } => {
                if action == InputAction::Cancel {
                    self.sub_modal = MatchSubModal::Pause;
                    self.pause_cursor = 0;
                    return;
                }
                let defs = self.legal_pick_deck_defs(data);
                if defs.is_empty() {
                    return;
                }
                let len = defs.len();
                match action {
                    InputAction::MoveLeft | InputAction::MoveUp => {
                        self.modal_cursor = (self.modal_cursor + len - 1) % len;
                    }
                    InputAction::MoveRight | InputAction::MoveDown => {
                        self.modal_cursor = (self.modal_cursor + 1) % len;
                    }
                    InputAction::Confirm => {
                        let def_id = defs[self.modal_cursor % len];
                        self.submit_action(
                            PlayerAction::PickDeck { def_id },
                            anim_speed,
                            data,
                            locale,
                        );
                    }
                    _ => {}
                }
            }
            PendingEffect::AcknowledgeRevealedHand { .. } => {
                if matches!(action, InputAction::Confirm | InputAction::Cancel) {
                    self.submit_action(PlayerAction::Acknowledge, anim_speed, data, locale);
                }
            }
        }
    }

    fn handle_graveyard_picker_input(
        &mut self,
        indices: &[usize],
        action: InputAction,
        anim_speed: AnimSpeed,
        data: &Data,
        locale: Locale,
    ) {
        if indices.is_empty() {
            return;
        }
        let len = indices.len();
        match action {
            InputAction::MoveLeft | InputAction::MoveUp => {
                self.modal_cursor = (self.modal_cursor + len - 1) % len;
            }
            InputAction::MoveRight | InputAction::MoveDown => {
                self.modal_cursor = (self.modal_cursor + 1) % len;
            }
            InputAction::Confirm => {
                let index = indices[self.modal_cursor % len];
                self.submit_action(
                    PlayerAction::PickGraveyard { index },
                    anim_speed,
                    data,
                    locale,
                );
            }
            _ => {}
        }
    }

    fn try_play_selected_hand_card(&mut self, anim_speed: AnimSpeed, data: &Data, locale: Locale) {
        let hand = &self.state().player(self.viewer).hand;
        let Some(&inst) = hand.get(self.hand_cursor) else {
            return;
        };
        let Some(def) = data.catalog.get(inst.def_id) else {
            return;
        };

        // For Agile units and RowHorn / RowMardroeme, passing `row: None` pushes
        // `PendingEffect::ChooseAgileRow` / `ChooseRowSlot` for smooth inline battlefield selection.
        // In Tutorial mode, if the guided step expects a direct `PlayCard { hand_index, row }`
        // (e.g. `commanders_horn` -> `Siege` or `mardroeme` -> `Close`), match its expected row!
        let mut row = if def.is_unit() && !def.is_agile() {
            def.rows.first().copied()
        } else {
            None
        };
        if let MatchEngine::Tutorial { session, .. } = &self.engine
            && let Some(step) = session.current_step()
            && let Some(expected_row) = step.expected_actions.iter().find_map(|a| match *a {
                PlayerAction::PlayCard { hand_index, row: r } if hand_index == self.hand_cursor => {
                    Some(r)
                }
                _ => None,
            })
        {
            row = expected_row;
        }

        self.submit_action(
            PlayerAction::PlayCard {
                hand_index: self.hand_cursor,
                row,
            },
            anim_speed,
            data,
            locale,
        );
    }

    pub fn handle_hover(&mut self, pos: Position, data: &Data) {
        self.hud_hover = None;
        self.top_bar_hover = None;
        if matches!(
            self.inspected,
            Some(InspectedCard::Played { .. } | InspectedCard::PlayedLeader(_))
        ) {
            self.inspected = None;
        }
        if self.presenter.showing_round() {
            return;
        }

        if self.hotseat_curtain_for.is_some() {
            return;
        }
        if self.is_finished() {
            if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                self.result_cursor = i;
            }
            return;
        }
        if self.sub_modal == MatchSubModal::Pause {
            if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                self.pause_cursor = i;
            }
            return;
        }
        if self.sub_modal != MatchSubModal::None {
            return;
        }
        if self.pass_hold.modal_open {
            if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                self.pass_hold.modal_cursor = i;
            }
            return;
        }

        let actor = self.state().current_actor();
        if self.is_human_side(actor)
            && let Some(pending) = self.state().pending_stack.last().cloned()
        {
            match pending {
                PendingEffect::ChooseAgileRow { .. } | PendingEffect::ChooseRowSlot { .. } => {
                    let legal = self.legal_pick_rows(data);
                    for &(r, side, row) in &self.field_hits.row_rects {
                        if side == self.viewer
                            && r.contains(pos)
                            && let Some(idx) = legal.iter().position(|&lr| lr == row)
                        {
                            self.row_target_cursor = idx;
                            return;
                        }
                    }
                    return;
                }
                PendingEffect::ChooseDecoyTarget { side, .. } => {
                    let legal = self.legal_decoy_targets(side, data);
                    for &(r, s, row, slot) in &self.field_hits.unit_rects {
                        if s == side
                            && r.contains(pos)
                            && let Some(idx) = legal.iter().position(|&t| t == (row, slot))
                        {
                            self.decoy_target_cursor = idx;
                            self.inspected = Some(InspectedCard::BoardUnit { side, row, slot });
                            return;
                        }
                    }
                    return;
                }
                PendingEffect::ChooseDiscardCards { .. } => {
                    for &(r, idx) in &self.field_hits.hand_slots {
                        if r.contains(pos) {
                            self.hand_cursor = idx;
                            self.inspected = Some(InspectedCard::HandIndex(idx));
                            return;
                        }
                    }
                    return;
                }
                PendingEffect::ScoiaTaelFirstTurn { .. } => {
                    if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                        self.modal_cursor = i;
                    }
                    return;
                }
                PendingEffect::Mulligan { .. } => {
                    for &(r, idx) in &self.overlay_hits.modal_items {
                        if r.contains(pos) {
                            self.modal_cursor = idx;
                            self.hand_cursor = idx;
                            self.inspected = Some(InspectedCard::HandIndex(idx));
                            return;
                        }
                    }
                    for &(r, idx) in &self.field_hits.hand_slots {
                        if r.contains(pos) {
                            self.modal_cursor = idx;
                            self.hand_cursor = idx;
                            self.inspected = Some(InspectedCard::HandIndex(idx));
                            return;
                        }
                    }
                    if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                        self.modal_btn_cursor = i;
                    }
                    return;
                }
                _ => {
                    for &(r, idx) in &self.overlay_hits.modal_items {
                        if r.contains(pos) {
                            self.modal_cursor = idx;
                            return;
                        }
                    }
                    if let Some(i) = hover_index(&self.overlay_hits.modal_buttons, pos) {
                        self.modal_btn_cursor = i;
                    }
                    return;
                }
            }
        }

        // Top Puzzle / Tutorial banner buttons
        if let Some(i) = hover_index(&self.overlay_hits.top_bar_buttons, pos) {
            self.top_bar_hover = Some(i);
            return;
        }

        // Standard battlefield HUD & board/hand live hover preview (NEVER triggers card play)
        if self.field_hits.leader_btn.is_some_and(|r| r.contains(pos)) {
            self.hud_hover = Some(HudHoverTarget::Leader);
            self.inspected = Some(InspectedCard::Leader(self.viewer));
            return;
        }
        if self
            .field_hits
            .opp_leader_btn
            .is_some_and(|r| r.contains(pos))
        {
            self.hud_hover = Some(HudHoverTarget::OppLeader);
            self.inspected = Some(InspectedCard::Leader(self.viewer.opponent()));
            return;
        }
        if self.field_hits.pass_btn.is_some_and(|r| r.contains(pos)) {
            self.hud_hover = Some(HudHoverTarget::Pass);
            return;
        }
        if self
            .field_hits
            .my_graveyard_btn
            .is_some_and(|r| r.contains(pos))
        {
            self.hud_hover = Some(HudHoverTarget::MyGraveyard);
            return;
        }
        if self
            .field_hits
            .opp_graveyard_btn
            .is_some_and(|r| r.contains(pos))
        {
            self.hud_hover = Some(HudHoverTarget::OppGraveyard);
            return;
        }
        for &(rect, cursor) in &self.field_hits.hand_pages {
            if rect.contains(pos) {
                self.hand_cursor = cursor.min(
                    self.state()
                        .player(self.viewer)
                        .hand
                        .len()
                        .saturating_sub(1),
                );
                if !self.state().player(self.viewer).hand.is_empty() {
                    self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                }
                return;
            }
        }
        for &(r, side, row, slot) in &self.field_hits.unit_rects {
            if r.contains(pos) {
                self.inspected = Some(InspectedCard::BoardUnit { side, row, slot });
                return;
            }
        }
        for &(r, idx) in &self.field_hits.hand_slots {
            if r.contains(pos) {
                self.hand_cursor = idx;
                self.inspected = Some(InspectedCard::HandIndex(idx));
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn handle_click(
        &mut self,
        pos: Position,
        pass_mode: PassConfirmMode,
        anim_speed: AnimSpeed,
        data: &Data,
        storage: &Storage,
        locale: Locale,
    ) -> MatchControlFlow {
        if self.hotseat_curtain_for.is_some() {
            self.hotseat_curtain_for = None;
            return MatchControlFlow::Stay;
        }

        if self.skip_round_banner() {
            return MatchControlFlow::Stay;
        }
        // Active modal overlays take priority
        if self.is_finished() {
            for (i, r) in self.overlay_hits.modal_buttons.iter().enumerate() {
                if r.contains(pos) {
                    self.result_cursor = i;
                    return self.handle_action(
                        InputAction::Confirm,
                        pass_mode,
                        anim_speed,
                        data,
                        storage,
                        locale,
                    );
                }
            }
            return MatchControlFlow::Stay;
        }

        if self.sub_modal == MatchSubModal::Pause {
            for (i, r) in self.overlay_hits.modal_buttons.iter().enumerate() {
                if r.contains(pos) {
                    self.pause_cursor = i;
                    return self.handle_action(
                        InputAction::Confirm,
                        pass_mode,
                        anim_speed,
                        data,
                        storage,
                        locale,
                    );
                }
            }
            return MatchControlFlow::Stay;
        }

        if matches!(
            self.sub_modal,
            MatchSubModal::Graveyard(_) | MatchSubModal::InspectCard(_)
        ) {
            self.sub_modal = MatchSubModal::None;
            return MatchControlFlow::Stay;
        }

        if self.pass_hold.modal_open {
            for (i, r) in self.overlay_hits.modal_buttons.iter().enumerate() {
                if r.contains(pos) {
                    self.pass_hold.modal_cursor = i;
                    return self.handle_action(
                        InputAction::Confirm,
                        pass_mode,
                        anim_speed,
                        data,
                        storage,
                        locale,
                    );
                }
            }
            return MatchControlFlow::Stay;
        }

        let actor = self.state().current_actor();
        if self.is_human_side(actor)
            && let Some(pending) = self.state().pending_stack.last().cloned()
        {
            match pending {
                PendingEffect::ChooseAgileRow { .. } | PendingEffect::ChooseRowSlot { .. } => {
                    let legal = self.legal_pick_rows(data);
                    for &(r, side, row) in &self.field_hits.row_rects {
                        if side == self.viewer && r.contains(pos) && legal.contains(&row) {
                            self.submit_action(
                                PlayerAction::PickRow { row },
                                anim_speed,
                                data,
                                locale,
                            );
                            return MatchControlFlow::Stay;
                        }
                    }
                    return MatchControlFlow::Stay;
                }
                PendingEffect::ChooseDecoyTarget { side, .. } => {
                    let legal = self.legal_decoy_targets(side, data);
                    for &(r, s, row, slot) in &self.field_hits.unit_rects {
                        if s == side && r.contains(pos) && legal.contains(&(row, slot)) {
                            self.submit_action(
                                PlayerAction::PickBoardTarget {
                                    owner: side,
                                    row,
                                    slot,
                                },
                                anim_speed,
                                data,
                                locale,
                            );
                            return MatchControlFlow::Stay;
                        }
                    }
                    return MatchControlFlow::Stay;
                }
                PendingEffect::ChooseDiscardCards { .. } => {
                    for &(r, idx) in &self.field_hits.hand_slots {
                        if r.contains(pos) {
                            self.hand_cursor = idx;
                            self.submit_action(
                                PlayerAction::PickDiscard { hand_index: idx },
                                anim_speed,
                                data,
                                locale,
                            );
                            return MatchControlFlow::Stay;
                        }
                    }
                    return MatchControlFlow::Stay;
                }
                PendingEffect::Mulligan { remaining, .. } => {
                    for &(r, target) in &self.overlay_hits.modal_pages {
                        if r.contains(pos) {
                            let hlen = self.state().player(self.viewer).hand.len();
                            if hlen > 0 {
                                self.modal_cursor = target.min(hlen - 1);
                                self.hand_cursor = self.modal_cursor;
                                self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                            }
                            return MatchControlFlow::Stay;
                        }
                    }
                    for &(r, idx) in &self.overlay_hits.modal_items {
                        if r.contains(pos) {
                            let already = self.modal_cursor == idx;
                            self.modal_cursor = idx;
                            self.hand_cursor = idx;
                            self.inspected = Some(InspectedCard::HandIndex(idx));
                            if already && remaining > 0 {
                                self.submit_action(
                                    PlayerAction::MulliganCard { hand_index: idx },
                                    anim_speed,
                                    data,
                                    locale,
                                );
                            }
                            return MatchControlFlow::Stay;
                        }
                    }
                    for &(r, target) in &self.field_hits.hand_pages {
                        if r.contains(pos) {
                            let hlen = self.state().player(self.viewer).hand.len();
                            if hlen > 0 {
                                self.modal_cursor = target.min(hlen - 1);
                                self.hand_cursor = self.modal_cursor;
                                self.inspected = Some(InspectedCard::HandIndex(self.modal_cursor));
                            }
                            return MatchControlFlow::Stay;
                        }
                    }
                    for &(r, idx) in &self.field_hits.hand_slots {
                        if r.contains(pos) {
                            let already = self.modal_cursor == idx || self.hand_cursor == idx;
                            self.modal_cursor = idx;
                            self.hand_cursor = idx;
                            self.inspected = Some(InspectedCard::HandIndex(idx));
                            if already && remaining > 0 {
                                self.submit_action(
                                    PlayerAction::MulliganCard { hand_index: idx },
                                    anim_speed,
                                    data,
                                    locale,
                                );
                            }
                            return MatchControlFlow::Stay;
                        }
                    }
                    for (i, r) in self.overlay_hits.modal_buttons.iter().enumerate() {
                        if r.contains(pos) {
                            if i == 0 {
                                return self.handle_action(
                                    InputAction::Confirm,
                                    pass_mode,
                                    anim_speed,
                                    data,
                                    storage,
                                    locale,
                                );
                            }
                            return self.handle_action(
                                InputAction::Cancel,
                                pass_mode,
                                anim_speed,
                                data,
                                storage,
                                locale,
                            );
                        }
                    }
                    return MatchControlFlow::Stay;
                }
                _ => {
                    for &(r, idx) in &self.overlay_hits.modal_items {
                        if r.contains(pos) {
                            let already = self.modal_cursor == idx;
                            self.modal_cursor = idx;
                            if already {
                                return self.handle_action(
                                    InputAction::Confirm,
                                    pass_mode,
                                    anim_speed,
                                    data,
                                    storage,
                                    locale,
                                );
                            }
                            return MatchControlFlow::Stay;
                        }
                    }
                    for (i, r) in self.overlay_hits.modal_buttons.iter().enumerate() {
                        if r.contains(pos) {
                            if matches!(pending, PendingEffect::ScoiaTaelFirstTurn { .. }) {
                                self.modal_cursor = i;
                            }
                            return self.handle_action(
                                InputAction::Confirm,
                                pass_mode,
                                anim_speed,
                                data,
                                storage,
                                locale,
                            );
                        }
                    }
                    return MatchControlFlow::Stay;
                }
            }
        }

        // Top banner buttons for Spectate / Puzzle / Tutorial
        if let Some(i) = self
            .overlay_hits
            .top_bar_buttons
            .iter()
            .position(|r| r.contains(pos))
        {
            if self.is_spectate() {
                match i {
                    0 => {
                        self.spectate_paused = !self.spectate_paused;
                    }
                    1 => {
                        self.spectate_paused = true;
                        self.spectate_step_budget = self.spectate_step_budget.saturating_add(1);
                    }
                    2 => return MatchControlFlow::CycleAnimSpeed,
                    3 => {
                        self.viewer = self.viewer.opponent();
                        self.hand_cursor = 0;
                        self.inspected = None;
                    }
                    _ => {
                        if let Some(job) = &self.ai_job {
                            job.cancel();
                        }
                        return MatchControlFlow::ExitToMenu;
                    }
                }
                return MatchControlFlow::Stay;
            }
            match &self.engine {
                MatchEngine::Puzzle { .. } => match i {
                    0 => self.undo_puzzle(data, locale),
                    1 => self.reset_special_session(data, locale),
                    _ => self.toggle_puzzle_hint(),
                },
                MatchEngine::Tutorial { .. } => {
                    self.reset_special_session(data, locale);
                }
                _ => {}
            }
            return MatchControlFlow::Stay;
        }

        // Standard battlefield clicks
        if self.field_hits.leader_btn.is_some_and(|r| r.contains(pos)) {
            return self.handle_action(
                InputAction::UseLeader,
                pass_mode,
                anim_speed,
                data,
                storage,
                locale,
            );
        }
        if self.field_hits.pass_btn.is_some_and(|r| r.contains(pos)) {
            return self.handle_action(
                InputAction::PassTrigger,
                pass_mode,
                anim_speed,
                data,
                storage,
                locale,
            );
        }
        for &(rect, cursor) in &self.field_hits.hand_pages {
            if rect.contains(pos) {
                self.hand_cursor = cursor.min(
                    self.state()
                        .player(self.viewer)
                        .hand
                        .len()
                        .saturating_sub(1),
                );
                self.inspected = Some(InspectedCard::HandIndex(self.hand_cursor));
                return MatchControlFlow::Stay;
            }
        }
        if self
            .field_hits
            .my_graveyard_btn
            .is_some_and(|r| r.contains(pos))
        {
            self.pass_hold.on_hold_key_release();
            self.graveyard_scroll = 0;
            self.sub_modal = MatchSubModal::Graveyard(self.viewer);
            return MatchControlFlow::Stay;
        }
        if self
            .field_hits
            .opp_graveyard_btn
            .is_some_and(|r| r.contains(pos))
        {
            self.pass_hold.on_hold_key_release();
            self.graveyard_scroll = 0;
            self.sub_modal = MatchSubModal::Graveyard(self.viewer.opponent());
            return MatchControlFlow::Stay;
        }
        for &(r, side, row, slot) in &self.field_hits.unit_rects {
            if r.contains(pos) {
                self.inspected = Some(InspectedCard::BoardUnit { side, row, slot });
                return MatchControlFlow::Stay;
            }
        }
        for &(r, idx) in &self.field_hits.hand_slots {
            if r.contains(pos) {
                let can_play = !self.presenter.is_busy()
                    && self.is_human_side(actor)
                    && self.state().pending_stack.is_empty()
                    && !self.state().player(self.viewer).passed;
                if self.hand_cursor == idx && can_play {
                    self.try_play_selected_hand_card(anim_speed, data, locale);
                } else {
                    self.hand_cursor = idx;
                    self.inspected = Some(InspectedCard::HandIndex(idx));
                }
                return MatchControlFlow::Stay;
            }
        }

        MatchControlFlow::Stay
    }

    pub fn try_save_replay(&mut self, storage: &Storage, locale: Locale) {
        let rec = match &self.engine {
            MatchEngine::Standard(r) => Some(r.record()),
            MatchEngine::Daily { session } => Some(session.replay()),
            MatchEngine::Practice(_)
            | MatchEngine::Puzzle { .. }
            | MatchEngine::Tutorial { .. } => None,
        };
        let Some(rec) = rec else {
            self.status_hint = Some(
                pick4(
                    locale,
                    "残局与教程模式无需保存常规录像",
                    "殘局與教程模式無需保存常規錄像",
                    "Replays are recorded for Standard & Daily matches",
                    "リプレイは通常対戦・デイリーのみ保存できます",
                )
                .to_string(),
            );
            return;
        };
        match storage.save_replay(rec) {
            Ok(rel) => {
                self.replay_saved = true;
                self.status_hint = Some(format!(
                    "{}: {rel}",
                    pick4(
                        locale,
                        "录像已保存",
                        "錄像已保存",
                        "Replay saved",
                        "リプレイ保存済"
                    )
                ));
            }
            Err(err) => {
                self.status_hint = Some(format!("Save replay failed: {err}"));
            }
        }
    }

    fn current_inspected_def_id(&self) -> Option<CardDefId> {
        match self.inspected {
            Some(InspectedCard::BoardUnit { side, row, slot }) => self
                .state()
                .board
                .row(side, row)
                .units
                .get(slot)
                .map(|c| c.def_id),
            Some(InspectedCard::HandIndex(idx)) => self
                .state()
                .player(self.viewer)
                .hand
                .get(idx)
                .map(|c| c.def_id),
            Some(InspectedCard::Leader(side) | InspectedCard::PlayedLeader(side)) => {
                Some(self.state().player(side).leader)
            }
            Some(InspectedCard::Played { card, .. }) => Some(card),
            None => self
                .state()
                .player(self.viewer)
                .hand
                .get(self.hand_cursor)
                .map(|c| c.def_id),
        }
    }

    fn legal_pick_rows(&self, data: &Data) -> Vec<CombatRow> {
        self.state()
            .legal_actions(&data.catalog)
            .into_iter()
            .filter_map(|a| match a {
                PlayerAction::PickRow { row } => Some(row),
                _ => None,
            })
            .collect()
    }

    fn legal_decoy_targets(&self, side: Side, data: &Data) -> Vec<(CombatRow, usize)> {
        self.state()
            .legal_actions(&data.catalog)
            .into_iter()
            .filter_map(|a| match a {
                PlayerAction::PickBoardTarget { owner, row, slot } if owner == side => {
                    Some((row, slot))
                }
                _ => None,
            })
            .collect()
    }

    fn legal_pick_deck_defs(&self, data: &Data) -> Vec<CardDefId> {
        self.state()
            .legal_actions(&data.catalog)
            .into_iter()
            .filter_map(|a| match a {
                PlayerAction::PickDeck { def_id } => Some(def_id),
                _ => None,
            })
            .collect()
    }

    /// Computes exact deterministic strength delta for placing the pending Agile unit
    /// or RowSlot card onto `row` by probing a clone of `MatchState`.
    fn probe_row_delta(&self, row: CombatRow, data: &Data) -> i32 {
        let before = self.state().scores(&data.catalog).side_total(self.viewer) as i32;
        let mut probe = self.state().clone();
        if probe
            .apply_action(PlayerAction::PickRow { row }, &data.catalog)
            .is_ok()
        {
            let after = probe.scores(&data.catalog).side_total(self.viewer) as i32;
            after - before
        } else {
            0
        }
    }

    fn build_inline_targeting(&self, data: &Data) -> InlineTargeting {
        let mut t = InlineTargeting::default();
        let actor = self.state().current_actor();
        if !self.is_human_side(actor) {
            return t;
        }
        match self.state().pending_stack.last() {
            Some(PendingEffect::ChooseAgileRow { .. } | PendingEffect::ChooseRowSlot { .. }) => {
                let rows = self.legal_pick_rows(data);
                for &r in &rows {
                    t.highlighted_rows.push((r, self.probe_row_delta(r, data)));
                }
                if !rows.is_empty() {
                    t.focused_row = Some(rows[self.row_target_cursor % rows.len()]);
                }
            }
            Some(PendingEffect::ChooseDecoyTarget { side, .. }) => {
                let targets = self.legal_decoy_targets(*side, data);
                if !targets.is_empty() {
                    t.focused_decoy = Some(targets[self.decoy_target_cursor % targets.len()]);
                }
                t.decoy_targets = targets;
            }
            _ => {}
        }
        t
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        pass_mode: PassConfirmMode,
        anim_speed: AnimSpeed,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        self.overlay_hits = MatchOverlayHits::default();

        // Local 2P Hotseat Privacy Curtain hides hands completely until confirmed!
        if let Some(next_side) = self.hotseat_curtain_for {
            render_hotseat_curtain(frame, area, next_side, locale, theme, glyphs);
            return;
        }

        // Sync right inspector automatically during Mulligan so 32x40 card art follows focus
        if self.inspected.is_none()
            && matches!(
                self.state().pending_stack.last(),
                Some(PendingEffect::Mulligan { side, .. }) if *side == self.viewer
            )
            && !self.state().player(self.viewer).hand.is_empty()
        {
            let idx = self
                .modal_cursor
                .min(self.state().player(self.viewer).hand.len() - 1);
            self.inspected = Some(InspectedCard::HandIndex(idx));
        }

        // Reserve guidance / control banner for Puzzle/Tutorial (3 rows), Spectate (3 rows), or Mode Tag (1 row on L1+)
        let board_area = if matches!(
            self.engine,
            MatchEngine::Puzzle { .. } | MatchEngine::Tutorial { .. }
        ) && area.height >= 20
        {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(3), Constraint::Min(16)])
                .split(area);
            self.render_special_mode_banner(frame, split[0], data, locale, theme, glyphs);
            split[1]
        } else if self.is_spectate() && area.height >= 27 {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(3), Constraint::Min(24)])
                .split(area);
            self.render_spectate_bar(frame, split[0], anim_speed, locale, theme, glyphs);
            split[1]
        } else if matches!(
            self.context,
            MatchContext::FreeSparring { .. }
                | MatchContext::DraftMatch
                | MatchContext::GauntletMatch
                | MatchContext::WhatIfPractice { .. }
        ) && area.height >= 25
        {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(1), Constraint::Min(24)])
                .split(area);
            let bar_style = Style::default()
                .fg(theme.bg)
                .bg(
                    if matches!(self.context, MatchContext::WhatIfPractice { .. }) {
                        theme.hero_gold
                    } else {
                        theme.buff_green
                    },
                )
                .add_modifier(Modifier::BOLD);
            fill_rect(frame.buffer_mut(), split[0], bar_style);
            let banner_txt = match &self.context {
                MatchContext::DraftMatch => pick4(
                    locale,
                    "[酒馆轮抽竞技场 · 不计生涯存档]",
                    "[酒館輪抽競技場 · 不計生涯存檔]",
                    "[Tavern Draft Arena · Career Save Untouched]",
                    "[酒場ドラフト闘技場 · キャリア未反映]",
                )
                .to_owned(),
                MatchContext::GauntletMatch => pick4(
                    locale,
                    "[无尽连胜挑战 · 不计生涯存档]",
                    "[無盡連勝挑戰 · 不計生涯存檔]",
                    "[Tavern Endless Gauntlet · Career Save Untouched]",
                    "[エンドレス連勝挑戦 · キャリア未反映]",
                )
                .to_owned(),
                MatchContext::WhatIfPractice { ply, action_label } => format!(
                    "[What-If {} · Ply #{ply} · {action_label}]",
                    pick4(
                        locale,
                        "假想试演 · 不计生涯/成就",
                        "假想試演 · 不計生涯/成就",
                        "Practice · Career Untouched",
                        "仮想試演 · キャリア未反映"
                    )
                ),
                _ => pick4(
                    locale,
                    "[自由切磋 · 不计生涯解锁/克朗/成就]",
                    "[自由切磋 · 不計生涯解鎖/克朗/成就]",
                    "[Free Sparring · Career & Achievements Untouched]",
                    "[フリー対戦 · キャリア・実績未反映]",
                )
                .to_owned(),
            };
            draw_centered_text(
                frame.buffer_mut(),
                split[0],
                split[0].y,
                &banner_txt,
                bar_style,
            );
            split[1]
        } else {
            area
        };

        let scores = self.state().scores(&data.catalog);
        let targeting = self.build_inline_targeting(data);
        let ctx = BattlefieldRenderCtx {
            state: self.state(),
            scores: &scores,
            viewer: self.viewer,
            data,
            sprites,
            locale,
            graphics_mode,
            glyphs,
            theme,
            hand_cursor: self.hand_cursor,
            hand_scroll: self.hand_cursor,
            pass_mode,
            inspected: self.inspected,
            hud_hover: self.hud_hover,
            targeting: &targeting,
            presenter: &self.presenter,
            pass_hold: &self.pass_hold,
            ai_thinking_ms: self.ai_job.as_ref().map(AiMoveJob::elapsed_ms),
            ai_move_ready: self.ai_ready.is_some(),
            battle_log: &self.battle_log,
            status_hint: self.status_hint.as_deref(),
        };
        let tier = LayoutTier::classify(area.width, area.height);
        self.field_hits = render_battlefield(frame, board_area, tier, &ctx);

        // PendingEffect modals (when human actor has a modal pending effect)
        let actor = self.state().current_actor();
        if self.is_human_side(actor)
            && !self.is_finished()
            && !self.presenter.showing_round()
            && self.sub_modal == MatchSubModal::None
            && !self.pass_hold.modal_open
            && let Some(pending) = self.state().pending_stack.last().cloned()
        {
            self.render_pending_overlay(
                frame,
                board_area,
                &pending,
                data,
                sprites,
                locale,
                graphics_mode,
                theme,
                glyphs,
            );
        }

        // Pass confirmation modal
        if self.pass_hold.modal_open {
            self.render_pass_confirm_modal(frame, board_area, &scores, locale, theme, glyphs);
        }

        // Sub-modals (Pause / Graveyard / Card Inspect)
        match self.sub_modal {
            MatchSubModal::Pause => {
                self.render_pause_modal(frame, board_area, locale, theme, glyphs);
            }
            MatchSubModal::Graveyard(side) => {
                self.render_graveyard_modal(frame, board_area, side, data, locale, theme);
            }
            MatchSubModal::InspectCard(def_id) => {
                self.render_inspect_modal(
                    frame,
                    board_area,
                    def_id,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                );
            }
            MatchSubModal::None => {}
        }

        // Let the whole closing sequence finish before covering it with results.
        if self.presenter.is_busy() {
            return;
        }
        match &self.engine {
            MatchEngine::Puzzle { .. } if self.puzzle_status != PuzzleStatus::InProgress => {
                self.render_puzzle_result_modal(frame, board_area, locale, theme, glyphs);
            }
            MatchEngine::Tutorial { session, .. } if session.is_completed() => {
                self.render_tutorial_complete_modal(frame, board_area, locale, theme, glyphs);
            }
            _ => {
                if let MatchPhase::Finished(outcome) = self.state().phase {
                    self.render_result_modal(
                        frame, board_area, outcome, data, locale, theme, glyphs,
                    );
                }
            }
        }
    }

    fn render_spectate_bar(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        anim_speed: AnimSpeed,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let state_lbl = if self.spectate_paused {
            pick4(locale, "已暂停", "已暫停", "PAUSED", "一時停止")
        } else {
            pick4(locale, "直播中", "直播中", "LIVE", "観戦中")
        };
        let title = format!(
            "{} [{state_lbl}] — P1 {} vs P2 {}",
            pick4(
                locale,
                "AI vs AI 观战模式",
                "AI vs AI 觀戰模式",
                "AI vs AI Spectate",
                "AI vs AI 観戦"
            ),
            self.p1_ai_diff.as_str(),
            if self.external_engine_cmd.is_some() {
                "GWI"
            } else {
                self.p2_ai_diff.as_str()
            }
        );
        let inner = render_panel_styled(
            frame.buffer_mut(),
            area,
            Some(&title),
            theme.panel_bg,
            theme.hero_gold,
            false,
            theme,
        );
        let b0 = if self.spectate_paused {
            pick4(
                locale,
                "[Space]继续",
                "[Space]繼續",
                "[Space]Play",
                "[Space]再開",
            )
        } else {
            pick4(
                locale,
                "[Space]暂停",
                "[Space]暫停",
                "[Space]Pause",
                "[Space]停止",
            )
        };
        let b1 = pick4(locale, "[N]单步", "[N]單步", "[N]Step", "[N]1手");
        let b2 = format!("[S]{}", anim_speed.label(locale));
        let b3 = format!(
            "[V]{}:{}",
            pick4(locale, "视角", "視角", "View", "視点"),
            side_tag(self.viewer)
        );
        let b4 = pick4(locale, "[Esc]退出", "[Esc]退出", "[Esc]Exit", "[Esc]終了");
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.buff_green),
            ButtonSpec::new(&b2, theme.accent),
            ButtonSpec::new(&b3, theme.border_focus),
            ButtonSpec::new(b4, theme.debuff_red),
        ];
        self.overlay_hits.top_bar_buttons = render_button_bar(
            frame,
            inner,
            &specs,
            self.top_bar_hover.unwrap_or(0),
            self.top_bar_hover.is_some(),
            ButtonOrientation::Horizontal,
            1,
            theme,
            glyphs,
        );
    }

    fn render_special_mode_banner(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        match &self.engine {
            MatchEngine::Puzzle { session, show_hint } => {
                let def = session.def();
                let title = format!(
                    "{}: {}  |  {} (Plies: {})",
                    pick4(locale, "残局挑战", "殘局挑戰", "PUZZLE", "パズル"),
                    data.tr(locale, &def.title_key),
                    format_puzzle_goal(def.goal, locale),
                    session.plies_taken()
                );
                let inner = render_panel_styled(
                    frame.buffer_mut(),
                    area,
                    Some(&title),
                    theme.panel_bg,
                    theme.hero_gold,
                    false,
                    theme,
                );
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(28), Constraint::Length(36)])
                    .split(inner);
                let msg = if *show_hint {
                    format!("[HINT] {}", data.tr(locale, &def.hint_key))
                } else {
                    data.tr(locale, &def.description_key).to_string()
                };
                draw_text_clipped(
                    frame.buffer_mut(),
                    cols[0],
                    cols[0].x,
                    cols[0].y,
                    &truncate_ellipsis(&msg, cols[0].width as usize),
                    Style::default()
                        .fg(if *show_hint {
                            theme.buff_green
                        } else {
                            theme.text
                        })
                        .bg(theme.panel_bg),
                );
                let b0 = pick4(locale, "[U]撤回", "[U]撤回", "[U]Undo", "[U]戻す");
                let b1 = pick4(locale, "[R]重置", "[R]重置", "[R]Reset", "[R]初期化");
                let b2 = pick4(locale, "[H]提示", "[H]提示", "[H]Hint", "[H]ヒント");
                let specs = [
                    ButtonSpec::new(b0, theme.accent),
                    ButtonSpec::new(b1, theme.debuff_red),
                    ButtonSpec::new(b2, theme.buff_green),
                ];
                self.overlay_hits.top_bar_buttons = render_button_bar(
                    frame,
                    cols[1],
                    &specs,
                    self.top_bar_hover.unwrap_or(0),
                    self.top_bar_hover.is_some(),
                    ButtonOrientation::Horizontal,
                    1,
                    theme,
                    glyphs,
                );
            }
            MatchEngine::Tutorial {
                session,
                wrong_move_tip,
            } => {
                let lesson = session.lesson();
                let step_no = (session.step_index() + 1).min(lesson.steps.len().max(1));
                let title = format!(
                    "Ch.{} {}  [{step_no}/{}]",
                    lesson.chapter,
                    data.tr(locale, &lesson.title_key),
                    lesson.steps.len()
                );
                let border = if wrong_move_tip.is_some() {
                    theme.debuff_red
                } else {
                    theme.buff_green
                };
                let inner = render_panel_styled(
                    frame.buffer_mut(),
                    area,
                    Some(&title),
                    theme.panel_bg,
                    border,
                    false,
                    theme,
                );
                let cols = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Min(28), Constraint::Length(14)])
                    .split(inner);
                let text = if let Some(tip) = wrong_move_tip {
                    format!("! {tip}")
                } else if let Some(step) = session.current_step() {
                    data.tr(locale, &step.prompt_key).to_string()
                } else {
                    pick4(
                        locale,
                        "本节练习已完成！",
                        "本節練習已完成！",
                        "Drill complete!",
                        "演習完了！",
                    )
                    .to_string()
                };
                draw_text_clipped(
                    frame.buffer_mut(),
                    cols[0],
                    cols[0].x,
                    cols[0].y,
                    &truncate_ellipsis(&text, cols[0].width as usize),
                    Style::default()
                        .fg(if wrong_move_tip.is_some() {
                            theme.hero_gold
                        } else {
                            theme.text
                        })
                        .bg(theme.panel_bg)
                        .add_modifier(Modifier::BOLD),
                );
                let b0 = pick4(locale, "[R]重置", "[R]重置", "[R]Reset", "[R]初期化");
                let specs = [ButtonSpec::new(b0, theme.accent)];
                self.overlay_hits.top_bar_buttons = render_button_bar(
                    frame,
                    cols[1],
                    &specs,
                    self.top_bar_hover.unwrap_or(0),
                    self.top_bar_hover.is_some(),
                    ButtonOrientation::Horizontal,
                    1,
                    theme,
                    glyphs,
                );
            }
            _ => {}
        }
    }

    fn render_puzzle_result_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let solved = self.puzzle_status == PuzzleStatus::Solved;
        let modal = centered_rect(area, 60, 12);
        let heading = if solved {
            pick4(
                locale,
                "残局破解成功！",
                "殘局破解成功！",
                "PUZZLE SOLVED!",
                "パズルクリア！",
            )
        } else {
            pick4(
                locale,
                "残局失败 — 可撤回或重试",
                "殘局失敗 — 可撤回或重試",
                "PUZZLE FAILED — Undo or Retry",
                "パズル失敗 — 戻すか再挑戦",
            )
        };
        let border = if solved {
            theme.hero_gold
        } else {
            theme.debuff_red
        };
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(heading),
            theme.panel_bg,
            border,
            true,
            theme,
        );
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(3)])
            .split(inner);
        if let Some(banner) = &self.settlement_banner {
            draw_centered_text(
                frame.buffer_mut(),
                parts[0],
                parts[0].y + 1,
                banner,
                Style::default()
                    .fg(theme.buff_green)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
        let (b0, b1, b2) = if solved {
            (
                pick4(locale, "下一关", "下一關", "Next Puzzle", "次のパズル"),
                pick4(locale, "重新挑战", "重新挑戰", "Replay", "もう一度"),
                pick4(locale, "返回大厅", "返回大廳", "Back to Lobby", "ロビーへ"),
            )
        } else {
            (
                pick4(locale, "重置本关", "重置本關", "Retry", "リセット"),
                pick4(locale, "撤回一步", "撤回一步", "Undo Move", "一手戻す"),
                pick4(locale, "返回大厅", "返回大廳", "Back to Lobby", "ロビーへ"),
            )
        };
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.border),
        ];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            parts[1],
            &specs,
            self.result_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }

    fn render_tutorial_complete_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let modal = centered_rect(area, 60, 11);
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(pick4(
                locale,
                "教程练习通关！",
                "教程練習通關！",
                "TUTORIAL DRILL COMPLETE!",
                "チュートリアル完了！",
            )),
            theme.panel_bg,
            theme.buff_green,
            true,
            theme,
        );
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(3), Constraint::Length(3)])
            .split(inner);
        draw_centered_text(
            frame.buffer_mut(),
            parts[0],
            parts[0].y + 1,
            self.settlement_banner.as_deref().unwrap_or(pick4(
                locale,
                "已掌握本课核心战术，已记录至进修档案！",
                "已掌握本課核心戰術，已記錄至進修檔案！",
                "Core tactic mastered and saved to your progress!",
                "戦術を習得し、進捗に記録されました！",
            )),
            Style::default().fg(theme.text).bg(theme.panel_bg),
        );
        let b0 = pick4(locale, "下一练习", "下一練習", "Next Drill", "次の演習");
        let b1 = pick4(locale, "重练本节", "重練本節", "Replay", "もう一度");
        let b2 = pick4(locale, "返回课程", "返回課程", "Back", "一覧へ");
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.border),
        ];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            parts[1],
            &specs,
            self.result_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pending_overlay(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        pending: &PendingEffect,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        match pending {
            PendingEffect::ScoiaTaelFirstTurn { .. } => {
                let modal = centered_rect(area, 60, 10);
                let inner = render_panel_styled(
                    frame.buffer_mut(),
                    modal,
                    Some(pick4(
                        locale,
                        "松鼠党阵营被动：选择先手方",
                        "松鼠黨陣營被動：選擇先手方",
                        "Scoia'tael Passive: Choose First Turn",
                        "スコイア＝テル特性：先攻選択",
                    )),
                    theme.panel_bg,
                    theme.faction_color(gwt_core::Faction::ScoiaTael),
                    true,
                    theme,
                );
                let parts = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([Constraint::Min(3), Constraint::Length(3)])
                    .split(inner);
                draw_centered_text(
                    frame.buffer_mut(),
                    parts[0],
                    parts[0].y + 1,
                    pick4(
                        locale,
                        "决定第一小局由谁率先出牌：",
                        "決定第一小局由誰率先出牌：",
                        "Choose who plays first in Round 1:",
                        "第1ラウンドの先攻を選んでください：",
                    ),
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
                let b0 = pick4(locale, "我方先手", "我方先手", "I Go First", "自分が先攻");
                let b1 = pick4(
                    locale,
                    "对手先手",
                    "對手先手",
                    "Opponent First",
                    "相手が先攻",
                );
                let specs = [
                    ButtonSpec::new(b0, theme.buff_green),
                    ButtonSpec::new(b1, theme.accent),
                ];
                self.overlay_hits.modal_buttons = render_button_bar(
                    frame,
                    parts[1],
                    &specs,
                    self.modal_cursor,
                    true,
                    ButtonOrientation::Horizontal,
                    2,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::Mulligan {
                side, remaining, ..
            } => {
                // Keep bottom hand bar visible when terminal is tall enough so players can also click bottom cards!
                let modal_h = area.height.saturating_sub(8).clamp(11, 18);
                let modal_w = area.width.min(98);
                let modal_x = area.x + area.width.saturating_sub(modal_w) / 2;
                let modal_y = area.y + area.height.saturating_sub(modal_h + 7) / 2;
                let modal = Rect::new(
                    modal_x,
                    modal_y.max(area.y),
                    modal_w,
                    modal_h.min(area.height),
                );
                let title = format!(
                    "{} ({remaining}/2)",
                    pick4(
                        locale,
                        "开局换牌 (Mulligan · 单击已选中牌或底部手牌直接换走)",
                        "開局換牌 (Mulligan · 單擊已選中牌或底部手牌直接換走)",
                        "Opening Mulligan (Click highlighted card or hand card to swap)",
                        "マリガン (強調カードまたは下部手札クリックで即交換)"
                    )
                );
                let inner = render_panel_styled(
                    frame.buffer_mut(),
                    modal,
                    Some(&title),
                    theme.panel_bg,
                    theme.border_focus,
                    true,
                    theme,
                );
                let parts = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([
                        Constraint::Length(1),
                        Constraint::Min(5),
                        Constraint::Length(3),
                    ])
                    .split(inner);

                let hand = self.state().player(*side).hand.clone();
                if !hand.is_empty() && self.modal_cursor >= hand.len() {
                    self.modal_cursor = hand.len() - 1;
                }
                // Count Muster groups strictly within own hand to provide gentle duplicate hint
                let mut muster_counts: BTreeMap<String, usize> = BTreeMap::new();
                for c in &hand {
                    if let Some(def) = data.catalog.get(c.def_id)
                        && let Some(grp) = def.muster_group().or(def.muster_target_group.as_deref())
                    {
                        *muster_counts.entry(grp.to_string()).or_insert(0) += 1;
                    }
                }

                // Horizontal portrait cards list with clickable `◄` / `►` pagination
                let list_area = parts[1];
                let card_w: u16 = if list_area.width >= 76 { 14 } else { 12 };
                let step_w = card_w + 1;
                let vis_cards = ((list_area.width.saturating_sub(6) + 1) / step_w).max(1) as usize;
                let page_count = hand.len().div_ceil(vis_cards).max(1);
                let cur_page = (self.modal_cursor / vis_cards).min(page_count - 1);
                let scroll = cur_page * vis_cards;

                draw_centered_text(
                    frame.buffer_mut(),
                    parts[0],
                    parts[0].y,
                    &format!(
                        "{} {}  {} {}  {} {}  |  {}/{}",
                        glyphs.dir_lr(),
                        pick4(locale, "选牌/滚轮", "選牌/滾輪", "Select/Wheel", "選択"),
                        glyphs.confirm(),
                        pick4(locale, "点击即换", "點擊即換", "Click Swap", "クリック交換"),
                        glyphs.cancel(),
                        pick4(locale, "完成", "完成", "Finish", "完了"),
                        cur_page + 1,
                        page_count,
                    ),
                    Style::default().fg(theme.text_dim).bg(theme.panel_bg),
                );

                let buf = frame.buffer_mut();
                let prev_rect = Rect::new(list_area.x, list_area.y, 3, list_area.height);
                let next_rect = Rect::new(
                    list_area.right().saturating_sub(3),
                    list_area.y,
                    3,
                    list_area.height,
                );
                if cur_page > 0 {
                    self.overlay_hits
                        .modal_pages
                        .push((prev_rect, scroll.saturating_sub(vis_cards)));
                    draw_centered_text(
                        buf,
                        prev_rect,
                        list_area.y + list_area.height / 2,
                        "◄",
                        Style::default()
                            .fg(theme.hero_gold)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                }

                let shown = hand.len().saturating_sub(scroll).min(vis_cards);
                let total_w = (shown as u16) * card_w + (shown.saturating_sub(1) as u16);
                let avail_w = list_area.width.saturating_sub(6);
                let mut x = list_area.x + 3 + avail_w.saturating_sub(total_w) / 2;

                for (idx, inst) in hand.iter().enumerate().skip(scroll).take(vis_cards) {
                    let w = card_w.min(list_area.right().saturating_sub(x + 3));
                    if w < 8 {
                        break;
                    }
                    let sel = idx == self.modal_cursor;
                    let can_lift = list_area.height >= 7;
                    let card_h = if can_lift {
                        list_area.height - 1
                    } else {
                        list_area.height
                    };
                    let card_y = if can_lift && !sel {
                        list_area.y + 1
                    } else {
                        list_area.y
                    };
                    let r = Rect::new(x, card_y, w, card_h);
                    let hit_r = Rect::new(x, list_area.y, w, list_area.height);
                    let def = data.catalog.get(inst.def_id);
                    let is_dup_muster = def.is_some_and(|d| {
                        d.muster_group()
                            .or(d.muster_target_group.as_deref())
                            .is_some_and(|g| muster_counts.get(g).copied().unwrap_or(0) > 1)
                    });
                    let dark_bg = def
                        .map(|d| theme.faction_dark(d.faction))
                        .unwrap_or(theme.panel_bg_alt);
                    let bg = if sel { theme.select_bg } else { dark_bg };
                    let border_col = if sel {
                        theme.hero_gold
                    } else if is_dup_muster {
                        theme.accent
                    } else if let Some(d) = def {
                        if d.is_hero {
                            theme.hero_gold
                        } else {
                            theme.faction_color(d.faction)
                        }
                    } else {
                        theme.border
                    };
                    let inner_c = render_panel_styled(buf, r, None, bg, border_col, sel, theme);
                    let name = data.card_name_by_id(locale, inst.def_id);
                    if let Some(d) = def {
                        let str_pill = if d.is_hero {
                            format!(" ★{} ", d.base_strength)
                        } else {
                            format!(" {} ", d.base_strength)
                        };
                        let sw = str_pill.width() as u16;
                        if r.width > sw + 2 {
                            buf.set_string(
                                r.x + 1,
                                r.y,
                                &str_pill,
                                Style::default()
                                    .fg(if d.is_hero {
                                        theme.hero_gold
                                    } else {
                                        theme.text
                                    })
                                    .bg(dark_bg)
                                    .add_modifier(Modifier::BOLD),
                            );
                        }
                        let tag = card_hand_tag(d, locale);
                        let tw = tag.width() as u16;
                        if !tag.is_empty() && r.width > sw + tw + 2 {
                            buf.set_string(
                                r.right().saturating_sub(tw + 1),
                                r.y,
                                tag,
                                Style::default()
                                    .fg(card_tag_color(d, theme))
                                    .bg(dark_bg)
                                    .add_modifier(Modifier::BOLD),
                            );
                        }
                        // Halfblock 16x20 pixel portrait inside Mulligan card!
                        let reserved_bottom = 1 + u16::from(is_dup_muster && inner_c.height >= 4);
                        if inner_c.height > reserved_bottom {
                            let portrait_h = inner_c.height - reserved_bottom;
                            let portrait =
                                Rect::new(inner_c.x, inner_c.y, inner_c.width, portrait_h);
                            if graphics_mode == GraphicsMode::Halfblock
                                && portrait_h >= 2
                                && let Some(sp) =
                                    sprites.card_or_fallback(&d.sprite_key, d.faction).0
                            {
                                render_sprite_halfblock(
                                    buf,
                                    portrait,
                                    sp,
                                    SpriteBackdrop::Faction(d.faction),
                                    theme,
                                    true,
                                );
                            } else {
                                draw_centered_text(
                                    buf,
                                    portrait,
                                    portrait.y + portrait.height / 2,
                                    &format!("[{}]", d.faction.code()),
                                    Style::default().fg(theme.faction_color(d.faction)).bg(bg),
                                );
                            }
                        }
                    }
                    // Bottom nameplate + optional duplicate muster warning
                    if inner_c.height >= 1 {
                        let name_y = if is_dup_muster && inner_c.height >= 4 {
                            let warn_y = inner_c.bottom() - 1;
                            draw_centered_text(
                                buf,
                                inner_c,
                                warn_y,
                                pick4(
                                    locale,
                                    "[集结重复]",
                                    "[集結重複]",
                                    "[Muster dup]",
                                    "[招集重複]",
                                ),
                                Style::default()
                                    .fg(theme.hero_gold)
                                    .bg(dark_bg)
                                    .add_modifier(Modifier::BOLD),
                            );
                            warn_y.saturating_sub(1)
                        } else {
                            inner_c.bottom() - 1
                        };
                        let nstyle = Style::default()
                            .fg(if def.is_some_and(|d| d.is_hero) {
                                theme.hero_gold
                            } else {
                                theme.text
                            })
                            .bg(dark_bg)
                            .add_modifier(Modifier::BOLD);
                        for cx in inner_c.x..inner_c.right() {
                            buf[(cx, name_y)].set_symbol(" ").set_style(nstyle);
                        }
                        draw_centered_text(
                            buf,
                            inner_c,
                            name_y,
                            &truncate_ellipsis(&name, inner_c.width as usize),
                            nstyle,
                        );
                    }
                    if can_lift && sel && r.bottom() < list_area.bottom() {
                        draw_centered_text(
                            buf,
                            Rect::new(x, r.bottom(), w, 1),
                            r.bottom(),
                            pick4(locale, "▲ 点击换走", "▲ 點擊換走", "▲ Swap", "▲ 交換"),
                            Style::default()
                                .fg(theme.hero_gold)
                                .bg(theme.panel_bg)
                                .add_modifier(Modifier::BOLD),
                        );
                    }
                    self.overlay_hits.modal_items.push((hit_r, idx));
                    x = x.saturating_add(w + 1);
                }

                if scroll + vis_cards < hand.len() {
                    self.overlay_hits
                        .modal_pages
                        .push((next_rect, scroll + vis_cards));
                    draw_centered_text(
                        buf,
                        next_rect,
                        list_area.y + list_area.height / 2,
                        "►",
                        Style::default()
                            .fg(theme.hero_gold)
                            .bg(theme.panel_bg)
                            .add_modifier(Modifier::BOLD),
                    );
                }

                let b0 = format!(
                    "[Enter] {}",
                    pick4(
                        locale,
                        "重抽所选牌",
                        "重抽所選牌",
                        "Redraw Card",
                        "選択カードを交換"
                    )
                );
                let b1 = format!(
                    "[Esc] {}",
                    pick4(
                        locale,
                        "结束换牌",
                        "結束換牌",
                        "Finish Mulligan",
                        "マリガン終了"
                    )
                );
                let specs = [
                    ButtonSpec::new(&b0, theme.hero_gold).enabled(*remaining > 0),
                    ButtonSpec::new(&b1, theme.buff_green),
                ];
                self.overlay_hits.modal_buttons = render_button_bar(
                    frame,
                    parts[2],
                    &specs,
                    self.modal_btn_cursor % 2,
                    true,
                    ButtonOrientation::Horizontal,
                    2,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::ChooseMedicTarget { side, chain_depth } => {
                let indices = self.state().medic_candidate_indices(*side, &data.catalog);
                let cards: Vec<CardDefId> = indices
                    .iter()
                    .filter_map(|&i| {
                        self.state()
                            .player(*side)
                            .graveyard
                            .get(i)
                            .map(|c| c.def_id)
                    })
                    .collect();
                let title = if *chain_depth > 1 {
                    format!(
                        "{} #{chain_depth}",
                        pick4(
                            locale,
                            "医官复活链",
                            "醫官復活鏈",
                            "Medic Chain",
                            "衛生兵チェイン"
                        )
                    )
                } else {
                    pick4(
                        locale,
                        "医官复活：选择己方墓地单位",
                        "醫官復活：選擇己方墓地單位",
                        "Medic: Choose Graveyard Unit",
                        "衛生兵：墓地ユニットを復活",
                    )
                    .to_string()
                };
                self.render_card_carousel_modal(
                    frame,
                    area,
                    &title,
                    &cards,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::ChooseGraveyardToHand { source_side, .. } => {
                let indices = self
                    .state()
                    .medic_candidate_indices(*source_side, &data.catalog);
                let cards: Vec<CardDefId> = indices
                    .iter()
                    .filter_map(|&i| {
                        self.state()
                            .player(*source_side)
                            .graveyard
                            .get(i)
                            .map(|c| c.def_id)
                    })
                    .collect();
                let title = if *source_side == self.viewer {
                    pick4(
                        locale,
                        "选择己方墓地单位回手",
                        "選擇己方墓地單位回手",
                        "Return Own Graveyard Unit to Hand",
                        "自墓地から手札へ戻す",
                    )
                } else {
                    pick4(
                        locale,
                        "恩希尔无情者：从敌方墓地取 1 张单位",
                        "恩希爾無情者：從敵方墓地取 1 張單位",
                        "Emhyr: Take Enemy Graveyard Unit",
                        "エムヒル：敵墓地からユニット取得",
                    )
                };
                self.render_card_carousel_modal(
                    frame,
                    area,
                    title,
                    &cards,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::ChooseDeckCard { .. } => {
                let cards = self.legal_pick_deck_defs(data);
                let title = pick4(
                    locale,
                    "从己方牌库选择 1 张卡牌入手",
                    "從己方牌庫選擇 1 張卡牌入手",
                    "Choose 1 Card from Deck",
                    "山札から1枚選んで手札へ",
                );
                self.render_card_carousel_modal(
                    frame,
                    area,
                    title,
                    &cards,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::ChooseDeckWeather { .. } => {
                let cards = self.legal_pick_deck_defs(data);
                let title = pick4(
                    locale,
                    "狂猎之王：从牌库选择 1 张天气卡打出",
                    "狂獵之王：從牌庫選擇 1 張天氣卡打出",
                    "Eredin: Play 1 Weather Card from Deck",
                    "エレディン：山札から天候カードを1枚使用",
                );
                self.render_card_carousel_modal(
                    frame,
                    area,
                    title,
                    &cards,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::AcknowledgeRevealedHand { revealed, .. } => {
                let cards: Vec<CardDefId> = revealed.iter().map(|c| c.def_id).collect();
                let title = pick4(
                    locale,
                    "恩希尔透视：已揭晓对手手牌（确认后保留角标）",
                    "恩希爾透視：已揭曉對手手牌（確認後保留角標）",
                    "Emhyr Reveal: Observed Opponent Hand Cards",
                    "エムヒル偵察：相手手札を確認",
                );
                self.render_card_carousel_modal(
                    frame,
                    area,
                    title,
                    &cards,
                    data,
                    sprites,
                    locale,
                    graphics_mode,
                    theme,
                    glyphs,
                );
            }
            PendingEffect::ChooseAgileRow { card, .. } => {
                let banner = format!(
                    "{}: {} — {} {} {}",
                    pick4(locale, "敏捷部署", "敏捷部署", "Agile Deploy", "機敏配置"),
                    data.card_name_by_id(locale, card.def_id),
                    glyphs.dir_ud(),
                    pick4(
                        locale,
                        "选排(含增量预览)",
                        "選排(含增量預覽)",
                        "Pick Row",
                        "列選択"
                    ),
                    glyphs.confirm(),
                );
                draw_inline_floating_banner(frame.buffer_mut(), area, &banner, theme);
            }
            PendingEffect::ChooseRowSlot { slot_kind, .. } => {
                let k = match slot_kind {
                    RowSlotKind::Horn => pick4(
                        locale,
                        "指挥官号角",
                        "指揮官號角",
                        "Commander's Horn",
                        "指揮官の角笛",
                    ),
                    RowSlotKind::Mardroeme => {
                        pick4(locale, "致幻菌", "致幻菌", "Mardroeme", "マルドローム")
                    }
                };
                let banner = format!(
                    "{k}: {} {} {}",
                    glyphs.dir_ud(),
                    pick4(
                        locale,
                        "选择己方空排特殊槽",
                        "選擇己方空排特殊槽",
                        "Pick open row slot",
                        "空きスロット列を選択"
                    ),
                    glyphs.confirm(),
                );
                draw_inline_floating_banner(frame.buffer_mut(), area, &banner, theme);
            }
            PendingEffect::ChooseDecoyTarget { .. } => {
                let banner = format!(
                    "{}: {} {} {}",
                    pick4(locale, "诱饵目标", "誘餌目標", "Decoy Target", "おとり対象"),
                    glyphs.dir_lr(),
                    pick4(
                        locale,
                        "选择己方非英雄单位",
                        "選擇己方非英雄單位",
                        "Select a friendly non-hero unit",
                        "自軍の非ヒーローを選択"
                    ),
                    glyphs.confirm(),
                );
                draw_inline_floating_banner(frame.buffer_mut(), area, &banner, theme);
            }
            PendingEffect::ChooseDiscardCards { remaining, .. } => {
                let banner = format!(
                    "{} ({remaining}) — {} {} {}",
                    pick4(
                        locale,
                        "世界毁灭者：从底部手牌选择弃牌",
                        "世界毀滅者：從底部手牌選擇棄牌",
                        "Destroyer of Worlds: Discard from hand",
                        "手札から捨てるカードを選択"
                    ),
                    glyphs.dir_lr(),
                    pick4(
                        locale,
                        "选牌 (奶牛/坎比弃牌下局触发复仇者!)",
                        "選牌 (奶牛/坎比棄牌下局觸發復仇者!)",
                        "Select card (Cow/Kambi trigger Avenger!)",
                        "選択 (牛/カンビは次局発動!)"
                    ),
                    glyphs.confirm(),
                );
                draw_inline_floating_banner(frame.buffer_mut(), area, &banner, theme);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_card_carousel_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        title: &str,
        cards: &[CardDefId],
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let modal = centered_rect(area, area.width.min(78), area.height.min(20));
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(title),
            theme.panel_bg,
            theme.border_focus,
            true,
            theme,
        );
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(8), Constraint::Length(3)])
            .split(inner);
        let body = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(parts[0]);

        let sel = if cards.is_empty() {
            0
        } else {
            self.modal_cursor % cards.len()
        };
        let vis = body[0].height as usize;
        let scroll = if vis > 0 && sel >= vis {
            sel + 1 - vis
        } else {
            0
        };

        for (row, &def_id) in cards.iter().enumerate().skip(scroll).take(vis) {
            let y = body[0].y + (row - scroll) as u16;
            let r = Rect::new(body[0].x, y, body[0].width, 1);
            let active = row == sel;
            let st = if active {
                Style::default()
                    .fg(theme.select_fg)
                    .bg(theme.select_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text).bg(theme.panel_bg)
            };
            fill_rect(frame.buffer_mut(), r, st);
            let name = data.card_name_by_id(locale, def_id);
            let str_b = data
                .catalog
                .get(def_id)
                .map(|d| format!("STR {}", d.base_strength))
                .unwrap_or_default();
            let prefix = if active { "▸ " } else { "  " };
            draw_row_with_right_badge(
                frame.buffer_mut(),
                r,
                r.x,
                &format!("{prefix}{name}"),
                st,
                &str_b,
                Style::default().fg(theme.hero_gold).bg(if active {
                    theme.select_bg
                } else {
                    theme.panel_bg
                }),
            );
            self.overlay_hits.modal_items.push((r, row));
        }

        if let Some(&def_id) = cards.get(sel)
            && let Some(def) = data.catalog.get(def_id)
        {
            let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
            render_portrait_box(
                frame.buffer_mut(),
                body[1],
                sp,
                def.faction,
                &data.card_name(locale, def),
                Some(def.faction.code()),
                graphics_mode,
                theme,
            );
        }

        let b0 = format!(
            "[Enter] {}",
            pick4(locale, "确认选择", "確認選擇", "Confirm", "決定")
        );
        let specs = [ButtonSpec::new(&b0, theme.hero_gold)];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            parts[1],
            &specs,
            0,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }

    fn render_pass_confirm_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        scores: &gwt_core::BoardStrengthSummary,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let modal = centered_rect(area, 56, 11);
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(pick4(
                locale,
                "确认放弃本小局 (Pass)?",
                "確認放棄本小局 (Pass)?",
                "Confirm Pass This Round?",
                "このラウンドをパスしますか？",
            )),
            theme.panel_bg,
            theme.hero_gold,
            true,
            theme,
        );
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(3)])
            .split(inner);

        let me = self.state().player(self.viewer);
        let opp = self.state().player(self.viewer.opponent());
        let my_s = scores.side_total(self.viewer);
        let opp_s = scores.side_total(self.viewer.opponent());
        let lines = [
            format!(
                "{}: {my_s}  vs  {opp_s}",
                pick4(
                    locale,
                    "当前比分",
                    "當前比分",
                    "Current Score",
                    "現在スコア"
                )
            ),
            format!(
                "{}: {} vs {}  |  {}: {} vs {}",
                pick4(locale, "宝石", "寶石", "Rubies", "ジェム"),
                me.gems,
                opp.gems,
                pick4(locale, "手牌", "手牌", "Hand", "手札"),
                me.hand.len(),
                opp.hand.len()
            ),
            pick4(
                locale,
                "放弃后本小局无法再出牌或发动领袖技能。",
                "放棄後本小局無法再出牌或發動領袖技能。",
                "After passing, you cannot play cards or use your leader this round.",
                "パス後、このラウンド中は行動できません。",
            )
            .to_string(),
        ];
        for (i, l) in lines.iter().enumerate() {
            if (i as u16) < parts[0].height {
                draw_centered_text(
                    frame.buffer_mut(),
                    parts[0],
                    parts[0].y + i as u16,
                    l,
                    Style::default().fg(theme.text).bg(theme.panel_bg),
                );
            }
        }

        let b0 = pick4(
            locale,
            "[Esc] 继续出牌",
            "[Esc] 繼續出牌",
            "[Esc] Cancel",
            "[Esc] キャンセル",
        );
        let b1 = pick4(
            locale,
            "[Enter] 确认 Pass",
            "[Enter] 確認 Pass",
            "[Enter] Confirm Pass",
            "[Enter] パス確定",
        );
        let specs = [
            ButtonSpec::new(b0, theme.border),
            ButtonSpec::new(b1, theme.debuff_red),
        ];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            parts[1],
            &specs,
            self.pass_hold.modal_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }

    fn render_pause_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let modal = centered_rect(area, 50, 12);
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(pick4(
                locale,
                "对局暂停",
                "對局暫停",
                "Match Paused",
                "一時停止",
            )),
            theme.panel_bg,
            theme.border_focus,
            true,
            theme,
        );
        let b0 = pick4(
            locale,
            "[Esc] 返回对局",
            "[Esc] 返回對局",
            "[Esc] Resume",
            "[Esc] 再開",
        );
        let b1 = if self.replay_saved {
            pick4(locale, "录像已保存", "錄像已保存", "Replay Saved", "保存済")
        } else {
            pick4(
                locale,
                "保存当前录像",
                "保存當前錄像",
                "Save Replay",
                "リプレイ保存",
            )
        };
        let b2 = pick4(
            locale,
            "认输并返回主菜单",
            "認輸並返回主選單",
            "Concede & Return to Menu",
            "降参してメニューへ",
        );
        let specs = [
            ButtonSpec::new(b0, theme.buff_green),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.debuff_red),
        ];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            inner,
            &specs,
            self.pause_cursor,
            true,
            ButtonOrientation::Vertical,
            1,
            theme,
            glyphs,
        );
    }

    fn render_graveyard_modal(
        &self,
        frame: &mut Frame,
        area: Rect,
        side: Side,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
    ) {
        let modal = centered_rect(area, 56, 18);
        let title = format!(
            "{} ({}) [←/→ {}]",
            pick4(locale, "墓地检视", "墓地檢視", "Graveyard", "墓地"),
            side_tag(side),
            pick4(locale, "切换双方", "切換雙方", "Switch Side", "切替")
        );
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(&title),
            theme.panel_bg,
            theme.accent,
            true,
            theme,
        );
        let gy = &self.state().player(side).graveyard;
        if gy.is_empty() {
            draw_centered_text(
                frame.buffer_mut(),
                inner,
                inner.y + inner.height / 2,
                pick4(
                    locale,
                    "墓地为空",
                    "墓地為空",
                    "Graveyard is empty",
                    "墓地は空です",
                ),
                Style::default().fg(theme.text_dim).bg(theme.panel_bg),
            );
            return;
        }
        let vis = inner.height as usize;
        let max_scroll = gy.len().saturating_sub(vis);
        let scroll = self.graveyard_scroll.min(max_scroll);
        for (i, inst) in gy.iter().enumerate().skip(scroll).take(vis) {
            let y = inner.y + (i - scroll) as u16;
            let name = data.card_name_by_id(locale, inst.def_id);
            let badge = data
                .catalog
                .get(inst.def_id)
                .map(|d| format!("STR {}", d.base_strength))
                .unwrap_or_default();
            draw_row_with_right_badge(
                frame.buffer_mut(),
                Rect::new(inner.x, y, inner.width, 1),
                inner.x,
                &format!("{}. {name}", i + 1),
                Style::default().fg(theme.text).bg(theme.panel_bg),
                &badge,
                Style::default().fg(theme.hero_gold).bg(theme.panel_bg),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_inspect_modal(
        &self,
        frame: &mut Frame,
        area: Rect,
        def_id: CardDefId,
        data: &Data,
        sprites: &Sprites,
        locale: Locale,
        graphics_mode: GraphicsMode,
        theme: &ThemePalette,
    ) {
        let Some(def) = data.catalog.get(def_id) else {
            return;
        };
        let modal = centered_rect(area, area.width.min(68), area.height.min(22));
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(&data.card_name(locale, def)),
            theme.panel_bg,
            theme.hero_gold,
            true,
            theme,
        );
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(inner);
        let (sp, _) = sprites.card_or_fallback(&def.sprite_key, def.faction);
        render_portrait_box(
            frame.buffer_mut(),
            cols[0],
            sp,
            def.faction,
            &data.card_name(locale, def),
            Some(def.faction.code()),
            graphics_mode,
            theme,
        );
        let max_y = cols[1].y + cols[1].height;
        let desc = data.card_ability_desc(locale, def);
        for (y, line) in (cols[1].y..max_y).zip(wrap_text_width(&desc, cols[1].width as usize)) {
            draw_text_clipped(
                frame.buffer_mut(),
                cols[1],
                cols[1].x,
                y,
                &line,
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_result_modal(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        outcome: MatchOutcome,
        data: &Data,
        locale: Locale,
        theme: &ThemePalette,
        glyphs: &PromptGlyphs,
    ) {
        let modal = centered_rect(area, 64, 16);
        let heading = match outcome {
            MatchOutcome::Winner(w) if w == self.viewer => {
                pick4(locale, "对局胜利!", "對局勝利!", "VICTORY!", "勝利!")
            }
            MatchOutcome::Winner(_) => pick4(locale, "对局落败", "對局落敗", "DEFEAT", "敗北"),
            MatchOutcome::Draw => pick4(locale, "平局收场", "平局收場", "DRAW", "引き分け"),
        };
        let border = match outcome {
            MatchOutcome::Winner(w) if w == self.viewer => theme.hero_gold,
            MatchOutcome::Draw => theme.accent,
            _ => theme.debuff_red,
        };
        let inner = render_panel_styled(
            frame.buffer_mut(),
            modal,
            Some(heading),
            theme.panel_bg,
            border,
            true,
            theme,
        );
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(6), Constraint::Length(3)])
            .split(inner);

        let mut cur_y = parts[0].y;
        let max_y = parts[0].y + parts[0].height;
        for rec in &self.state().round_history {
            if cur_y >= max_y {
                break;
            }
            let w_txt = match rec.winner {
                RoundWinner::P1 => "P1",
                RoundWinner::P2 => "P2",
                RoundWinner::Draw => "Draw",
            };
            draw_centered_text(
                frame.buffer_mut(),
                parts[0],
                cur_y,
                &format!(
                    "Round {}: P1 {} - {} P2  ({w_txt})",
                    rec.round, rec.score_p1, rec.score_p2
                ),
                Style::default().fg(theme.text).bg(theme.panel_bg),
            );
            cur_y += 1;
        }
        if let Some(banner) = &self.settlement_banner
            && cur_y < max_y
        {
            draw_centered_text(
                frame.buffer_mut(),
                parts[0],
                cur_y,
                &truncate_ellipsis(banner, parts[0].width as usize),
                Style::default()
                    .fg(theme.hero_gold)
                    .bg(theme.panel_bg)
                    .add_modifier(Modifier::BOLD),
            );
            cur_y += 1;
        }
        // Lightweight Witcher 3 NPC Tavern Banter quote on match completion
        if let Some(npc_id) = self.opponent_npc_id.as_deref()
            && let Some(banter) = data.npc_banter(locale, npc_id)
            && cur_y < max_y
        {
            let quote = match outcome {
                MatchOutcome::Winner(Side::P1) => banter.npc_lose,
                _ => banter.npc_win,
            };
            let full_quote = format!("「{}：{quote}」", banter.npc_name);
            for line in wrap_text_width(&full_quote, parts[0].width.saturating_sub(2) as usize) {
                if cur_y >= max_y {
                    break;
                }
                draw_centered_text(
                    frame.buffer_mut(),
                    parts[0],
                    cur_y,
                    &line,
                    Style::default().fg(theme.accent).bg(theme.panel_bg),
                );
                cur_y += 1;
            }
        }

        let b0 = match self.context {
            MatchContext::DraftMatch => pick4(
                locale,
                "返回轮抽",
                "返回輪抽",
                "Back to Draft",
                "ドラフトへ",
            ),
            MatchContext::GauntletMatch => pick4(
                locale,
                "返回连胜",
                "返回連勝",
                "Back to Gauntlet",
                "連勝画面へ",
            ),
            MatchContext::WhatIfPractice { .. } => pick4(
                locale,
                "返回复盘",
                "返回復盤",
                "Back to Replay",
                "リプレイへ",
            ),
            _ => pick4(locale, "再来一局", "再來一局", "Rematch", "再戦"),
        };
        let b1 = if self.replay_saved {
            pick4(locale, "录像已存", "錄像已存", "Saved", "保存済")
        } else {
            pick4(
                locale,
                "保存录像",
                "保存錄像",
                "Save Replay",
                "リプレイ保存",
            )
        };
        let b2 = pick4(
            locale,
            "返回主菜单",
            "返回主選單",
            "Main Menu",
            "メニューへ",
        );
        let specs = [
            ButtonSpec::new(b0, theme.hero_gold),
            ButtonSpec::new(b1, theme.accent),
            ButtonSpec::new(b2, theme.border),
        ];
        self.overlay_hits.modal_buttons = render_button_bar(
            frame,
            parts[1],
            &specs,
            self.result_cursor,
            true,
            ButtonOrientation::Horizontal,
            2,
            theme,
            glyphs,
        );
    }
}

fn render_hotseat_curtain(
    frame: &mut Frame,
    area: Rect,
    next_side: Side,
    locale: Locale,
    theme: &ThemePalette,
    glyphs: &PromptGlyphs,
) {
    fill_rect(
        frame.buffer_mut(),
        area,
        Style::default().fg(theme.text).bg(theme.bg),
    );
    let modal = centered_rect(area, 58, 9);
    let inner = render_panel_styled(
        frame.buffer_mut(),
        modal,
        Some(pick4(
            locale,
            "本地双人防偷看幕布 (Local 2P)",
            "本地雙人防偷看幕布 (Local 2P)",
            "Local 2P Privacy Curtain",
            "ローカル2人 覗き見防止カーテン",
        )),
        theme.panel_bg,
        theme.hero_gold,
        true,
        theme,
    );
    let who = side_tag(next_side);
    draw_centered_text(
        frame.buffer_mut(),
        inner,
        inner.y + 1,
        &format!(
            "{} {who} {}",
            pick4(locale, "请交给", "請交給", "Pass keyboard to", "操作交代："),
            pick4(locale, "入座操作", "入座操作", "to continue", "の番です")
        ),
        Style::default()
            .fg(theme.hero_gold)
            .bg(theme.panel_bg)
            .add_modifier(Modifier::BOLD),
    );
    draw_centered_text(
        frame.buffer_mut(),
        inner,
        inner.y + 3,
        &format!(
            "{} / {}",
            glyphs.confirm(),
            pick4(
                locale,
                "点击揭开手牌",
                "點擊揭開手牌",
                "Click to reveal hand",
                "クリックで手札を表示"
            ),
        ),
        Style::default().fg(theme.text).bg(theme.panel_bg),
    );
}

fn draw_inline_floating_banner(
    buf: &mut ratatui::buffer::Buffer,
    area: Rect,
    text: &str,
    theme: &ThemePalette,
) {
    if area.width < 20 || area.height < 6 {
        return;
    }
    let y = area.y;
    let rect = Rect::new(area.x, y, area.width, 1);
    let style = Style::default()
        .fg(theme.bg)
        .bg(theme.hero_gold)
        .add_modifier(Modifier::BOLD);
    fill_rect(buf, rect, style);
    draw_centered_text(
        buf,
        rect,
        y,
        &truncate_ellipsis(text, area.width as usize),
        style,
    );
}
