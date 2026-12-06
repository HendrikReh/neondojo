#!/usr/bin/env python3
"""Generate golden fixtures for the Rust NeonGammon port from the 4.1.1 wheel.

Run with the NeonGammon 4.1.1 interpreter, for example:

    local-data/neongammon-4.1.1/venv/bin/python \
        tools/neongammon-rs/generate_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-4.1.1.json

Positions come from seeded games that mix random legal plays with the
network's preferred play, and sampling continues until every one of the 24
`stage11r` network slots has examples. Floats are stored as IEEE-754 bit
patterns so the Rust tests can demand exact equality.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import struct
import sys
from collections import Counter


def bits(values) -> str:
    """Little-endian float32 bytes as hex."""
    return struct.pack(f"<{len(values)}f", *[float(v) for v in values]).hex()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261204)
    parser.add_argument("--per-slot", type=int, default=12)
    parser.add_argument("--max-positions", type=int, default=600)
    args = parser.parse_args()

    import bgbot_cpp
    import neongammon
    from neongammon.weights import WeightConfigPair, PRODUCTION_MODEL

    from importlib.metadata import version
    if version("neongammon") != "4.1.1":
        print(f"expected NeonGammon 4.1.1, found {version('neongammon')}", file=sys.stderr)
        return 1
    weights = WeightConfigPair.from_model(PRODUCTION_MODEL)
    routing = bgbot_cpp.RoutingManifest()
    for name, value in weights.routing.items():
        setattr(routing, name, value)
    strategy = bgbot_cpp.create_strategy(
        weights.strategy_type, weights.weight_paths_list, weights.hidden_sizes_list, routing=routing)

    rng = random.Random(args.seed)
    slots: Counter[int] = Counter()
    positions = []
    seen = set()
    games = 0
    while len(positions) < args.max_positions and games < 20000:
        games += 1
        board = list(bgbot_cpp.flip_board(list(neongammon.STARTING_BOARD))) if games % 2 else list(neongammon.STARTING_BOARD)
        greedy = rng.random()
        for _ply in range(400):
            if bgbot_cpp.check_game_over(board) != 0:
                break
            d1, d2 = rng.randint(1, 6), rng.randint(1, 6)
            moves = bgbot_cpp.possible_moves_unsorted(board, d1, d2)
            key = tuple(board)
            slot = strategy.select_nn_idx(board)
            if key not in seen and slots[slot] < args.per_slot and rng.random() < 0.35:
                seen.add(key)
                slots[slot] += 1
                positions.append((board, d1, d2, moves, slot))
            if rng.random() < greedy:
                scored = [strategy.evaluate_board(m, board)["equity"] for m in moves]
                choice = moves[max(range(len(moves)), key=scored.__getitem__)]
            else:
                choice = rng.choice(moves)
            board = list(bgbot_cpp.flip_board(choice))
        if all(slots[s] >= args.per_slot for s in range(24)):
            break

    records = []
    for board, d1, d2, moves, slot in positions:
        # The sorted API is the lexicographic order of the same set; the Rust
        # test checks its own sort against that order instead of a second list.
        if [list(m) for m in bgbot_cpp.possible_moves(board, d1, d2)] != sorted(map(list, moves)):
            print(f"possible_moves is not the sorted generation order for {board}", file=sys.stderr)
            return 1
        pre = board
        post = moves[rng.randrange(len(moves))]
        evaluated = strategy.evaluate_board(post, pre)
        records.append({
            "board": board,
            "dice": [d1, d2],
            "moves_unsorted": moves,
            "slot": slot,
            "tesauro": bits(bgbot_cpp.compute_tesauro_inputs(board)),
            "extended": bits(bgbot_cpp.compute_extended_contact_inputs(board)),
            "post_move": list(post),
            "post_move_probs": bits(evaluated["probs"]),
        })

    from neongammon.weights import bearoff_db_path
    db = bgbot_cpp.BearoffDB()
    if not db.load(bearoff_db_path()):
        print("cannot load the bearoff database", file=sys.stderr)
        return 1

    def home(total: int) -> list[int]:
        counts = [0] * 6
        for _ in range(total):
            counts[rng.randrange(rng.randint(1, 6))] += 1
        return counts

    bearoff = []
    for case in range(400):
        # Mostly random sizes; every fifth case keeps all 15 checkers on one side
        # to reach the gammon-saving branches.
        mine = home(15 if case % 5 == 0 else rng.randint(1, 15))
        theirs = home(rng.choice([1, 2, 3]) if case % 5 == 0 else rng.randint(1, 15))
        if case % 10 == 5:
            mine, theirs = theirs, mine
        board = [0] * 26
        for i in range(6):
            board[i + 1] = mine[i]
            board[24 - i] = -theirs[i]
        for post_move in (False, True):
            bearoff.append({"board": board, "post_move": post_move,
                            "probs": bits(db.lookup_probs(board, post_move))})

    payload = {
        "source": "neongammon 4.1.1 bgbot_cpp",
        "model": PRODUCTION_MODEL,
        "seed": args.seed,
        "slot_counts": {str(k): v for k, v in sorted(slots.items())},
        "positions": records,
        "bearoff": bearoff,
    }
    text = json.dumps(payload, separators=(",", ":"))
    with open(args.output, "w", encoding="utf-8") as f:
        f.write(text)
    missing = [s for s in range(24) if slots[s] == 0]
    print(f"{len(records)} positions from {games} games; slots {dict(sorted(slots.items()))}; "
          f"sha256 {hashlib.sha256(text.encode()).hexdigest()[:12]}", file=sys.stderr)
    if missing:
        print(f"warning: no positions for slots {missing}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
