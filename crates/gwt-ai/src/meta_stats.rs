// SPDX-License-Identifier: GPL-3.0-only

//! Self-play arena statistics & meta-report aggregation (`meta_stats.rs`).
//!
//! Guards all ratios and averages against division-by-zero so outputs are strictly finite (zero `NaN`).

use std::collections::BTreeMap;

use gwt_core::{Faction, MatchOutcome, Side};
use serde::{Deserialize, Serialize};

/// Per-faction win-rate and card-advantage breakdown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FactionStats {
    pub games: u32,
    pub wins: u32,
    pub losses: u32,
    pub draws: u32,
    pub total_ca_sum: f64,
    pub total_score_diff_sum: f64,
}

impl FactionStats {
    /// Win rate in `0.0..=1.0` (`0.0` when `games == 0`).
    #[must_use]
    pub fn win_rate(&self) -> f64 {
        if self.games == 0 {
            0.0
        } else {
            f64::from(self.wins) / f64::from(self.games)
        }
    }

    /// Average final card advantage (`0.0` when `games == 0`).
    #[must_use]
    pub fn avg_ca(&self) -> f64 {
        if self.games == 0 {
            0.0
        } else {
            self.total_ca_sum / f64::from(self.games)
        }
    }

    /// Average final board score difference (`0.0` when `games == 0`).
    #[must_use]
    pub fn avg_score_diff(&self) -> f64 {
        if self.games == 0 {
            0.0
        } else {
            self.total_score_diff_sum / f64::from(self.games)
        }
    }
}

/// Summary of one completed self-play game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArenaGameSummary {
    pub seed: u32,
    pub outcome: MatchOutcome,
    pub plies: u32,
    pub rounds_played: u8,
    pub p1_faction: Faction,
    pub p2_faction: Faction,
    pub final_ca_p1: i32,
    pub final_score_diff_p1: i32,
}

/// Aggregated report across an arena self-play batch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArenaReport {
    pub games_played: u32,
    pub p1_wins: u32,
    pub p2_wins: u32,
    pub draws: u32,
    pub avg_plies: f64,
    pub avg_final_ca_p1: f64,
    pub by_faction: BTreeMap<Faction, FactionStats>,
}

impl ArenaReport {
    #[must_use]
    pub fn p1_win_rate(&self) -> f64 {
        if self.games_played == 0 {
            0.0
        } else {
            f64::from(self.p1_wins) / f64::from(self.games_played)
        }
    }

    #[must_use]
    pub fn p2_win_rate(&self) -> f64 {
        if self.games_played == 0 {
            0.0
        } else {
            f64::from(self.p2_wins) / f64::from(self.games_played)
        }
    }

    #[must_use]
    pub fn draw_rate(&self) -> f64 {
        if self.games_played == 0 {
            0.0
        } else {
            f64::from(self.draws) / f64::from(self.games_played)
        }
    }
}

/// Incrementally collects `ArenaGameSummary` entries into a NaN-free `ArenaReport`.
#[derive(Debug, Clone, Default)]
pub struct MetaStatsAccumulator {
    games_played: u32,
    p1_wins: u32,
    p2_wins: u32,
    draws: u32,
    total_plies: u64,
    total_ca_p1: i64,
    by_faction: BTreeMap<Faction, FactionStats>,
}

impl MetaStatsAccumulator {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, game: &ArenaGameSummary) {
        self.games_played += 1;
        self.total_plies += u64::from(game.plies);
        self.total_ca_p1 += i64::from(game.final_ca_p1);

        match game.outcome {
            MatchOutcome::Winner(Side::P1) => self.p1_wins += 1,
            MatchOutcome::Winner(Side::P2) => self.p2_wins += 1,
            MatchOutcome::Draw => self.draws += 1,
        }

        self.record_side(
            game.p1_faction,
            Side::P1,
            game.outcome,
            game.final_ca_p1,
            game.final_score_diff_p1,
        );
        self.record_side(
            game.p2_faction,
            Side::P2,
            game.outcome,
            -game.final_ca_p1,
            -game.final_score_diff_p1,
        );
    }

    fn record_side(
        &mut self,
        faction: Faction,
        side: Side,
        outcome: MatchOutcome,
        ca: i32,
        score_diff: i32,
    ) {
        let entry = self.by_faction.entry(faction).or_default();
        entry.games += 1;
        entry.total_ca_sum += f64::from(ca);
        entry.total_score_diff_sum += f64::from(score_diff);
        match outcome {
            MatchOutcome::Winner(w) if w == side => entry.wins += 1,
            MatchOutcome::Winner(_) => entry.losses += 1,
            MatchOutcome::Draw => entry.draws += 1,
        }
    }

    #[must_use]
    pub fn finalize(self) -> ArenaReport {
        let avg_plies = if self.games_played == 0 {
            0.0
        } else {
            self.total_plies as f64 / f64::from(self.games_played)
        };
        let avg_final_ca_p1 = if self.games_played == 0 {
            0.0
        } else {
            self.total_ca_p1 as f64 / f64::from(self.games_played)
        };

        ArenaReport {
            games_played: self.games_played,
            p1_wins: self.p1_wins,
            p2_wins: self.p2_wins,
            draws: self.draws,
            avg_plies,
            avg_final_ca_p1,
            by_faction: self.by_faction,
        }
    }
}
