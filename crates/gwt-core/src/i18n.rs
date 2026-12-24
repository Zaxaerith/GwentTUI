// SPDX-License-Identifier: GPL-3.0-only
//! 4-language (`zh-CN`, `zh-TW`, `en`, `ja`) localization catalog contracts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const I18N_SCHEMA_VERSION: u8 = 1;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Locale {
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "ja")]
    Ja,
}

impl Locale {
    pub const ALL: [Self; 4] = [Self::ZhCn, Self::ZhTw, Self::En, Self::Ja];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[derive(Debug, Error)]
pub enum I18nError {
    #[error("unsupported locale '{0}'")]
    UnsupportedLocale(String),
    #[error("unsupported i18n schema version {0}")]
    UnsupportedSchemaVersion(u8),
    #[error("invalid i18n JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("missing required locale '{0}'")]
    MissingLocale(&'static str),
    #[error("locale '{locale}' is missing key '{key}'")]
    MissingKey { locale: String, key: String },
}

impl FromStr for Locale {
    type Err = I18nError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "zh-CN" | "zh_CN" | "zh-cn" => Ok(Self::ZhCn),
            "zh-TW" | "zh_TW" | "zh-tw" => Ok(Self::ZhTw),
            "en" | "EN" | "en-US" => Ok(Self::En),
            "ja" | "JA" | "ja-JP" => Ok(Self::Ja),
            other => Err(I18nError::UnsupportedLocale(other.to_string())),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct I18nCatalog {
    pub schema_version: u8,
    pub locales: BTreeMap<String, BTreeMap<String, String>>,
}

impl I18nCatalog {
    pub fn from_json_str(json: &str) -> Result<Self, I18nError> {
        let catalog: Self = serde_json::from_str(json)?;
        if catalog.schema_version != I18N_SCHEMA_VERSION {
            return Err(I18nError::UnsupportedSchemaVersion(catalog.schema_version));
        }
        Ok(catalog)
    }

    #[must_use]
    pub fn get(&self, locale: &str, key: &str) -> Option<&str> {
        self.locales
            .get(locale)
            .and_then(|table| table.get(key))
            .or_else(|| self.locales.get("en").and_then(|table| table.get(key)))
            .map(String::as_str)
    }

    #[must_use]
    pub fn get_locale(&self, locale: Locale, key: &str) -> Option<&str> {
        self.get(locale.code(), key)
    }

    /// Verifies that all 4 required locales exist and contain 100% synchronized key sets.
    pub fn validate_sync(&self) -> Result<(), I18nError> {
        let mut all_keys: BTreeSet<&str> = BTreeSet::new();
        for locale in Locale::ALL {
            let Some(table) = self.locales.get(locale.code()) else {
                return Err(I18nError::MissingLocale(locale.code()));
            };
            for key in table.keys() {
                all_keys.insert(key.as_str());
            }
        }
        for locale in Locale::ALL {
            let table = &self.locales[locale.code()];
            for &key in &all_keys {
                if !table.contains_key(key) {
                    return Err(I18nError::MissingKey {
                        locale: locale.code().to_string(),
                        key: key.to_string(),
                    });
                }
            }
        }
        Ok(())
    }
}
