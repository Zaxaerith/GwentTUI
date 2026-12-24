// SPDX-License-Identifier: GPL-3.0-only
//! Interactive Gwent tutorial catalog and step-guided lesson session.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::cards::CardCatalog;
use crate::state::{MatchError, MatchEvent, MatchState, PlayerAction};

pub const TUTORIAL_SCHEMA_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorialStepDef {
    pub prompt_key: String,
    pub hint_key: String,
    /// Accepted player actions for this guided step; empty allows any legal action.
    #[serde(default)]
    pub expected_actions: Vec<PlayerAction>,
    /// Optional scripted opponent response executed immediately after the player's action.
    #[serde(default)]
    pub scripted_followups: Vec<PlayerAction>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorialLessonDef {
    pub id: String,
    pub chapter: u8,
    pub title_key: String,
    pub summary_key: String,
    pub initial_state: MatchState,
    pub steps: Vec<TutorialStepDef>,
}

#[derive(Debug, Error)]
pub enum TutorialError {
    #[error("invalid tutorials JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported tutorial schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("lesson is already complete")]
    AlreadyComplete,
    #[error("action does not match the guided tutorial step")]
    UnexpectedTutorialAction,
    #[error(transparent)]
    Match(#[from] MatchError),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorialCatalog {
    pub schema_version: u8,
    pub lessons: Vec<TutorialLessonDef>,
}

impl TutorialCatalog {
    pub fn from_json_str(json: &str) -> Result<Self, TutorialError> {
        let catalog: Self = serde_json::from_str(json)?;
        if catalog.schema_version != TUTORIAL_SCHEMA_VERSION {
            return Err(TutorialError::UnsupportedSchemaVersion(
                catalog.schema_version,
            ));
        }
        Ok(catalog)
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<&TutorialLessonDef> {
        self.lessons.iter().find(|l| l.id == id)
    }
}

#[derive(Clone, Debug)]
pub struct TutorialSession {
    lesson: TutorialLessonDef,
    state: MatchState,
    step_index: usize,
}

impl TutorialSession {
    pub fn new(lesson: TutorialLessonDef, catalog: &CardCatalog) -> Result<Self, TutorialError> {
        lesson.initial_state.validate(catalog)?;
        let state = lesson.initial_state.clone();
        Ok(Self {
            lesson,
            state,
            step_index: 0,
        })
    }

    #[must_use]
    pub const fn lesson(&self) -> &TutorialLessonDef {
        &self.lesson
    }

    #[must_use]
    pub const fn state(&self) -> &MatchState {
        &self.state
    }

    #[must_use]
    pub const fn step_index(&self) -> usize {
        self.step_index
    }

    #[must_use]
    pub fn is_completed(&self) -> bool {
        self.step_index >= self.lesson.steps.len()
    }

    #[must_use]
    pub fn current_step(&self) -> Option<&TutorialStepDef> {
        self.lesson.steps.get(self.step_index)
    }

    pub fn reset(&mut self) {
        self.state = self.lesson.initial_state.clone();
        self.step_index = 0;
    }

    pub fn apply_action(
        &mut self,
        action: PlayerAction,
        catalog: &CardCatalog,
    ) -> Result<Vec<MatchEvent>, TutorialError> {
        let step = self
            .lesson
            .steps
            .get(self.step_index)
            .ok_or(TutorialError::AlreadyComplete)?
            .clone();

        if !step.expected_actions.is_empty() && !step.expected_actions.contains(&action) {
            return Err(TutorialError::UnexpectedTutorialAction);
        }

        let mut events = self.state.apply_action(action, catalog)?;
        for followup in step.scripted_followups {
            let sub_events = self.state.apply_action(followup, catalog)?;
            events.extend(sub_events);
        }
        self.step_index += 1;
        Ok(events)
    }
}
