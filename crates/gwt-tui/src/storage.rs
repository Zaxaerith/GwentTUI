// SPDX-License-Identifier: GPL-3.0-only
//! Three-track atomic local persistence (`storage.rs`):
//! - Track 1: `settings.json` (locale, 7 themes, graphics mode, anim speed, PassConfirmMode, controls)
//! - Track 2: `career.v1.json` (`gwt_core::CareerState`)
//! - Track 3: `progress.v1.json` + `replays/*.json`
//!
//! Every write uses `.tmp.<pid>.<ns>` + `serde_json::to_writer_pretty` + `sync_all` + atomic `rename`.
//! Corrupt JSON files are automatically renamed to `.corrupt.<ts>.json` without crashing.

use crate::data::{Locale, Result};
use crate::input::{AnimSpeed, ControlConfig, PassConfirmMode};
use crate::renderer::halfblock::GraphicsMode;
use crate::theme::ThemeId;
use gwt_core::{
    AchievementTracker, CareerState, CustomPuzzle, DailyScore, DeckList, DraftSession, DraftStats,
    Faction, GauntletSession, GauntletStats, NAMED_DECK_SLOTS, NamedDeckSlot, ReplayRecord,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressRecord {
    #[serde(default = "default_progress_schema")]
    pub schema_version: u8,
    #[serde(default)]
    pub solved_puzzles: BTreeSet<String>,
    #[serde(default)]
    pub completed_tutorials: BTreeSet<String>,
    #[serde(default)]
    pub daily_scores: BTreeMap<String, DailyScore>,
    #[serde(default)]
    pub achievements: AchievementTracker,
    #[serde(default)]
    pub workshop_puzzles: Vec<CustomPuzzle>,
    #[serde(default)]
    pub free_decks: BTreeMap<Faction, DeckList>,
    #[serde(default = "default_named_decks")]
    pub named_decks: Vec<Option<NamedDeckSlot>>,
    #[serde(default)]
    pub active_draft: Option<DraftSession>,
    #[serde(default)]
    pub draft_stats: DraftStats,
    #[serde(default)]
    pub active_gauntlet: Option<GauntletSession>,
    #[serde(default)]
    pub gauntlet_stats: GauntletStats,
}

const fn default_progress_schema() -> u8 {
    1
}

fn default_named_decks() -> Vec<Option<NamedDeckSlot>> {
    vec![None; NAMED_DECK_SLOTS]
}

impl ProgressRecord {
    pub fn ensure_named_slots(&mut self) {
        if self.named_decks.len() < NAMED_DECK_SLOTS {
            self.named_decks.resize(NAMED_DECK_SLOTS, None);
        } else if self.named_decks.len() > NAMED_DECK_SLOTS {
            self.named_decks.truncate(NAMED_DECK_SLOTS);
        }
    }
}

impl Default for ProgressRecord {
    fn default() -> Self {
        Self {
            schema_version: 1,
            solved_puzzles: BTreeSet::new(),
            completed_tutorials: BTreeSet::new(),
            daily_scores: BTreeMap::new(),
            achievements: AchievementTracker::default(),
            workshop_puzzles: Vec::new(),
            free_decks: BTreeMap::new(),
            named_decks: default_named_decks(),
            active_draft: None,
            draft_stats: DraftStats::default(),
            active_gauntlet: None,
            gauntlet_stats: GauntletStats::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsRecord {
    #[serde(default = "default_locale")]
    pub locale: Locale,
    #[serde(default)]
    pub theme: ThemeId,
    #[serde(default)]
    pub graphics_mode: GraphicsMode,
    #[serde(default)]
    pub anim_speed: AnimSpeed,
    #[serde(default)]
    pub pass_confirm_mode: PassConfirmMode,
    #[serde(default)]
    pub controls: ControlConfig,
    #[serde(default)]
    pub free_mode: bool,
}

const fn default_locale() -> Locale {
    Locale::ZhCn
}

impl Default for SettingsRecord {
    fn default() -> Self {
        Self {
            locale: Locale::ZhCn,
            theme: ThemeId::TavernOak,
            graphics_mode: GraphicsMode::Halfblock,
            anim_speed: AnimSpeed::Normal,
            pass_confirm_mode: PassConfirmMode::Both,
            controls: ControlConfig::default(),
            free_mode: false,
        }
    }
}

pub struct Storage {
    pub root: PathBuf,
}

pub fn default_save_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(appdata) = env::var("APPDATA")
        && !appdata.trim().is_empty()
    {
        return PathBuf::from(appdata).join("Witcher3GwentTUI");
    }
    #[cfg(not(windows))]
    if let Ok(xdg) = env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return PathBuf::from(xdg).join("witcher3-gwent-tui");
    }
    if let Ok(home) = env::var("HOME").or_else(|_| env::var("USERPROFILE"))
        && !home.trim().is_empty()
    {
        return PathBuf::from(home).join(".witcher3-gwent-tui");
    }
    PathBuf::from(".gwt-save")
}

pub fn timestamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

pub fn write_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let parent = path.parent().ok_or("save path has no parent")?;
    fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .ok_or("save path has no file name")?
            .to_string_lossy(),
        std::process::id(),
        timestamp()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let result = (|| -> Result<()> {
        serde_json::to_writer_pretty(&mut file, value)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        #[cfg(unix)]
        File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() && temporary.try_exists()? {
        let _ = fs::remove_file(&temporary);
    }
    result
}

pub fn backup_corrupt_file(path: &Path) -> io::Result<PathBuf> {
    let backup = path.with_extension(format!("corrupt.{}.json", timestamp()));
    fs::rename(path, &backup)?;
    Ok(backup)
}

#[allow(dead_code)]
impl Storage {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn read<T: DeserializeOwned>(&self, relative: &str) -> Result<Option<T>> {
        let path = self.root.join(relative);
        if !path.try_exists()? {
            return Ok(None);
        }
        match serde_json::from_reader(File::open(&path)?) {
            Ok(value) => Ok(Some(value)),
            Err(error) => {
                let backup = backup_corrupt_file(&path)?;
                Err(format!(
                    "{}: {error}; backed up to {}",
                    path.display(),
                    backup.display()
                )
                .into())
            }
        }
    }

    pub fn write<T: Serialize>(&self, relative: &str, value: &T) -> Result<()> {
        write_atomic(&self.root.join(relative), value)
    }

    pub fn load_settings(&self) -> (SettingsRecord, Option<String>) {
        match self.read::<SettingsRecord>("settings.json") {
            Ok(Some(rec)) => (rec, None),
            Ok(None) => (SettingsRecord::default(), None),
            Err(err) => (SettingsRecord::default(), Some(err.to_string())),
        }
    }

    pub fn save_settings(&self, settings: &SettingsRecord) -> Result<()> {
        self.write("settings.json", settings)
    }

    pub fn has_career_save(&self) -> bool {
        self.root.join("career.v1.json").exists()
    }

    pub fn load_career(&self) -> (Option<CareerState>, Option<String>) {
        match self.read::<CareerState>("career.v1.json") {
            Ok(val) => (val, None),
            Err(err) => (None, Some(err.to_string())),
        }
    }

    pub fn save_career(&self, career: &CareerState) -> Result<()> {
        self.write("career.v1.json", career)
    }

    pub fn load_progress(&self) -> (ProgressRecord, Option<String>) {
        match self.read::<ProgressRecord>("progress.v1.json") {
            Ok(Some(mut val)) => {
                val.ensure_named_slots();
                (val, None)
            }
            Ok(None) => (ProgressRecord::default(), None),
            Err(err) => (ProgressRecord::default(), Some(err.to_string())),
        }
    }

    pub fn save_progress(&self, progress: &ProgressRecord) -> Result<()> {
        self.write("progress.v1.json", progress)
    }

    pub fn save_replay(&self, record: &ReplayRecord) -> Result<String> {
        let dir = self.root.join("replays");
        fs::create_dir_all(&dir)?;
        let ts = timestamp();
        let slug: String = record
            .metadata
            .label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(18)
            .collect();
        let name = if slug.is_empty() {
            format!("match_{ts}.json")
        } else {
            format!("{ts}_{slug}.json")
        };
        let rel = format!("replays/{name}");
        write_atomic(&self.root.join(&rel), record)?;
        Ok(rel)
    }

    pub fn load_all_replays(&self) -> Vec<(String, ReplayRecord)> {
        let Ok(files) = self.replay_files() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for rel in files {
            let path = self.root.join(&rel);
            match fs::read_to_string(&path) {
                Ok(text) => match ReplayRecord::from_json_str(&text) {
                    Ok(rec) => out.push((rel, rec)),
                    Err(_) => {
                        let _ = backup_corrupt_file(&path);
                    }
                },
                Err(_) => {
                    let _ = backup_corrupt_file(&path);
                }
            }
        }
        out
    }

    pub fn replay_files(&self) -> Result<Vec<String>> {
        let dir = self.root.join("replays");
        let mut files = Vec::new();
        if dir.try_exists()? {
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                if entry.path().extension().is_some_and(|ext| ext == "json")
                    && !entry.file_name().to_string_lossy().contains(".corrupt.")
                {
                    files.push(format!("replays/{}", entry.file_name().to_string_lossy()));
                }
            }
        }
        files.sort_by(|a, b| b.cmp(a));
        Ok(files)
    }

    pub fn reset_all(&self) -> Result<()> {
        for rel in ["settings.json", "career.v1.json", "progress.v1.json"] {
            let path = self.root.join(rel);
            if path.try_exists()? {
                fs::remove_file(path)?;
            }
        }
        let replay_dir = self.root.join("replays");
        if replay_dir.try_exists()? {
            let _ = fs::remove_dir_all(&replay_dir);
        }
        Ok(())
    }
}
