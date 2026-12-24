# Changelog

Notable changes to Witcher 3 Gwent TUI are documented here.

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
