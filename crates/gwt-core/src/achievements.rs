// SPDX-License-Identifier: GPL-3.0-only
//! Achievement definitions and deterministic unlock evaluation for matches and career milestones.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::cards::CardCatalog;
use crate::career::CareerState;
use crate::state::{MatchEvent, MatchOutcome, MatchPhase, MatchState};
use crate::types::{Faction, Side};
use crate::world::{TournamentId, WorldCatalog};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AchievementId {
    FirstVictory,
    CleanSweep,
    Overkill100,
    Overkill187,
    ScorchMaster,
    SpyNetwork,
    MusterWave,
    BearAwakening,
    WhiteFlameNullifier,
    CardCollector,
    PassifloraChampion,
    BeauclairChampion,
    ContinentLegend,
    PuzzleMaster,
    DailyChallenger,
}

impl AchievementId {
    pub const ALL: [Self; 15] = [
        Self::FirstVictory,
        Self::CleanSweep,
        Self::Overkill100,
        Self::Overkill187,
        Self::ScorchMaster,
        Self::SpyNetwork,
        Self::MusterWave,
        Self::BearAwakening,
        Self::WhiteFlameNullifier,
        Self::CardCollector,
        Self::PassifloraChampion,
        Self::BeauclairChampion,
        Self::ContinentLegend,
        Self::PuzzleMaster,
        Self::DailyChallenger,
    ];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementTracker {
    pub unlocked: BTreeSet<AchievementId>,
    pub puzzles_solved: u16,
    pub dailies_won: u16,
}

impl AchievementTracker {
    pub fn unlock(&mut self, id: AchievementId) -> bool {
        self.unlocked.insert(id)
    }

    #[must_use]
    pub fn is_unlocked(&self, id: AchievementId) -> bool {
        self.unlocked.contains(&id)
    }

    /// Evaluates match events & final state for `player_side`, returning newly unlocked IDs.
    pub fn evaluate_match(
        &mut self,
        player_side: Side,
        state: &MatchState,
        events: &[MatchEvent],
    ) -> Vec<AchievementId> {
        let mut newly = Vec::new();
        let mut grant = |tracker: &mut Self, id: AchievementId| {
            if tracker.unlock(id) {
                newly.push(id);
            }
        };

        let mut spies_played = 0usize;
        for event in events {
            match event {
                MatchEvent::ScorchDestroyed { targets } if targets.len() >= 3 => {
                    grant(self, AchievementId::ScorchMaster);
                }
                MatchEvent::SpyDeployed { actor, .. } if *actor == player_side => {
                    spies_played += 1;
                    if spies_played >= 3 {
                        grant(self, AchievementId::SpyNetwork);
                    }
                }
                MatchEvent::MusterTriggered { side, pulled, .. }
                    if *side == player_side && pulled.len() >= 2 =>
                {
                    grant(self, AchievementId::MusterWave);
                }
                MatchEvent::BerserkerTransformed { side, .. } if *side == player_side => {
                    grant(self, AchievementId::BearAwakening);
                }
                _ => {}
            }
        }

        for rec in &state.round_history {
            let my_score = match player_side {
                Side::P1 => rec.score_p1,
                Side::P2 => rec.score_p2,
            };
            if my_score >= 100 {
                grant(self, AchievementId::Overkill100);
            }
            if my_score >= 187 {
                grant(self, AchievementId::Overkill187);
            }
        }

        if let MatchPhase::Finished(MatchOutcome::Winner(winner)) = state.phase
            && winner == player_side
        {
            grant(self, AchievementId::FirstVictory);
            if state.player(player_side).gems == 2 {
                grant(self, AchievementId::CleanSweep);
            }
            if state.player(player_side.opponent()).leader_disabled
                && state.player(player_side).faction == Faction::Nilfgaard
            {
                grant(self, AchievementId::WhiteFlameNullifier);
            }
        }

        newly
    }

    /// Evaluates persistent career progress, returning newly unlocked achievement IDs.
    pub fn evaluate_career(
        &mut self,
        career: &CareerState,
        catalog: &CardCatalog,
        world: &WorldCatalog,
    ) -> Vec<AchievementId> {
        let mut newly = Vec::new();
        let mut grant = |tracker: &mut Self, id: AchievementId| {
            if tracker.unlock(id) {
                newly.push(id);
            }
        };

        if career
            .tournaments
            .get(&TournamentId::PassifloraHighStakes)
            .is_some_and(|t| t.completed)
        {
            grant(self, AchievementId::PassifloraChampion);
        }
        if career
            .tournaments
            .get(&TournamentId::BeauclairTournament)
            .is_some_and(|t| t.completed)
        {
            grant(self, AchievementId::BeauclairChampion);
        }

        let report = career.miraculous_guide(catalog, world);
        if report.total_collectible > 0 && report.total_missing_collectible == 0 {
            grant(self, AchievementId::CardCollector);
        }

        let total_npcs = world.all_npcs().len();
        if total_npcs > 0 && career.defeated_npcs.len() >= total_npcs {
            grant(self, AchievementId::ContinentLegend);
        }

        newly
    }

    pub fn record_puzzle_solved(&mut self, total_puzzles: u16) -> Vec<AchievementId> {
        self.puzzles_solved = self.puzzles_solved.saturating_add(1);
        let mut newly = Vec::new();
        if total_puzzles > 0
            && self.puzzles_solved >= total_puzzles
            && self.unlock(AchievementId::PuzzleMaster)
        {
            newly.push(AchievementId::PuzzleMaster);
        }
        newly
    }

    pub fn record_daily_won(&mut self) -> Vec<AchievementId> {
        self.dailies_won = self.dailies_won.saturating_add(1);
        let mut newly = Vec::new();
        if self.unlock(AchievementId::DailyChallenger) {
            newly.push(AchievementId::DailyChallenger);
        }
        newly
    }
}
