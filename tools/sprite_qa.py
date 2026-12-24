# SPDX-License-Identifier: GPL-3.0-only
"""Validate Witcher 3 Gwent TUI .px v3 sprites and their provenance manifest."""

import argparse
import json
import re
from pathlib import Path

try:
    import tomllib
except ImportError:
    tomllib = None

ROOT = Path(__file__).resolve().parent.parent
SPRITES = ROOT / "assets" / "sprites"
MANIFEST = ROOT / "assets" / "MANIFEST.toml"
CARDS_DATA = ROOT / "assets" / "data" / "cards.v1.json"
SPDX = "SPDX-License-Identifier: GPL-3.0-only"
SOURCES = {"original-gwt", "adapted-local"}
CATEGORIES = {"cards", "leaders", "factions", "ui", "maps"}
GRID_RE = re.compile(r"^---(\d+)x(\d+)---$")
COLOR_RE = re.compile(r"^#[0-9a-fA-F]{6}$")
SLUG_RE = re.compile(r"^[a-z0-9_]+$")
CARD_FILE_RE = re.compile(r"^(\d{3})_([a-z0-9_]+)\.px$")
STANDARD_DIMS = {(32, 40), (16, 20)}
MAP_DIMS = {(160, 90), (96, 54)}


def load_card_catalog(errors):
    """Load assets/data/cards.v1.json if available for cross-checking."""
    if not CARDS_DATA.is_file():
        return None
    try:
        document = json.loads(CARDS_DATA.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, ValueError) as exc:
        errors.append("assets/data/cards.v1.json: {}".format(exc))
        return {}
    cards = document.get("cards") if isinstance(document, dict) else None
    if not isinstance(cards, list) or len(cards) != 185:
        errors.append("assets/data/cards.v1.json must contain exactly 185 cards")
        return {}
    by_sprite_key = {}
    for index, card in enumerate(cards):
        if not isinstance(card, dict) or card.get("id") != index:
            errors.append(
                "cards[{}] must have sequential 0-based id {}".format(index, index)
            )
            continue
        sprite_key = card.get("sprite_key")
        if not isinstance(sprite_key, str) or not sprite_key:
            errors.append("cards[{}].sprite_key is missing".format(index))
            continue
        if sprite_key in by_sprite_key:
            errors.append("Duplicate cards.v1.json sprite_key: {}".format(sprite_key))
        by_sprite_key[sprite_key] = card
    return by_sprite_key


def parse_sprite(path, card_catalog):
    errors = []
    rel = path.relative_to(ROOT).as_posix()
    try:
        text = path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return {}, [], ["{}: {}".format(rel, exc)]

    lines = text.splitlines()
    meta = {}
    comments = []
    section = "header"
    palette = {}
    grids = {}
    current = None

    for number, line in enumerate(lines, 1):
        stripped = line.strip()
        grid_match = GRID_RE.fullmatch(stripped)
        if stripped == "---palette---":
            if section != "header":
                errors.append("{}: line {}: unexpected palette marker".format(rel, number))
            section, current = "palette", None
        elif grid_match:
            dims = (int(grid_match.group(1)), int(grid_match.group(2)))
            if dims in grids:
                errors.append(
                    "{}: line {}: duplicate grid {}x{}".format(rel, number, dims[0], dims[1])
                )
            grids.setdefault(dims, [])
            section, current = "grid", dims
        elif section == "header":
            if not stripped:
                continue
            if stripped.startswith("#"):
                comments.append(stripped)
            elif ":" in line:
                key, value = line.split(":", 1)
                key = key.strip()
                if key in meta:
                    errors.append(
                        "{}: line {}: duplicate header field {}".format(rel, number, key)
                    )
                meta[key] = value.strip()
            else:
                errors.append("{}: line {}: invalid header line".format(rel, number))
        elif section == "palette":
            if not stripped or stripped.startswith("#"):
                continue
            if "=" not in stripped:
                errors.append(
                    "{}: line {}: palette entry must be KEY=#RRGGBB".format(rel, number)
                )
                continue
            key, color = (part.strip() for part in stripped.split("=", 1))
            if len(key) != 1 or ord(key) > 127 or not key.isprintable() or key == ".":
                errors.append(
                    "{}: line {}: palette key must be one printable ASCII char other than '.'".format(
                        rel, number
                    )
                )
            if not COLOR_RE.fullmatch(color):
                errors.append(
                    "{}: line {}: invalid palette color {}".format(rel, number, color)
                )
            if key in palette:
                errors.append(
                    "{}: line {}: duplicate palette key {}".format(rel, number, key)
                )
            palette[key] = color
        elif current is not None:
            grids[current].append(line)

    category = path.parent.name
    if category not in CATEGORIES:
        errors.append(
            "{}: category '{}' must be one of {}".format(
                rel, category, ", ".join(sorted(CATEGORIES))
            )
        )

    source = meta.get("source", "")
    if meta.get("format") != "px3":
        errors.append("{}: format must be px3".format(rel))
    if source not in SOURCES:
        errors.append("{}: invalid or missing source '{}'".format(rel, source))
    elif source == "original-gwt":
        if not lines or lines[0].strip() != "# " + SPDX:
            errors.append("{}: original-gwt must start with GPL-3.0-only SPDX".format(rel))
    else:
        if SPDX in text:
            errors.append("{}: adapted-local sprite must not contain GPL SPDX".format(rel))
        comment = " ".join(comments).lower()
        if "unofficial" not in comment or (
            "fan adaptation" not in comment and "not covered by gpl" not in comment
        ):
            errors.append(
                "{}: adapted-local sprite needs an unofficial fan-adaptation notice".format(rel)
            )

    slug = meta.get("slug", "")
    if not slug or slug != path.stem or not SLUG_RE.fullmatch(slug):
        errors.append(
            "{}: slug '{}' must be ASCII snake_case matching filename stem '{}'".format(
                rel, slug, path.stem
            )
        )

    if len(palette) > 24:
        errors.append("{}: palette has {} colors (max 24)".format(rel, len(palette)))
    if not palette:
        errors.append("{}: palette is empty".format(rel))
    if not grids:
        errors.append("{}: no pixel grids".format(rel))

    expected_dims = MAP_DIMS if category == "maps" else STANDARD_DIMS
    if set(grids.keys()) != expected_dims:
        expected_str = ", ".join("{}x{}".format(w, h) for w, h in sorted(expected_dims, reverse=True))
        errors.append("{}: {} sprite must contain exactly {} grids".format(rel, category, expected_str))

    if category == "cards":
        card_match = CARD_FILE_RE.fullmatch(path.name)
        if not card_match:
            errors.append(
                "{}: card filename must follow NNN_slug.px (000..184)".format(rel)
            )
        else:
            file_id = int(card_match.group(1))
            if not 0 <= file_id <= 184:
                errors.append("{}: card id {:03d} out of 000..184 range".format(rel, file_id))
            try:
                header_id = int(meta.get("id", "-1"))
            except ValueError:
                header_id = -1
            if header_id != file_id:
                errors.append(
                    "{}: .px id '{}' must match 0-based filename prefix {}".format(
                        rel, meta.get("id", ""), file_id
                    )
                )
            if card_catalog is not None:
                expected_key = "cards/" + path.name
                card = card_catalog.get(expected_key)
                if card is None:
                    errors.append(
                        "{}: filename does not match any cards.v1.json sprite_key".format(rel)
                    )
                elif card.get("id") != file_id:
                    errors.append(
                        "{}: file id {} differs from cards.v1.json id {}".format(
                            rel, file_id, card.get("id")
                        )
                    )
    elif category == "leaders" and card_catalog is not None:
        expected_key = "leaders/" + path.name
        if expected_key not in card_catalog:
            errors.append(
                "{}: leader filename does not match any cards.v1.json sprite_key".format(rel)
            )

    used = set()
    for (width, height), rows in sorted(grids.items(), reverse=True):
        if width < 1 or height < 1:
            errors.append("{}: grid dimensions must be positive".format(rel))
            continue
        if len(rows) != height:
            errors.append(
                "{}: {}x{} has {} rows, expected {}".format(rel, width, height, len(rows), height)
            )
        has_transparent = False
        for row_number, row in enumerate(rows, 1):
            if len(row) != width:
                errors.append(
                    "{}: {}x{} row {} has width {}, expected {}".format(
                        rel, width, height, row_number, len(row), width
                    )
                )
            if "." in row:
                has_transparent = True
            unknown = set(row) - set(palette.keys()) - {"."}
            if unknown:
                errors.append(
                    "{}: undefined palette characters {}".format(rel, "".join(sorted(unknown)))
                )
            used.update(set(row) - {"."})
        if category != "maps" and len(rows) == height and all(len(r) == width for r in rows):
            if not has_transparent:
                errors.append(
                    "{}: {}x{} must use '.' transparent background".format(rel, width, height)
                )
            corners = (rows[0][0], rows[0][-1], rows[-1][0], rows[-1][-1])
            if width == 32 and height == 40 and any(pixel != "." for pixel in corners):
                errors.append(
                    "{}: 32x40 sprite must keep all 4 corners transparent ('.')".format(rel)
                )

    if len(used) > 24:
        errors.append("{}: grids use {} colors (max 24)".format(rel, len(used)))
    if not used:
        errors.append("{}: sprite contains no visible pixels".format(rel))

    dimensions = ["{}x{}".format(w, h) for w, h in sorted(grids.keys(), reverse=True)]
    entry = {
        "path": rel,
        "slug": slug,
        "source": source,
        "category": category,
        "dimensions": dimensions,
    }
    return entry, lines, errors


def load_manifest():
    if not MANIFEST.is_file():
        return None
    text = MANIFEST.read_text(encoding="utf-8")
    if tomllib is not None:
        return tomllib.loads(text)
    manifest = {"sprites": []}
    current = None
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if stripped == "[[sprites]]":
            current = {}
            manifest["sprites"].append(current)
        elif "=" in stripped:
            key, value = (part.strip() for part in stripped.split("=", 1))
            parsed = json.loads(value)
            if current is None:
                manifest[key] = parsed
            else:
                current[key] = parsed
    return manifest


def check_manifest(actual, errors):
    try:
        manifest = load_manifest()
    except (OSError, UnicodeDecodeError, ValueError, RuntimeError) as exc:
        errors.append("assets/MANIFEST.toml: {}".format(exc))
        return
    if manifest is None:
        errors.append("assets/MANIFEST.toml is missing; run python tools/sync_manifest.py")
        return
    if manifest.get("schema_version") != 1:
        errors.append("assets/MANIFEST.toml schema_version must be 1")
    entries = manifest.get("sprites")
    if not isinstance(entries, list):
        errors.append("assets/MANIFEST.toml must contain [[sprites]] entries")
        return
    expected = {item["path"]: item for item in actual}
    registered = {}
    for item in entries:
        if not isinstance(item, dict) or not isinstance(item.get("path"), str):
            errors.append("assets/MANIFEST.toml contains an invalid sprite entry")
            continue
        if item["path"] in registered:
            errors.append("assets/MANIFEST.toml repeats {}".format(item["path"]))
        registered[item["path"]] = item
    for path in sorted(set(expected.keys()) - set(registered.keys())):
        errors.append("{} is missing from assets/MANIFEST.toml".format(path))
    for path in sorted(set(registered.keys()) - set(expected.keys())):
        errors.append("{} is registered but no .px file exists".format(path))
    for path in sorted(set(expected.keys()) & set(registered.keys())):
        for field in ("slug", "source", "category", "dimensions"):
            if expected[path][field] != registered[path].get(field):
                errors.append("{} manifest field {} is out of sync".format(path, field))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="validate all sprites and the provenance manifest",
    )
    args = parser.parse_args(argv)
    if not args.check:
        parser.error("specify --check")

    if SPRITES.is_dir():
        files = sorted(
            SPRITES.rglob("*.px"),
            key=lambda path: path.relative_to(ROOT).as_posix(),
        )
    else:
        files = []

    entries, errors = [], []
    card_catalog = load_card_catalog(errors)
    if card_catalog is None:
        print("Note: assets/data/cards.v1.json not present yet; skipping catalog cross-check.")

    for path in files:
        entry, _, sprite_errors = parse_sprite(path, card_catalog)
        entries.append(entry)
        errors.extend(sprite_errors)
    check_manifest(entries, errors)

    if errors:
        print("Sprite QA failed:")
        for error in errors:
            print("  ERROR: " + error)
        return 1

    print(
        "Sprite QA passed: {} .px v3 sprites match protocol, transparency, SPDX, and manifest.".format(
            len(files)
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
