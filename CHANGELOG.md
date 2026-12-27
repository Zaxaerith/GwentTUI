# Changelog

Notable changes to Witcher 3 Gwent TUI are documented here.

## [1.2.1] - 2026-12-27

### Added

- Added an original 16-bit pixel application icon as a text-based `.px v3` sprite.
- Embedded the Windows `.exe` application icon as a native Win32 resource at compile time using a zero-dependency Rust build script; no binary icon file is required in the repository.
- Reworked the public README with bilingual project branding, feature and game-mode summaries, five-platform downloads, controls, build/CLI/GWI/arena references, and licensing information.
- Added automated, formatted GitHub Release Notes generated from the matching version section in this changelog.

## [1.2.0] - 2026-12-26

### Added

- **8-slot named Free Mode deck builder & preset cloning**: Expanded custom Free Mode decks to 8 named slots per profile (with backward-compatible save loading), official preset cloning into editable slots, card sorting/ability filtering, and tactical curve / muster brick-risk analytics (`DeckAnalytics`).
- **Portable `gwd1:` deck share codes**: Added deterministic deck import/export codes (`gwd1:` prefix) with clipboard copy support via OSC 52.
- **Tavern Draft Arena**: Added a replayable draft mode featuring 26 rounds of 3-pick drafting, a 5-win / 3-loss run structure, medals, and resumable run persistence.
- **Tavern Gauntlet**: Added an endless win-streak challenge mode with persistent progress tracking and escalating NPC runs.
- **Expanded puzzle suite (24 official puzzles)**: Added 6 high-difficulty *Blood and Wine* themed puzzles (`p19`–`p24`, tier distribution `[4/6/7/7]`) with synchronized 4-locale entries and updated data validation.
- **Self-play benchmark CLI (`gwt-engine --arena`)**: Added deterministic headless self-play benchmarking (`--games`, `--p1`, `--p2`, `--diff-p1`, `--diff-p2`, `--seed`, and `--json` for `ArenaReport` JSON output).
- **Coach What-If branch play**: Added branch hand-off from post-match Coach review so players can take over and play out alternative lines directly.
- **AI vs AI Spectator mode**: Added watch-only matches between AI opponents inside the game client.
- **Tavern Banter (32 named NPCs, 4 locales)**: Added `assets/data/banter.v1.json` with 32 canonical named character opening/win/loss lines synchronized across `zh-CN`, `zh-TW`, `en`, and `ja` (1,010 i18n keys × 4 locales).
- **Miraculous Guide quick card lookup**: Added direct jump navigation from missing cards to their corresponding NPC/shop source.
- **Tournament bracket view & 22-settlement Continent map**: Added visual bracket display for both 4-round tournaments and settlement selection across all 22 settlements on the Continent map.
- **Batch skin conversion & map cleanup**: Extended `tools/img2px.py` with `--batch` directory conversion (writing `source: adapted-local` assets into `assets_override/`) and `--map-clean` light-margin cropping / noise cleanup for custom map overrides.

### Changed

- **AI macro-strategy, R1 anti-forfeit reshaping & Bayesian inference**: Reworked AI macro-strategy and Pass valuation to prevent premature R1 forfeits and instant-pass regressions, and upgraded Master-level opponent inference with Bayesian tracking over masked `BotView` information only.
- **Battlefield entity card art & strong event feedback**: Rendered the six-row battlefield and raised hand as full pixel-portrait card faces across all terminal breakpoints, with animated feedback for game events and round-result settlement banners.
- **Mulligan popup & click fixes**: Fixed Mulligan card-exchange modal and bottom-hand click handling, and added portrait rendering with inspector linkage in the Mulligan overlay.

## [1.1.0] - 2026-12-25

### Added

- **Global Free Mode**: Added a persistent mode toggle (`free_mode` in `settings.json`, synchronized across the top-bar pill, keybinding shortcut, and Settings) that opens all 185 cards, all 22 leaders, all 6 regions, all 72 NPC opponents, and both 4-round tournaments without affecting career progression, crowns, or achievements.
- **Independent free decks**: Added `free_decks` storage in `progress.v1.json` (one custom deck per faction) with backward-compatible defaults for `v1.0.0` saves.
- **Expanded Quick Match**: Added support for choosing custom free decks, career decks, and any of the 72 canonical NPC opponents for sparring.

### Changed

- **Reworked Continent map artwork**: Replaced `assets/sprites/maps/continent_map.px` with an original parchment-toned west-sea/east-continent map featuring layered mountain ridges, natural coastlines, organic forests, and the six-island Skellige archipelago.
- **Canonical 72-NPC world audit**: Corrected six groups of Witcher 3 NPC inaccuracies in `assets/data/world.v1.json` (with synchronized 4-locale entries in `assets/i18n/i18n.v1.json`), including the 4 Beauclair tournament opponents (`Hamal ogn Dangbahli`, `Ambassador von Hinn`, `Count Martin Monnier`, and `Yaki Rafiberg`), `Barnabas-Basil Foulty`, the 3 Vegelbud masquerade nobles, the Hearts of Stone wedding halfling player, `Ravik`, and removal of 4 non-playing NPCs while preserving full career card collectability.
- **UI and rendering polish**: Removed blue-margin letterboxing on the career map viewport and resolved 10+ UI, input, focus-loss, and rendering edge cases discovered during the `v1.0.0` audit.

### Quality and release

- Upgraded CI and Release workflows to a 5-platform free official runner matrix: `windows-x86_64` (`windows-latest`), `linux-x86_64` (`ubuntu-latest`), `linux-aarch64` (`ubuntu-24.04-arm`), `macos-x86_64` (`macos-15-intel`), and `macos-aarch64` (cross-compiled on `macos-15-intel` with `lipo -info` / `file` verification).
- Enabled `workflow_dispatch` on both workflows and added `actions/setup-python@v5` (`3.12`) to the release `package` job to fix missing `python` on macOS.
- Release publishing uploads 10 assets (5 platform archives + 5 `.sha256` checksum files).

## [1.0.0] - 2026-12-24

### Added

- Released the standalone `gwt` terminal game and independent `gwt-engine` binary with GWI v1 stdio support.
- Completed the canonical 185-entry Witcher 3 Complete Edition card catalog: 22 leaders, 150 deck-buildable units, 9 special/weather cards, and 4 tokens.
- Added the full five-faction ruleset, deterministic game core, masked `BotView` interface, replay/career systems, and 24 differential rule fixtures.
- Added AI search, legal-action/evaluation commands, deterministic puzzle solving, and post-match Coach review.
- Added 18 verified puzzles, 5 interactive tutorial lessons with 16 exercises, and four synchronized locales.
- Completed 201 original `.px v3` pixel-art assets, including original character portraits, faction art, UI sprites, and the Continent map.
- Completed terminal game screens for matches, career, deck building, collection, puzzles, tutorials, daily play, workshop, achievements, replays, and Coach review.
- Added keyboard, mouse, and gamepad input, seven themes, TrueColor half-block rendering, text-only fallback, and a standalone pixel-art gallery.
- Added public data/artifact validation and DMCA-strip checks.

### Quality and release

- Added Linux, macOS, and Windows CI checks for data/assets, formatting, Clippy, tests, and both release binaries.
- Added tag-triggered three-platform release archives with SHA-256 checksum files.
- Published under GPL-3.0-only with an explicit unofficial fan-project notice.
