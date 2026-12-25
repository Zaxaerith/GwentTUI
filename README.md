# Witcher 3 Gwent TUI

Witcher 3 Gwent TUI (`gwt`) is an offline, native Rust terminal implementation of the Gwent card game found in *The Witcher 3: Wild Hunt*. The workspace also builds `gwt-engine`, a standalone macro-strategy and puzzle-solving engine that communicates over the line-oriented GWI v1 stdio protocol.

The project targets the Complete Edition 1.31 / 4.04 card pool and rules: 185 canonical card entries, consisting of 22 leaders, 150 deck-buildable units, 9 special/weather cards, and 4 tokens. It is an unofficial fan project and is not affiliated with CD PROJEKT RED.

## Features

- **Original-game card pool and rules**: 5 factions with their original faction abilities, 22 leader abilities, round-based play, and a deterministic rules core:
  - **Northern Realms** draws a card after winning a round.
  - **Nilfgaard** wins a non-mirror tie.
  - **Scoia'tael** chooses who takes the first turn.
  - **Monsters** keeps one eligible unit on the board between rounds.
  - **Skellige** revives up to two eligible units from its graveyard at the start of round three.

  This project does not add custom card abilities or use mechanics from the standalone online *Gwent* game.
- **Full terminal game**: Ratatui interface with keyboard, mouse, and gamepad input; multiple game modes and screens include local matches, career, deck building, collection, puzzles, tutorials, daily play, workshop, achievements, replays, and post-match Coach review.
- **Global Free Mode & Career Mode**: Switch between progression-locked Career Mode and Free Mode (`free_mode` in `settings.json`, toggled from the header mode pill, screen shortcut, or Settings). Free Mode opens all 185 cards, 22 leaders, independent per-faction `free_decks` (`progress.v1.json`), all 6 regions, both 4-round tournaments, and sparring against any of the 72 canonical NPC opponents without modifying career unlocks, crowns, or achievements.
- **Standalone AI engine**: `gwt-engine` offers macro-strategy search, legal-action and position-evaluation commands, and puzzle solving through GWI v1.
- **Original pixel-art assets**: 201 original `.px v3` sprites, including all 185 card entries, 22 leader portraits, faction emblems, UI art, and a Continent map. Character portraits use an original 16-bit, Final Fantasy Record Keeper (FFRK)-inspired chibi presentation; monsters, heraldry, and maps use original pixel-art designs. No game-extracted artwork is included.
- **Four locales**: Simplified Chinese (`zh-CN`), Traditional Chinese (`zh-TW`), English (`en`), and Japanese (`ja`).
- **Terminal-friendly rendering**: TrueColor half-block rendering with a text-only fallback, seven themes including a monochrome high-contrast theme, and a standalone sprite gallery.
- **Local-first and private**: No network or audio dependencies. AI and external engines receive masked `BotView` position data rather than unrevealed opponent information.

## Prebuilt binaries (5 platforms)

Tagged releases publish archives and SHA-256 checksums for five targets:

- `windows-x86_64` (`.zip`)
- `linux-x86_64` (`.tar.gz`)
- `linux-aarch64` (`.tar.gz`, built natively on `ubuntu-24.04-arm`)
- `macos-x86_64` (`.tar.gz`, built natively on `macos-15-intel`)
- `macos-aarch64` (`.tar.gz`, cross-compiled on `macos-15-intel` and verified with `lipo -info` / `file`)

## Build

Install the stable Rust toolchain (Rust 2024 Edition support) and Python 3 for the asset checks. On Linux, install `pkg-config` and `libudev-dev` for gamepad support.

From the repository root:

```sh
python tools/validate_data.py
python tools/sprite_qa.py --check
python tools/public_source_check.py --check-dmca-strip

cargo build --release --locked -p gwt-ai --bin gwt-engine
cargo build --release --locked -p gwt-tui --bin gwt
```

The binaries are written to `target/release/` (`.exe` suffix on Windows). Run `gwt --help` for all available options.

## Run

```sh
# Launch the terminal game
target/release/gwt

# Browse the embedded pixel art
target/release/gwt --preview

# Select locale and theme
target/release/gwt --lang en --theme northern-steel

# Use an external GWI v1 engine as the second player
target/release/gwt --engine-p2 "target/release/gwt-engine"

# Start the included sample bot instead
target/release/gwt --engine-p2 "python tools/sample_gwi_bot.py"
```

On Windows, use `target\release\gwt.exe` and `target\release\gwt-engine.exe` (or the paths in the downloaded release archive).

### CLI options

| Option | Description |
| --- | --- |
| `--lang <CODE>` | Startup language: `zh-CN`, `zh-TW`, `en`, or `ja` |
| `--theme <NAME>` | Startup theme: `tavern-oak`, `northern-steel`, `nilfgaard-gold`, `brokilon-moss`, `wild-hunt-frost`, `toussaint-wine`, or `monochrome` |
| `--engine-p2 <CMD>` | Run an external GWI v1 stdio engine as the second-player opponent |
| `--assets-dir <DIR>` | Load external data/assets and `.px v3` sprites; sprites can be reloaded in-game |
| `--save-dir <DIR>` | Override the local settings and save directory |
| `--original-art-only` | Restrict sprite loading to `original-gwt` artwork |
| `--preview` | Launch the standalone `.px v3` gallery |
| `-V`, `--version` | Print version and license notice |
| `-h`, `--help` | Print CLI usage |

## GWI v1 quick reference

`gwt-engine` reads one command per line from stdin and writes responses to stdout. Start a session with `gwi` and `isready`; the engine replies with identification/options, `gwiok`, and `readyok`. Send `quit` to end the session.

Common commands:

| Command | Purpose |
| --- | --- |
| `gwi` | Protocol handshake and engine options |
| `isready` | Readiness check |
| `gwinewgame` | Reset per-game state |
| `setoption name Difficulty value <Novice\|Adept\|Veteran\|Master>` | Select search difficulty |
| `setoption name Samples value <1-256>` | Set search sample count |
| `setoption name Seed value <none\|INTEGER>` | Configure a reproducible search seed |
| `position gwpos v1:<JSON>` | Load a strictly masked `BotView` position |
| `legal` / `eval` | List legal action tokens / return a macro evaluation |
| `go [movetime MILLISECONDS\|infinite]` / `stop` | Search for an action / interrupt search |
| `quit` | Stop and exit |

Positions must be the masked `GWPos` representation (`kind: "masked"`); full or private game state is rejected. Search responses use `bestmove <token>`. For a minimal end-to-end handshake:

```sh
printf 'gwi\nisready\nquit\n' | target/release/gwt-engine
```

The included Python sample bot demonstrates the same stdio protocol and masked-position checks:

```sh
python tools/sample_gwi_bot.py
```

## License and disclaimer

Original GWT source code, tools, documentation, workflows, and `source: original-gwt` pixel art are licensed under **GPL-3.0-only**; see [LICENSE](LICENSE) and [NOTICE](NOTICE).

This is an unofficial, non-commercial fan project. It is not affiliated with, endorsed by, or sponsored by CD PROJEKT S.A., CD PROJEKT RED, or Andrzej Sapkowski. *The Witcher*, *The Witcher 3: Wild Hunt*, *Hearts of Stone*, *Blood and Wine*, and *Gwent* and related names and marks belong to their respective rights holders. No original game binaries, images, or audio are distributed by this project.
