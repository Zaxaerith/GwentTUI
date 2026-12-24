#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Sample external GWI v1 (Gwent Interface v1) bot script for Witcher 3 Gwent TUI.

Demonstrates:
- Full GWI v1 stdio handshake (`gwi` / `gwiok`, `isready` / `readyok`, `setoption`).
- Strict zero-leak `position gwpos v1:<json>` validation (rejecting `full` or private fields).
- Legal action listing (`legal`), basic macro evaluation (`eval`), and move selection (`go`).

Usage:
    gwt --engine-p2 "python tools/sample_gwi_bot.py"
"""

import json
import sys
from typing import Any, Dict, List, Optional, Tuple

ENGINE_NAME = "sample-gwi-bot"
ENGINE_AUTHOR = "GWT"

FORBIDDEN_PRIVATE_KEYS = frozenset(
    {
        "rng",
        "seed",
        "next_instance_id",
        "replaced_ids",
        "deck",
        "opp_hand",
        "opponent_hand",
        "players",
        "pending_stack",
    }
)


def contains_forbidden_key(obj: Any) -> Optional[str]:
    """Recursively checks a decoded JSON payload for forbidden private state fields."""
    if isinstance(obj, dict):
        for key, value in obj.items():
            if key in FORBIDDEN_PRIVATE_KEYS:
                return str(key)
            found = contains_forbidden_key(value)
            if found is not None:
                return found
    elif isinstance(obj, list):
        for item in obj:
            found = contains_forbidden_key(item)
            if found is not None:
                return found
    return None


def row_to_token(row: str) -> str:
    lower = row.lower()
    if lower in ("close", "melee", "m"):
        return "m"
    if lower in ("ranged", "range", "r"):
        return "r"
    return "s"


def action_to_token(action: Dict[str, Any], actor: str) -> str:
    """Serializes a gwt-core JSON PlayerAction into the GWI v1 token grammar."""
    kind = action.get("type")
    if kind == "play_card":
        idx = action["hand_index"]
        row = action.get("row")
        if row is None:
            return "play:{}".format(idx)
        return "play:{}:row:{}".format(idx, row_to_token(row))
    if kind == "use_leader":
        return "leader"
    if kind == "pass":
        return "pass"
    if kind == "mulligan_card":
        return "mulligan:{}".format(action["hand_index"])
    if kind == "finish_mulligan":
        return "mulligan:done"
    if kind == "pick_row":
        return "pick:row:{}".format(row_to_token(action["row"]))
    if kind == "pick_board_target":
        rel = "me" if action["owner"] == actor else "opp"
        return "pick:board:{}:{}:{}".format(rel, row_to_token(action["row"]), action["slot"])
    if kind == "pick_graveyard":
        return "pick:grave:{}".format(action["index"])
    if kind == "pick_deck":
        return "pick:deck:{}".format(action["def_id"])
    if kind == "pick_discard":
        return "pick:discard:{}".format(action["hand_index"])
    if kind == "choose_first_turn":
        rel = "me" if action["starter"] == actor else "opp"
        return "first:{}".format(rel)
    if kind == "acknowledge":
        return "ack"
    return "pass"


def parse_masked_gwpos(payload: str) -> Tuple[Optional[Dict[str, Any]], Optional[str]]:
    """Parses `v1:<json>` and strictly enforces `kind == 'masked'` with zero private keys."""
    text = payload.strip()
    if not text.startswith("v1:"):
        return None, "missing v1: prefix"
    try:
        data = json.loads(text[3:])
    except ValueError as exc:
        return None, "invalid JSON: {}".format(exc)

    bad_key = contains_forbidden_key(data)
    if bad_key is not None:
        return None, "forbidden private field '{}' detected".format(bad_key)

    if not isinstance(data, dict) or data.get("kind") != "masked":
        return None, "unmasked Full GWPos rejected; masked BotView required"

    position = data.get("position")
    if not isinstance(position, dict):
        return None, "missing masked position object"
    return position, None


def choose_simple_action(view: Dict[str, Any]) -> Tuple[str, float, float]:
    """Chooses a legal GWI v1 action token using simple four-quadrant Gwent heuristics."""
    actor = str(view.get("side", "p1"))
    me_idx = 0 if actor == "p1" else 1
    opp_idx = 1 - me_idx

    legal = view.get("legal_actions", [])  # type: List[Dict[str, Any]]
    if not legal:
        return "none", 0.5, 0.0

    totals = view.get("totals", [0, 0])
    gems = view.get("gems", [2, 2])
    passed = view.get("passed", [False, False])
    my_hand = view.get("my_hand", [])
    opp_hand_count = int(view.get("opp_hand_count", 0))

    my_total = int(totals[me_idx])
    opp_total = int(totals[opp_idx])
    my_gems = int(gems[me_idx])
    opp_gems = int(gems[opp_idx])
    opp_passed = bool(passed[opp_idx])
    ca = float(len(my_hand) - opp_hand_count)

    tokens = [action_to_token(a, actor) for a in legal]

    # Scoia'tael first-turn choice: prefer going second.
    if "first:opp" in tokens:
        return "first:opp", 0.55, ca

    # Mulligan phase: stop immediately in this minimal demo bot.
    if "mulligan:done" in tokens:
        return "mulligan:done", 0.52, ca

    # If opponent already passed and we are strictly ahead, Pass to preserve cards.
    if opp_passed and my_total > opp_total and "pass" in tokens:
        return "pass", 0.78, ca

    # Round 2 match point ahead (2, 1) at 0-0: classic Dry Pass.
    if my_gems == 2 and opp_gems == 1 and my_total == 0 and opp_total == 0 and "pass" in tokens:
        return "pass", 0.72, ca + 1.0

    # Round 1 parity (2, 2) far behind: concede round to protect card advantage.
    if my_gems == 2 and opp_gems == 2 and (my_total - opp_total) <= -24 and "pass" in tokens:
        return "pass", 0.55, ca

    # Otherwise play the first non-pass action (never suicidal-pass when trailing with 1 gem).
    for tok in tokens:
        if tok != "pass":
            wp = max(0.05, min(0.95, 0.5 + (my_total - opp_total) * 0.01 + ca * 0.06))
            return tok, wp, ca

    return tokens[0], 0.5, ca


def main() -> int:
    current_view = None  # type: Optional[Dict[str, Any]]
    difficulty = "Adept"

    for raw_line in sys.stdin:
        line = raw_line.strip()
        if not line:
            continue

        parts = line.split(None, 1)
        cmd = parts[0]
        rest = parts[1].strip() if len(parts) > 1 else ""

        if cmd == "gwi":
            print("id name {}".format(ENGINE_NAME))
            print("id author {}".format(ENGINE_AUTHOR))
            print(
                "option name Difficulty type combo default Adept "
                "var Novice var Adept var Veteran var Master"
            )
            print("gwiok", flush=True)
        elif cmd == "isready":
            print("readyok", flush=True)
        elif cmd == "gwinewgame":
            current_view = None
        elif cmd == "setoption":
            tokens = rest.split()
            if len(tokens) >= 4 and tokens[0].lower() == "name" and tokens[2].lower() == "value":
                if tokens[1].lower() == "difficulty":
                    difficulty = tokens[3]
        elif cmd == "position":
            payload = rest[5:].strip() if rest.startswith("gwpos") else rest
            view, err = parse_masked_gwpos(payload)
            if err is not None:
                current_view = None
                print("info string rejected position: {}".format(err), flush=True)
            else:
                current_view = view
        elif cmd == "legal":
            if current_view is None:
                print("legal none", flush=True)
            else:
                actor = str(current_view.get("side", "p1"))
                legal = current_view.get("legal_actions", [])
                if not legal:
                    print("legal none", flush=True)
                else:
                    toks = [action_to_token(a, actor) for a in legal]
                    print("legal {}".format(" ".join(toks)), flush=True)
        elif cmd == "eval":
            if current_view is None:
                print("info string no position loaded", flush=True)
            else:
                actor = str(current_view.get("side", "p1"))
                me_idx = 0 if actor == "p1" else 1
                totals = current_view.get("totals", [0, 0])
                diff = int(totals[me_idx]) - int(totals[1 - me_idx])
                ca = len(current_view.get("my_hand", [])) - int(current_view.get("opp_hand_count", 0))
                wp = max(0.05, min(0.95, 0.5 + diff * 0.01 + ca * 0.06))
                print(
                    "eval wp {:.4f} score_diff {} ca {} macro {:.2f}".format(
                        wp, diff, ca, diff + ca * 15.0
                    ),
                    flush=True,
                )
        elif cmd == "go":
            if current_view is None:
                print("info string no position loaded")
                print("bestmove none", flush=True)
            else:
                token, wp, ca = choose_simple_action(current_view)
                print(
                    "info samples 1 nodes 1 time 0 wp {:.4f} ca {:.2f} "
                    "pv {} string difficulty={}".format(wp, ca, token, difficulty)
                )
                print("bestmove {}".format(token), flush=True)
        elif cmd == "stop":
            pass
        elif cmd == "quit":
            break
        else:
            print("info string unknown command: {}".format(cmd), flush=True)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
