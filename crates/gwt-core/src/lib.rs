// SPDX-License-Identifier: GPL-3.0-only
//! `gwt-core`: Zero-I/O deterministic Witcher 3: Wild Hunt Gwent rules engine.
//!
//! Strictly implements Complete Edition (`1.31 / 4.04`) original rules with zero homebrew,
//! zero runtime filesystem/network/audio dependencies, and strict `BotView` information isolation.

pub mod achievements;
pub mod bot_view;
pub mod cards;
pub mod career;
pub mod daily;
pub mod deck_code;
pub mod draft;
pub mod gauntlet;
pub mod gwpos;
pub mod i18n;
pub mod puzzles;
pub mod replay;
pub mod rng;
pub mod scoring;
pub mod state;
pub mod tutorial;
pub mod types;
pub mod workshop;
pub mod world;

pub use achievements::{AchievementId, AchievementTracker};
pub use bot_view::{
    BotView, BotViewLeakError, LeaderPublicState, VisibleCard, VisiblePendingEffect, VisibleRow,
    VisibleRowSlot, VisibleWeather,
};
pub use cards::{
    CANONICAL_COLLECTIBLE_UNITS, CANONICAL_LEADERS, CANONICAL_SPECIAL_AND_WEATHER,
    CANONICAL_TOKENS, CANONICAL_TOTAL_CARDS, CARD_SCHEMA_VERSION, CardAbility, CardCatalog,
    CardCatalogError, CardDef, DeckList, DeckSummary, DeckValidationError, DeckValidator,
    LeaderAbility, MAX_DECK_SPECIALS, MIN_DECK_UNITS,
};
pub use career::{
    CAREER_SCHEMA_VERSION, CareerError, CareerState, Inventory, MiraculousGuideReport,
    NpcMatchReward, TournamentProgress, TournamentRoundOutcome,
};
pub use daily::{
    DAILY_SCHEMA_VERSION, DailyChallenge, DailyDate, DailyError, DailyScore, DailySession,
};
pub use deck_code::{
    DECK_CODE_PREFIX, DeckAnalytics, DeckCodeError, MusterRisk, NAMED_DECK_SLOTS, NamedDeckSlot,
    analyze_deck, decode_deck_code, encode_deck_code,
};
pub use draft::{
    DRAFT_MAX_LOSSES, DRAFT_MAX_WINS, DRAFT_SCHEMA_VERSION, DRAFT_TOTAL_PICKS, DraftError,
    DraftMedal, DraftPhase, DraftSession, DraftStats,
};
pub use gauntlet::{GAUNTLET_SCHEMA_VERSION, GauntletSession, GauntletStats};
pub use gwpos::{GWPOS_VERSION, GWPos, GWPosError};
pub use i18n::{I18N_SCHEMA_VERSION, I18nCatalog, I18nError, Locale};
pub use puzzles::{
    PUZZLE_SCHEMA_VERSION, PuzzleCatalog, PuzzleDef, PuzzleError, PuzzleGoal, PuzzleSession,
    PuzzleStatus,
};
pub use replay::{
    REPLAY_SCHEMA_VERSION, ReplayError, ReplayMetadata, ReplayPlayer, ReplayRecord, ReplayRecorder,
    ReplaySetup, ReplayStep, state_checksum,
};
pub use rng::Mulberry32;
pub use scoring::{
    BoardStrengthSummary, CardStrengthBreakdown, RowStrengthSummary, compute_row_strengths,
    recalculate_board,
};
pub use state::{
    ActionTokenError, BoardState, EMPEROR_REVEAL_COUNT, INITIAL_GEMS, INITIAL_HAND_SIZE,
    INITIAL_MULLIGANS, LeaderUnavailableReason, MatchError, MatchEvent, MatchOutcome, MatchPhase,
    MatchState, PendingEffect, PlayerAction, PlayerState, ROW_SCORCH_THRESHOLD, RoundRecord,
    RoundWinner, RowSlot, RowState, WeatherCard,
};
pub use tutorial::{
    TUTORIAL_SCHEMA_VERSION, TutorialCatalog, TutorialError, TutorialLessonDef, TutorialSession,
    TutorialStepDef,
};
pub use types::{
    ArtStyle, CardDefId, CardInstance, CardInstanceId, CardKind, CombatRow, Expansion, Faction,
    RowSlotKind, Side, WeatherKind,
};
pub use workshop::{CustomPuzzle, WORKSHOP_SCHEMA_VERSION, WorkshopError};
pub use world::{
    MapAnchor, NpcDef, NpcDifficulty, NpcRole, RandomPoolKind, RegionDef, SettlementDef, ShopOffer,
    TournamentDef, TournamentId, TournamentRoundDef, UnlockRule, WORLD_SCHEMA_VERSION,
    WorldCatalog, WorldCatalogError,
};
