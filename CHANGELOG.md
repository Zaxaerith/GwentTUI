# Changelog

Notable changes to Witcher 3 Gwent TUI are documented here.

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
