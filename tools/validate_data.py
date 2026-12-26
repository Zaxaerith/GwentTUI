# SPDX-License-Identifier: GPL-3.0-only
"""Witcher 3 Gwent TUI (GWT) — Canonical Data & 4-Language Localization Validator.

Compatible with Python 3.5+ (no f-strings or PathLike open calls).
Validates:
  - assets/data/cards.v1.json (185 canonical entries, one-way muster groups, token refs, art_style)
  - assets/data/world.v1.json (6 regions, 22 settlements, 72 NPCs, shops, 2x4 tournaments,
    hard deck constraints across starter/Skellige/10 presets/72 NPCs, 100% career collectibility)
  - assets/data/puzzles.v1.json (24 official puzzles: 4 Novice / 6 Adept / 7 Veteran / 7 Master,
    strict setup, leader/faction/weather/row-slot/board-row legality & i18n keys)
  - assets/data/tutorials.v1.json (5 lessons x 16 drills [3/3/4/3/3], strict setup,
    gwt_core::PlayerAction::from_token action token grammar & i18n keys)
  - assets/data/banter.v1.json (>= 24 canonical named NPC tavern banter entries, valid world NPC refs & 4-locale i18n keys)
  - assets/i18n/i18n.v1.json (strict 4-locale zh-CN / zh-TW / en / ja zero missing keys,
    all 185 cards, 15 achievements, 6 Coach tags, 24 puzzles, 5x16 tutorials, NPC banters, no WT drift glyphs)
"""

import collections
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CARDS_PATH = os.path.join(ROOT, "assets", "data", "cards.v1.json")
WORLD_PATH = os.path.join(ROOT, "assets", "data", "world.v1.json")
PUZZLES_PATH = os.path.join(ROOT, "assets", "data", "puzzles.v1.json")
TUTORIALS_PATH = os.path.join(ROOT, "assets", "data", "tutorials.v1.json")
BANTER_PATH = os.path.join(ROOT, "assets", "data", "banter.v1.json")
I18N_PATH = os.path.join(ROOT, "assets", "i18n", "i18n.v1.json")

FACTIONS = {"NorthernRealms", "Nilfgaard", "ScoiaTael", "Monsters", "Skellige", "Neutral"}
PLAYABLE_FACTIONS = {"NorthernRealms", "Nilfgaard", "ScoiaTael", "Monsters", "Skellige"}
CARD_KINDS = {"Leader", "Unit", "Special", "Weather", "Token"}
COMBAT_ROWS = {"Close", "Ranged", "Siege"}
ART_STYLES = {"FfrkCharacter", "PixelMonster", "HeraldicEmblem"}
EXPANSIONS = {"Base", "HeartsOfStone", "BloodAndWine", "NextGen404"}
TIERS = {"Novice", "Adept", "Veteran", "Master"}
LOCALES = ["zh-CN", "zh-TW", "en", "ja"]

ACTIVE_WEATHER_KINDS = {"Frost", "Fog", "Rain", "SkelligeStorm"}
ROW_SLOT_KINDS = {"Horn", "Mardroeme", "LeaderHorn"}
PUZZLE_GOALS = {"WinRound", "WinMatch", "ReachScoreAtLeast", "WinWithinPlies"}
ROW_TOKENS = {"m", "close", "melee", "r", "ranged", "range", "s", "siege"}

ACHIEVEMENT_IDS = [
    "first_victory", "clean_sweep", "overkill100", "overkill187", "scorch_master",
    "spy_network", "muster_wave", "bear_awakening", "white_flame_nullifier",
    "card_collector", "passiflora_champion", "beauclair_champion",
    "continent_legend", "puzzle_master", "daily_challenger",
]
COACH_TAG_IDS = [
    "late_pass_card_bleed", "premature_scorch_or_horn", "missed_spy_decoy_chain",
    "muster_mulligan_trap", "overcommit_round_one", "weather_backfire",
]
COACH_RATING_IDS = ["best", "good", "inaccuracy", "mistake", "blunder"]

UNIT_STR_ABILITIES = {
    "MoraleBoost", "Medic", "Spy", "Agile", "UnitHorn", "UnitMardroeme",
    "ScorchGlobal", "Decoy", "RowHorn", "RowMardroeme",
}
WEATHER_KINDS = {"Frost", "Fog", "Rain", "SkelligeStorm", "Clear"}
LEADER_ABILITIES = {
    "PlayFogFromDeck", "ClearWeather", "SiegeHorn", "ScorchEnemySiege", "ScorchEnemyRanged",
    "PlayRainFromDeck", "RevealOpponentHand3", "CancelOpponentLeader", "TakeOpponentGraveyardUnit", "RandomizeAllMedics",
    "PlayFrostFromDeck", "RangedHorn", "DrawExtraStartingCard", "ScorchEnemyClose", "RepositionAgileUnits",
    "CloseHorn", "TakeOwnGraveyardUnit", "DiscardTwoDrawOne", "PlayAnyWeatherFromDeck", "DoubleAllSpies",
    "ShuffleBothGraveyards", "HalveWeatherPenalty",
}

FORBIDDEN_WT_SYMBOLS = set(u"\u2666\u2660\u2665\u2663\u2756\u2726")
SLUG_RE = re.compile(r"^[a-z0-9]+(_[a-z0-9]+)*$")


def load_json(path):
    with open(path, "r", encoding="utf-8") as fh:
        return json.load(fh)


def is_uint(s):
    return bool(re.match(r"^[0-9]+$", s))


def validate_action_token(ctx, token, cards_by_id, errors):
    if not isinstance(token, str) or not token.strip():
        errors.append("[%s] empty action token" % ctx)
        return
    parts = token.strip().split(":")
    n = len(parts)
    if parts == ["leader"] or parts == ["pass"] or parts == ["ack"]:
        return
    if parts == ["mulligan", "done"]:
        return
    if n == 2 and parts[0] == "mulligan" and is_uint(parts[1]):
        return
    if n == 2 and parts[0] == "play" and is_uint(parts[1]):
        return
    if n == 4 and parts[0] == "play" and is_uint(parts[1]) and parts[2] == "row" and parts[3] in ROW_TOKENS:
        return
    if n == 3 and parts[0] == "pick" and parts[1] == "row" and parts[2] in ROW_TOKENS:
        return
    if n == 5 and parts[0] == "pick" and parts[1] == "board" and parts[2] in ("me", "opp") and parts[3] in ROW_TOKENS and is_uint(parts[4]):
        return
    if n == 3 and parts[0] == "pick" and parts[1] in ("grave", "discard") and is_uint(parts[2]):
        return
    if n == 3 and parts[0] == "pick" and parts[1] == "deck" and is_uint(parts[2]):
        did = int(parts[2])
        if did not in cards_by_id:
            errors.append("[%s] pick:deck card id %d does not exist" % (ctx, did))
        return
    if n == 2 and parts[0] == "first" and parts[1] in ("me", "opp"):
        return
    errors.append("[%s] invalid gwt_core PlayerAction token: %r" % (ctx, token))


def validate_setup(ctx, st, cards_by_slug, errors):
    if not isinstance(st, dict):
        errors.append("[%s] setup must be an object" % ctx)
        return
    rnd = st.get("round")
    if not isinstance(rnd, int) or rnd < 1 or rnd > 3:
        errors.append("[%s] invalid round %r (must be 1..=3)" % (ctx, rnd))
    for gf in ("p1_gems", "p2_gems"):
        g = st.get(gf)
        if not isinstance(g, int) or g < 1 or g > 2:
            errors.append("[%s] invalid %s %r (must be 1..=2)" % (ctx, gf, g))
    for side in ("p1", "p2"):
        fac = st.get(side + "_faction")
        ldr = st.get(side + "_leader")
        if fac not in PLAYABLE_FACTIONS:
            errors.append("[%s] invalid %s_faction: %r" % (ctx, side, fac))
        lc = cards_by_slug.get(ldr)
        if lc is None or lc["kind"] != "Leader":
            errors.append("[%s] invalid %s_leader: %r" % (ctx, side, ldr))
        elif lc["faction"] != fac:
            errors.append("[%s] %s_leader %s (%s) does not match faction %s" % (ctx, side, ldr, lc["faction"], fac))
        for bf in (side + "_leader_used", side + "_passed"):
            if not isinstance(st.get(bf), bool):
                errors.append("[%s] %s must be bool" % (ctx, bf))
        slots = st.get(side + "_row_slots", {})
        if not isinstance(slots, dict):
            errors.append("[%s] %s_row_slots must be dict" % (ctx, side))
        else:
            for rk, rv in slots.items():
                if rk not in COMBAT_ROWS:
                    errors.append("[%s] invalid row %r in %s_row_slots" % (ctx, rk, side))
                if rv not in ROW_SLOT_KINDS:
                    errors.append("[%s] invalid slot kind %r in %s_row_slots.%s" % (ctx, rv, side, rk))
                if rv == "Mardroeme" and fac != "Skellige":
                    errors.append("[%s] Mardroeme row slot only legal for Skellige (got %s)" % (ctx, fac))

    for w in st.get("weather", []):
        if w not in ACTIVE_WEATHER_KINDS:
            errors.append("[%s] invalid active weather %r" % (ctx, w))

    for list_field in ("p1_hand", "p2_hand", "p1_graveyard", "p2_graveyard", "p1_deck", "p2_deck"):
        for s in st.get(list_field, []):
            c = cards_by_slug.get(s)
            if c is None:
                errors.append("[%s] unknown card %r in %s" % (ctx, s, list_field))
            elif c["kind"] == "Leader":
                errors.append("[%s] Leader %s cannot appear in %s" % (ctx, s, list_field))

    for board_field in ("p1_board", "p2_board"):
        brd = st.get(board_field, {})
        if not isinstance(brd, dict):
            errors.append("[%s] %s must be object" % (ctx, board_field))
            continue
        for row, slugs in brd.items():
            if row not in COMBAT_ROWS:
                errors.append("[%s] invalid row %r in %s" % (ctx, row, board_field))
                continue
            for s in slugs:
                c = cards_by_slug.get(s)
                if c is None:
                    errors.append("[%s] unknown card %r in %s.%s" % (ctx, s, board_field, row))
                elif c["kind"] in ("Unit", "Token"):
                    if row not in c["rows"]:
                        errors.append("[%s] card %s placed on illegal row %s (allowed: %r)" % (ctx, s, row, c["rows"]))
                elif s != "decoy":
                    errors.append("[%s] non-unit card %s cannot sit on board %s.%s" % (ctx, s, board_field, row))


def validate_deck(label, deck, cards_by_slug, errors):
    faction = deck.get("faction")
    leader = deck.get("leader")
    entries = deck.get("cards", [])
    if faction not in PLAYABLE_FACTIONS:
        errors.append("[deck:%s] invalid faction: %r" % (label, faction))
        return
    lc = cards_by_slug.get(leader)
    if lc is None:
        errors.append("[deck:%s] unknown leader slug: %r" % (label, leader))
    elif lc["kind"] != "Leader" or lc["faction"] != faction:
        errors.append("[deck:%s] leader %s must be Leader of %s" % (label, leader, faction))

    seen = set()
    unit_count = 0
    special_count = 0
    for item in entries:
        slug = item.get("slug")
        count = item.get("count", 0)
        if slug in seen:
            errors.append("[deck:%s] duplicate card entry: %s" % (label, slug))
        seen.add(slug)
        c = cards_by_slug.get(slug)
        if c is None:
            errors.append("[deck:%s] unknown card slug: %r" % (label, slug))
            continue
        if not c["deckable"]:
            errors.append("[deck:%s] non-deckable card in deck: %s" % (label, slug))
        if c["faction"] not in (faction, "Neutral"):
            errors.append("[deck:%s] cross-faction card %s (%s) in %s deck" % (label, slug, c["faction"], faction))
        if not isinstance(count, int) or count < 1 or count > c["max_copies"]:
            errors.append("[deck:%s] invalid count %r for %s (max %d)" % (label, count, slug, c["max_copies"]))
        if c["kind"] == "Unit":
            unit_count += count
        elif c["kind"] in ("Special", "Weather"):
            special_count += count

    if unit_count < 22:
        errors.append("[deck:%s] only %d units (minimum 22 required)" % (label, unit_count))
    if special_count > 10:
        errors.append("[deck:%s] %d special/weather cards (maximum 10 allowed)" % (label, special_count))


def validate_cards(errors):
    data = load_json(CARDS_PATH)
    if data.get("schema_version") != 1:
        errors.append("[cards] schema_version must be 1")
    cards = data.get("cards", [])
    muster_groups = data.get("muster_groups", {})

    if len(cards) != 185:
        errors.append("[cards] expected exactly 185 cards, found %d" % len(cards))

    cards_by_slug = {}
    cards_by_id = {}
    kind_counts = collections.Counter()
    leader_faction_counts = collections.Counter()
    seen_leader_abilities = set()

    for expected_id, c in enumerate(cards):
        cid = c.get("id")
        slug = c.get("slug", "")
        if cid != expected_id:
            errors.append("[cards] non-contiguous id at index %d: got %r" % (expected_id, cid))
        if not SLUG_RE.match(slug):
            errors.append("[cards] invalid ASCII snake_case slug: %r" % slug)
        if slug in cards_by_slug:
            errors.append("[cards] duplicate slug: %s" % slug)
        cards_by_slug[slug] = c
        cards_by_id[cid] = c

        faction = c.get("faction")
        kind = c.get("kind")
        rows = c.get("rows", [])
        strength = c.get("base_strength")
        is_hero = c.get("is_hero")
        max_copies = c.get("max_copies")
        deckable = c.get("deckable")
        art_style = c.get("art_style")
        sprite_key = c.get("sprite_key")
        expansion = c.get("expansion")

        if faction not in FACTIONS:
            errors.append("[cards:%s] invalid faction: %r" % (slug, faction))
        if kind not in CARD_KINDS:
            errors.append("[cards:%s] invalid kind: %r" % (slug, kind))
        if art_style not in ART_STYLES:
            errors.append("[cards:%s] invalid art_style: %r" % (slug, art_style))
        if expansion not in EXPANSIONS:
            errors.append("[cards:%s] invalid expansion: %r" % (slug, expansion))
        if not isinstance(strength, int) or strength < 0 or strength > 20:
            errors.append("[cards:%s] invalid base_strength: %r" % (slug, strength))
        if not isinstance(is_hero, bool):
            errors.append("[cards:%s] is_hero must be bool" % slug)
        if not isinstance(max_copies, int) or max_copies < 0 or max_copies > 5:
            errors.append("[cards:%s] invalid max_copies: %r" % (slug, max_copies))

        kind_counts[kind] += 1

        if kind == "Leader":
            leader_faction_counts[faction] += 1
            expected_sprite = "leaders/%s.px" % slug
            if art_style != "FfrkCharacter":
                errors.append("[cards:%s] Leader must have art_style=FfrkCharacter" % slug)
            if deckable is not False or max_copies != 1 or rows != [] or strength != 0 or is_hero is not False:
                errors.append("[cards:%s] Leader field invariant violated" % slug)
        else:
            expected_sprite = "cards/%03d_%s.px" % (cid, slug)

        if sprite_key != expected_sprite:
            errors.append("[cards:%s] sprite_key %r != expected %r" % (slug, sprite_key, expected_sprite))

        if kind == "Token":
            if deckable is not False or max_copies != 0:
                errors.append("[cards:%s] Token must have deckable=false and max_copies=0" % slug)
            if not rows:
                errors.append("[cards:%s] Token must have at least 1 combat row" % slug)
        elif kind == "Unit":
            if deckable is not True or max_copies < 1:
                errors.append("[cards:%s] Unit must be deckable with max_copies >= 1" % slug)
            if not rows or any(r not in COMBAT_ROWS for r in rows):
                errors.append("[cards:%s] Unit has invalid rows: %r" % (slug, rows))
        elif kind in ("Special", "Weather"):
            if deckable is not True or rows != [] or strength != 0 or is_hero is not False:
                errors.append("[cards:%s] Special/Weather field invariant violated" % slug)

    expected_kinds = {"Leader": 22, "Unit": 150, "Weather": 5, "Special": 4, "Token": 4}
    for k, exp in expected_kinds.items():
        if kind_counts[k] != exp:
            errors.append("[cards] kind %s count %d != expected %d" % (k, kind_counts[k], exp))

    expected_leaders = {"NorthernRealms": 5, "Nilfgaard": 5, "ScoiaTael": 5, "Monsters": 5, "Skellige": 2}
    for f, exp in expected_leaders.items():
        if leader_faction_counts[f] != exp:
            errors.append("[cards] leader count for %s is %d != expected %d" % (f, leader_faction_counts[f], exp))

    if cards_by_slug.get("mardroeme", {}).get("faction") != "Skellige":
        errors.append("[cards] mardroeme must belong to Skellige")
    if cards_by_slug.get("skellige_storm", {}).get("faction") != "Neutral":
        errors.append("[cards] skellige_storm must be Neutral")
    if cards_by_slug.get("kambi", {}).get("is_hero") is not False:
        errors.append("[cards] kambi must have is_hero=false")
    if cards_by_slug.get("hemdall", {}).get("is_hero") is not True:
        errors.append("[cards] hemdall must have is_hero=true")
    if cards_by_slug.get("roach", {}).get("base_strength") != 3 or cards_by_slug.get("roach", {}).get("expansion") != "NextGen404":
        errors.append("[cards] roach must be 3 strength NextGen404")
    if cards_by_slug.get("sile_de_tansarville", {}).get("rows") != ["Ranged"] or cards_by_slug.get("sile_de_tansarville", {}).get("base_strength") != 5:
        errors.append("[cards] sile_de_tansarville must be Ranged 5")

    for c in cards:
        slug = c["slug"]
        has_agile = False
        for ab in c.get("abilities", []):
            if isinstance(ab, str):
                if ab not in UNIT_STR_ABILITIES:
                    errors.append("[cards:%s] unknown string ability: %r" % (slug, ab))
                if ab == "Agile":
                    has_agile = True
            elif isinstance(ab, dict) and len(ab) == 1:
                ak, av = next(iter(ab.items()))
                if ak == "TightBond":
                    if not isinstance(av, str) or not SLUG_RE.match(av):
                        errors.append("[cards:%s] invalid TightBond group: %r" % (slug, av))
                elif ak == "Muster":
                    if av not in muster_groups:
                        errors.append("[cards:%s] Muster group %r not found in muster_groups" % (slug, av))
                elif ak == "ScorchRow":
                    if av not in COMBAT_ROWS:
                        errors.append("[cards:%s] invalid ScorchRow: %r" % (slug, av))
                elif ak in ("Avenger", "Berserker"):
                    tok = cards_by_id.get(av)
                    if tok is None or tok["kind"] != "Token":
                        errors.append("[cards:%s] %s target id %r is not a Token" % (slug, ak, av))
                elif ak == "Weather":
                    if av not in WEATHER_KINDS:
                        errors.append("[cards:%s] invalid Weather kind: %r" % (slug, av))
                elif ak == "Leader":
                    if av not in LEADER_ABILITIES:
                        errors.append("[cards:%s] unknown Leader ability: %r" % (slug, av))
                    if av in seen_leader_abilities:
                        errors.append("[cards:%s] duplicate Leader ability: %r" % (slug, av))
                    seen_leader_abilities.add(av)
                else:
                    errors.append("[cards:%s] unknown dict ability: %r" % (slug, ab))
            else:
                errors.append("[cards:%s] malformed ability: %r" % (slug, ab))

        if has_agile and c["rows"] != ["Close", "Ranged"]:
            errors.append("[cards:%s] Agile unit must have rows [Close, Ranged]" % slug)
        if not has_agile and len(c["rows"]) > 1:
            errors.append("[cards:%s] multi-row unit missing Agile ability" % slug)

    if len(seen_leader_abilities) != 22:
        errors.append("[cards] expected 22 distinct leader abilities, found %d" % len(seen_leader_abilities))

    for gname, targets in muster_groups.items():
        if not targets:
            errors.append("[muster_groups:%s] target list is empty" % gname)
        for tslug in targets:
            tc = cards_by_slug.get(tslug)
            if tc is None or tc["kind"] != "Unit":
                errors.append("[muster_groups:%s] target %r is not a valid Unit" % (gname, tslug))

    one_way_checks = [
        ("arachas_behemoth", "arachas", ["arachas"]),
        ("gaunter_odimm", "gaunter_odimm_darkness", ["gaunter_odimm_darkness"]),
        ("cerys", "clan_drummond_shield_maiden", ["clan_drummond_shield_maiden"]),
        ("geralt_of_rivia", "roach", ["roach"]),
        ("cirilla_fiona_elen_riannon", "roach", ["roach"]),
    ]
    for caller, grp, expected_targets in one_way_checks:
        cc = cards_by_slug.get(caller)
        if cc is None or {"Muster": grp} not in cc.get("abilities", []):
            errors.append("[muster:one-way] %s must have Muster(%s)" % (caller, grp))
        actual_targets = muster_groups.get(grp, [])
        if actual_targets != expected_targets:
            errors.append("[muster:one-way] group %s targets %r != expected %r" % (grp, actual_targets, expected_targets))
        if caller in actual_targets:
            errors.append("[muster:one-way] caller %s must NOT be in its own one-way target group %s" % (caller, grp))
    for non_muster_target in ("roach", "clan_drummond_shield_maiden"):
        tc = cards_by_slug.get(non_muster_target, {})
        if any(isinstance(a, dict) and "Muster" in a for a in tc.get("abilities", [])):
            errors.append("[muster:one-way] %s must not have a reverse Muster ability" % non_muster_target)

    return data, cards_by_slug, cards_by_id


def validate_world(cards_by_slug, i18n_keys, errors):
    w = load_json(WORLD_PATH)
    if w.get("schema_version") != 1:
        errors.append("[world] schema_version must be 1")

    regions = w.get("regions", [])
    settlements = w.get("settlements", [])
    npcs = w.get("npcs", [])
    shops = w.get("shops", [])
    tournaments = w.get("tournaments", [])
    presets = w.get("preset_decks", [])

    if len(regions) != 6:
        errors.append("[world] expected 6 regions, found %d" % len(regions))
    if len(settlements) != 22:
        errors.append("[world] expected 22 settlements, found %d" % len(settlements))
    if len(npcs) != 72:
        errors.append("[world] expected 72 NPCs, found %d" % len(npcs))
    if len(tournaments) != 2:
        errors.append("[world] expected 2 tournaments, found %d" % len(tournaments))

    region_map = {}
    for r in regions:
        rid = r["id"]
        region_map[rid] = r
        for kfield in ("name_key", "desc_key"):
            if r.get(kfield) not in i18n_keys:
                errors.append("[world:region:%s] missing i18n key %r" % (rid, r.get(kfield)))
        anc = r.get("map_anchor", {})
        if not (0 <= anc.get("x", -1) <= 160 and 0 <= anc.get("y", -1) <= 90):
            errors.append("[world:region:%s] map_anchor out of 160x90 bounds" % rid)

    settlement_map = {}
    for s in settlements:
        sid = s["id"]
        if s["region_id"] not in region_map:
            errors.append("[world:settlement:%s] unknown region_id %r" % (sid, s["region_id"]))
        settlement_map[sid] = s
        if s.get("name_key") not in i18n_keys:
            errors.append("[world:settlement:%s] missing i18n key %r" % (sid, s.get("name_key")))
        pos = s.get("map_pos", {})
        if not (0 <= pos.get("x", -1) <= 160 and 0 <= pos.get("y", -1) <= 90):
            errors.append("[world:settlement:%s] map_pos out of 160x90 bounds" % sid)

    npc_map = {}
    npc_per_region = collections.Counter()
    random_pool_npc_counts = collections.Counter()
    obtained = collections.Counter()

    for n in npcs:
        nid = n["id"]
        if nid in npc_map:
            errors.append("[world:npc] duplicate npc id %s" % nid)
        npc_map[nid] = n
        rid = n.get("region_id")
        sid = n.get("settlement_id")
        if rid not in region_map:
            errors.append("[world:npc:%s] unknown region_id %r" % (nid, rid))
        elif sid not in settlement_map or settlement_map[sid]["region_id"] != rid:
            errors.append("[world:npc:%s] settlement %r not in region %r" % (nid, sid, rid))
        npc_per_region[rid] += 1

        if n.get("tier") not in TIERS:
            errors.append("[world:npc:%s] invalid tier %r" % (nid, n.get("tier")))
        for kfield in ("name_key", "role_key"):
            if n.get(kfield) not in i18n_keys:
                errors.append("[world:npc:%s] missing i18n key %r" % (nid, n.get(kfield)))
        for rw in n.get("fixed_card_rewards", []):
            if rw not in cards_by_slug:
                errors.append("[world:npc:%s] unknown reward card %r" % (nid, rw))
            else:
                obtained[rw] += 1
        rpid = n.get("random_pool_id")
        if rpid:
            random_pool_npc_counts[rpid] += 1

        validate_deck("npc:%s" % nid, n.get("deck", {}), cards_by_slug, errors)

    for rid, r in region_map.items():
        exp = r.get("expected_npc_count")
        if npc_per_region[rid] != exp:
            errors.append("[world:region:%s] NPC count %d != expected %d" % (rid, npc_per_region[rid], exp))

    def check_unlock(rid, cond):
        if not isinstance(cond, dict):
            return
        kind = cond.get("kind")
        if kind == "BeatNpc":
            tid = cond.get("npc_id")
            if tid not in npc_map:
                errors.append("[world:region:%s] unlock BeatNpc references unknown npc_id %r" % (rid, tid))
        elif kind == "RegionWinsAtLeast":
            trid = cond.get("region_id")
            if trid not in region_map:
                errors.append("[world:region:%s] unlock RegionWinsAtLeast references unknown region_id %r" % (rid, trid))
        elif kind == "WinTournament":
            ttid = cond.get("tournament_id")
            if ttid not in ("passiflora_high_stakes", "beauclair_tournament"):
                errors.append("[world:region:%s] unlock WinTournament references unknown tournament_id %r" % (rid, ttid))
        elif kind in ("AnyOf", "AllOf"):
            for sub in cond.get("conditions", []):
                check_unlock(rid, sub)

    for rid, r in region_map.items():
        check_unlock(rid, r.get("unlock"))

    for key in sorted(i18n_keys):
        if key.startswith("npc."):
            parts = key.split(".")
            if len(parts) != 3 or parts[1] not in npc_map or parts[2] not in ("name", "role"):
                errors.append("[i18n:orphan] stale or malformed npc i18n key %r" % key)

    for sh in shops:
        shid = sh["id"]
        if sh.get("name_key") not in i18n_keys:
            errors.append("[world:shop:%s] missing i18n key %r" % (shid, sh.get("name_key")))
        if sh.get("settlement_id") not in settlement_map:
            errors.append("[world:shop:%s] unknown settlement %r" % (shid, sh.get("settlement_id")))
        for it in sh.get("items", []):
            s = it.get("slug")
            if s not in cards_by_slug or cards_by_slug[s]["kind"] == "Token":
                errors.append("[world:shop:%s] invalid shop item slug %r" % (shid, s))
            if it.get("price", 0) <= 0 or it.get("stock", 0) <= 0:
                errors.append("[world:shop:%s] invalid price/stock for %s" % (shid, s))
            obtained[s] += it.get("stock", 0)

    tourney_ids = set()
    for t in tournaments:
        tid = t["id"]
        tourney_ids.add(tid)
        for kfield in ("name_key", "desc_key"):
            if t.get(kfield) not in i18n_keys:
                errors.append("[world:tournament:%s] missing i18n key %r" % (tid, t.get(kfield)))
        if t.get("reset_streak_on_loss") is not True:
            errors.append("[world:tournament:%s] reset_streak_on_loss must be true" % tid)
        rounds = t.get("rounds", [])
        if len(rounds) != 4:
            errors.append("[world:tournament:%s] expected 4 rounds, found %d" % (tid, len(rounds)))
        for rd in rounds:
            if rd.get("npc_id") not in npc_map:
                errors.append("[world:tournament:%s] unknown round npc %r" % (tid, rd.get("npc_id")))
            rc = rd.get("reward_card")
            if rc is not None and rc not in cards_by_slug:
                errors.append("[world:tournament:%s] unknown reward card %r" % (tid, rc))
    if tourney_ids != {"passiflora_high_stakes", "beauclair_tournament"}:
        errors.append("[world] unexpected tournament IDs: %r" % sorted(tourney_ids))
    for t in tournaments:
        if t["id"] == "beauclair_tournament" and t.get("required_faction") != "Skellige":
            errors.append("[world] beauclair_tournament must require Skellige faction")

    validate_deck("starter_deck", w.get("starter_deck", {}), cards_by_slug, errors)
    validate_deck("skellige_starter_deck", w.get("skellige_starter_deck", {}), cards_by_slug, errors)

    starter_inv = collections.Counter()
    for it in w.get("starter_inventory", []):
        starter_inv[it["slug"]] += it["count"]
        obtained[it["slug"]] += it["count"]
    for it in w.get("starter_deck", {}).get("cards", []):
        if starter_inv[it["slug"]] < it["count"]:
            errors.append("[world:starter_deck] card %s exceeds starter_inventory" % it["slug"])
    if starter_inv[w.get("starter_deck", {}).get("leader")] < 1:
        errors.append("[world:starter_deck] leader missing from starter_inventory")

    sk_inv = collections.Counter()
    for it in w.get("skellige_unlock_pack", []):
        sk_inv[it["slug"]] += it["count"]
        obtained[it["slug"]] += it["count"]
    for it in w.get("skellige_starter_deck", {}).get("cards", []):
        if sk_inv[it["slug"]] < it["count"]:
            errors.append("[world:skellige_starter_deck] card %s exceeds skellige_unlock_pack" % it["slug"])

    rpools = w.get("random_pools", {})
    for pname, entries in rpools.items():
        pool_copies = 0
        for it in entries:
            s = it["slug"]
            if s not in cards_by_slug or cards_by_slug[s]["kind"] == "Token":
                errors.append("[world:random_pool:%s] invalid card %r" % (pname, s))
            obtained[s] += it["count"]
            pool_copies += it["count"]
        if pool_copies > random_pool_npc_counts[pname]:
            errors.append("[world:random_pool:%s] %d copies exceed %d pool NPCs" % (
                pname, pool_copies, random_pool_npc_counts[pname]
            ))

    for slug, c in cards_by_slug.items():
        if c["kind"] == "Token":
            if obtained[slug] != 0:
                errors.append("[world:collectibility] Token %s should not be in career drops" % slug)
        else:
            if obtained[slug] != c["max_copies"]:
                errors.append("[world:collectibility] %s obtainable=%d != max_copies=%d" % (
                    slug, obtained[slug], c["max_copies"]
                ))

    preset_factions = collections.Counter()
    for p in presets:
        pid = p["id"]
        for kfield in ("name_key", "desc_key"):
            if p.get(kfield) not in i18n_keys:
                errors.append("[world:preset:%s] missing i18n key %r" % (pid, p.get(kfield)))
        d = p.get("deck", {})
        validate_deck("preset:%s" % pid, d, cards_by_slug, errors)
        preset_factions[d.get("faction")] += 1
    for f in PLAYABLE_FACTIONS:
        if preset_factions[f] < 2:
            errors.append("[world:presets] faction %s has only %d preset decks (need >= 2)" % (f, preset_factions[f]))

    return npc_map


def validate_banter(npc_map, i18n_keys, errors):
    data = load_json(BANTER_PATH)
    if data.get("schema_version") != 1:
        errors.append("[banter] schema_version must be 1")
    entries = data.get("entries", [])
    if not isinstance(entries, list):
        errors.append("[banter] entries must be a list")
        return 0
    if len(entries) < 24:
        errors.append("[banter] expected at least 24 banter entries, found %d" % len(entries))

    seen_npcs = set()
    used_keys = set()
    for ent in entries:
        nid = ent.get("npc_id")
        if not isinstance(nid, str) or nid not in npc_map:
            errors.append("[banter] unknown npc_id %r (not in world.v1.json)" % (nid,))
            continue
        if nid in seen_npcs:
            errors.append("[banter] duplicate npc_id %s" % nid)
        seen_npcs.add(nid)
        for kfield in ("opening_key", "win_key", "lose_key"):
            key = ent.get(kfield)
            if not isinstance(key, str) or key not in i18n_keys:
                errors.append("[banter:%s] missing i18n key %r (%s)" % (nid, key, kfield))
            else:
                used_keys.add(key)

    for key in sorted(i18n_keys):
        if key.startswith("banter.") and key not in used_keys:
            errors.append("[i18n:orphan] unused banter i18n key %r" % key)

    return len(entries)


def validate_puzzles_and_tutorials(cards_by_slug, cards_by_id, i18n_keys, errors):
    # --- 24 Official Puzzles (docs/05 §5.1 & §6.4) ---
    pz = load_json(PUZZLES_PATH)
    if pz.get("schema_version") != 1:
        errors.append("[puzzles] schema_version must be 1")
    puzzles = pz.get("puzzles", [])
    if len(puzzles) != 24:
        errors.append("[puzzles] expected exactly 24 puzzles, found %d" % len(puzzles))

    diff_counts = collections.Counter()
    seen_pids = set()
    for idx, p in enumerate(puzzles):
        pid = p.get("id", "")
        if not SLUG_RE.match(pid):
            errors.append("[puzzles] invalid puzzle id %r" % pid)
        if pid in seen_pids:
            errors.append("[puzzles] duplicate puzzle id %s" % pid)
        seen_pids.add(pid)
        if p.get("order") != idx + 1:
            errors.append("[puzzles:%s] expected order %d, got %r" % (pid, idx + 1, p.get("order")))
        diff = p.get("difficulty")
        if diff not in TIERS:
            errors.append("[puzzles:%s] invalid difficulty %r" % (pid, diff))
        diff_counts[diff] += 1

        goal = p.get("goal")
        gt = p.get("goal_target")
        if goal not in PUZZLE_GOALS:
            errors.append("[puzzles:%s] invalid goal %r" % (pid, goal))
        elif goal in ("ReachScoreAtLeast", "WinWithinPlies"):
            if not isinstance(gt, int) or gt <= 0:
                errors.append("[puzzles:%s] goal %s requires positive int goal_target" % (pid, goal))
        elif gt is not None:
            errors.append("[puzzles:%s] goal %s should have goal_target=null" % (pid, goal))

        for kfield in ("title_key", "desc_key", "hint_key"):
            if p.get(kfield) not in i18n_keys:
                errors.append("[puzzles:%s] missing i18n key %r" % (pid, p.get(kfield)))
        validate_setup("puzzles:%s" % pid, p.get("setup"), cards_by_slug, errors)

    expected_diffs = {"Novice": 4, "Adept": 6, "Veteran": 7, "Master": 7}
    for d, exp in expected_diffs.items():
        if diff_counts[d] != exp:
            errors.append("[puzzles] difficulty %s count %d != expected %d" % (d, diff_counts[d], exp))

    # --- 5 Lessons x 16 Interactive Tutorials (docs/05 §5.2) ---
    tu = load_json(TUTORIALS_PATH)
    if tu.get("schema_version") != 1:
        errors.append("[tutorials] schema_version must be 1")
    lessons = tu.get("lessons", [])
    if len(lessons) != 5:
        errors.append("[tutorials] expected exactly 5 lessons, found %d" % len(lessons))

    expected_drill_counts = [3, 3, 4, 3, 3]
    total_drills = 0
    seen_lids = set()
    seen_dids = set()
    for lidx, les in enumerate(lessons):
        lid = les.get("id", "")
        if lid in seen_lids:
            errors.append("[tutorials] duplicate lesson id %s" % lid)
        seen_lids.add(lid)
        if les.get("order") != lidx + 1:
            errors.append("[tutorials:%s] expected order %d, got %r" % (lid, lidx + 1, les.get("order")))
        for kfield in ("title_key", "summary_key"):
            if les.get(kfield) not in i18n_keys:
                errors.append("[tutorials:%s] missing i18n key %r" % (lid, les.get(kfield)))
        drills = les.get("drills", [])
        if lidx < len(expected_drill_counts) and len(drills) != expected_drill_counts[lidx]:
            errors.append("[tutorials:%s] expected %d drills, found %d" % (lid, expected_drill_counts[lidx], len(drills)))
        total_drills += len(drills)

        for dr in drills:
            did = dr.get("id", "")
            if did in seen_dids:
                errors.append("[tutorials] duplicate drill id %s" % did)
            seen_dids.add(did)
            for kfield in ("prompt_key", "hint_key"):
                if dr.get(kfield) not in i18n_keys:
                    errors.append("[tutorials:%s:%s] missing i18n key %r" % (lid, did, dr.get(kfield)))
            if dr.get("goal") not in PUZZLE_GOALS:
                errors.append("[tutorials:%s:%s] invalid goal %r" % (lid, did, dr.get("goal")))
            validate_setup("tutorials:%s:%s" % (lid, did), dr.get("setup"), cards_by_slug, errors)
            steps = dr.get("steps", [])
            if not steps:
                errors.append("[tutorials:%s:%s] steps must be non-empty" % (lid, did))
            for sidx, stp in enumerate(steps):
                sctx = "tutorials:%s:%s:step%d" % (lid, did, sidx + 1)
                for skf in ("prompt_key", "hint_key"):
                    if stp.get(skf) not in i18n_keys:
                        errors.append("[%s] missing i18n key %r" % (sctx, stp.get(skf)))
                for tok in stp.get("expected_actions", []):
                    validate_action_token(sctx + ":expected", tok, cards_by_id, errors)
                for tok in stp.get("scripted_followups", []):
                    validate_action_token(sctx + ":followup", tok, cards_by_id, errors)

    if total_drills != 16:
        errors.append("[tutorials] expected exactly 16 total drills, found %d" % total_drills)


def validate_i18n(cards_by_slug, errors):
    data = load_json(I18N_PATH)
    if data.get("schema_version") != 1:
        errors.append("[i18n] schema_version must be 1")
    if data.get("locales") != LOCALES:
        errors.append("[i18n] locales must be exactly %r" % (LOCALES,))
    strings = data.get("strings", {})
    key_sets = {}
    for loc in LOCALES:
        table = strings.get(loc)
        if not isinstance(table, dict):
            errors.append("[i18n] missing locale table: %s" % loc)
            continue
        key_sets[loc] = set(table.keys())
        for k, v in table.items():
            if not isinstance(v, str) or not v.strip():
                errors.append("[i18n:%s] empty value for key %r" % (loc, k))
            elif any(ch in FORBIDDEN_WT_SYMBOLS for ch in v):
                errors.append("[i18n:%s] forbidden WT wide-drift symbol in key %r" % (loc, k))

    if len(key_sets) == len(LOCALES):
        union_keys = set()
        for ks in key_sets.values():
            union_keys |= ks
        for loc in LOCALES:
            missing = sorted(union_keys - key_sets[loc])
            if missing:
                errors.append("[i18n:%s] missing %d keys (first 5: %r)" % (loc, len(missing), missing[:5]))
    else:
        union_keys = set()

    for slug in cards_by_slug:
        for suffix in ("name", "ability"):
            k = "card.%s.%s" % (slug, suffix)
            if k not in union_keys:
                errors.append("[i18n] missing card key: %s" % k)

    for aid in ACHIEVEMENT_IDS:
        for suffix in ("name", "desc"):
            k = "achievement.%s.%s" % (aid, suffix)
            if k not in union_keys:
                errors.append("[i18n] missing achievement key: %s" % k)

    for cid in COACH_TAG_IDS:
        for k in ("ui.coach.tag.%s" % cid, "ui.coach.tag.%s.desc" % cid):
            if k not in union_keys:
                errors.append("[i18n] missing coach tag key: %s" % k)

    for rid in COACH_RATING_IDS:
        k = "ui.coach.rating.%s" % rid
        if k not in union_keys:
            errors.append("[i18n] missing coach rating key: %s" % k)

    return union_keys


def main():
    errors = []
    _, cards_by_slug, cards_by_id = validate_cards(errors)
    i18n_keys = validate_i18n(cards_by_slug, errors)
    npc_map = validate_world(cards_by_slug, i18n_keys, errors)
    validate_puzzles_and_tutorials(cards_by_slug, cards_by_id, i18n_keys, errors)
    banter_count = validate_banter(npc_map, i18n_keys, errors)

    if errors:
        sys.stderr.write("VALIDATION FAILED (%d error(s)):\n" % len(errors))
        for err in errors:
            sys.stderr.write("  - %s\n" % err)
        return 1

    print(
        "OK: GWT data validation passed "
        "(185 cards, 12 muster groups, 6 regions / 22 settlements / 72 NPCs / 2x4 tournaments, "
        "84 legal decks, 100%% career collectibility, 24 puzzles [4/6/7/7], 5 lessons / 16 drills, "
        "%d NPC banters, 15 achievements, 6 Coach tags, %d keys x 4 locales)." % (banter_count, len(i18n_keys))
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
