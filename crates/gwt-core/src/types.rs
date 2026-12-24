// SPDX-License-Identifier: GPL-3.0-only
//! Core primitive types shared across the Witcher 3 Gwent engine.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Match participant side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[serde(alias = "P1")]
    P1,
    #[serde(alias = "P2")]
    P2,
}

impl Side {
    pub const ALL: [Self; 2] = [Self::P1, Self::P2];

    #[must_use]
    pub const fn opponent(self) -> Self {
        match self {
            Self::P1 => Self::P2,
            Self::P2 => Self::P1,
        }
    }

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::P1 => 0,
            Self::P2 => 1,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::P1),
            1 => Some(Self::P2),
            _ => None,
        }
    }
}

impl fmt::Display for Side {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::P1 => f.write_str("p1"),
            Self::P2 => f.write_str("p2"),
        }
    }
}

/// Faction membership for decks, leaders, and cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Faction {
    #[serde(alias = "NorthernRealms")]
    NorthernRealms,
    #[serde(alias = "Nilfgaard")]
    Nilfgaard,
    #[serde(alias = "scoiatael", alias = "ScoiaTael", alias = "Scoiatael")]
    ScoiaTael,
    #[serde(alias = "Monsters")]
    Monsters,
    #[serde(alias = "Skellige")]
    Skellige,
    #[serde(alias = "Neutral")]
    Neutral,
}

impl Faction {
    pub const PLAYABLE: [Self; 5] = [
        Self::NorthernRealms,
        Self::Nilfgaard,
        Self::ScoiaTael,
        Self::Monsters,
        Self::Skellige,
    ];

    pub const ALL: [Self; 6] = [
        Self::NorthernRealms,
        Self::Nilfgaard,
        Self::ScoiaTael,
        Self::Monsters,
        Self::Skellige,
        Self::Neutral,
    ];

    #[must_use]
    pub const fn is_playable(self) -> bool {
        !matches!(self, Self::Neutral)
    }

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NorthernRealms => "NR",
            Self::Nilfgaard => "NG",
            Self::ScoiaTael => "ST",
            Self::Monsters => "MO",
            Self::Skellige => "SK",
            Self::Neutral => "NE",
        }
    }
}

impl fmt::Display for Faction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::NorthernRealms => "northern_realms",
            Self::Nilfgaard => "nilfgaard",
            Self::ScoiaTael => "scoia_tael",
            Self::Monsters => "monsters",
            Self::Skellige => "skellige",
            Self::Neutral => "neutral",
        };
        f.write_str(name)
    }
}

/// The three combat rows per side.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatRow {
    #[serde(alias = "Close", alias = "melee")]
    Close,
    #[serde(alias = "Ranged", alias = "range")]
    Ranged,
    #[serde(alias = "Siege")]
    Siege,
}

impl CombatRow {
    pub const ALL: [Self; 3] = [Self::Close, Self::Ranged, Self::Siege];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Close => 0,
            Self::Ranged => 1,
            Self::Siege => 2,
        }
    }

    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Close),
            1 => Some(Self::Ranged),
            2 => Some(Self::Siege),
            _ => None,
        }
    }

    /// Short token used in GWI v1 (`m`, `r`, `s`).
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Close => "m",
            Self::Ranged => "r",
            Self::Siege => "s",
        }
    }

    #[must_use]
    pub fn from_token(token: &str) -> Option<Self> {
        match token {
            "m" | "close" | "melee" => Some(Self::Close),
            "r" | "ranged" | "range" => Some(Self::Ranged),
            "s" | "siege" => Some(Self::Siege),
            _ => None,
        }
    }

    /// Returns the paired row for Agile units (`Close <-> Ranged`).
    #[must_use]
    pub const fn other_agile_row(self) -> Option<Self> {
        match self {
            Self::Close => Some(Self::Ranged),
            Self::Ranged => Some(Self::Close),
            Self::Siege => None,
        }
    }
}

/// Weather card effect types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeatherKind {
    #[serde(alias = "Frost", alias = "biting_frost")]
    Frost,
    #[serde(alias = "Fog", alias = "impenetrable_fog")]
    Fog,
    #[serde(alias = "Rain", alias = "torrential_rain")]
    Rain,
    #[serde(alias = "SkelligeStorm", alias = "storm")]
    SkelligeStorm,
    #[serde(alias = "Clear", alias = "clear_weather")]
    Clear,
}

impl WeatherKind {
    /// Whether this weather card degrades strength on `row`.
    #[must_use]
    pub const fn affects_row(self, row: CombatRow) -> bool {
        matches!(
            (self, row),
            (Self::Frost, CombatRow::Close)
                | (Self::Fog | Self::SkelligeStorm, CombatRow::Ranged)
                | (Self::Rain | Self::SkelligeStorm, CombatRow::Siege)
        )
    }

    /// Primary row associated with single-row weather cards.
    #[must_use]
    pub const fn single_row(self) -> Option<CombatRow> {
        match self {
            Self::Frost => Some(CombatRow::Close),
            Self::Fog => Some(CombatRow::Ranged),
            Self::Rain => Some(CombatRow::Siege),
            Self::SkelligeStorm | Self::Clear => None,
        }
    }
}

/// Effect occupying a combat row's single special slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowSlotKind {
    #[serde(alias = "Horn")]
    Horn,
    #[serde(alias = "Mardroeme")]
    Mardroeme,
}

/// High-level card category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    #[serde(alias = "Leader")]
    Leader,
    #[serde(alias = "Unit")]
    Unit,
    #[serde(alias = "Special")]
    Special,
    #[serde(alias = "Weather")]
    Weather,
    #[serde(alias = "Token")]
    Token,
}

/// Sprite art style classification for QA and fallback rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtStyle {
    #[serde(alias = "FfrkCharacter")]
    FfrkCharacter,
    #[serde(alias = "PixelMonster")]
    PixelMonster,
    #[serde(alias = "HeraldicEmblem")]
    HeraldicEmblem,
}

/// Witcher 3 content release origin for canonical 185-card audit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expansion {
    #[serde(alias = "Base")]
    Base,
    #[serde(alias = "HeartsOfStone")]
    HeartsOfStone,
    #[serde(alias = "BloodAndWine")]
    BloodAndWine,
    #[serde(alias = "NextGen404", alias = "next_gen_404", alias = "nextgen_404")]
    NextGen404,
}

/// Stable canonical card definition identifier (`0..=184`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CardDefId(pub u16);

impl fmt::Display for CardDefId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Unique runtime identifier for a physical card or summoned token instance inside a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CardInstanceId(pub u32);

impl fmt::Display for CardInstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// A concrete card copy or summoned token inside a match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CardInstance {
    pub id: CardInstanceId,
    pub def_id: CardDefId,
}
