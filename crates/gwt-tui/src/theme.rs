// SPDX-License-Identifier: GPL-3.0-only
//! Seven Witcher-world terminal themes (`ThemeId`, default `TavernOak`) and
//! 3-stop faction card gradients for zero-white-bar Halfblock rendering (`docs/06 §1`).

use crate::data::{Locale, pick4};
use gwt_core::Faction;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn to_color(self) -> Color {
        Color::Rgb(self.0, self.1, self.2)
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| -> u8 {
            ((f32::from(a) + (f32::from(b) - f32::from(a)) * t).round()).clamp(0.0, 255.0) as u8
        };
        Self(
            mix(self.0, other.0),
            mix(self.1, other.1),
            mix(self.2, other.2),
        )
    }
}

/// 3-stop vertical gradient for compositing transparent `.px v3` card backgrounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardGradient {
    pub top: Rgb,
    pub mid: Rgb,
    pub bottom: Rgb,
}

impl CardGradient {
    pub fn sample_color(self, py: usize, total_px_h: usize) -> Color {
        if total_px_h <= 1 {
            return self.mid.to_color();
        }
        let t = (py as f32) / ((total_px_h - 1) as f32);
        let rgb = if t <= 0.5 {
            self.top.lerp(self.mid, t * 2.0)
        } else {
            self.mid.lerp(self.bottom, (t - 0.5) * 2.0)
        };
        rgb.to_color()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeId {
    #[default]
    TavernOak,
    NorthernSteel,
    NilfgaardGold,
    BrokilonMoss,
    WildHuntFrost,
    ToussaintWine,
    Monochrome,
}

impl ThemeId {
    pub const ALL: [ThemeId; 7] = [
        ThemeId::TavernOak,
        ThemeId::NorthernSteel,
        ThemeId::NilfgaardGold,
        ThemeId::BrokilonMoss,
        ThemeId::WildHuntFrost,
        ThemeId::ToussaintWine,
        ThemeId::Monochrome,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Self::TavernOak => "tavern-oak",
            Self::NorthernSteel => "northern-steel",
            Self::NilfgaardGold => "nilfgaard-gold",
            Self::BrokilonMoss => "brokilon-moss",
            Self::WildHuntFrost => "wild-hunt-frost",
            Self::ToussaintWine => "toussaint-wine",
            Self::Monochrome => "monochrome",
        }
    }

    pub const fn cli_help_list() -> &'static str {
        "tavern-oak | northern-steel | nilfgaard-gold | brokilon-moss | wild-hunt-frost | toussaint-wine | monochrome"
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tavern-oak" | "tavern_oak" | "tavern" | "oak" => Some(Self::TavernOak),
            "northern-steel" | "northern_steel" | "northern" | "steel" => Some(Self::NorthernSteel),
            "nilfgaard-gold" | "nilfgaard_gold" | "nilfgaard" => Some(Self::NilfgaardGold),
            "brokilon-moss" | "brokilon_moss" | "brokilon" | "moss" => Some(Self::BrokilonMoss),
            "wild-hunt-frost" | "wild_hunt_frost" | "frost" | "wild-hunt" => {
                Some(Self::WildHuntFrost)
            }
            "toussaint-wine" | "toussaint_wine" | "toussaint" | "wine" => Some(Self::ToussaintWine),
            "monochrome" | "mono" | "high-contrast" => Some(Self::Monochrome),
            _ => None,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::TavernOak => Self::NorthernSteel,
            Self::NorthernSteel => Self::NilfgaardGold,
            Self::NilfgaardGold => Self::BrokilonMoss,
            Self::BrokilonMoss => Self::WildHuntFrost,
            Self::WildHuntFrost => Self::ToussaintWine,
            Self::ToussaintWine => Self::Monochrome,
            Self::Monochrome => Self::TavernOak,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::TavernOak => Self::Monochrome,
            Self::NorthernSteel => Self::TavernOak,
            Self::NilfgaardGold => Self::NorthernSteel,
            Self::BrokilonMoss => Self::NilfgaardGold,
            Self::WildHuntFrost => Self::BrokilonMoss,
            Self::ToussaintWine => Self::WildHuntFrost,
            Self::Monochrome => Self::ToussaintWine,
        }
    }

    pub const fn name(self, locale: Locale) -> &'static str {
        match self {
            Self::TavernOak => pick4(
                locale,
                "酒馆橡木 (Tavern Oak)",
                "酒館橡木 (Tavern Oak)",
                "Tavern Oak",
                "酒場のオーク (Tavern Oak)",
            ),
            Self::NorthernSteel => pick4(
                locale,
                "北方钢铁 (Northern Steel)",
                "北方鋼鐵 (Northern Steel)",
                "Northern Steel",
                "北方の鋼鉄 (Northern Steel)",
            ),
            Self::NilfgaardGold => pick4(
                locale,
                "尼弗迦德黑金 (Nilfgaard Gold)",
                "尼弗迦德黑金 (Nilfgaard Gold)",
                "Nilfgaard Gold",
                "ニルフガード黒金 (Nilfgaard Gold)",
            ),
            Self::BrokilonMoss => pick4(
                locale,
                "布洛克莱昂 (Brokilon Moss)",
                "布洛克萊昂 (Brokilon Moss)",
                "Brokilon Moss",
                "ブロキロンの苔 (Brokilon Moss)",
            ),
            Self::WildHuntFrost => pick4(
                locale,
                "狂猎冰霜 (Wild Hunt Frost)",
                "狂獵冰霜 (Wild Hunt Frost)",
                "Wild Hunt Frost",
                "ワイルドハント霜 (Wild Hunt Frost)",
            ),
            Self::ToussaintWine => pick4(
                locale,
                "陶森特酒庄 (Toussaint Wine)",
                "陶森特酒莊 (Toussaint Wine)",
                "Toussaint Wine",
                "トゥサン葡萄酒 (Toussaint Wine)",
            ),
            Self::Monochrome => pick4(
                locale,
                "高对比无障碍 (Monochrome)",
                "高對比無障礙 (Monochrome)",
                "Monochrome (High Contrast)",
                "高コントラスト (Monochrome)",
            ),
        }
    }

    pub const fn palette(self) -> ThemePalette {
        match self {
            Self::TavernOak => ThemePalette {
                bg: Color::Rgb(0x18, 0x12, 0x0E),
                panel_bg: Color::Rgb(0x26, 0x1D, 0x16),
                panel_bg_alt: Color::Rgb(0x1E, 0x17, 0x12),
                board_mat: Color::Rgb(0x21, 0x1A, 0x14),
                board_mat_alt: Color::Rgb(0x2A, 0x20, 0x17),
                border: Color::Rgb(0x8C, 0x6F, 0x42),
                border_subtle: Color::Rgb(0x4A, 0x39, 0x28),
                border_focus: Color::Rgb(0xDF, 0xB9, 0x68),
                text: Color::Rgb(0xF2, 0xE7, 0xD2),
                text_dim: Color::Rgb(0x9E, 0x8C, 0x74),
                accent: Color::Rgb(0xDF, 0xB9, 0x68),
                select_bg: Color::Rgb(0x4D, 0x3A, 0x1E),
                select_fg: Color::Rgb(0xFF, 0xF5, 0xDA),
                hero_gold: Color::Rgb(0xF6, 0xC8, 0x4C),
                buff_green: Color::Rgb(0x62, 0xD6, 0x7A),
                debuff_red: Color::Rgb(0xEA, 0x5B, 0x5B),
                ruby_alive: Color::Rgb(0xE8, 0x3A, 0x4A),
                ruby_lost: Color::Rgb(0x4E, 0x42, 0x3B),
                weather_frost: Color::Rgb(0x74, 0xC2, 0xF5),
                weather_fog: Color::Rgb(0xB8, 0xC2, 0xCC),
                weather_rain: Color::Rgb(0x5A, 0x94, 0xE6),
                weather_storm: Color::Rgb(0xB4, 0x8C, 0xF0),
                p1_accent: Color::Rgb(0x68, 0xB4, 0xF2),
                p2_accent: Color::Rgb(0xE8, 0x6A, 0x6A),
                high_contrast: false,
            },
            Self::NorthernSteel => ThemePalette {
                bg: Color::Rgb(0x11, 0x18, 0x22),
                panel_bg: Color::Rgb(0x1E, 0x2A, 0x3A),
                panel_bg_alt: Color::Rgb(0x16, 0x20, 0x2E),
                board_mat: Color::Rgb(0x17, 0x21, 0x30),
                board_mat_alt: Color::Rgb(0x1E, 0x2B, 0x3E),
                border: Color::Rgb(0x66, 0x80, 0x9E),
                border_subtle: Color::Rgb(0x36, 0x46, 0x5A),
                border_focus: Color::Rgb(0xC8, 0xD6, 0xE8),
                text: Color::Rgb(0xE6, 0xEE, 0xF7),
                text_dim: Color::Rgb(0x8A, 0x9D, 0xB5),
                accent: Color::Rgb(0xC8, 0xD6, 0xE8),
                select_bg: Color::Rgb(0x2C, 0x44, 0x66),
                select_fg: Color::Rgb(0xFF, 0xFF, 0xFF),
                hero_gold: Color::Rgb(0xF5, 0xCC, 0x56),
                buff_green: Color::Rgb(0x5E, 0xDC, 0x84),
                debuff_red: Color::Rgb(0xEE, 0x64, 0x64),
                ruby_alive: Color::Rgb(0xE8, 0x3A, 0x4A),
                ruby_lost: Color::Rgb(0x41, 0x4F, 0x60),
                weather_frost: Color::Rgb(0x88, 0xD4, 0xFF),
                weather_fog: Color::Rgb(0xC0, 0xCA, 0xD6),
                weather_rain: Color::Rgb(0x68, 0xA8, 0xF5),
                weather_storm: Color::Rgb(0xBA, 0x96, 0xF8),
                p1_accent: Color::Rgb(0x74, 0xBE, 0xFA),
                p2_accent: Color::Rgb(0xEC, 0x6E, 0x6E),
                high_contrast: false,
            },
            Self::NilfgaardGold => ThemePalette {
                bg: Color::Rgb(0x10, 0x10, 0x12),
                panel_bg: Color::Rgb(0x1C, 0x1A, 0x18),
                panel_bg_alt: Color::Rgb(0x15, 0x14, 0x13),
                board_mat: Color::Rgb(0x15, 0x14, 0x16),
                board_mat_alt: Color::Rgb(0x1E, 0x1C, 0x1A),
                border: Color::Rgb(0x98, 0x7C, 0x2E),
                border_subtle: Color::Rgb(0x46, 0x3D, 0x22),
                border_focus: Color::Rgb(0xE8, 0xC1, 0x4A),
                text: Color::Rgb(0xF2, 0xEC, 0xDC),
                text_dim: Color::Rgb(0x96, 0x8C, 0x78),
                accent: Color::Rgb(0xE8, 0xC1, 0x4A),
                select_bg: Color::Rgb(0x45, 0x37, 0x14),
                select_fg: Color::Rgb(0xFF, 0xF6, 0xD6),
                hero_gold: Color::Rgb(0xFF, 0xD6, 0x52),
                buff_green: Color::Rgb(0x66, 0xDA, 0x7A),
                debuff_red: Color::Rgb(0xEC, 0x5C, 0x5C),
                ruby_alive: Color::Rgb(0xEC, 0x38, 0x48),
                ruby_lost: Color::Rgb(0x44, 0x40, 0x3C),
                weather_frost: Color::Rgb(0x78, 0xC4, 0xF6),
                weather_fog: Color::Rgb(0xB8, 0xBE, 0xC8),
                weather_rain: Color::Rgb(0x62, 0x9E, 0xEC),
                weather_storm: Color::Rgb(0xBC, 0x90, 0xF5),
                p1_accent: Color::Rgb(0xE8, 0xC1, 0x4A),
                p2_accent: Color::Rgb(0xE2, 0x62, 0x62),
                high_contrast: false,
            },
            Self::BrokilonMoss => ThemePalette {
                bg: Color::Rgb(0x0F, 0x18, 0x14),
                panel_bg: Color::Rgb(0x1A, 0x2B, 0x22),
                panel_bg_alt: Color::Rgb(0x14, 0x21, 0x1A),
                board_mat: Color::Rgb(0x14, 0x22, 0x1B),
                board_mat_alt: Color::Rgb(0x1B, 0x2D, 0x24),
                border: Color::Rgb(0x7B, 0x8A, 0x54),
                border_subtle: Color::Rgb(0x36, 0x4C, 0x3C),
                border_focus: Color::Rgb(0xD4, 0xB4, 0x6A),
                text: Color::Rgb(0xE8, 0xF0, 0xE2),
                text_dim: Color::Rgb(0x88, 0xA0, 0x8E),
                accent: Color::Rgb(0xD4, 0xB4, 0x6A),
                select_bg: Color::Rgb(0x2B, 0x4A, 0x34),
                select_fg: Color::Rgb(0xFA, 0xFF, 0xF2),
                hero_gold: Color::Rgb(0xF0, 0xC8, 0x58),
                buff_green: Color::Rgb(0x72, 0xE4, 0x88),
                debuff_red: Color::Rgb(0xEC, 0x66, 0x62),
                ruby_alive: Color::Rgb(0xE6, 0x42, 0x4E),
                ruby_lost: Color::Rgb(0x3B, 0x4D, 0x42),
                weather_frost: Color::Rgb(0x78, 0xCC, 0xF4),
                weather_fog: Color::Rgb(0xB8, 0xCA, 0xC2),
                weather_rain: Color::Rgb(0x64, 0xA2, 0xEC),
                weather_storm: Color::Rgb(0xB4, 0x92, 0xF0),
                p1_accent: Color::Rgb(0x78, 0xD4, 0x8E),
                p2_accent: Color::Rgb(0xE8, 0x72, 0x66),
                high_contrast: false,
            },
            Self::WildHuntFrost => ThemePalette {
                bg: Color::Rgb(0x0E, 0x13, 0x20),
                panel_bg: Color::Rgb(0x1A, 0x23, 0x38),
                panel_bg_alt: Color::Rgb(0x13, 0x1A, 0x2A),
                board_mat: Color::Rgb(0x13, 0x1B, 0x2C),
                board_mat_alt: Color::Rgb(0x1A, 0x25, 0x3B),
                border: Color::Rgb(0x5C, 0x7D, 0xA8),
                border_subtle: Color::Rgb(0x2D, 0x3D, 0x5A),
                border_focus: Color::Rgb(0x9C, 0xC4, 0xF0),
                text: Color::Rgb(0xE6, 0xF0, 0xFF),
                text_dim: Color::Rgb(0x84, 0x9B, 0xBA),
                accent: Color::Rgb(0x9C, 0xC4, 0xF0),
                select_bg: Color::Rgb(0x26, 0x3C, 0x62),
                select_fg: Color::Rgb(0xFF, 0xFF, 0xFF),
                hero_gold: Color::Rgb(0xF0, 0xCB, 0x60),
                buff_green: Color::Rgb(0x66, 0xDE, 0x9C),
                debuff_red: Color::Rgb(0xF0, 0x64, 0x74),
                ruby_alive: Color::Rgb(0xEC, 0x3C, 0x58),
                ruby_lost: Color::Rgb(0x3A, 0x45, 0x5E),
                weather_frost: Color::Rgb(0x9C, 0xDE, 0xFF),
                weather_fog: Color::Rgb(0xC2, 0xCE, 0xDE),
                weather_rain: Color::Rgb(0x6E, 0xAE, 0xFC),
                weather_storm: Color::Rgb(0xC0, 0x9C, 0xFF),
                p1_accent: Color::Rgb(0x9C, 0xC4, 0xF0),
                p2_accent: Color::Rgb(0xEA, 0x6A, 0x7A),
                high_contrast: false,
            },
            Self::ToussaintWine => ThemePalette {
                bg: Color::Rgb(0x1C, 0x10, 0x14),
                panel_bg: Color::Rgb(0x2E, 0x1A, 0x22),
                panel_bg_alt: Color::Rgb(0x24, 0x14, 0x1A),
                board_mat: Color::Rgb(0x24, 0x14, 0x1A),
                board_mat_alt: Color::Rgb(0x30, 0x1B, 0x23),
                border: Color::Rgb(0xA6, 0x7A, 0x56),
                border_subtle: Color::Rgb(0x54, 0x32, 0x3E),
                border_focus: Color::Rgb(0xEC, 0xC8, 0x70),
                text: Color::Rgb(0xFA, 0xEE, 0xE6),
                text_dim: Color::Rgb(0xB4, 0x92, 0x9A),
                accent: Color::Rgb(0xEC, 0xC8, 0x70),
                select_bg: Color::Rgb(0x5A, 0x2C, 0x3C),
                select_fg: Color::Rgb(0xFF, 0xF8, 0xE6),
                hero_gold: Color::Rgb(0xFC, 0xD4, 0x62),
                buff_green: Color::Rgb(0x6E, 0xDF, 0x86),
                debuff_red: Color::Rgb(0xF4, 0x62, 0x68),
                ruby_alive: Color::Rgb(0xF6, 0x42, 0x56),
                ruby_lost: Color::Rgb(0x56, 0x3C, 0x44),
                weather_frost: Color::Rgb(0x82, 0xCC, 0xFA),
                weather_fog: Color::Rgb(0xCC, 0xC4, 0xC8),
                weather_rain: Color::Rgb(0x6E, 0xA4, 0xF2),
                weather_storm: Color::Rgb(0xC6, 0x94, 0xF8),
                p1_accent: Color::Rgb(0xEC, 0xC8, 0x70),
                p2_accent: Color::Rgb(0xF0, 0x76, 0x88),
                high_contrast: false,
            },
            Self::Monochrome => ThemePalette {
                bg: Color::Rgb(0x00, 0x00, 0x00),
                panel_bg: Color::Rgb(0x12, 0x12, 0x12),
                panel_bg_alt: Color::Rgb(0x0A, 0x0A, 0x0A),
                board_mat: Color::Rgb(0x0E, 0x0E, 0x0E),
                board_mat_alt: Color::Rgb(0x18, 0x18, 0x18),
                border: Color::Rgb(0xB0, 0xB0, 0xB0),
                border_subtle: Color::Rgb(0x52, 0x52, 0x52),
                border_focus: Color::Rgb(0xFF, 0xFF, 0xFF),
                text: Color::Rgb(0xFF, 0xFF, 0xFF),
                text_dim: Color::Rgb(0xA4, 0xA4, 0xA4),
                accent: Color::Rgb(0xFF, 0xFF, 0xFF),
                select_bg: Color::Rgb(0x3C, 0x3C, 0x3C),
                select_fg: Color::Rgb(0xFF, 0xFF, 0xFF),
                hero_gold: Color::Rgb(0xFF, 0xFF, 0xFF),
                buff_green: Color::Rgb(0xD8, 0xFF, 0xD8),
                debuff_red: Color::Rgb(0xFF, 0xB0, 0xB0),
                ruby_alive: Color::Rgb(0xFF, 0xFF, 0xFF),
                ruby_lost: Color::Rgb(0x48, 0x48, 0x48),
                weather_frost: Color::Rgb(0xE0, 0xE0, 0xE0),
                weather_fog: Color::Rgb(0xC8, 0xC8, 0xC8),
                weather_rain: Color::Rgb(0xD4, 0xD4, 0xD4),
                weather_storm: Color::Rgb(0xEC, 0xEC, 0xEC),
                p1_accent: Color::Rgb(0xFF, 0xFF, 0xFF),
                p2_accent: Color::Rgb(0xC8, 0xC8, 0xC8),
                high_contrast: true,
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub bg: Color,
    pub panel_bg: Color,
    pub panel_bg_alt: Color,
    pub board_mat: Color,
    pub board_mat_alt: Color,
    pub border: Color,
    pub border_subtle: Color,
    pub border_focus: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub select_bg: Color,
    pub select_fg: Color,
    pub hero_gold: Color,
    pub buff_green: Color,
    pub debuff_red: Color,
    pub ruby_alive: Color,
    pub ruby_lost: Color,
    pub weather_frost: Color,
    pub weather_fog: Color,
    pub weather_rain: Color,
    pub weather_storm: Color,
    pub p1_accent: Color,
    pub p2_accent: Color,
    pub high_contrast: bool,
}

impl ThemePalette {
    pub const fn faction_color(&self, faction: Faction) -> Color {
        if self.high_contrast {
            return Color::Rgb(0xFF, 0xFF, 0xFF);
        }
        match faction {
            Faction::NorthernRealms => Color::Rgb(0x5E, 0x9E, 0xE8),
            Faction::Nilfgaard => Color::Rgb(0xE6, 0xBF, 0x48),
            Faction::ScoiaTael => Color::Rgb(0x64, 0xC8, 0x7A),
            Faction::Monsters => Color::Rgb(0xE2, 0x58, 0x52),
            Faction::Skellige => Color::Rgb(0x9E, 0x7C, 0xE6),
            Faction::Neutral => Color::Rgb(0xC8, 0xB2, 0x8A),
        }
    }

    pub const fn faction_gradient(&self, faction: Faction) -> CardGradient {
        if self.high_contrast {
            return CardGradient {
                top: Rgb(0x28, 0x28, 0x28),
                mid: Rgb(0x16, 0x16, 0x16),
                bottom: Rgb(0x0A, 0x0A, 0x0A),
            };
        }
        match faction {
            Faction::NorthernRealms => CardGradient {
                top: Rgb(0x28, 0x4A, 0x7C),
                mid: Rgb(0x1A, 0x32, 0x56),
                bottom: Rgb(0x10, 0x1D, 0x34),
            },
            Faction::Nilfgaard => CardGradient {
                top: Rgb(0x4A, 0x3D, 0x1A),
                mid: Rgb(0x2B, 0x24, 0x14),
                bottom: Rgb(0x14, 0x12, 0x10),
            },
            Faction::ScoiaTael => CardGradient {
                top: Rgb(0x24, 0x54, 0x34),
                mid: Rgb(0x18, 0x38, 0x24),
                bottom: Rgb(0x0E, 0x20, 0x16),
            },
            Faction::Monsters => CardGradient {
                top: Rgb(0x68, 0x22, 0x20),
                mid: Rgb(0x42, 0x16, 0x16),
                bottom: Rgb(0x22, 0x0C, 0x0D),
            },
            Faction::Skellige => CardGradient {
                top: Rgb(0x3A, 0x2A, 0x64),
                mid: Rgb(0x24, 0x1C, 0x44),
                bottom: Rgb(0x14, 0x10, 0x28),
            },
            Faction::Neutral => CardGradient {
                top: Rgb(0x4C, 0x3B, 0x28),
                mid: Rgb(0x32, 0x26, 0x1A),
                bottom: Rgb(0x1E, 0x16, 0x10),
            },
        }
    }

    pub const fn faction_dark(&self, faction: Faction) -> Color {
        self.faction_gradient(faction).bottom.to_color()
    }
}
