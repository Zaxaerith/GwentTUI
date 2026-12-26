# SPDX-License-Identifier: GPL-3.0-only
"""Convert local PNG images into Witcher 3 Gwent TUI override sprites (.px v3).

Supports both single-file conversion (100% backward-compatible CLI) and
directory batch conversion (--batch) with optional map margin/noise cleanup
(--map-clean). All outputs are tagged ``source: adapted-local`` without a GPL
SPDX header and are strictly guarded against writing into public assets/sprites/.
"""

import argparse
import json
import os
import re
import struct
import sys
import zlib
from collections import Counter, deque
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARDS_DATA = ROOT / "assets" / "data" / "cards.v1.json"
PUBLIC_SPRITES_DIR = ROOT / "assets" / "sprites"
DEFAULT_OVERRIDE_DIR = ROOT / "assets_override" / "sprites"

STANDARD_SIZES = ((32, 40), (16, 20))
MAP_SIZES = ((160, 90), (96, 54))
PALETTE_KEYS = "ABCDEFGHIJKLMNOPQRSTUVWX"
CATEGORIES = ("cards", "leaders", "factions", "ui", "maps")

CARD_STEM_RE = re.compile(r"^(\d{3})_([a-z0-9_]+)$")
SLUG_RE = re.compile(r"^[a-z0-9_]+$")

KNOWN_MAP_SLUGS = {"continent_map"}
KNOWN_FACTION_SLUGS = {
    "northern_realms",
    "nilfgaard",
    "scoiatael",
    "monsters",
    "skellige",
}
KNOWN_UI_SLUGS = {
    "card_back_nr",
    "card_back_ng",
    "card_back_st",
    "card_back_mo",
    "card_back_sk",
    "ruby_gem",
    "coin_p1",
    "coin_p2",
    "title_crest",
    "trophy_cup",
}


def is_within_dir(target_path, base_dir):
    """Python 3.5-compatible containment check using normalized absolute paths."""
    base_abs = os.path.normcase(os.path.abspath(str(base_dir)))
    target_abs = os.path.normcase(os.path.abspath(str(target_path)))
    return target_abs == base_abs or target_abs.startswith(base_abs + os.sep)


def guard_not_public_sprites(output_path):
    """ADR-014 hard guard: adapted-local outputs must never enter assets/sprites/."""
    if is_within_dir(output_path, PUBLIC_SPRITES_DIR):
        raise ValueError(
            "refusing to write adapted-local sprite inside public assets/sprites/: {}; "
            "use assets_override/sprites/ or --out-dir outside assets/sprites/".format(
                output_path
            )
        )


def load_catalog_index():
    """Load leader slugs and card slug->id mapping from assets/data/cards.v1.json."""
    leader_slugs = set()
    card_slug_to_id = {}
    if not CARDS_DATA.is_file():
        return leader_slugs, card_slug_to_id
    try:
        doc = json.loads(CARDS_DATA.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, ValueError):
        return leader_slugs, card_slug_to_id
    cards = doc.get("cards") if isinstance(doc, dict) else None
    if not isinstance(cards, list):
        return leader_slugs, card_slug_to_id
    for card in cards:
        if not isinstance(card, dict):
            continue
        slug = card.get("slug")
        sprite_key = card.get("sprite_key")
        card_id = card.get("id")
        if not isinstance(slug, str) or not isinstance(sprite_key, str):
            continue
        if sprite_key.startswith("leaders/"):
            leader_slugs.add(slug)
        elif sprite_key.startswith("cards/") and isinstance(card_id, int):
            if 0 <= card_id <= 184:
                card_slug_to_id[slug] = card_id
    return leader_slugs, card_slug_to_id


def decode_png(path):
    raw = path.read_bytes()
    if raw[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("input is not a PNG file")
    offset, compressed, palette, transparency = 8, bytearray(), [], b""
    width = height = depth = color_type = interlace = None
    while offset < len(raw):
        size = struct.unpack(">I", raw[offset:offset + 4])[0]
        kind = raw[offset + 4:offset + 8]
        data = raw[offset + 8:offset + 8 + size]
        offset += size + 12
        if kind == b"IHDR":
            width, height, depth, color_type, compression, filtering, interlace = struct.unpack(
                ">IIBBBBB", data
            )
            if depth != 8 or interlace != 0 or compression != 0 or filtering != 0:
                raise ValueError("PNG must use 8-bit, non-interlaced samples")
        elif kind == b"IDAT":
            compressed.extend(data)
        elif kind == b"PLTE":
            palette = [tuple(data[index:index + 3]) for index in range(0, len(data), 3)]
        elif kind == b"tRNS":
            transparency = data
        elif kind == b"IEND":
            break
    channel_counts = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in channel_counts or not width or not height:
        raise ValueError("PNG color type or dimensions are unsupported")
    channels = channel_counts[color_type]
    stride = width * channels
    decoded = zlib.decompress(compressed)
    rows, cursor = [], 0
    previous = bytearray(stride)
    for _ in range(height):
        filter_type = decoded[cursor]
        cursor += 1
        scan = bytearray(decoded[cursor:cursor + stride])
        cursor += stride
        for index in range(stride):
            left = scan[index - channels] if index >= channels else 0
            up = previous[index]
            upper_left = previous[index - channels] if index >= channels else 0
            if filter_type == 1:
                scan[index] = (scan[index] + left) & 255
            elif filter_type == 2:
                scan[index] = (scan[index] + up) & 255
            elif filter_type == 3:
                scan[index] = (scan[index] + ((left + up) // 2)) & 255
            elif filter_type == 4:
                p = left + up - upper_left
                pa, pb, pc = abs(p - left), abs(p - up), abs(p - upper_left)
                predictor = left if pa <= pb and pa <= pc else up if pb <= pc else upper_left
                scan[index] = (scan[index] + predictor) & 255
            elif filter_type != 0:
                raise ValueError("unsupported PNG filter {}".format(filter_type))
        rows.append(scan)
        previous = scan
    pixels = []
    for row in rows:
        for x in range(width):
            sample = row[x * channels:(x + 1) * channels]
            if color_type == 6:
                rgba = tuple(sample)
            elif color_type == 2:
                rgba = (sample[0], sample[1], sample[2], 255)
            elif color_type == 0:
                rgba = (sample[0], sample[0], sample[0], 255)
            elif color_type == 4:
                rgba = (sample[0], sample[0], sample[0], sample[1])
            else:
                palette_index = sample[0]
                if palette_index >= len(palette):
                    raise ValueError("PNG palette index is out of range")
                color = palette[palette_index]
                alpha = transparency[palette_index] if palette_index < len(transparency) else 255
                rgba = color + (alpha,)
            pixels.append(rgba)
    return width, height, pixels


def remove_edge_background(width, height, pixels):
    opaque_edges = [
        pixels[index][:3]
        for index in range(width * height)
        if index % width in (0, width - 1) or index // width in (0, height - 1)
        if pixels[index][3] >= 128
    ]
    if not opaque_edges:
        return pixels
    background = Counter(opaque_edges).most_common(1)[0][0]
    cleared = list(pixels)
    queue = deque()
    visited = set()
    for x in range(width):
        queue.extend((x, y) for y in (0, height - 1))
    for y in range(height):
        queue.extend((x, y) for x in (0, width - 1))
    while queue:
        x, y = queue.popleft()
        index = y * width + x
        if index in visited:
            continue
        visited.add(index)
        pixel = pixels[index]
        if pixel[3] < 128 or sum((pixel[i] - background[i]) ** 2 for i in range(3)) > 24 ** 2:
            continue
        cleared[index] = (0, 0, 0, 0)
        if x:
            queue.append((x - 1, y))
        if x + 1 < width:
            queue.append((x + 1, y))
        if y:
            queue.append((x, y - 1))
        if y + 1 < height:
            queue.append((x, y + 1))
    return cleared


def resize_contain(width, height, pixels, out_width, out_height, pad=2):
    occupied = [index for index, pixel in enumerate(pixels) if pixel[3] >= 128]
    if not occupied:
        raise ValueError("PNG contains no visible pixels after background removal")
    left = min(index % width for index in occupied)
    right = max(index % width for index in occupied) + 1
    top = min(index // width for index in occupied)
    bottom = max(index // width for index in occupied) + 1
    box_width, box_height = right - left, bottom - top
    scale = min(
        float(max(1, out_width - pad)) / box_width,
        float(max(1, out_height - pad)) / box_height,
    )
    resized_width = max(1, int(round(box_width * scale)))
    resized_height = max(1, int(round(box_height * scale)))
    x0 = (out_width - resized_width) // 2
    y0 = (out_height - resized_height) // 2
    result = [(0, 0, 0, 0)] * (out_width * out_height)
    for y in range(resized_height):
        source_y = top + min(box_height - 1, y * box_height // resized_height)
        for x in range(resized_width):
            source_x = left + min(box_width - 1, x * box_width // resized_width)
            result[(y0 + y) * out_width + x0 + x] = pixels[source_y * width + source_x]
    return result


# ---------------------------------------------------------------------------
# --map-clean purification pipeline (pure Python stdlib)
# ---------------------------------------------------------------------------

def _is_light_margin_pixel(rgba):
    r, g, b, a = rgba
    if a < 128:
        return True
    hi = max(r, g, b)
    lo = min(r, g, b)
    spread = hi - lo
    # Pure white / off-white PDF margin OR light neutral gray paper border
    if lo >= 218 and spread <= 24:
        return True
    if lo >= 196 and spread <= 14:
        return True
    return False


def crop_map_margins(width, height, pixels):
    """Detect and crop white / light-gray PDF page margins around a map PNG."""
    def row_is_margin(y):
        row_off = y * width
        margin_count = 0
        for x in range(width):
            if _is_light_margin_pixel(pixels[row_off + x]):
                margin_count += 1
        return margin_count * 100 >= width * 94

    def col_is_margin(x, y0, y1):
        span = max(1, y1 - y0)
        margin_count = 0
        for y in range(y0, y1):
            if _is_light_margin_pixel(pixels[y * width + x]):
                margin_count += 1
        return margin_count * 100 >= span * 94

    top = 0
    while top < height and row_is_margin(top):
        top += 1
    bottom = height
    while bottom > top and row_is_margin(bottom - 1):
        bottom -= 1

    if bottom - top < 4:
        return width, height, pixels, (0, 0, width, height)

    left = 0
    while left < width and col_is_margin(left, top, bottom):
        left += 1
    right = width
    while right > left and col_is_margin(right - 1, top, bottom):
        right -= 1

    if right - left < 4:
        return width, height, pixels, (0, 0, width, height)

    # Shave 1px anti-aliased white fringe on any side that was actively trimmed
    if top > 0 and bottom - top >= 32:
        top += 1
    if bottom < height and bottom - top >= 32:
        bottom -= 1
    if left > 0 and right - left >= 32:
        left += 1
    if right < width and right - left >= 32:
        right -= 1

    crop_w = right - left
    crop_h = bottom - top
    cropped = []
    for y in range(top, bottom):
        off = y * width
        cropped.extend(pixels[off + left:off + right])
    return crop_w, crop_h, cropped, (left, top, right, bottom)


def _clamp8(val):
    if val < 0:
        return 0
    if val > 255:
        return 255
    return int(round(val))


def downsample_map_clean(width, height, pixels, out_width, out_height):
    """Area-averaged trimmed-mean downsampling + gentle contrast/saturation cleanup."""
    # Preserve full-bleed map without transparent letterbox bars:
    # if aspect ratio is within ~18% of target, resample full cropped area;
    # otherwise center-contain and fill pad with sampled outer edge color.
    src_aspect = float(width) / float(max(1, height))
    dst_aspect = float(out_width) / float(max(1, out_height))
    ratio_diff = abs(src_aspect - dst_aspect) / dst_aspect

    if ratio_diff <= 0.18:
        draw_w, draw_h, x0, y0 = out_width, out_height, 0, 0
    else:
        scale = min(float(out_width) / width, float(out_height) / height)
        draw_w = max(1, int(round(width * scale)))
        draw_h = max(1, int(round(height * scale)))
        x0 = (out_width - draw_w) // 2
        y0 = (out_height - draw_h) // 2

    # Sample border fallback color (for rare non-16:9 maps)
    edge_samples = [
        pixels[y * width + x][:3]
        for y in (0, height - 1)
        for x in range(0, width, max(1, width // 32))
        if pixels[y * width + x][3] >= 128
    ]
    edge_rgb = Counter(edge_samples).most_common(1)[0][0] if edge_samples else (27, 45, 58)
    result = [(edge_rgb[0], edge_rgb[1], edge_rgb[2], 255)] * (out_width * out_height)

    # Trimmed-mean area sampling (up to 4x4 sub-samples per destination pixel)
    # suppresses crisp 1-2px map text & speckling while preserving coastlines.
    for dy in range(draw_h):
        sy0 = (dy * height) // draw_h
        sy1 = max(sy0 + 1, ((dy + 1) * height) // draw_h)
        span_y = sy1 - sy0
        step_y = max(1, (span_y + 3) // 4)
        for dx in range(draw_w):
            sx0 = (dx * width) // draw_w
            sx1 = max(sx0 + 1, ((dx + 1) * width) // draw_w)
            span_x = sx1 - sx0
            step_x = max(1, (span_x + 3) // 4)

            samples = []
            for sy in range(sy0, sy1, step_y):
                row_off = sy * width
                for sx in range(sx0, sx1, step_x):
                    px = pixels[row_off + sx]
                    if px[3] >= 128:
                        samples.append((px[0], px[1], px[2]))
            if not samples:
                continue
            if len(samples) >= 8:
                samples.sort(key=lambda c: c[0] * 30 + c[1] * 59 + c[2] * 11)
                samples = samples[1:-1]
            count = len(samples)
            r_avg = sum(c[0] for c in samples) // count
            g_avg = sum(c[1] for c in samples) // count
            b_avg = sum(c[2] for c in samples) // count
            result[(y0 + dy) * out_width + (x0 + dx)] = (r_avg, g_avg, b_avg, 255)

    # Gentle edge-preserving despeckle: soften isolated 1px text/noise dots
    # without blurring coastlines or rivers.
    despeckled = list(result)
    for y in range(1, out_height - 1):
        row_off = y * out_width
        for x in range(1, out_width - 1):
            c = result[row_off + x]
            neighbors = (
                result[row_off + x - 1],
                result[row_off + x + 1],
                result[row_off - out_width + x],
                result[row_off + out_width + x],
            )
            nr = sum(p[0] for p in neighbors) // 4
            ng = sum(p[1] for p in neighbors) // 4
            nb = sum(p[2] for p in neighbors) // 4
            # Check if neighbors are mutually coherent while center pixel is a sharp outlier
            nb_spread = max(
                abs(p[0] - nr) + abs(p[1] - ng) + abs(p[2] - nb) for p in neighbors
            )
            center_diff = abs(c[0] - nr) + abs(c[1] - ng) + abs(c[2] - nb)
            if nb_spread <= 52 and center_diff >= 115:
                despeckled[row_off + x] = (
                    (c[0] + nr * 3) // 4,
                    (c[1] + ng * 3) // 4,
                    (c[2] + nb * 3) // 4,
                    255,
                )

    # Mild contrast & saturation cleanup for crisp parchment/slate sea separation
    lumas = [
        (0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2])
        for p in despeckled
    ]
    mean_luma = sum(lumas) / float(max(1, len(lumas)))
    contrast = 1.12
    sat_boost = 1.08

    polished = []
    for (r, g, b, a), luma in zip(despeckled, lumas):
        # Contrast around mean luminance
        r1 = mean_luma + (r - mean_luma) * contrast
        g1 = mean_luma + (g - mean_luma) * contrast
        b1 = mean_luma + (b - mean_luma) * contrast
        # Mild saturation balance (damp near-gray haze slightly, clarify tinted hues)
        l1 = 0.299 * r1 + 0.587 * g1 + 0.114 * b1
        chroma = max(r1, g1, b1) - min(r1, g1, b1)
        sf = 0.92 if chroma < 14.0 else sat_boost
        rf = _clamp8(l1 + (r1 - l1) * sf)
        gf = _clamp8(l1 + (g1 - l1) * sf)
        bf = _clamp8(l1 + (b1 - l1) * sf)
        polished.append((rf, gf, bf, a))
    return polished


def _median_cut_palette(color_counts, max_colors=24):
    """Pure-stdlib frequency-weighted median-cut quantizer (deterministic, <=24 colors)."""
    items = sorted(color_counts.items(), key=lambda kv: (-kv[1], kv[0]))
    if len(items) <= max_colors:
        return [color for color, _ in items]

    buckets = [items]
    while len(buckets) < max_colors:
        best_idx = -1
        best_score = -1
        best_channel = 0
        for idx, bucket in enumerate(buckets):
            if len(bucket) <= 1:
                continue
            total_w = sum(w for _, w in bucket)
            for ch in range(3):
                vals = [c[ch] for c, _ in bucket]
                span = max(vals) - min(vals)
                score = span * (total_w ** 0.35)
                if score > best_score:
                    best_score = score
                    best_idx = idx
                    best_channel = ch
        if best_idx < 0 or best_score <= 0:
            break
        bucket = buckets.pop(best_idx)
        bucket.sort(key=lambda kv: (kv[0][best_channel], kv[0]))
        total_w = sum(w for _, w in bucket)
        half_w = total_w / 2.0
        acc = 0
        split = 1
        for i, (_, w) in enumerate(bucket):
            acc += w
            if acc >= half_w and i + 1 < len(bucket):
                split = i + 1
                break
        buckets.append(bucket[:split])
        buckets.append(bucket[split:])

    palette = []
    for bucket in buckets:
        total_w = sum(w for _, w in bucket)
        r = sum(c[0] * w for c, w in bucket) // total_w
        g = sum(c[1] * w for c, w in bucket) // total_w
        b = sum(c[2] * w for c, w in bucket) // total_w
        palette.append(((r, g, b), total_w))
    palette.sort(key=lambda item: (-item[1], item[0]))
    # Deduplicate centroids if two tiny buckets rounded to identical RGB
    unique = []
    seen = set()
    for rgb, _ in palette:
        if rgb not in seen:
            seen.add(rgb)
            unique.append(rgb)
    return unique[:max_colors]


def quantize(grids, use_median_cut=False):
    colors = Counter(pixel[:3] for grid in grids for pixel in grid if pixel[3] >= 128)
    if not colors:
        raise ValueError("image quantized to an empty palette")
    if use_median_cut and len(colors) > 24:
        palette = _median_cut_palette(colors, max_colors=24)
    else:
        palette = [color for color, _ in colors.most_common(24)]

    nearest_cache = {}

    def nearest(rgb):
        cached = nearest_cache.get(rgb)
        if cached is not None:
            return cached
        best = min(
            range(len(palette)),
            key=lambda index: (
                (rgb[0] - palette[index][0]) ** 2
                + (rgb[1] - palette[index][1]) ** 2
                + (rgb[2] - palette[index][2]) ** 2
            ),
        )
        nearest_cache[rgb] = best
        return best

    indexed = []
    for grid in grids:
        indexed.append([None if pixel[3] < 128 else nearest(pixel[:3]) for pixel in grid])
    return palette, indexed


def format_sprite(card_id, slug, grid_sizes, palette, indexed):
    lines = [
        "# Unofficial local fan adaptation for personal offline override; NOT covered by GPL-3.0-only",
        "# Load via --assets-dir <DIR> or assets_override/ (never commit to the public repository).",
        "format: px3",
    ]
    if card_id is not None:
        lines.append("id: {}".format(card_id))
    lines.extend([
        "slug: {}".format(slug),
        "source: adapted-local",
        "style: local override pixel art",
        "---palette---",
    ])
    for index, (red, green, blue) in enumerate(palette):
        lines.append("{}=#{:02X}{:02X}{:02X}".format(PALETTE_KEYS[index], red, green, blue))
    for (width, height), grid in zip(grid_sizes, indexed):
        lines.append("---{}x{}---".format(width, height))
        for y in range(height):
            row = grid[y * width:(y + 1) * width]
            lines.append("".join("." if color is None else PALETTE_KEYS[color] for color in row))
    return "\n".join(lines) + "\n"


def convert_single(source, output, category, card_id, stem, no_bg_remove=False, map_clean=False):
    """Convert one PNG file into an adapted-local .px v3 file."""
    guard_not_public_sprites(output)
    grid_sizes = MAP_SIZES if category == "maps" else STANDARD_SIZES
    pad = 0 if category == "maps" else 2

    width, height, pixels = decode_png(source)
    crop_info = None
    if category == "maps" and map_clean:
        width, height, pixels, crop_box = crop_map_margins(width, height, pixels)
        crop_info = crop_box
        grids = [downsample_map_clean(width, height, pixels, w, h) for w, h in grid_sizes]
        palette, indexed = quantize(grids, use_median_cut=True)
    else:
        if not no_bg_remove and category != "maps":
            pixels = remove_edge_background(width, height, pixels)
        grids = [resize_contain(width, height, pixels, w, h, pad=pad) for w, h in grid_sizes]
        palette, indexed = quantize(grids, use_median_cut=(category == "maps"))

    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", encoding="utf-8", newline="\n") as stream:
        stream.write(format_sprite(card_id, stem, grid_sizes, palette, indexed))
    return len(palette), grid_sizes[0], crop_info


def infer_batch_target(png_path, input_dir, forced_category, leader_slugs, card_slug_to_id):
    """Infer (category, card_id, stem) for a PNG inside --batch <input_dir>."""
    stem = png_path.stem
    card_match = CARD_STEM_RE.fullmatch(stem)
    if card_match:
        file_id = int(card_match.group(1))
        if 0 <= file_id <= 184:
            return "cards", file_id, "{:03d}_{}".format(file_id, card_match.group(2)), None
        return None, None, None, "card id {:03d} outside 000..184".format(file_id)

    if not SLUG_RE.fullmatch(stem):
        return None, None, None, "filename stem '{}' is not lowercase ASCII snake_case".format(stem)

    if forced_category is not None:
        if forced_category == "cards":
            if stem in card_slug_to_id:
                cid = card_slug_to_id[stem]
                return "cards", cid, "{:03d}_{}".format(cid, stem), None
            return None, None, None, "cannot map '{}' to card id (use NNN_slug.png)".format(stem)
        return forced_category, None, stem, None

    # Auto-infer from cards.v1.json catalog and canonical sprite slugs
    if stem in leader_slugs:
        return "leaders", None, stem, None
    if stem in card_slug_to_id:
        cid = card_slug_to_id[stem]
        return "cards", cid, "{:03d}_{}".format(cid, stem), None
    if stem in KNOWN_MAP_SLUGS:
        return "maps", None, stem, None
    if stem in KNOWN_FACTION_SLUGS:
        return "factions", None, stem, None
    if stem in KNOWN_UI_SLUGS:
        return "ui", None, stem, None

    # Fallback: check if placed inside a recognized category subfolder (e.g. maps/foo.png)
    try:
        rel_parts = png_path.relative_to(input_dir).parts
    except ValueError:
        rel_parts = ()
    if len(rel_parts) >= 2 and rel_parts[0] in ("leaders", "factions", "ui", "maps"):
        return rel_parts[0], None, stem, None

    return (
        None,
        None,
        None,
        "cannot infer category for '{}' (use NNN_slug.png, known slug, or --category)".format(stem),
    )


def run_batch(args):
    input_dir = Path(os.path.abspath(str(args.batch)))
    if not input_dir.is_dir():
        print("img2px: --batch directory does not exist: {}".format(input_dir), file=sys.stderr)
        return 1

    out_dir = Path(os.path.abspath(str(args.out_dir or DEFAULT_OVERRIDE_DIR)))
    try:
        guard_not_public_sprites(out_dir)
    except ValueError as exc:
        print("img2px: {}".format(exc), file=sys.stderr)
        return 1

    leader_slugs, card_slug_to_id = load_catalog_index()
    png_files = sorted(
        (p for p in input_dir.rglob("*") if p.is_file() and p.suffix.lower() == ".png"),
        key=lambda p: p.relative_to(input_dir).as_posix(),
    )
    if not png_files:
        print("img2px: no .png files found under {}".format(input_dir), file=sys.stderr)
        return 1

    converted = 0
    skipped = 0
    failed = 0

    for png_path in png_files:
        rel_name = png_path.relative_to(input_dir).as_posix()
        category, card_id, stem, skip_reason = infer_batch_target(
            png_path, input_dir, args.category, leader_slugs, card_slug_to_id
        )
        if skip_reason is not None:
            print("  SKIP  {} -> {}".format(rel_name, skip_reason))
            skipped += 1
            continue

        output = out_dir / category / (stem + ".px")
        try:
            use_map_clean = args.map_clean and category == "maps"
            color_count, dims, crop_info = convert_single(
                png_path,
                output,
                category,
                card_id,
                stem,
                no_bg_remove=args.no_bg_remove,
                map_clean=use_map_clean,
            )
            extra = ""
            if crop_info is not None:
                extra = ", map-clean crop={}..{}x{}..{}".format(
                    crop_info[0], crop_info[2], crop_info[1], crop_info[3]
                )
            print(
                "  OK    {} -> {}/{}.px ({}x{}, {} colors, source=adapted-local{})".format(
                    rel_name, category, stem, dims[0], dims[1], color_count, extra
                )
            )
            converted += 1
        except (OSError, ValueError, zlib.error, struct.error) as exc:
            print("  FAIL  {} -> {}".format(rel_name, exc), file=sys.stderr)
            failed += 1

    print(
        "Batch complete: {} converted, {} skipped, {} failed (out-dir: {}).".format(
            converted, skipped, failed, out_dir
        )
    )
    return 1 if failed > 0 else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "input",
        nargs="?",
        type=Path,
        default=None,
        help="local PNG image to convert (single-file mode)",
    )
    parser.add_argument(
        "--batch",
        type=Path,
        default=None,
        help="batch-convert all .png files in an input directory into --out-dir",
    )
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=None,
        help="output root directory for --batch mode (default: assets_override/sprites/)",
    )
    parser.add_argument(
        "--category",
        choices=CATEGORIES,
        default=None,
        help="target sprite category (default: cards in single-file mode; auto-inferred in --batch mode)",
    )
    parser.add_argument(
        "--id",
        type=int,
        default=None,
        help="0-based card id (0..184); required when --category=cards in single-file mode",
    )
    parser.add_argument(
        "--slug",
        default=None,
        help="lowercase ASCII snake_case slug (without NNN_ prefix for cards; required in single-file mode)",
    )
    parser.add_argument(
        "--no-bg-remove",
        action="store_true",
        help="disable automatic edge-flood transparent background removal",
    )
    parser.add_argument(
        "--map-clean",
        action="store_true",
        help="crop light/white page margins and apply noise/contrast cleanup for --category maps",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=None,
        help="output .px path for single-file mode (default: assets_override/sprites/<category>/<name>.px)",
    )
    args = parser.parse_args(argv)

    if args.batch is not None:
        if args.input is not None:
            parser.error("cannot combine positional input file with --batch")
        if args.out is not None:
            parser.error("use --out-dir instead of --out with --batch")
        return run_batch(args)

    # Single-file mode (100% backward-compatible with original CLI)
    if args.input is None:
        parser.error("input PNG is required unless --batch is specified")
    if not args.slug or not SLUG_RE.fullmatch(args.slug):
        parser.error("--slug must contain lowercase ASCII letters, digits, and underscores")

    category = args.category or "cards"
    if category == "cards":
        if args.id is None or not 0 <= args.id <= 184:
            parser.error("--id (0..184) is required when --category=cards")
        stem = "{:03d}_{}".format(args.id, args.slug)
    else:
        stem = args.slug

    source = Path(os.path.abspath(str(args.input)))
    if not source.is_file() or source.suffix.lower() != ".png":
        parser.error("input must be an existing .png file")

    output = Path(os.path.abspath(str(args.out))) if args.out else (DEFAULT_OVERRIDE_DIR / category / (stem + ".px"))
    if output.suffix.lower() != ".px":
        parser.error("output path must end in .px")

    try:
        color_count, dims, crop_info = convert_single(
            source,
            output,
            category,
            args.id if category == "cards" else None,
            stem,
            no_bg_remove=args.no_bg_remove,
            map_clean=(args.map_clean and category == "maps"),
        )
    except (OSError, ValueError, zlib.error, struct.error) as exc:
        print("img2px: {}".format(exc), file=sys.stderr)
        return 1

    extra = ""
    if crop_info is not None:
        extra = ", map-clean crop={}..{}x{}..{}".format(
            crop_info[0], crop_info[2], crop_info[1], crop_info[3]
        )
    print(
        "Wrote {} ({}x{}, {} colors, source=adapted-local{}).".format(
            output, dims[0], dims[1], color_count, extra
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
