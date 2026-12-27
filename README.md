<div align="center">

# Witcher 3 Gwent TUI

### 原版昆特牌 · 终端里的大陆之旅
### Faithful Witcher 3 Gwent, played in your terminal

[![CI](https://github.com/Zaxaerith/GwentTUI/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Zaxaerith/GwentTUI/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/Zaxaerith/GwentTUI?label=release)](https://github.com/Zaxaerith/GwentTUI/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0--only-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024-orange.svg)](https://www.rust-lang.org/)
[![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20x64%2BARM64%20%7C%20macOS%20x64%2BARM64-lightgrey.svg)](#download-prebuilt-binaries)
[![Locales](https://img.shields.io/badge/locales-4-8A63D2.svg)](#highlights--game-modes)

**An offline, native Rust terminal game inspired by the original Gwent in _The Witcher 3: Wild Hunt_.**<br>
**离线运行的原生 Rust 终端游戏，忠实呈现《巫师 3：狂猎》中的昆特牌。**

</div>

## Highlights & Game Modes

- **Original rules and card pool** — 185 canonical entries: 22 leaders, 150 deck-buildable units, 9 special/weather cards, and 4 tokens. Five original factions retain their distinct passives. No standalone online _Gwent_ mechanics or custom card rules.
- **Career across the Continent** — 72 named NPC opponents, 22 settlements across six regions, collectible rewards, and two four-round tournaments.
- **Global Free Mode** — Play without changing career unlocks or rewards. Build and name up to eight decks, clone presets, inspect deck analytics, and exchange portable `gwd1:` deck codes.
- **Tavern Draft Arena** — Draft from 26 rounds of three-card picks and pursue a five-win / three-loss run.
- **Tavern Gauntlet** — An endless win-streak challenge with escalating opponents.
- **Puzzle & learning modes** — 24 verified official puzzles and five interactive lessons with 16 exercises.
- **Coach & What-If** — Review replays after a match and branch into an alternative line you can play yourself.
- **AI spectator & benchmark** — Watch AI opponents in the game or run deterministic headless self-play with `gwt-engine --arena`.
- **Tavern Banter** — Opening, victory, and defeat lines for 32 named characters, localized in four languages.
- **Terminal presentation** — Keyboard, mouse, and gamepad support; seven themes; TrueColor pixel rendering with a text-only fallback; and a standalone sprite gallery.

The five faction passives follow the original game: Northern Realms draws after winning a round; Nilfgaard wins a non-mirror tie; Scoia'tael chooses who goes first; Monsters keeps an eligible unit between rounds; and Skellige revives up to two eligible units at the start of round three.

## Screenshots Showcase

> **Screenshots welcome.** Add Windows Terminal captures here after field testing. Upload them as GitHub `user-attachments` and link them in this section; the repository intentionally contains no screenshot or other raw image binaries.
>
> Suggested captures: title screen, six-row match board, Continent career map, leader profile, and the sprite gallery.

## Download Prebuilt Binaries

Tagged releases provide these five platform archives, each accompanied by a `.sha256` checksum file:

| Platform archive | Target |
| --- | --- |
| `gwt-windows-x86_64.zip` | Windows x86_64 |
| `gwt-linux-x86_64.tar.gz` | Linux x86_64 |
| `gwt-linux-aarch64.tar.gz` | Linux ARM64 |
| `gwt-macos-x86_64.tar.gz` | macOS Intel |
| `gwt-macos-aarch64.tar.gz` | macOS Apple Silicon |

Get the latest assets from [GitHub Releases](https://github.com/Zaxaerith/GwentTUI/releases/latest). Each archive contains `gwt`, `gwt-engine`, `LICENSE`, `NOTICE`, `README.md`, and `CHANGELOG.md`.

Verify a downloaded checksum from the archive's directory:

```sh
sha256sum -c gwt-linux-x86_64.tar.gz.sha256
```

On Windows PowerShell, compare the archive hash with the value in its `.sha256` file:

```powershell
(Get-FileHash .\gwt-windows-x86_64.zip -Algorithm SHA256).Hash.ToLower()
```

## Controls & Shortcuts

| Action | Keyboard | Mouse | Xbox / PlayStation / Switch |
| --- | --- | --- | --- |
| Navigate | Arrows, `W`/`A`/`S`/`D`, or `K`/`J`/`H`/`L` | Hover / wheel | D-pad / left stick |
| Confirm / select | `Enter` or `Z` | Hover then left-click | `A` / `×` / `B` |
| Cancel / back | `Esc` or `Backspace` | — | `B` / `○` / `A` |
| Use leader | `X` | Click the leader control | `X` / `□` / `Y` |
| Pass this round | By default, `P` opens confirmation; hold `Space` for 600 ms | Use the Pass control | `Y` / `△` / `X` (hold) |
| Toggle Career / Free Mode | `F` on supported screens | Click the mode pill where shown | Click the mode pill |
| Inspect / cycle tabs | `I` or `Tab`; `[` / `]` | Click a tab | `Select`; `LB` / `L1` / `L` and `RB` / `R1` / `R` |
| Reload external sprites | `Ctrl+R` | — | — |
| Cycle theme / locale | `T` / `O` | Settings | — |
| Quit | `Q` or `Ctrl+C` | — | — |

Gamepad prompts adapt to Xbox, PlayStation, and Switch glyph styles. Confirm and cancel can be swapped in Settings. Pass protection is configurable: the default mode offers both a `[P]` confirmation modal and a 600 ms hold (`Space` or the mapped gamepad button); Settings also offers modal-only and hold-only modes.

## Build

Install the stable Rust toolchain with Rust 2024 Edition support. Python 3 is needed for the data and asset checks. On Linux, install `pkg-config` and `libudev-dev` for gamepad support.

From the repository root:

```sh
python tools/validate_data.py
python tools/sprite_qa.py --check
python tools/public_source_check.py --check-dmca-strip

cargo build --release --locked -p gwt-ai --bin gwt-engine
cargo build --release --locked -p gwt-tui --bin gwt
```

The executables are written to `target/release/` (`.exe` suffix on Windows). On Windows, the build embeds the application icon by converting the original text-based `.px v3` sprite into a Win32 resource at compile time; no icon binary is stored in the repository.

## Run & CLI Options

```sh
# Launch the game or its pixel-art gallery
target/release/gwt
target/release/gwt --preview

# Choose language and theme
target/release/gwt --lang en --theme northern-steel

# Use the bundled engine or sample Python bot as the second player
target/release/gwt --engine-p2 "target/release/gwt-engine"
target/release/gwt --engine-p2 "python tools/sample_gwi_bot.py"

# Run two deterministic self-play games and print JSON results
target/release/gwt-engine --arena --games 2 --p1 NR --p2 NG --seed 42 --json
```

| Option | Description |
| --- | --- |
| `gwt --lang <CODE>` | Startup language: `zh-CN`, `zh-TW`, `en`, or `ja` |
| `gwt --theme <NAME>` | Startup theme: `tavern-oak`, `northern-steel`, `nilfgaard-gold`, `brokilon-moss`, `wild-hunt-frost`, `toussaint-wine`, or `monochrome` |
| `gwt --engine-p2 <CMD>` | Run an external GWI v1 stdio engine as the second-player opponent |
| `gwt --assets-dir <DIR>` | Load external data and `.px v3` sprites |
| `gwt --save-dir <DIR>` | Override the local settings and save directory |
| `gwt --original-art-only` | Use only `original-gwt` sprites |
| `gwt --preview` | Open the standalone `.px v3` gallery |
| `gwt -V`, `--version` | Print the game version |
| `gwt -h`, `--help` | Print game CLI help |

`gwt-engine --arena` accepts `--games <N>`, `--p1/--p2 <NR|NG|ST|MO|SK>`, `--diff-p1/--diff-p2 <Novice|Adept|Veteran|Master>`, `--seed <N>`, and `--json`. Without `--arena`, the engine starts its GWI v1 stdio loop.

## GWI v1 Protocol

`gwt-engine` communicates using one command per line over stdin/stdout. A basic readiness handshake is:

```text
gwi
isready
```

The engine responds with its identity and options, followed by `gwiok` and `readyok`. Common commands:

| Command | Purpose |
| --- | --- |
| `gwi`, `isready`, `gwinewgame` | Handshake, readiness, and new-game reset |
| `setoption name Difficulty value Adept` | Set search difficulty (`Novice`, `Adept`, `Veteran`, `Master`) |
| `setoption name Samples value 8` | Set the search sample count (1–256) |
| `setoption name Seed value none` | Clear the optional search seed |
| `position gwpos v1:<JSON>` | Load a strictly masked `BotView` position |
| `legal`, `eval` | List legal action tokens or evaluate the current position |
| `go`, `go movetime <MS>`, `go infinite`, `stop` | Search for an action and optionally interrupt it |
| `quit` | Stop the current search and exit |

Position payloads must be masked (`kind: "masked"`); full/private game state is rejected. Search results use `bestmove <token>`. The included Python bot demonstrates the protocol:

```sh
python tools/sample_gwi_bot.py
```

## Original Pixel Art & Offline Skins

The project includes **202 original `.px v3` sprites**, including all 185 card entries, 22 leader portraits, faction emblems, UI art, the Continent map, and the application-icon artwork. Character portraits use original 16-bit, FFRK-inspired pixel art; monsters and heraldry use original designs.

To convert your own local PNG artwork into override sprites (not into the public artwork directory):

```sh
python tools/img2px.py --batch ./my_pngs --out-dir assets_override/sprites --map-clean
```

`--map-clean` applies map margin/noise cleanup for map inputs. The converter labels outputs as `adapted-local`; it does not place those assets in the public `assets/sprites/` tree. No game-extracted image, audio, or other raw copyrighted binary is included in the repository.

## License & Unofficial Fan Project

Original GWT source code, tools, documentation, workflows, and `source: original-gwt` pixel art are licensed under **GPL-3.0-only**; see [LICENSE](LICENSE) and [NOTICE](NOTICE).

Witcher names, characters, and setting belong to their respective rights holders. This is an unofficial, non-commercial fan project. It is not affiliated with, endorsed by, or sponsored by CD PROJEKT S.A., CD PROJEKT RED, or Andrzej Sapkowski.
