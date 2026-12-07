#!/usr/bin/env python3
"""Generate difficulty-preset golden fixtures for the Rust NeonGammon port.

Run with the NeonGammon 5.0.0 interpreter after `generate_fixtures.py`, for
example:

    local-data/neongammon-5.0.0/venv/bin/python -I \
        tools/neongammon-rs/generate_difficulty_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-5.0.0.json \
        crates/neongammon-engine/tests/fixtures/difficulty-5.0.0.json

The oracle is `DifficultyPolicy` with the analyzers NeonDojo's worker
injects: 1-ply checker play and cube decisions for the presets, and for
Full Strength 2- or 3-ply checker play with 2-ply cube decisions, all
sharing models with the bearoff database. Each policy makes a sequence of
checker and cube choices over the core fixture's positions and the cube
contexts of the 1-ply cube fixture (half the cube decisions drawn from
close ones), some continuing the policy's random
stream and some after a reseed, as the worker reseeds per request. The
fixture also records Python's `random.Random` draws and weighted
`choices` for a few seeds. Floats are stored as IEEE-754 bit patterns.
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib
import random
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from generate_cube_fixtures import CONTEXTS, f64  # noqa: E402

# (difficulty, checker plies): Full Strength at the worker's 2- and 3-ply profiles.
POLICIES = [("beginner", 1), ("casual", 1), ("intermediate", 1),
            ("full_strength", 2), ("full_strength", 3)]
SEEDS = [0, 7, 42, 2**32 + 5, 2**64 - 1]
CALLS = 14
RANDOM_SEEDS = [0, 1, 42, 5489, 2**32 - 1, 2**32, 2**63 + 11, 2**64 - 1]
WEIGHTS = [
    [1.0, 0.0, 0.0],
    [1.0, math.exp(-0.05 / 0.5), math.exp(-0.12 / 0.5), 0.0, 0.0],
    [1.0, math.exp(-0.001 / 0.072), math.exp(-0.03 / 0.072), math.exp(-0.079 / 0.072)],
    [0.25] * 9,
]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261208)
    args = parser.parse_args()

    from importlib.metadata import version
    if version("neongammon") != "5.0.0":
        print(f"expected NeonGammon 5.0.0, found {version('neongammon')}", file=sys.stderr)
        return 1
    from neongammon import DifficultyPolicy
    from neongammon.batch import BatchModels
    from neongammon.facade import BgBotAnalyzer

    rng = random.Random(args.seed)
    core = json.load(open(args.core))
    positions = [(p["board"], p["dice"]) for p in core["positions"]]
    models = BatchModels(bearoff_db=True)
    analyzers = {plies: BgBotAnalyzer(eval_level=f"{plies}ply", models=models)
                 for plies in (1, 2, 3)}

    def kwargs(ctx):
        cv, owner, a1, a2, craw, jacoby, beaver, cap = CONTEXTS[ctx]
        return dict(cube_value=cv, cube_owner=owner, away1=a1, away2=a2, is_crawford=craw,
                    jacoby=jacoby, beaver=beaver, max_cube_value=cap)

    # Cube decisions within a preset's loss limit, where flips are likely.
    close = []
    for _ in range(3000):
        board, _dice = rng.choice(positions)
        ctx = rng.randrange(len(CONTEXTS))
        d = analyzers[1].cube_decision(board, **kwargs(ctx))
        gaps = (abs(d.equity_nd - min(d.equity_dt, d.equity_dp)), abs(d.equity_dt - d.equity_dp))
        if not d.is_beaver and min(gaps) <= 0.06:
            close.append((board, ctx))

    policies = []
    for difficulty, plies in POLICIES:
        for seed in SEEDS:
            policy = DifficultyPolicy(
                difficulty, seed=seed, checker_analyzer=analyzers[plies],
                cube_analyzer=analyzers[2 if difficulty == "full_strength" else 1])
            calls = []
            for _ in range(CALLS):
                reseed = rng.randrange(2**64) if rng.random() < 0.3 else None
                if reseed is not None:
                    policy.reseed(reseed)
                board, dice = rng.choice(positions)
                ctx = rng.randrange(len(CONTEXTS))
                checker = rng.random() < 0.5
                if not checker and close and rng.random() < 0.5:
                    board, ctx = rng.choice(close)
                call = {"reseed": reseed, "board": board, "ctx": ctx}
                if checker:
                    call["dice"] = dice
                    call["result"] = policy.select_checker_move(board, *dice, **kwargs(ctx))
                else:
                    d = policy.cube_decision(board, **kwargs(ctx))
                    call["result"] = [d.should_double, d.should_take]
                calls.append(call)
            policies.append({"difficulty": difficulty, "checker_plies": plies, "seed": seed,
                             "calls": calls})
        print(f"{difficulty} at {plies}-ply done", file=sys.stderr)

    draws = []
    for s in RANDOM_SEEDS:
        r = random.Random(s)
        draws.append({"seed": s, "values": f64([r.random() for _ in range(12)])})
    choices = []
    for s in RANDOM_SEEDS[:4]:
        for w in WEIGHTS:
            r = random.Random(s)
            picks = [r.choices(range(len(w)), weights=w)[0] for _ in range(40)]
            choices.append({"seed": s, "weights": f64(w), "picks": picks})

    json.dump({
        "neongammon": "5.0.0",
        "random": draws,
        "choices": choices,
        "policies": policies,
    }, open(args.output, "w"), separators=(",", ":"))
    print(f"{len(policies)} policies, {len(policies) * CALLS} choices")
    return 0


if __name__ == "__main__":
    sys.exit(main())
