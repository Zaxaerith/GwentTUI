// SPDX-License-Identifier: GPL-3.0-only
//! Three-layer `.px v3` sprite loader:
//! `assets_override/` (highest) -> `--assets-dir` -> embedded (`build.rs`),
//! with `Ctrl+R` hot reload, `--original-art-only` filtering, and graceful
//! faction heraldic emblem fallback when individual card sprites are absent.

use crate::{data::Result, embedded::EMBEDDED_PX3, renderer::px3::Sprite};
use gwt_core::Faction;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub struct Sprites {
    map: BTreeMap<String, Sprite>,
    override_root: Option<PathBuf>,
    local_override_root: PathBuf,
    original_art_only: bool,
}

impl Sprites {
    pub fn load(root: Option<&Path>, original_art_only: bool) -> Result<Self> {
        let mut sprites = Self {
            map: BTreeMap::new(),
            override_root: root.map(Path::to_path_buf),
            local_override_root: PathBuf::from("assets_override"),
            original_art_only,
        };
        sprites.reload()?;
        Ok(sprites)
    }

    pub fn reload(&mut self) -> Result<usize> {
        let mut map = BTreeMap::new();

        // Layer 3 (lowest): embedded sprites from build.rs
        for &(key, text) in EMBEDDED_PX3 {
            let sprite = Sprite::parse(text).map_err(|error| format!("{key}: {error}"))?;
            if !self.original_art_only || sprite.is_original() {
                map.insert(key.to_owned(), sprite);
            }
        }

        // Layer 2: explicit --assets-dir override
        if let Some(root) = &self.override_root {
            Self::load_layer(root, self.original_art_only, &mut map)?;
        }

        // Layer 1 (highest): local ./assets_override/ directory
        Self::load_layer(&self.local_override_root, self.original_art_only, &mut map)?;

        let count = map.len();
        self.map = map;
        Ok(count)
    }

    fn load_layer(
        root: &Path,
        original_art_only: bool,
        map: &mut BTreeMap<String, Sprite>,
    ) -> Result<()> {
        let sprites_sub = root.join("sprites");
        if sprites_sub.try_exists()? && sprites_sub.is_dir() {
            Self::visit(&sprites_sub, &sprites_sub, original_art_only, map)?;
        } else if root.try_exists()? && root.is_dir() {
            Self::visit(root, root, original_art_only, map)?;
        }
        Ok(())
    }

    fn visit(
        root: &Path,
        dir: &Path,
        original_art_only: bool,
        map: &mut BTreeMap<String, Sprite>,
    ) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                Self::visit(root, &path, original_art_only, map)?;
            } else if path.extension().is_some_and(|ext| ext == "px") {
                let key = path
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let sprite = Sprite::parse(&fs::read_to_string(&path)?)
                    .map_err(|error| format!("{key}: {error}"))?;
                if !original_art_only || sprite.is_original() {
                    map.insert(key, sprite);
                }
            }
        }
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<&Sprite> {
        self.map.get(key)
    }

    pub fn faction_emblem(&self, faction: Faction) -> Option<&Sprite> {
        let key = match faction {
            Faction::NorthernRealms => "factions/northern_realms.px",
            Faction::Nilfgaard => "factions/nilfgaard.px",
            Faction::ScoiaTael => "factions/scoiatael.px",
            Faction::Monsters => "factions/monsters.px",
            Faction::Skellige => "factions/skellige.px",
            Faction::Neutral => "ui/title_crest.px",
        };
        self.map
            .get(key)
            .or_else(|| self.map.get("ui/title_crest.px"))
    }

    /// Resolve a card's sprite, gracefully falling back to its faction heraldic emblem
    /// if the individual card sprite has not been painted yet or was stripped.
    pub fn card_or_fallback(&self, sprite_key: &str, faction: Faction) -> (Option<&Sprite>, bool) {
        if let Some(sp) = self.map.get(sprite_key) {
            (Some(sp), false)
        } else {
            (self.faction_emblem(faction), true)
        }
    }

    /// Resolve the HD Continent map sprite (`maps/continent_map.px`).
    pub fn continent_map(&self) -> Option<&Sprite> {
        self.map.get("maps/continent_map.px")
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn keys(&self) -> Vec<String> {
        self.map.keys().cloned().collect()
    }
}
