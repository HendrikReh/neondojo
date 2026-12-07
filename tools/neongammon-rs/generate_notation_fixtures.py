#!/usr/bin/env python3
"""Generate move-notation golden fixtures for the Rust NeonGammon port.

Run with the NeonGammon 5.0.0 interpreter after `generate_fixtures.py`, for
example:

    local-data/neongammon-5.0.0/venv/bin/python -I \
        tools/neongammon-rs/generate_notation_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-5.0.0.json \
        crates/neongammon-engine/tests/fixtures/notation-5.0.0.json

The oracle is `neongammon.text_export.compute_move_notation`, which NeonDojo's
worker uses for every checker candidate. Each core position is recorded with
its own roll and two random ones, and every legal play of each roll is
written with its notation, so bar entries, hits, chained journeys, doubles and
bear-offs appear. A few boards the move generator does not list for the roll
are recorded too: those no legal sequence of the dice connects have a null
notation, because since 5.0.0 the wheel rejects them with ``ValueError``.
"""

from __future__ import annotations

import argparse
import json
import random
import sys


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261209)
    args = parser.parse_args()

    from importlib.metadata import version
    if version("neongammon") != "5.0.0":
        print(f"expected NeonGammon 5.0.0, found {version('neongammon')}", file=sys.stderr)
        return 1
    import neongammon
    from neongammon.text_export import compute_move_notation

    rng = random.Random(args.seed)
    core = json.load(open(args.core))
    cases = []
    for position in core["positions"]:
        board = position["board"]
        rolls = [tuple(position["dice"])] + [(rng.randint(1, 6), rng.randint(1, 6)) for _ in range(2)]
        for d1, d2 in rolls:
            plays = [list(b) for b in neongammon.possible_moves(board, d1, d2)]
            cases.append({"board": board, "dice": [d1, d2], "plays": plays,
                          "notation": [compute_move_notation(board, b, d1, d2) for b in plays]})
    def notation_or_none(board, play, d1, d2):
        try:
            return compute_move_notation(board, play, d1, d2)
        except ValueError:
            return None

    # Boards the roll cannot reach: a legal play of another roll.
    unreachable = []
    for position in rng.sample(core["positions"], 40):
        board = position["board"]
        d1, d2 = rng.randint(1, 6), rng.randint(1, 6)
        e1, e2 = rng.randint(1, 6), rng.randint(1, 6)
        plays = [list(b) for b in neongammon.possible_moves(board, e1, e2)]
        legal = {tuple(b) for b in neongammon.possible_moves(board, d1, d2)}
        plays = [b for b in plays if tuple(b) not in legal][:3]
        if plays:
            unreachable.append({"board": board, "dice": [d1, d2], "plays": plays,
                                "notation": [notation_or_none(board, b, d1, d2) for b in plays]})
    json.dump({"neongammon": "5.0.0", "cases": cases + unreachable}, open(args.output, "w"),
              separators=(",", ":"))
    plays = sum(len(c["plays"]) for c in cases + unreachable)
    rejected = sum(n is None for c in unreachable for n in c["notation"])
    print(f"{len(cases)} legal and {len(unreachable)} unlisted cases, {plays} plays, {rejected} rejected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
