// SPDX-License-Identifier: GPL-3.0-only
//! Deterministic Witcher 3 Gwent match state, 11-variant LIFO `PendingEffect` stack,
//! all 22 leaders, all 5 faction passives, and strict 8-step round-end resolution.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bot_view::BotView;
use crate::cards::{CardCatalog, DeckList, LeaderAbility};
use crate::rng::Mulberry32;
use crate::scoring::{BoardStrengthSummary, recalculate_board};
use crate::types::{
    CardDefId, CardInstance, CardInstanceId, CardKind, CombatRow, Faction, RowSlotKind, Side,
    WeatherKind,
};

pub const INITIAL_HAND_SIZE: usize = 10;
pub const INITIAL_MULLIGANS: u8 = 2;
pub const INITIAL_GEMS: u8 = 2;
pub const ROW_SCORCH_THRESHOLD: u32 = 10;
pub const EMPEROR_REVEAL_COUNT: usize = 3;

/// Active weather card lying in the shared weather zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeatherCard {
    pub instance: CardInstance,
    pub owner: Side,
    pub kind: WeatherKind,
}

/// Occupant of a combat row's single special slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowSlot {
    Card {
        instance: CardInstance,
        slot_kind: RowSlotKind,
    },
    LeaderHorn,
}

impl RowSlot {
    #[must_use]
    pub const fn kind(&self) -> RowSlotKind {
        match self {
            Self::Card { slot_kind, .. } => *slot_kind,
            Self::LeaderHorn => RowSlotKind::Horn,
        }
    }
}

/// One combat row (Close / Ranged / Siege) on one player's side.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowState {
    pub slot: Option<RowSlot>,
    pub units: Vec<CardInstance>,
}

/// Shared 6-row battlefield and weather zone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardState {
    pub rows: [[RowState; 3]; 2],
    pub weather: Vec<WeatherCard>,
}

impl BoardState {
    #[must_use]
    pub fn row(&self, side: Side, row: CombatRow) -> &RowState {
        &self.rows[side.index()][row.index()]
    }

    pub fn row_mut(&mut self, side: Side, row: CombatRow) -> &mut RowState {
        &mut self.rows[side.index()][row.index()]
    }

    #[must_use]
    pub fn is_row_weathered(&self, row: CombatRow) -> bool {
        self.weather.iter().any(|w| w.kind.affects_row(row))
    }

    /// True if `row` on `side` has a `Mardroeme` special card in its slot OR a unit with
    /// `UnitMardroeme` (Ermion) on that row.
    #[must_use]
    pub fn has_mardroeme(&self, side: Side, row: CombatRow, catalog: &CardCatalog) -> bool {
        let row_state = self.row(side, row);
        if row_state
            .slot
            .as_ref()
            .is_some_and(|slot| slot.kind() == RowSlotKind::Mardroeme)
        {
            return true;
        }
        row_state.units.iter().any(|inst| {
            catalog
                .get(inst.def_id)
                .is_some_and(|def| def.has_unit_mardroeme())
        })
    }
}

/// Per-player match state (private zones strictly excluded from opponent's `BotView`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
    pub faction: Faction,
    pub leader: CardDefId,
    pub leader_ability: LeaderAbility,
    pub leader_used: bool,
    pub leader_disabled: bool,
    pub gems: u8,
    pub passed: bool,
    pub hand: Vec<CardInstance>,
    pub deck: Vec<CardInstance>,
    pub graveyard: Vec<CardInstance>,
    /// Avenger tokens queued from round-end cleanup or hand discard (`Cow` / `Kambi`).
    pub pending_next_round_spawns: Vec<CardDefId>,
    /// Opponent hand cards legally observed by THIS player (Emhyr reveal, decoyed/stolen cards).
    pub known_opponent_hand: Vec<CardInstance>,
}

impl PlayerState {
    fn forget_known_opponent_card(&mut self, instance_id: CardInstanceId) {
        self.known_opponent_hand
            .retain(|card| card.id != instance_id);
    }

    fn record_known_opponent_card(&mut self, card: CardInstance) {
        if !self.known_opponent_hand.iter().any(|c| c.id == card.id) {
            self.known_opponent_hand.push(card);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundWinner {
    P1,
    P2,
    Draw,
}

impl RoundWinner {
    #[must_use]
    pub const fn side(self) -> Option<Side> {
        match self {
            Self::P1 => Some(Side::P1),
            Self::P2 => Some(Side::P2),
            Self::Draw => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundRecord {
    pub round: u8,
    pub score_p1: u32,
    pub score_p2: u32,
    pub winner: RoundWinner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchOutcome {
    Winner(Side),
    Draw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchPhase {
    Setup,
    Playing,
    Finished(MatchOutcome),
}

/// Machine-readable reason why a leader ability cannot be activated right now (`docs/02 R12`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaderUnavailableReason {
    AlreadyUsed,
    DisabledByWhiteFlame,
    PassiveAbility,
    NotYourTurn,
    PendingChoiceActive,
    MatchNotInPlay,
    NoMatchingWeatherInDeck,
    NoWeatherToClear,
    RowAlreadyHasHorn,
    RowSlotOccupiedByMardroeme,
    EnemyRowBelowTen,
    EnemyRowOnlyHeroes,
    NoAgileGain,
    OpponentHandEmpty,
    NoValidGraveyardUnit,
    InsufficientHandOrDeckForDestroyer,
    BothGraveyardsEmpty,
}

/// Explicit 11-variant LIFO nested interaction stack (`ADR-006`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PendingEffect {
    ScoiaTaelFirstTurn {
        chooser: Side,
    },
    Mulligan {
        side: Side,
        remaining: u8,
        replaced_ids: Vec<CardInstanceId>,
    },
    ChooseAgileRow {
        side: Side,
        card: CardInstance,
        trigger_abilities: bool,
        end_turn_on_complete: bool,
    },
    ChooseRowSlot {
        side: Side,
        card: CardInstance,
        slot_kind: RowSlotKind,
    },
    ChooseDecoyTarget {
        side: Side,
        decoy_card: CardInstance,
    },
    ChooseMedicTarget {
        side: Side,
        chain_depth: u8,
    },
    ChooseGraveyardToHand {
        side: Side,
        source_side: Side,
    },
    ChooseDiscardCards {
        side: Side,
        remaining: u8,
        then_draw_from_deck: bool,
    },
    ChooseDeckCard {
        side: Side,
    },
    ChooseDeckWeather {
        side: Side,
    },
    AcknowledgeRevealedHand {
        side: Side,
        revealed: Vec<CardInstance>,
    },
}

impl PendingEffect {
    #[must_use]
    pub const fn actor(&self) -> Side {
        match self {
            Self::ScoiaTaelFirstTurn { chooser } => *chooser,
            Self::Mulligan { side, .. }
            | Self::ChooseAgileRow { side, .. }
            | Self::ChooseRowSlot { side, .. }
            | Self::ChooseDecoyTarget { side, .. }
            | Self::ChooseMedicTarget { side, .. }
            | Self::ChooseGraveyardToHand { side, .. }
            | Self::ChooseDiscardCards { side, .. }
            | Self::ChooseDeckCard { side }
            | Self::ChooseDeckWeather { side }
            | Self::AcknowledgeRevealedHand { side, .. } => *side,
        }
    }
}

/// Complete player action set with GWI v1 zero-based token round-tripping (`docs/07 §2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerAction {
    PlayCard {
        hand_index: usize,
        row: Option<CombatRow>,
    },
    UseLeader,
    Pass,
    MulliganCard {
        hand_index: usize,
    },
    FinishMulligan,
    PickRow {
        row: CombatRow,
    },
    PickBoardTarget {
        owner: Side,
        row: CombatRow,
        slot: usize,
    },
    PickGraveyard {
        index: usize,
    },
    PickDeck {
        def_id: CardDefId,
    },
    PickDiscard {
        hand_index: usize,
    },
    ChooseFirstTurn {
        starter: Side,
    },
    Acknowledge,
}

#[derive(Debug, Error)]
pub enum ActionTokenError {
    #[error("invalid action token '{0}'")]
    Invalid(String),
}

impl PlayerAction {
    /// Serializes this action into the GWI v1 token grammar (`docs/07 §2`).
    #[must_use]
    pub fn to_token(&self, actor: Side) -> String {
        match *self {
            Self::PlayCard {
                hand_index,
                row: None,
            } => format!("play:{hand_index}"),
            Self::PlayCard {
                hand_index,
                row: Some(row),
            } => format!("play:{hand_index}:row:{}", row.token()),
            Self::UseLeader => "leader".to_string(),
            Self::Pass => "pass".to_string(),
            Self::MulliganCard { hand_index } => format!("mulligan:{hand_index}"),
            Self::FinishMulligan => "mulligan:done".to_string(),
            Self::PickRow { row } => format!("pick:row:{}", row.token()),
            Self::PickBoardTarget { owner, row, slot } => {
                let rel = if owner == actor { "me" } else { "opp" };
                format!("pick:board:{rel}:{}:{slot}", row.token())
            }
            Self::PickGraveyard { index } => format!("pick:grave:{index}"),
            Self::PickDeck { def_id } => format!("pick:deck:{}", def_id.0),
            Self::PickDiscard { hand_index } => format!("pick:discard:{hand_index}"),
            Self::ChooseFirstTurn { starter } => {
                let rel = if starter == actor { "me" } else { "opp" };
                format!("first:{rel}")
            }
            Self::Acknowledge => "ack".to_string(),
        }
    }

    /// Parses a GWI v1 token relative to `actor`.
    pub fn from_token(token: &str, actor: Side) -> Result<Self, ActionTokenError> {
        let err = || ActionTokenError::Invalid(token.to_string());
        let parts: Vec<&str> = token.trim().split(':').collect();
        match parts.as_slice() {
            ["leader"] => Ok(Self::UseLeader),
            ["pass"] => Ok(Self::Pass),
            ["ack"] => Ok(Self::Acknowledge),
            ["mulligan", "done"] => Ok(Self::FinishMulligan),
            ["mulligan", idx] => Ok(Self::MulliganCard {
                hand_index: idx.parse().map_err(|_| err())?,
            }),
            ["play", idx] => Ok(Self::PlayCard {
                hand_index: idx.parse().map_err(|_| err())?,
                row: None,
            }),
            ["play", idx, "row", row] => Ok(Self::PlayCard {
                hand_index: idx.parse().map_err(|_| err())?,
                row: Some(CombatRow::from_token(row).ok_or_else(err)?),
            }),
            ["pick", "row", row] => Ok(Self::PickRow {
                row: CombatRow::from_token(row).ok_or_else(err)?,
            }),
            ["pick", "board", rel, row, slot] => {
                let owner = match *rel {
                    "me" => actor,
                    "opp" => actor.opponent(),
                    _ => return Err(err()),
                };
                Ok(Self::PickBoardTarget {
                    owner,
                    row: CombatRow::from_token(row).ok_or_else(err)?,
                    slot: slot.parse().map_err(|_| err())?,
                })
            }
            ["pick", "grave", idx] => Ok(Self::PickGraveyard {
                index: idx.parse().map_err(|_| err())?,
            }),
            ["pick", "deck", id] => Ok(Self::PickDeck {
                def_id: CardDefId(id.parse().map_err(|_| err())?),
            }),
            ["pick", "discard", idx] => Ok(Self::PickDiscard {
                hand_index: idx.parse().map_err(|_| err())?,
            }),
            ["first", rel] => {
                let starter = match *rel {
                    "me" => actor,
                    "opp" => actor.opponent(),
                    _ => return Err(err()),
                };
                Ok(Self::ChooseFirstTurn { starter })
            }
            _ => Err(err()),
        }
    }
}

/// Structured event log emitted by `MatchState::apply_action` for TUI Presenter and achievements.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum MatchEvent {
    FirstTurnChosen {
        chooser: Side,
        starter: Side,
    },
    MulliganRedrawn {
        side: Side,
        hand_index: usize,
        replaced: CardDefId,
        drawn: CardDefId,
    },
    MulliganFinished {
        side: Side,
    },
    CardPlayed {
        side: Side,
        card: CardDefId,
        row: Option<CombatRow>,
    },
    SpyDeployed {
        actor: Side,
        card: CardDefId,
        target_side: Side,
        row: CombatRow,
        drawn: usize,
    },
    MusterTriggered {
        side: Side,
        caller: CardDefId,
        pulled: Vec<CardDefId>,
    },
    MedicRevived {
        side: Side,
        card: CardDefId,
        random: bool,
    },
    DecoySwapped {
        side: Side,
        returned_card: CardDefId,
        row: CombatRow,
    },
    WeatherApplied {
        side: Side,
        kind: WeatherKind,
    },
    WeatherCleared {
        side: Side,
    },
    RowSlotPlaced {
        side: Side,
        row: CombatRow,
        slot_kind: RowSlotKind,
        from_leader: bool,
    },
    ScorchDestroyed {
        targets: Vec<(Side, CombatRow, CardDefId)>,
    },
    AvengerSpawned {
        side: Side,
        token: CardDefId,
        immediate: bool,
    },
    BerserkerTransformed {
        side: Side,
        row: CombatRow,
        from: CardDefId,
        to: CardDefId,
    },
    LeaderActivated {
        side: Side,
        ability: LeaderAbility,
    },
    AgileMoved {
        side: Side,
        card: CardDefId,
        from: CombatRow,
        to: CombatRow,
    },
    CardsDiscarded {
        side: Side,
        card: CardDefId,
    },
    CardDrawn {
        side: Side,
        count: usize,
    },
    HandRevealed {
        viewer: Side,
        count: usize,
    },
    GraveyardsShuffledIntoDecks,
    Passed {
        side: Side,
    },
    AutoPassed {
        side: Side,
    },
    RoundEnded {
        record: RoundRecord,
    },
    MonstersKeptUnit {
        side: Side,
        row: CombatRow,
        card: CardDefId,
    },
    NorthernRealmsDraw {
        side: Side,
    },
    SkelligeRevived {
        side: Side,
        cards: Vec<CardDefId>,
    },
    MatchFinished {
        outcome: MatchOutcome,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Error, Serialize, Deserialize)]
pub enum MatchError {
    #[error("match is already finished")]
    MatchFinished,
    #[error("unknown card definition {0}")]
    UnknownCard(CardDefId),
    #[error("card {0} is not a leader")]
    InvalidLeader(CardDefId),
    #[error("illegal action in current state: {0}")]
    IllegalAction(String),
    #[error("leader ability unavailable: {0:?}")]
    LeaderUnavailable(LeaderUnavailableReason),
    #[error("invalid state invariant: {0}")]
    InvalidState(String),
}

/// Authoritative deterministic Witcher 3 Gwent match state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchState {
    pub phase: MatchPhase,
    pub round: u8,
    pub active_side: Side,
    pub round_starter: Side,
    pub players: [PlayerState; 2],
    pub board: BoardState,
    pub pending_stack: Vec<PendingEffect>,
    pub round_history: Vec<RoundRecord>,
    pub rng: Mulberry32,
    pub next_instance_id: u32,
    pub ply: u32,
}

impl MatchState {
    /// Initializes a full match from two decks and a deterministic seed.
    ///
    /// Follows `SPEC_CORE §4.1`:
    /// 1. Shuffle both decks with `Mulberry32(seed)`.
    /// 2. Apply `Emhyr: The White Flame` leader cancellation (both cancelled on mirror).
    /// 3. Deal 10 cards (11 if `Francesca: Daisy of the Valley` and not cancelled).
    /// 4. Single Scoia'tael pushes `ScoiaTaelFirstTurn`; mirror/none coin-flips starter.
    /// 5. Push P1 & P2 `Mulligan` (up to 2 redraws each, LIFO stack).
    pub fn new(catalog: &CardCatalog, decks: [DeckList; 2], seed: u32) -> Result<Self, MatchError> {
        let mut rng = Mulberry32::new(seed);
        let mut next_id = 1u32;

        let build_player = |deck: &DeckList,
                            rng: &mut Mulberry32,
                            next_id: &mut u32|
         -> Result<PlayerState, MatchError> {
            let leader_def = catalog
                .get(deck.leader)
                .ok_or(MatchError::UnknownCard(deck.leader))?;
            let leader_ability = leader_def
                .leader_ability()
                .ok_or(MatchError::InvalidLeader(deck.leader))?;

            let mut deck_instances = Vec::with_capacity(deck.cards.len());
            for &card_id in &deck.cards {
                if catalog.get(card_id).is_none() {
                    return Err(MatchError::UnknownCard(card_id));
                }
                deck_instances.push(CardInstance {
                    id: CardInstanceId(*next_id),
                    def_id: card_id,
                });
                *next_id += 1;
            }
            rng.shuffle(&mut deck_instances);

            Ok(PlayerState {
                faction: deck.faction,
                leader: deck.leader,
                leader_ability,
                leader_used: false,
                leader_disabled: false,
                gems: INITIAL_GEMS,
                passed: false,
                hand: Vec::new(),
                deck: deck_instances,
                graveyard: Vec::new(),
                pending_next_round_spawns: Vec::new(),
                known_opponent_hand: Vec::new(),
            })
        };

        let mut p1 = build_player(&decks[0], &mut rng, &mut next_id)?;
        let mut p2 = build_player(&decks[1], &mut rng, &mut next_id)?;

        // Emhyr: The White Flame cancels opponent's leader ability (including passive ones)
        let p1_white_flame = p1.leader_ability == LeaderAbility::EmhyrTheWhiteFlame;
        let p2_white_flame = p2.leader_ability == LeaderAbility::EmhyrTheWhiteFlame;
        if p1_white_flame {
            p2.leader_disabled = true;
        }
        if p2_white_flame {
            p1.leader_disabled = true;
        }

        // Deal initial hands (10, or 11 for uncancelled Francesca: Daisy of the Valley)
        for p in [&mut p1, &mut p2] {
            let extra = usize::from(
                p.leader_ability == LeaderAbility::FrancescaDaisyOfTheValley && !p.leader_disabled,
            );
            let draw_n = (INITIAL_HAND_SIZE + extra).min(p.deck.len());
            p.hand.extend(p.deck.drain(..draw_n));
        }

        // Single Scoia'tael decides first turn; mirror or none uses coin flip
        let p1_st = p1.faction == Faction::ScoiaTael;
        let p2_st = p2.faction == Faction::ScoiaTael;
        let (round_starter, scoia_chooser) = match (p1_st, p2_st) {
            (true, false) => (Side::P1, Some(Side::P1)),
            (false, true) => (Side::P2, Some(Side::P2)),
            _ => (if rng.next_bool() { Side::P1 } else { Side::P2 }, None),
        };

        // LIFO stack: popped top-down -> ScoiaTaelFirstTurn -> Mulligan(P1) -> Mulligan(P2)
        let mut pending_stack = Vec::with_capacity(3);
        pending_stack.push(PendingEffect::Mulligan {
            side: Side::P2,
            remaining: INITIAL_MULLIGANS,
            replaced_ids: Vec::new(),
        });
        pending_stack.push(PendingEffect::Mulligan {
            side: Side::P1,
            remaining: INITIAL_MULLIGANS,
            replaced_ids: Vec::new(),
        });
        if let Some(chooser) = scoia_chooser {
            pending_stack.push(PendingEffect::ScoiaTaelFirstTurn { chooser });
        }

        let active_side = pending_stack
            .last()
            .map_or(round_starter, PendingEffect::actor);

        Ok(Self {
            phase: MatchPhase::Setup,
            round: 1,
            active_side,
            round_starter,
            players: [p1, p2],
            board: BoardState::default(),
            pending_stack,
            round_history: Vec::new(),
            rng,
            next_instance_id: next_id,
            ply: 0,
        })
    }

    /// Constructs a clean `MatchPhase::Playing` sandbox state (for puzzles, tutorials, and differential tests).
    pub fn new_sandbox(
        catalog: &CardCatalog,
        factions: [Faction; 2],
        leaders: [CardDefId; 2],
        starter: Side,
        seed: u32,
    ) -> Result<Self, MatchError> {
        let l1 = catalog
            .get(leaders[0])
            .ok_or(MatchError::UnknownCard(leaders[0]))?
            .leader_ability()
            .ok_or(MatchError::InvalidLeader(leaders[0]))?;
        let l2 = catalog
            .get(leaders[1])
            .ok_or(MatchError::UnknownCard(leaders[1]))?
            .leader_ability()
            .ok_or(MatchError::InvalidLeader(leaders[1]))?;

        let make_player = |faction, leader, leader_ability, leader_disabled| PlayerState {
            faction,
            leader,
            leader_ability,
            leader_used: false,
            leader_disabled,
            gems: INITIAL_GEMS,
            passed: false,
            hand: Vec::new(),
            deck: Vec::new(),
            graveyard: Vec::new(),
            pending_next_round_spawns: Vec::new(),
            known_opponent_hand: Vec::new(),
        };

        let p1_disabled = l2 == LeaderAbility::EmhyrTheWhiteFlame;
        let p2_disabled = l1 == LeaderAbility::EmhyrTheWhiteFlame;

        Ok(Self {
            phase: MatchPhase::Playing,
            round: 1,
            active_side: starter,
            round_starter: starter,
            players: [
                make_player(factions[0], leaders[0], l1, p1_disabled),
                make_player(factions[1], leaders[1], l2, p2_disabled),
            ],
            board: BoardState::default(),
            pending_stack: Vec::new(),
            round_history: Vec::new(),
            rng: Mulberry32::new(seed),
            next_instance_id: 1,
            ply: 0,
        })
    }

    /// Allocates a unique runtime `CardInstance` for sandbox/puzzle setup or token spawning.
    pub fn alloc_instance(&mut self, def_id: CardDefId) -> CardInstance {
        let id = CardInstanceId(self.next_instance_id);
        self.next_instance_id = self.next_instance_id.wrapping_add(1).max(1);
        CardInstance { id, def_id }
    }

    #[must_use]
    pub fn player(&self, side: Side) -> &PlayerState {
        &self.players[side.index()]
    }

    pub fn player_mut(&mut self, side: Side) -> &mut PlayerState {
        &mut self.players[side.index()]
    }

    /// Side currently required to submit the next action.
    #[must_use]
    pub fn current_actor(&self) -> Side {
        self.pending_stack
            .last()
            .map_or(self.active_side, PendingEffect::actor)
    }

    /// True if `Eredin: The Treacherous` is active on either side and not disabled.
    #[must_use]
    pub fn is_treacherous_active(&self) -> bool {
        self.players
            .iter()
            .any(|p| p.leader_ability == LeaderAbility::EredinTheTreacherous && !p.leader_disabled)
    }

    /// True if `Emhyr: Invader of the North` is active on either side and not disabled.
    #[must_use]
    pub fn is_invader_active(&self) -> bool {
        self.players.iter().any(|p| {
            p.leader_ability == LeaderAbility::EmhyrInvaderOfTheNorth && !p.leader_disabled
        })
    }

    /// True if `side` has an active, uncancelled `King Bran`.
    #[must_use]
    pub fn is_king_bran_active(&self, side: Side) -> bool {
        let p = self.player(side);
        p.leader_ability == LeaderAbility::KingBran && !p.leader_disabled
    }

    /// Computes live board strengths via the pure 6-step pipeline.
    #[must_use]
    pub fn scores(&self, catalog: &CardCatalog) -> BoardStrengthSummary {
        recalculate_board(self, catalog)
    }

    /// Projects a zero-leak `BotView` for `side`.
    #[must_use]
    pub fn bot_view(&self, side: Side, catalog: &CardCatalog) -> BotView {
        BotView::from_match_state(self, side, catalog)
    }

    /// Validates structural invariants (used when loading `GWPos::Full` or custom puzzles).
    pub fn validate(&self, catalog: &CardCatalog) -> Result<(), MatchError> {
        if self.round == 0 || self.round > 3 {
            return Err(MatchError::InvalidState(format!(
                "invalid round number {}",
                self.round
            )));
        }
        let mut seen_ids = BTreeSet::new();
        for side in Side::ALL {
            let p = self.player(side);
            if catalog.get(p.leader).is_none() {
                return Err(MatchError::UnknownCard(p.leader));
            }
            if p.gems > INITIAL_GEMS {
                return Err(MatchError::InvalidState("gems exceed 2".into()));
            }
            for card in p.hand.iter().chain(&p.deck).chain(&p.graveyard) {
                if catalog.get(card.def_id).is_none() {
                    return Err(MatchError::UnknownCard(card.def_id));
                }
                if !seen_ids.insert(card.id) {
                    return Err(MatchError::InvalidState(format!(
                        "duplicate instance id {}",
                        card.id
                    )));
                }
            }
            for row in CombatRow::ALL {
                let rs = self.board.row(side, row);
                if let Some(RowSlot::Card { instance, .. }) = rs.slot {
                    if catalog.get(instance.def_id).is_none() {
                        return Err(MatchError::UnknownCard(instance.def_id));
                    }
                    if !seen_ids.insert(instance.id) {
                        return Err(MatchError::InvalidState(format!(
                            "duplicate slot instance id {}",
                            instance.id
                        )));
                    }
                }
                for card in &rs.units {
                    if catalog.get(card.def_id).is_none() {
                        return Err(MatchError::UnknownCard(card.def_id));
                    }
                    if !seen_ids.insert(card.id) {
                        return Err(MatchError::InvalidState(format!(
                            "duplicate board instance id {}",
                            card.id
                        )));
                    }
                }
            }
        }
        for weather in &self.board.weather {
            if catalog.get(weather.instance.def_id).is_none() {
                return Err(MatchError::UnknownCard(weather.instance.def_id));
            }
            if !seen_ids.insert(weather.instance.id) {
                return Err(MatchError::InvalidState(format!(
                    "duplicate weather instance id {}",
                    weather.instance.id
                )));
            }
        }
        Ok(())
    }

    /// Returns `None` if `side` can legally activate its leader ability right now, or `Some(reason)`.
    #[must_use]
    pub fn leader_unavailable_reason(
        &self,
        side: Side,
        catalog: &CardCatalog,
    ) -> Option<LeaderUnavailableReason> {
        if self.phase != MatchPhase::Playing {
            return Some(LeaderUnavailableReason::MatchNotInPlay);
        }
        if !self.pending_stack.is_empty() {
            return Some(LeaderUnavailableReason::PendingChoiceActive);
        }
        if self.active_side != side || self.player(side).passed {
            return Some(LeaderUnavailableReason::NotYourTurn);
        }
        self.leader_target_unavailable_reason(side, catalog)
    }

    /// Checks whether `side`'s leader ability itself is usable on the current board (ignoring turn check,
    /// used both for `leader_unavailable_reason` and auto-pass checks).
    #[must_use]
    fn leader_target_unavailable_reason(
        &self,
        side: Side,
        catalog: &CardCatalog,
    ) -> Option<LeaderUnavailableReason> {
        let me = self.player(side);
        let opp = self.player(side.opponent());

        if me.leader_disabled {
            return Some(LeaderUnavailableReason::DisabledByWhiteFlame);
        }
        if me.leader_ability.is_passive() {
            return Some(LeaderUnavailableReason::PassiveAbility);
        }
        if me.leader_used {
            return Some(LeaderUnavailableReason::AlreadyUsed);
        }

        if let Some(weather_kind) = me.leader_ability.fixed_deck_weather() {
            let has_card = me.deck.iter().any(|c| {
                catalog
                    .get(c.def_id)
                    .is_some_and(|def| def.weather_kind() == Some(weather_kind))
            });
            return if has_card {
                None
            } else {
                Some(LeaderUnavailableReason::NoMatchingWeatherInDeck)
            };
        }

        if let Some(row) = me.leader_ability.horn_row() {
            return match self.board.row(side, row).slot {
                None => None,
                Some(slot) if slot.kind() == RowSlotKind::Horn => {
                    Some(LeaderUnavailableReason::RowAlreadyHasHorn)
                }
                Some(_) => Some(LeaderUnavailableReason::RowSlotOccupiedByMardroeme),
            };
        }

        if let Some(row) = me.leader_ability.scorch_row() {
            let summary = self.scores(catalog);
            let opp_row = summary.row(side.opponent(), row);
            if opp_row.total < ROW_SCORCH_THRESHOLD {
                return Some(LeaderUnavailableReason::EnemyRowBelowTen);
            }
            let has_non_hero = opp_row.cards.iter().any(|c| !c.is_hero && !c.is_decoy);
            return if has_non_hero {
                None
            } else {
                Some(LeaderUnavailableReason::EnemyRowOnlyHeroes)
            };
        }

        match me.leader_ability {
            LeaderAbility::FoltestLordCommander => {
                if self.board.weather.is_empty() {
                    Some(LeaderUnavailableReason::NoWeatherToClear)
                } else {
                    None
                }
            }
            LeaderAbility::EmhyrEmperorOfNilfgaard => {
                if opp.hand.is_empty() {
                    Some(LeaderUnavailableReason::OpponentHandEmpty)
                } else {
                    None
                }
            }
            LeaderAbility::EmhyrTheRelentless => {
                if self
                    .medic_candidate_indices(side.opponent(), catalog)
                    .is_empty()
                {
                    Some(LeaderUnavailableReason::NoValidGraveyardUnit)
                } else {
                    None
                }
            }
            LeaderAbility::EredinBringerOfDeath => {
                if self.medic_candidate_indices(side, catalog).is_empty() {
                    Some(LeaderUnavailableReason::NoValidGraveyardUnit)
                } else {
                    None
                }
            }
            LeaderAbility::EredinDestroyerOfWorlds => {
                if me.hand.len() >= 2 && !me.deck.is_empty() {
                    None
                } else {
                    Some(LeaderUnavailableReason::InsufficientHandOrDeckForDestroyer)
                }
            }
            LeaderAbility::EredinKingOfTheWildHunt => {
                let has_weather = me.deck.iter().any(|c| {
                    catalog
                        .get(c.def_id)
                        .is_some_and(|def| def.weather_kind().is_some())
                });
                if has_weather {
                    None
                } else {
                    Some(LeaderUnavailableReason::NoMatchingWeatherInDeck)
                }
            }
            LeaderAbility::FrancescaHopeOfTheAenSeidhe => {
                let mut probe = self.clone();
                if probe.optimize_agile(side, catalog).is_empty() {
                    Some(LeaderUnavailableReason::NoAgileGain)
                } else {
                    None
                }
            }
            LeaderAbility::CrachAnCraite => {
                if me.graveyard.is_empty() && opp.graveyard.is_empty() {
                    Some(LeaderUnavailableReason::BothGraveyardsEmpty)
                } else {
                    None
                }
            }
            _ => Some(LeaderUnavailableReason::PassiveAbility),
        }
    }

    /// True if `side` has at least one legal `Decoy` target on their own board.
    #[must_use]
    pub fn has_decoy_target(&self, side: Side, catalog: &CardCatalog) -> bool {
        CombatRow::ALL.iter().any(|&row| {
            self.board.row(side, row).units.iter().any(|inst| {
                catalog
                    .get(inst.def_id)
                    .is_some_and(|def| def.is_decoy_target())
            })
        })
    }

    /// Indices in `side`'s graveyard eligible for Medic / Relentless / Bringer of Death.
    #[must_use]
    pub fn medic_candidate_indices(&self, side: Side, catalog: &CardCatalog) -> Vec<usize> {
        self.player(side)
            .graveyard
            .iter()
            .enumerate()
            .filter_map(|(idx, inst)| {
                catalog
                    .get(inst.def_id)
                    .filter(|def| def.is_medic_candidate())
                    .map(|_| idx)
            })
            .collect()
    }

    /// True if `side` has no playable cards in hand and no usable leader right now.
    #[must_use]
    fn is_out_of_plays(&self, side: Side, catalog: &CardCatalog) -> bool {
        let me = self.player(side);
        me.hand.is_empty()
            && self
                .leader_target_unavailable_reason(side, catalog)
                .is_some()
    }

    /// Deterministic list of all legal actions for `current_actor()`.
    #[must_use]
    pub fn legal_actions(&self, catalog: &CardCatalog) -> Vec<PlayerAction> {
        if matches!(self.phase, MatchPhase::Finished(_)) {
            return Vec::new();
        }

        if let Some(pending) = self.pending_stack.last() {
            return match pending {
                PendingEffect::ScoiaTaelFirstTurn { .. } => vec![
                    PlayerAction::ChooseFirstTurn { starter: Side::P1 },
                    PlayerAction::ChooseFirstTurn { starter: Side::P2 },
                ],
                PendingEffect::Mulligan {
                    side,
                    remaining,
                    replaced_ids,
                } => {
                    let me = self.player(*side);
                    let mut actions = Vec::with_capacity(me.hand.len() + 1);
                    let has_fresh_deck_card = me.deck.iter().any(|c| !replaced_ids.contains(&c.id));
                    if *remaining > 0 && has_fresh_deck_card {
                        for idx in 0..me.hand.len() {
                            actions.push(PlayerAction::MulliganCard { hand_index: idx });
                        }
                    }
                    actions.push(PlayerAction::FinishMulligan);
                    actions
                }
                PendingEffect::ChooseAgileRow { card, .. } => {
                    if let Some(def) = catalog.get(card.def_id) {
                        def.rows
                            .iter()
                            .copied()
                            .map(|row| PlayerAction::PickRow { row })
                            .collect()
                    } else {
                        vec![
                            PlayerAction::PickRow {
                                row: CombatRow::Close,
                            },
                            PlayerAction::PickRow {
                                row: CombatRow::Ranged,
                            },
                        ]
                    }
                }
                PendingEffect::ChooseRowSlot { side, .. } => CombatRow::ALL
                    .iter()
                    .copied()
                    .filter(|&row| self.board.row(*side, row).slot.is_none())
                    .map(|row| PlayerAction::PickRow { row })
                    .collect(),
                PendingEffect::ChooseDecoyTarget { side, .. } => {
                    let mut actions = Vec::new();
                    for row in CombatRow::ALL {
                        for (slot, inst) in self.board.row(*side, row).units.iter().enumerate() {
                            if catalog
                                .get(inst.def_id)
                                .is_some_and(|def| def.is_decoy_target())
                            {
                                actions.push(PlayerAction::PickBoardTarget {
                                    owner: *side,
                                    row,
                                    slot,
                                });
                            }
                        }
                    }
                    actions
                }
                PendingEffect::ChooseMedicTarget { side, .. } => self
                    .medic_candidate_indices(*side, catalog)
                    .into_iter()
                    .map(|index| PlayerAction::PickGraveyard { index })
                    .collect(),
                PendingEffect::ChooseGraveyardToHand { source_side, .. } => self
                    .medic_candidate_indices(*source_side, catalog)
                    .into_iter()
                    .map(|index| PlayerAction::PickGraveyard { index })
                    .collect(),
                PendingEffect::ChooseDiscardCards { side, .. } => {
                    (0..self.player(*side).hand.len())
                        .map(|hand_index| PlayerAction::PickDiscard { hand_index })
                        .collect()
                }
                PendingEffect::ChooseDeckCard { side } => {
                    let mut distinct: BTreeSet<CardDefId> = BTreeSet::new();
                    for inst in &self.player(*side).deck {
                        distinct.insert(inst.def_id);
                    }
                    distinct
                        .into_iter()
                        .map(|def_id| PlayerAction::PickDeck { def_id })
                        .collect()
                }
                PendingEffect::ChooseDeckWeather { side } => {
                    let mut distinct: BTreeSet<CardDefId> = BTreeSet::new();
                    for inst in &self.player(*side).deck {
                        if catalog
                            .get(inst.def_id)
                            .is_some_and(|def| def.weather_kind().is_some())
                        {
                            distinct.insert(inst.def_id);
                        }
                    }
                    distinct
                        .into_iter()
                        .map(|def_id| PlayerAction::PickDeck { def_id })
                        .collect()
                }
                PendingEffect::AcknowledgeRevealedHand { .. } => vec![PlayerAction::Acknowledge],
            };
        }

        // Standard playing turn actions
        let side = self.active_side;
        let me = self.player(side);
        if me.passed {
            return Vec::new();
        }

        let mut actions = Vec::new();
        for (hand_index, inst) in me.hand.iter().enumerate() {
            let Some(def) = catalog.get(inst.def_id) else {
                continue;
            };
            match def.kind {
                CardKind::Unit => {
                    if def.is_agile() {
                        for &row in &def.rows {
                            actions.push(PlayerAction::PlayCard {
                                hand_index,
                                row: Some(row),
                            });
                        }
                    } else if let Some(&row) = def.rows.first() {
                        actions.push(PlayerAction::PlayCard {
                            hand_index,
                            row: Some(row),
                        });
                    }
                }
                CardKind::Weather => {
                    actions.push(PlayerAction::PlayCard {
                        hand_index,
                        row: None,
                    });
                }
                CardKind::Special => {
                    if def.is_decoy() {
                        if self.has_decoy_target(side, catalog) {
                            actions.push(PlayerAction::PlayCard {
                                hand_index,
                                row: None,
                            });
                        }
                    } else if def.has_row_horn() || def.has_row_mardroeme() {
                        for row in CombatRow::ALL {
                            if self.board.row(side, row).slot.is_none() {
                                actions.push(PlayerAction::PlayCard {
                                    hand_index,
                                    row: Some(row),
                                });
                            }
                        }
                    } else if def.has_scorch_global() {
                        actions.push(PlayerAction::PlayCard {
                            hand_index,
                            row: None,
                        });
                    }
                }
                CardKind::Leader | CardKind::Token => {}
            }
        }

        if self.leader_unavailable_reason(side, catalog).is_none() {
            actions.push(PlayerAction::UseLeader);
        }

        actions.push(PlayerAction::Pass);
        actions
    }

    /// Executes `action` for `current_actor()`, mutating `self` deterministically and returning events.
    pub fn apply_action(
        &mut self,
        action: PlayerAction,
        catalog: &CardCatalog,
    ) -> Result<Vec<MatchEvent>, MatchError> {
        if matches!(self.phase, MatchPhase::Finished(_)) {
            return Err(MatchError::MatchFinished);
        }

        let mut events = Vec::new();

        if let Some(pending) = self.pending_stack.last().cloned() {
            self.apply_pending_action(pending, action, catalog, &mut events)?;
            self.ply += 1;
            return Ok(events);
        }

        if self.phase != MatchPhase::Playing {
            return Err(MatchError::IllegalAction(
                "match not in Playing phase".into(),
            ));
        }

        let actor = self.active_side;
        if self.player(actor).passed {
            return Err(MatchError::IllegalAction(
                "active side already passed".into(),
            ));
        }

        match action {
            PlayerAction::PlayCard { hand_index, row } => {
                self.play_hand_card(actor, hand_index, row, catalog, &mut events)?;
                if self.pending_stack.is_empty() {
                    self.advance_after_turn(actor, catalog, &mut events);
                } else {
                    self.sync_active_side_to_pending();
                }
            }
            PlayerAction::UseLeader => {
                if let Some(reason) = self.leader_unavailable_reason(actor, catalog) {
                    return Err(MatchError::LeaderUnavailable(reason));
                }
                self.activate_leader(actor, catalog, &mut events)?;
                if self.pending_stack.is_empty() {
                    self.advance_after_turn(actor, catalog, &mut events);
                } else {
                    self.sync_active_side_to_pending();
                }
            }
            PlayerAction::Pass => {
                self.player_mut(actor).passed = true;
                events.push(MatchEvent::Passed { side: actor });
                self.advance_after_turn(actor, catalog, &mut events);
            }
            _ => {
                return Err(MatchError::IllegalAction(
                    "pending-only action submitted with empty pending stack".into(),
                ));
            }
        }

        self.ply += 1;
        Ok(events)
    }

    fn sync_active_side_to_pending(&mut self) {
        if let Some(top) = self.pending_stack.last() {
            self.active_side = top.actor();
        }
    }

    fn apply_pending_action(
        &mut self,
        pending: PendingEffect,
        action: PlayerAction,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        match (pending, action) {
            (
                PendingEffect::ScoiaTaelFirstTurn { chooser },
                PlayerAction::ChooseFirstTurn { starter },
            ) => {
                self.pending_stack.pop();
                self.round_starter = starter;
                events.push(MatchEvent::FirstTurnChosen { chooser, starter });
                self.finish_setup_if_ready(catalog, events);
            }
            (
                PendingEffect::Mulligan {
                    side,
                    remaining,
                    mut replaced_ids,
                },
                PlayerAction::MulliganCard { hand_index },
            ) => {
                if remaining == 0 {
                    return Err(MatchError::IllegalAction("no mulligans remaining".into()));
                }
                let me = self.player_mut(side);
                if hand_index >= me.hand.len() {
                    return Err(MatchError::IllegalAction(
                        "mulligan hand index out of range".into(),
                    ));
                }
                let Some(deck_pos) = me.deck.iter().position(|c| !replaced_ids.contains(&c.id))
                else {
                    return Err(MatchError::IllegalAction(
                        "no eligible card left in deck for mulligan".into(),
                    ));
                };
                let drawn = me.deck.remove(deck_pos);
                let replaced = std::mem::replace(&mut me.hand[hand_index], drawn);
                me.deck.push(replaced);
                replaced_ids.push(replaced.id);
                let new_remaining = remaining - 1;
                events.push(MatchEvent::MulliganRedrawn {
                    side,
                    hand_index,
                    replaced: replaced.def_id,
                    drawn: drawn.def_id,
                });

                self.pending_stack.pop();
                if new_remaining == 0 {
                    let mut deck = std::mem::take(&mut self.player_mut(side).deck);
                    self.rng.shuffle(&mut deck);
                    self.player_mut(side).deck = deck;
                    events.push(MatchEvent::MulliganFinished { side });
                    self.finish_setup_if_ready(catalog, events);
                } else {
                    self.pending_stack.push(PendingEffect::Mulligan {
                        side,
                        remaining: new_remaining,
                        replaced_ids,
                    });
                    self.sync_active_side_to_pending();
                }
            }
            (PendingEffect::Mulligan { side, .. }, PlayerAction::FinishMulligan) => {
                self.pending_stack.pop();
                let mut deck = std::mem::take(&mut self.player_mut(side).deck);
                self.rng.shuffle(&mut deck);
                self.player_mut(side).deck = deck;
                events.push(MatchEvent::MulliganFinished { side });
                self.finish_setup_if_ready(catalog, events);
            }
            (
                PendingEffect::ChooseAgileRow {
                    side,
                    card,
                    trigger_abilities,
                    end_turn_on_complete,
                },
                PlayerAction::PickRow { row },
            ) => {
                let def = catalog
                    .get(card.def_id)
                    .ok_or(MatchError::UnknownCard(card.def_id))?;
                if !def.rows.contains(&row) {
                    return Err(MatchError::IllegalAction(
                        "invalid row for agile unit".into(),
                    ));
                }
                self.pending_stack.pop();
                self.resolve_unit_enter(side, card, row, trigger_abilities, 0, catalog, events)?;
                self.finish_playing_pending(side, end_turn_on_complete, catalog, events);
            }
            (
                PendingEffect::ChooseRowSlot {
                    side,
                    card,
                    slot_kind,
                },
                PlayerAction::PickRow { row },
            ) => {
                if self.board.row(side, row).slot.is_some() {
                    return Err(MatchError::IllegalAction(
                        "row special slot already occupied".into(),
                    ));
                }
                self.pending_stack.pop();
                self.board.row_mut(side, row).slot = Some(RowSlot::Card {
                    instance: card,
                    slot_kind,
                });
                events.push(MatchEvent::RowSlotPlaced {
                    side,
                    row,
                    slot_kind,
                    from_leader: false,
                });
                if slot_kind == RowSlotKind::Mardroeme {
                    self.transform_berserkers(side, catalog, events);
                }
                self.finish_playing_pending(side, true, catalog, events);
            }
            (
                PendingEffect::ChooseDecoyTarget { side, decoy_card },
                PlayerAction::PickBoardTarget { owner, row, slot },
            ) => {
                if owner != side {
                    return Err(MatchError::IllegalAction(
                        "decoy must target your own row".into(),
                    ));
                }
                let target_inst = self
                    .board
                    .row(side, row)
                    .units
                    .get(slot)
                    .copied()
                    .ok_or_else(|| MatchError::IllegalAction("decoy slot out of range".into()))?;
                let target_def = catalog
                    .get(target_inst.def_id)
                    .ok_or(MatchError::UnknownCard(target_inst.def_id))?;
                if !target_def.is_decoy_target() {
                    return Err(MatchError::IllegalAction(
                        "decoy cannot target heroes, tokens, or decoys".into(),
                    ));
                }
                self.pending_stack.pop();
                // Swap in place: target returns to hand (does NOT trigger Avenger!), Decoy stays as 0-str placeholder
                let returned =
                    std::mem::replace(&mut self.board.row_mut(side, row).units[slot], decoy_card);
                self.player_mut(side).hand.push(returned);
                // Opponent saw this public battlefield unit return to `side`'s hand
                self.player_mut(side.opponent())
                    .record_known_opponent_card(returned);
                events.push(MatchEvent::DecoySwapped {
                    side,
                    returned_card: returned.def_id,
                    row,
                });
                self.finish_playing_pending(side, true, catalog, events);
            }
            (
                PendingEffect::ChooseMedicTarget { side, chain_depth },
                PlayerAction::PickGraveyard { index },
            ) => {
                let target_inst =
                    self.player(side)
                        .graveyard
                        .get(index)
                        .copied()
                        .ok_or_else(|| {
                            MatchError::IllegalAction("graveyard index out of range".into())
                        })?;
                let target_def = catalog
                    .get(target_inst.def_id)
                    .ok_or(MatchError::UnknownCard(target_inst.def_id))?;
                if !target_def.is_medic_candidate() {
                    return Err(MatchError::IllegalAction(
                        "medic can only revive non-hero, non-special, non-token units".into(),
                    ));
                }
                self.pending_stack.pop();
                let revived = self.player_mut(side).graveyard.remove(index);
                events.push(MatchEvent::MedicRevived {
                    side,
                    card: revived.def_id,
                    random: false,
                });
                self.enter_revived_unit(side, revived, chain_depth, catalog, events)?;
                self.finish_playing_pending(side, true, catalog, events);
            }
            (
                PendingEffect::ChooseGraveyardToHand { side, source_side },
                PlayerAction::PickGraveyard { index },
            ) => {
                let target_inst = self
                    .player(source_side)
                    .graveyard
                    .get(index)
                    .copied()
                    .ok_or_else(|| {
                        MatchError::IllegalAction("graveyard index out of range".into())
                    })?;
                let target_def = catalog
                    .get(target_inst.def_id)
                    .ok_or(MatchError::UnknownCard(target_inst.def_id))?;
                if !target_def.is_medic_candidate() {
                    return Err(MatchError::IllegalAction(
                        "leader can only take non-hero, non-special, non-token units from graveyard".into(),
                    ));
                }
                self.pending_stack.pop();
                let taken = self.player_mut(source_side).graveyard.remove(index);
                self.player_mut(side).hand.push(taken);
                // Graveyard is public, so opponent knows `side` took this card into hand
                self.player_mut(side.opponent())
                    .record_known_opponent_card(taken);
                self.finish_playing_pending(side, true, catalog, events);
            }
            (
                PendingEffect::ChooseDiscardCards {
                    side,
                    remaining,
                    then_draw_from_deck,
                },
                PlayerAction::PickDiscard { hand_index },
            ) => {
                if hand_index >= self.player(side).hand.len() {
                    return Err(MatchError::IllegalAction(
                        "discard hand index out of range".into(),
                    ));
                }
                self.pending_stack.pop();
                let discarded = self.player_mut(side).hand.remove(hand_index);
                self.player_mut(side.opponent())
                    .forget_known_opponent_card(discarded.id);
                self.discard_to_graveyard_non_combat(side, discarded, catalog);
                events.push(MatchEvent::CardsDiscarded {
                    side,
                    card: discarded.def_id,
                });

                let next_remaining = remaining.saturating_sub(1);
                if next_remaining > 0 {
                    self.pending_stack.push(PendingEffect::ChooseDiscardCards {
                        side,
                        remaining: next_remaining,
                        then_draw_from_deck,
                    });
                    self.sync_active_side_to_pending();
                } else if then_draw_from_deck && !self.player(side).deck.is_empty() {
                    self.pending_stack
                        .push(PendingEffect::ChooseDeckCard { side });
                    self.sync_active_side_to_pending();
                } else {
                    self.finish_playing_pending(side, true, catalog, events);
                }
            }
            (PendingEffect::ChooseDeckCard { side }, PlayerAction::PickDeck { def_id }) => {
                let Some(pos) = self
                    .player(side)
                    .deck
                    .iter()
                    .position(|c| c.def_id == def_id)
                else {
                    return Err(MatchError::IllegalAction(
                        "requested card not in deck".into(),
                    ));
                };
                self.pending_stack.pop();
                let chosen = self.player_mut(side).deck.remove(pos);
                self.player_mut(side).hand.push(chosen);
                let mut deck = std::mem::take(&mut self.player_mut(side).deck);
                self.rng.shuffle(&mut deck);
                self.player_mut(side).deck = deck;
                events.push(MatchEvent::CardDrawn { side, count: 1 });
                self.finish_playing_pending(side, true, catalog, events);
            }
            (PendingEffect::ChooseDeckWeather { side }, PlayerAction::PickDeck { def_id }) => {
                let def = catalog.get(def_id).ok_or(MatchError::UnknownCard(def_id))?;
                if def.weather_kind().is_none() {
                    return Err(MatchError::IllegalAction(
                        "selected deck card is not a weather card".into(),
                    ));
                }
                let Some(pos) = self
                    .player(side)
                    .deck
                    .iter()
                    .position(|c| c.def_id == def_id)
                else {
                    return Err(MatchError::IllegalAction(
                        "selected weather card not in deck".into(),
                    ));
                };
                self.pending_stack.pop();
                let card = self.player_mut(side).deck.remove(pos);
                let mut deck = std::mem::take(&mut self.player_mut(side).deck);
                self.rng.shuffle(&mut deck);
                self.player_mut(side).deck = deck;
                self.play_weather(side, card, catalog, events)?;
                self.finish_playing_pending(side, true, catalog, events);
            }
            (PendingEffect::AcknowledgeRevealedHand { side, .. }, PlayerAction::Acknowledge) => {
                self.pending_stack.pop();
                self.finish_playing_pending(side, true, catalog, events);
            }
            _ => {
                return Err(MatchError::IllegalAction(
                    "action does not match top pending effect".into(),
                ));
            }
        }
        Ok(())
    }

    fn finish_setup_if_ready(&mut self, catalog: &CardCatalog, events: &mut Vec<MatchEvent>) {
        if self.pending_stack.is_empty() && self.phase == MatchPhase::Setup {
            self.phase = MatchPhase::Playing;
            self.active_side = self.round_starter;
            self.check_auto_pass_and_rounds(catalog, events);
        } else {
            self.sync_active_side_to_pending();
        }
    }

    fn finish_playing_pending(
        &mut self,
        actor: Side,
        end_turn_on_complete: bool,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) {
        if self.pending_stack.is_empty() {
            if end_turn_on_complete {
                self.advance_after_turn(actor, catalog, events);
            } else {
                self.active_side = self.round_starter;
                self.check_auto_pass_and_rounds(catalog, events);
            }
        } else {
            self.sync_active_side_to_pending();
        }
    }

    fn play_hand_card(
        &mut self,
        actor: Side,
        hand_index: usize,
        row: Option<CombatRow>,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        let inst = self
            .player(actor)
            .hand
            .get(hand_index)
            .copied()
            .ok_or_else(|| MatchError::IllegalAction("hand index out of range".into()))?;
        let def = catalog
            .get(inst.def_id)
            .ok_or(MatchError::UnknownCard(inst.def_id))?;

        // Validate before mutating state
        match def.kind {
            CardKind::Unit => {
                if let Some(chosen_row) = row
                    && !def.rows.contains(&chosen_row)
                {
                    return Err(MatchError::IllegalAction("invalid row for unit".into()));
                }
            }
            CardKind::Weather => {}
            CardKind::Special => {
                if def.is_decoy() {
                    if !self.has_decoy_target(actor, catalog) {
                        return Err(MatchError::IllegalAction(
                            "no valid decoy target on your board".into(),
                        ));
                    }
                } else if def.has_row_horn() || def.has_row_mardroeme() {
                    if let Some(chosen_row) = row {
                        if self.board.row(actor, chosen_row).slot.is_some() {
                            return Err(MatchError::IllegalAction(
                                "row special slot already occupied".into(),
                            ));
                        }
                    } else if CombatRow::ALL
                        .iter()
                        .all(|&r| self.board.row(actor, r).slot.is_some())
                    {
                        return Err(MatchError::IllegalAction(
                            "all row special slots are already occupied".into(),
                        ));
                    }
                } else if !def.has_scorch_global() {
                    return Err(MatchError::IllegalAction("unsupported special card".into()));
                }
            }
            CardKind::Leader | CardKind::Token => {
                return Err(MatchError::IllegalAction(
                    "leaders and tokens cannot be played from hand".into(),
                ));
            }
        }

        // Remove from hand and forget from opponent's known hand tracker
        let card = self.player_mut(actor).hand.remove(hand_index);
        self.player_mut(actor.opponent())
            .forget_known_opponent_card(card.id);
        events.push(MatchEvent::CardPlayed {
            side: actor,
            card: card.def_id,
            row,
        });

        match def.kind {
            CardKind::Weather => {
                self.play_weather(actor, card, catalog, events)?;
            }
            CardKind::Special => {
                if def.is_decoy() {
                    self.pending_stack.push(PendingEffect::ChooseDecoyTarget {
                        side: actor,
                        decoy_card: card,
                    });
                } else if def.has_row_horn() || def.has_row_mardroeme() {
                    let slot_kind = if def.has_row_horn() {
                        RowSlotKind::Horn
                    } else {
                        RowSlotKind::Mardroeme
                    };
                    if let Some(chosen_row) = row {
                        self.board.row_mut(actor, chosen_row).slot = Some(RowSlot::Card {
                            instance: card,
                            slot_kind,
                        });
                        events.push(MatchEvent::RowSlotPlaced {
                            side: actor,
                            row: chosen_row,
                            slot_kind,
                            from_leader: false,
                        });
                        if slot_kind == RowSlotKind::Mardroeme {
                            self.transform_berserkers(actor, catalog, events);
                        }
                    } else {
                        self.pending_stack.push(PendingEffect::ChooseRowSlot {
                            side: actor,
                            card,
                            slot_kind,
                        });
                    }
                } else if def.has_scorch_global() {
                    self.player_mut(actor).graveyard.push(card);
                    self.scorch_global(catalog, events);
                }
            }
            CardKind::Unit => {
                if def.is_agile() {
                    if let Some(chosen_row) = row {
                        self.resolve_unit_enter(actor, card, chosen_row, true, 0, catalog, events)?;
                    } else {
                        self.pending_stack.push(PendingEffect::ChooseAgileRow {
                            side: actor,
                            card,
                            trigger_abilities: true,
                            end_turn_on_complete: true,
                        });
                    }
                } else {
                    let target_row = def.rows.first().copied().unwrap_or(CombatRow::Close);
                    self.resolve_unit_enter(actor, card, target_row, true, 0, catalog, events)?;
                }
            }
            CardKind::Leader | CardKind::Token => {}
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_unit_enter(
        &mut self,
        actor: Side,
        card: CardInstance,
        row: CombatRow,
        trigger_abilities: bool,
        medic_chain_depth: u8,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        let def = catalog
            .get(card.def_id)
            .ok_or(MatchError::UnknownCard(card.def_id))?;

        let mut board_owner = actor;

        if trigger_abilities {
            // Spy: draw up to 2 cards and place on opponent's row
            if def.has_spy() {
                let drawn = self.draw_cards(actor, 2);
                board_owner = actor.opponent();
                events.push(MatchEvent::SpyDeployed {
                    actor,
                    card: card.def_id,
                    target_side: board_owner,
                    row,
                    drawn,
                });
            }

            // Clan Dimun Pirate: global scorch BEFORE landing so it never scorches itself!
            if def.has_scorch_global() {
                self.scorch_global(catalog, events);
            }
        }

        // Land unit on target row
        self.board.row_mut(board_owner, row).units.push(card);

        // Berserker / Ermion transformation
        self.transform_berserkers(board_owner, catalog, events);

        if trigger_abilities {
            // Muster: scan BOTH own deck AND own hand (no secondary recursion)
            if def.muster_group().is_some() {
                let mut pulled_defs = Vec::new();
                // Pull from deck
                let mut deck_keep = Vec::new();
                let deck_cards = std::mem::take(&mut self.player_mut(actor).deck);
                for c in deck_cards {
                    let matched = catalog
                        .get(c.def_id)
                        .is_some_and(|c_def| c_def.is_muster_pulled_by(def));
                    if matched {
                        let c_row = catalog
                            .get(c.def_id)
                            .and_then(|c_def| c_def.rows.first().copied())
                            .unwrap_or(row);
                        self.board.row_mut(actor, c_row).units.push(c);
                        pulled_defs.push(c.def_id);
                    } else {
                        deck_keep.push(c);
                    }
                }
                self.player_mut(actor).deck = deck_keep;

                // Pull from hand
                let mut hand_keep = Vec::new();
                let hand_cards = std::mem::take(&mut self.player_mut(actor).hand);
                for c in hand_cards {
                    let matched = catalog
                        .get(c.def_id)
                        .is_some_and(|c_def| c_def.is_muster_pulled_by(def));
                    if matched {
                        self.player_mut(actor.opponent())
                            .forget_known_opponent_card(c.id);
                        let c_row = catalog
                            .get(c.def_id)
                            .and_then(|c_def| c_def.rows.first().copied())
                            .unwrap_or(row);
                        self.board.row_mut(actor, c_row).units.push(c);
                        pulled_defs.push(c.def_id);
                    } else {
                        hand_keep.push(c);
                    }
                }
                self.player_mut(actor).hand = hand_keep;

                if !pulled_defs.is_empty() {
                    events.push(MatchEvent::MusterTriggered {
                        side: actor,
                        caller: card.def_id,
                        pulled: pulled_defs,
                    });
                    self.transform_berserkers(actor, catalog, events);
                }
            }

            // Row Scorch (Villentretenmerth / Toad / Schirru)
            if let Some(scorch_row) = def.scorch_row() {
                self.scorch_enemy_row(actor.opponent(), scorch_row, catalog, events);
            }

            // Medic
            if def.has_medic() {
                let candidates = self.medic_candidate_indices(actor, catalog);
                if !candidates.is_empty() {
                    if self.is_invader_active() {
                        let pick = self.rng.next_usize_bound(candidates.len());
                        let grave_idx = candidates[pick];
                        let revived = self.player_mut(actor).graveyard.remove(grave_idx);
                        events.push(MatchEvent::MedicRevived {
                            side: actor,
                            card: revived.def_id,
                            random: true,
                        });
                        self.enter_revived_unit(
                            actor,
                            revived,
                            medic_chain_depth + 1,
                            catalog,
                            events,
                        )?;
                    } else {
                        self.pending_stack.push(PendingEffect::ChooseMedicTarget {
                            side: actor,
                            chain_depth: medic_chain_depth + 1,
                        });
                    }
                }
            }
        }

        Ok(())
    }

    fn enter_revived_unit(
        &mut self,
        actor: Side,
        revived: CardInstance,
        chain_depth: u8,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        let revived_def = catalog
            .get(revived.def_id)
            .ok_or(MatchError::UnknownCard(revived.def_id))?;
        if revived_def.is_agile() {
            self.pending_stack.push(PendingEffect::ChooseAgileRow {
                side: actor,
                card: revived,
                trigger_abilities: true,
                end_turn_on_complete: true,
            });
        } else {
            let row = revived_def
                .rows
                .first()
                .copied()
                .unwrap_or(CombatRow::Close);
            self.resolve_unit_enter(actor, revived, row, true, chain_depth, catalog, events)?;
        }
        Ok(())
    }

    fn play_weather(
        &mut self,
        owner: Side,
        card: CardInstance,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        let def = catalog
            .get(card.def_id)
            .ok_or(MatchError::UnknownCard(card.def_id))?;
        let kind = def
            .weather_kind()
            .ok_or_else(|| MatchError::IllegalAction("card is not a weather card".into()))?;

        if kind == WeatherKind::Clear {
            self.clear_weather(owner, events);
            self.player_mut(owner).graveyard.push(card);
            return Ok(());
        }

        if self.board.weather.iter().any(|w| w.kind == kind) {
            self.player_mut(owner).graveyard.push(card);
        } else {
            self.board.weather.push(WeatherCard {
                instance: card,
                owner,
                kind,
            });
        }
        events.push(MatchEvent::WeatherApplied { side: owner, kind });
        Ok(())
    }

    fn clear_weather(&mut self, actor: Side, events: &mut Vec<MatchEvent>) {
        let active = std::mem::take(&mut self.board.weather);
        for w in active {
            self.player_mut(w.owner).graveyard.push(w.instance);
        }
        events.push(MatchEvent::WeatherCleared { side: actor });
    }

    fn scorch_global(&mut self, catalog: &CardCatalog, events: &mut Vec<MatchEvent>) {
        let summary = self.scores(catalog);
        let mut max_strength: Option<u16> = None;
        for side in Side::ALL {
            for row in CombatRow::ALL {
                for entry in &summary.row(side, row).cards {
                    if !entry.is_hero && !entry.is_decoy {
                        max_strength = Some(
                            max_strength
                                .map_or(entry.final_strength, |m| m.max(entry.final_strength)),
                        );
                    }
                }
            }
        }
        let Some(top) = max_strength else {
            return;
        };

        let mut destroyed = Vec::new();
        for side in Side::ALL {
            let mut avengers = Vec::new();
            for row in CombatRow::ALL {
                let row_summary = &summary.row(side, row).cards;
                let to_kill: BTreeSet<CardInstanceId> = row_summary
                    .iter()
                    .filter(|e| !e.is_hero && !e.is_decoy && e.final_strength == top)
                    .map(|e| e.instance_id)
                    .collect();
                if to_kill.is_empty() {
                    continue;
                }
                let units = std::mem::take(&mut self.board.row_mut(side, row).units);
                let mut survivors = Vec::with_capacity(units.len());
                for inst in units {
                    if to_kill.contains(&inst.id) {
                        destroyed.push((side, row, inst.def_id));
                        if let Some(def) = catalog.get(inst.def_id) {
                            if !def.is_token() {
                                self.player_mut(side).graveyard.push(inst);
                            }
                            if let Some(token_id) = def.avenger_token() {
                                avengers.push(token_id);
                            }
                        }
                    } else {
                        survivors.push(inst);
                    }
                }
                self.board.row_mut(side, row).units = survivors;
            }
            // Spawn scorched avengers immediately on their native row (never burned by this scorch)
            for token_id in avengers {
                self.spawn_avenger_now(side, token_id, catalog, events);
            }
        }

        if !destroyed.is_empty() {
            events.push(MatchEvent::ScorchDestroyed { targets: destroyed });
        }
    }

    fn scorch_enemy_row(
        &mut self,
        target_side: Side,
        row: CombatRow,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) {
        let summary = self.scores(catalog);
        let row_summary = summary.row(target_side, row);
        if row_summary.total < ROW_SCORCH_THRESHOLD {
            return;
        }
        let max_strength = row_summary
            .cards
            .iter()
            .filter(|e| !e.is_hero && !e.is_decoy)
            .map(|e| e.final_strength)
            .max();
        let Some(top) = max_strength else {
            return;
        };

        let to_kill: BTreeSet<CardInstanceId> = row_summary
            .cards
            .iter()
            .filter(|e| !e.is_hero && !e.is_decoy && e.final_strength == top)
            .map(|e| e.instance_id)
            .collect();

        let units = std::mem::take(&mut self.board.row_mut(target_side, row).units);
        let mut survivors = Vec::with_capacity(units.len());
        let mut destroyed = Vec::new();
        let mut avengers = Vec::new();

        for inst in units {
            if to_kill.contains(&inst.id) {
                destroyed.push((target_side, row, inst.def_id));
                if let Some(def) = catalog.get(inst.def_id) {
                    if !def.is_token() {
                        self.player_mut(target_side).graveyard.push(inst);
                    }
                    if let Some(token_id) = def.avenger_token() {
                        avengers.push(token_id);
                    }
                }
            } else {
                survivors.push(inst);
            }
        }
        self.board.row_mut(target_side, row).units = survivors;

        for token_id in avengers {
            self.spawn_avenger_now(target_side, token_id, catalog, events);
        }
        if !destroyed.is_empty() {
            events.push(MatchEvent::ScorchDestroyed { targets: destroyed });
        }
    }

    fn spawn_avenger_now(
        &mut self,
        side: Side,
        token_def_id: CardDefId,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) {
        let target_row = catalog
            .get(token_def_id)
            .and_then(|def| def.rows.first().copied())
            .unwrap_or(CombatRow::Close);
        let token_inst = self.alloc_instance(token_def_id);
        self.board.row_mut(side, target_row).units.push(token_inst);
        events.push(MatchEvent::AvengerSpawned {
            side,
            token: token_def_id,
            immediate: true,
        });
    }

    fn discard_to_graveyard_non_combat(
        &mut self,
        side: Side,
        inst: CardInstance,
        catalog: &CardCatalog,
    ) {
        if let Some(def) = catalog.get(inst.def_id) {
            if !def.is_token() {
                self.player_mut(side).graveyard.push(inst);
            }
            if let Some(token_id) = def.avenger_token() {
                self.player_mut(side)
                    .pending_next_round_spawns
                    .push(token_id);
            }
        }
    }

    fn transform_berserkers(
        &mut self,
        side: Side,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) {
        for row in CombatRow::ALL {
            if !self.board.has_mardroeme(side, row, catalog) {
                continue;
            }
            let len = self.board.row(side, row).units.len();
            for idx in 0..len {
                let current = self.board.row(side, row).units[idx];
                let Some(bear_def_id) = catalog
                    .get(current.def_id)
                    .and_then(|def| def.berserker_token())
                else {
                    continue;
                };
                // Original Berserker card moves to graveyard immediately (card conservation);
                // Bear token replaces it in place.
                let bear_inst = self.alloc_instance(bear_def_id);
                self.player_mut(side).graveyard.push(current);
                self.board.row_mut(side, row).units[idx] = bear_inst;
                events.push(MatchEvent::BerserkerTransformed {
                    side,
                    row,
                    from: current.def_id,
                    to: bear_def_id,
                });
            }
        }
    }

    fn activate_leader(
        &mut self,
        actor: Side,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) -> Result<(), MatchError> {
        let ability = self.player(actor).leader_ability;
        self.player_mut(actor).leader_used = true;
        events.push(MatchEvent::LeaderActivated {
            side: actor,
            ability,
        });

        if let Some(weather_kind) = ability.fixed_deck_weather() {
            let Some(pos) = self.player(actor).deck.iter().position(|c| {
                catalog
                    .get(c.def_id)
                    .is_some_and(|def| def.weather_kind() == Some(weather_kind))
            }) else {
                return Err(MatchError::LeaderUnavailable(
                    LeaderUnavailableReason::NoMatchingWeatherInDeck,
                ));
            };
            let card = self.player_mut(actor).deck.remove(pos);
            let mut deck = std::mem::take(&mut self.player_mut(actor).deck);
            self.rng.shuffle(&mut deck);
            self.player_mut(actor).deck = deck;
            self.play_weather(actor, card, catalog, events)?;
            return Ok(());
        }

        if let Some(row) = ability.horn_row() {
            self.board.row_mut(actor, row).slot = Some(RowSlot::LeaderHorn);
            events.push(MatchEvent::RowSlotPlaced {
                side: actor,
                row,
                slot_kind: RowSlotKind::Horn,
                from_leader: true,
            });
            return Ok(());
        }

        if let Some(row) = ability.scorch_row() {
            self.scorch_enemy_row(actor.opponent(), row, catalog, events);
            return Ok(());
        }

        match ability {
            LeaderAbility::FoltestLordCommander => {
                self.clear_weather(actor, events);
            }
            LeaderAbility::EmhyrEmperorOfNilfgaard => {
                let opp_hand = self.player(actor.opponent()).hand.clone();
                let mut indices: Vec<usize> = (0..opp_hand.len()).collect();
                self.rng.shuffle(&mut indices);
                let reveal_n = EMPEROR_REVEAL_COUNT.min(indices.len());
                let revealed: Vec<CardInstance> = indices
                    .into_iter()
                    .take(reveal_n)
                    .map(|i| opp_hand[i])
                    .collect();
                for &card in &revealed {
                    self.player_mut(actor).record_known_opponent_card(card);
                }
                events.push(MatchEvent::HandRevealed {
                    viewer: actor,
                    count: revealed.len(),
                });
                self.pending_stack
                    .push(PendingEffect::AcknowledgeRevealedHand {
                        side: actor,
                        revealed,
                    });
            }
            LeaderAbility::EmhyrTheRelentless => {
                self.pending_stack
                    .push(PendingEffect::ChooseGraveyardToHand {
                        side: actor,
                        source_side: actor.opponent(),
                    });
            }
            LeaderAbility::EredinBringerOfDeath => {
                self.pending_stack
                    .push(PendingEffect::ChooseGraveyardToHand {
                        side: actor,
                        source_side: actor,
                    });
            }
            LeaderAbility::EredinDestroyerOfWorlds => {
                self.pending_stack.push(PendingEffect::ChooseDiscardCards {
                    side: actor,
                    remaining: 2,
                    then_draw_from_deck: true,
                });
            }
            LeaderAbility::EredinKingOfTheWildHunt => {
                self.pending_stack
                    .push(PendingEffect::ChooseDeckWeather { side: actor });
            }
            LeaderAbility::FrancescaHopeOfTheAenSeidhe => {
                let moved = self.optimize_agile(actor, catalog);
                for (card, from, to) in moved {
                    events.push(MatchEvent::AgileMoved {
                        side: actor,
                        card,
                        from,
                        to,
                    });
                }
            }
            LeaderAbility::CrachAnCraite => {
                for side in Side::ALL {
                    let grave = std::mem::take(&mut self.player_mut(side).graveyard);
                    let mut deck = std::mem::take(&mut self.player_mut(side).deck);
                    deck.extend(grave);
                    self.rng.shuffle(&mut deck);
                    self.player_mut(side).deck = deck;
                }
                events.push(MatchEvent::GraveyardsShuffledIntoDecks);
            }
            _ => {
                return Err(MatchError::LeaderUnavailable(
                    LeaderUnavailableReason::PassiveAbility,
                ));
            }
        }
        Ok(())
    }

    /// `Francesca: Hope of the Aen Seidhe` (`SPEC_CORE §3 L15`, `AbilityRules.cs:212-243`):
    /// inspects non-hero agile units on Ranged row first, then Close row; moves a unit iff
    /// its own individual strength strictly increases on the paired agile row.
    fn optimize_agile(
        &mut self,
        side: Side,
        catalog: &CardCatalog,
    ) -> Vec<(CardDefId, CombatRow, CombatRow)> {
        let mut candidates = Vec::new();
        for row in [CombatRow::Ranged, CombatRow::Close] {
            for &inst in &self.board.row(side, row).units {
                if catalog
                    .get(inst.def_id)
                    .is_some_and(|def| def.is_agile() && !def.is_hero)
                {
                    candidates.push((row, inst));
                }
            }
        }

        let mut moved = Vec::new();
        for (from, inst) in candidates {
            let Some(to) = from.other_agile_row() else {
                continue;
            };
            let before = self
                .scores(catalog)
                .instance_strength(side, from, inst.id)
                .unwrap_or(0);
            let Some(pos) = self
                .board
                .row(side, from)
                .units
                .iter()
                .position(|c| c.id == inst.id)
            else {
                continue;
            };
            let removed = self.board.row_mut(side, from).units.remove(pos);
            self.board.row_mut(side, to).units.push(removed);
            let after = self
                .scores(catalog)
                .instance_strength(side, to, inst.id)
                .unwrap_or(0);
            if after > before {
                moved.push((inst.def_id, from, to));
            } else {
                self.board.row_mut(side, to).units.pop();
                self.board.row_mut(side, from).units.insert(pos, removed);
            }
        }
        moved
    }

    fn draw_cards(&mut self, side: Side, count: usize) -> usize {
        let me = self.player_mut(side);
        let actual = count.min(me.deck.len());
        if actual > 0 {
            let drawn: Vec<CardInstance> = me.deck.drain(..actual).collect();
            me.hand.extend(drawn);
        }
        actual
    }

    fn advance_after_turn(
        &mut self,
        actor: Side,
        catalog: &CardCatalog,
        events: &mut Vec<MatchEvent>,
    ) {
        self.active_side = actor.opponent();
        self.check_auto_pass_and_rounds(catalog, events);
    }

    fn check_auto_pass_and_rounds(&mut self, catalog: &CardCatalog, events: &mut Vec<MatchEvent>) {
        loop {
            if self.phase != MatchPhase::Playing || !self.pending_stack.is_empty() {
                break;
            }
            let p1_passed = self.player(Side::P1).passed;
            let p2_passed = self.player(Side::P2).passed;
            if p1_passed && p2_passed {
                self.resolve_round_end(catalog, events);
                continue;
            }
            if self.player(self.active_side).passed {
                self.active_side = self.active_side.opponent();
                continue;
            }
            if self.is_out_of_plays(self.active_side, catalog) {
                let s = self.active_side;
                self.player_mut(s).passed = true;
                events.push(MatchEvent::AutoPassed { side: s });
                if self.player(Side::P1).passed && self.player(Side::P2).passed {
                    self.resolve_round_end(catalog, events);
                } else {
                    self.active_side = s.opponent();
                }
                continue;
            }
            break;
        }
    }

    /// Strict 8-step round-end resolution (`SPEC_CORE §5`).
    fn resolve_round_end(&mut self, catalog: &CardCatalog, events: &mut Vec<MatchEvent>) {
        // Step 1: Freeze scores & decide winner (Nilfgaard wins non-mirror ties)
        let summary = self.scores(catalog);
        let score_p1 = summary.side_total(Side::P1);
        let score_p2 = summary.side_total(Side::P2);
        let winner = if score_p1 > score_p2 {
            RoundWinner::P1
        } else if score_p2 > score_p1 {
            RoundWinner::P2
        } else {
            let p1_ng = self.player(Side::P1).faction == Faction::Nilfgaard;
            let p2_ng = self.player(Side::P2).faction == Faction::Nilfgaard;
            match (p1_ng, p2_ng) {
                (true, false) => RoundWinner::P1,
                (false, true) => RoundWinner::P2,
                _ => RoundWinner::Draw,
            }
        };

        let record = RoundRecord {
            round: self.round,
            score_p1,
            score_p2,
            winner,
        };
        self.round_history.push(record);
        events.push(MatchEvent::RoundEnded { record });

        match winner {
            RoundWinner::P1 => {
                self.player_mut(Side::P2).gems = self.player(Side::P2).gems.saturating_sub(1);
            }
            RoundWinner::P2 => {
                self.player_mut(Side::P1).gems = self.player(Side::P1).gems.saturating_sub(1);
            }
            RoundWinner::Draw => {
                self.player_mut(Side::P1).gems = self.player(Side::P1).gems.saturating_sub(1);
                self.player_mut(Side::P2).gems = self.player(Side::P2).gems.saturating_sub(1);
            }
        }

        // Step 2: Match-end short-circuit (skip steps 3-8)
        let g1 = self.player(Side::P1).gems;
        let g2 = self.player(Side::P2).gems;
        if g1 == 0 || g2 == 0 {
            let outcome = if g1 == g2 {
                MatchOutcome::Draw
            } else if g1 > 0 {
                MatchOutcome::Winner(Side::P1)
            } else {
                MatchOutcome::Winner(Side::P2)
            };
            self.phase = MatchPhase::Finished(outcome);
            events.push(MatchEvent::MatchFinished { outcome });
            return;
        }

        // Step 3: Lock Monsters faction passive kept card (non-hero, non-decoy unit)
        let mut kept: [Option<(CombatRow, CardInstance)>; 2] = [None, None];
        for side in Side::ALL {
            if self.player(side).faction != Faction::Monsters {
                continue;
            }
            let mut eligible = Vec::new();
            for row in CombatRow::ALL {
                for (slot, inst) in self.board.row(side, row).units.iter().enumerate() {
                    if catalog
                        .get(inst.def_id)
                        .is_some_and(|def| def.is_monsters_keep_candidate())
                    {
                        eligible.push((row, slot));
                    }
                }
            }
            if !eligible.is_empty() {
                let pick = self.rng.next_usize_bound(eligible.len());
                let (row, slot) = eligible[pick];
                let inst = self.board.row_mut(side, row).units.remove(slot);
                kept[side.index()] = Some((row, inst));
            }
        }

        // Step 4: Clear weather, row special slots, decoys, and remaining units; collect Avengers
        let weather = std::mem::take(&mut self.board.weather);
        for w in weather {
            self.player_mut(w.owner).graveyard.push(w.instance);
        }
        for side in Side::ALL {
            for row in CombatRow::ALL {
                if let Some(RowSlot::Card { instance, .. }) =
                    self.board.row_mut(side, row).slot.take()
                {
                    self.player_mut(side).graveyard.push(instance);
                }
                let units = std::mem::take(&mut self.board.row_mut(side, row).units);
                for inst in units {
                    self.discard_to_graveyard_non_combat(side, inst, catalog);
                }
            }
            if let Some((kept_row, kept_inst)) = kept[side.index()].take() {
                self.board.row_mut(side, kept_row).units.push(kept_inst);
                events.push(MatchEvent::MonstersKeptUnit {
                    side,
                    row: kept_row,
                    card: kept_inst.def_id,
                });
            }
        }

        // Step 5: Advance round, reset passed flags, spawn queued Avengers
        self.round += 1;
        for side in Side::ALL {
            self.player_mut(side).passed = false;
            let spawns = std::mem::take(&mut self.player_mut(side).pending_next_round_spawns);
            for token_id in spawns {
                let target_row = catalog
                    .get(token_id)
                    .and_then(|def| def.rows.first().copied())
                    .unwrap_or(CombatRow::Close);
                let token_inst = self.alloc_instance(token_id);
                self.board.row_mut(side, target_row).units.push(token_inst);
                events.push(MatchEvent::AvengerSpawned {
                    side,
                    token: token_id,
                    immediate: false,
                });
            }
        }

        // Step 6: Northern Realms passive (round winner draws 1 card; skips if deck empty or draw)
        if let Some(win_side) = winner.side()
            && self.player(win_side).faction == Faction::NorthernRealms
            && self.draw_cards(win_side, 1) > 0
        {
            events.push(MatchEvent::NorthernRealmsDraw { side: win_side });
        }

        // Step 7: Skellige Round 3 passive (revive up to 2 random non-hero, non-special, non-spy, non-token units)
        if self.round == 3 {
            // Process P2 then P1 so any pushed agile choices resolve cleanly in LIFO order
            for side in [Side::P2, Side::P1] {
                if self.player(side).faction != Faction::Skellige {
                    continue;
                }
                let mut revived_defs = Vec::new();
                for _ in 0..2 {
                    let candidates: Vec<usize> = self
                        .player(side)
                        .graveyard
                        .iter()
                        .enumerate()
                        .filter_map(|(idx, inst)| {
                            catalog
                                .get(inst.def_id)
                                .filter(|def| def.is_skellige_r3_candidate())
                                .map(|_| idx)
                        })
                        .collect();
                    if candidates.is_empty() {
                        break;
                    }
                    let pick = self.rng.next_usize_bound(candidates.len());
                    let grave_idx = candidates[pick];
                    let card = self.player_mut(side).graveyard.remove(grave_idx);
                    revived_defs.push(card.def_id);
                    let is_agile = catalog.get(card.def_id).is_some_and(|def| def.is_agile());
                    if is_agile {
                        self.pending_stack.push(PendingEffect::ChooseAgileRow {
                            side,
                            card,
                            trigger_abilities: false,
                            end_turn_on_complete: false,
                        });
                    } else {
                        let target_row = catalog
                            .get(card.def_id)
                            .and_then(|def| def.rows.first().copied())
                            .unwrap_or(CombatRow::Close);
                        self.board.row_mut(side, target_row).units.push(card);
                    }
                }
                if !revived_defs.is_empty() {
                    events.push(MatchEvent::SkelligeRevived {
                        side,
                        cards: revived_defs,
                    });
                }
            }
        }

        // Step 8: Decide next round starter (winner starts; draw retains previous round starter)
        if let Some(win_side) = winner.side() {
            self.round_starter = win_side;
        }
        self.active_side = self
            .pending_stack
            .last()
            .map_or(self.round_starter, PendingEffect::actor);
    }
}
