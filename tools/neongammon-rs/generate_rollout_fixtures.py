#!/usr/bin/env python3
"""Generate rollout golden fixtures for the Rust NeonGammon port.

Run with the NeonGammon 5.0.0 interpreter after `generate_fixtures.py`, for
example:

    local-data/neongammon-5.0.0/venv/bin/python -I \
        tools/neongammon-rs/generate_rollout_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-5.0.0.json \
        crates/neongammon-engine/tests/fixtures/rollout-5.0.0.json

The oracle is the public analyzer with `eval_level='rollout'`, configured as
NeonDojo's worker configures it (`decision_ply`, `truncation_ply` and
`late_ply` equal, no target standard error, no prefilter, cube-aware trial
moves when cubeful). Each configuration (decision ply, truncation depth,
trial count, bearoff database) rolls out cubeful and cubeless post-move
positions and cube actions from the core fixture's positions, the starting
position and a sample of bearoff positions, over the cube contexts of the
1-ply cube fixture. Every case runs with one thread and with eight: the
threaded cubeless runner sums its trials in a vectorised order, so both
results are kept (the decisions must agree), with the single-threaded
progress reports. Cubeful post-move rollouts of finished games are recorded
separately over cube contexts of their own, among them money cubes that are
both dead and under the Jacoby rule (fixed in 5.0.0). Floats are stored as
IEEE-754 bit patterns.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import random
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from generate_cube_fixtures import CONTEXTS, f64  # noqa: E402

# (decision ply, truncation depth, trials, bearoff database, positions per operation)
CONFIGS = [
    (1, 0, 36, True, 10),
    (1, 0, 37, True, 5),
    (1, 5, 72, False, 10),
    (1, 2, 36, False, 6),
    (1, 1, 36, True, 4),
    (1, 0, 300, True, 2),
    (2, 3, 36, True, 6),
    (2, 5, 40, False, 5),
    (2, 0, 36, True, 2),
]

# Finished games from the mover's perspective after the move: a single, a
# gammon and a backgammon win.
TERMINAL_BOARDS = [
    [0, 0, 0, 0, 0, 0, 0, -3, 0, 0, 0, 0, -2, -9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, -2, 0, 0, 0, 0, 0, 0, 0, 0, 0, -13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
]
# (cube value, owner, away1, away2, Crawford, Jacoby, beaver, max cube value):
# the Jacoby rule applies to a centered money cube unless the cap kills it.
TERMINAL_CONTEXTS = [
    (2, "centered", 0, 0, False, True, False, 2),
    (4, "centered", 0, 0, False, True, True, 4),
    (2, "centered", 0, 0, False, True, False, 0),
    (1, "centered", 0, 0, False, True, False, 2),
    (2, "player", 0, 0, False, True, False, 2),
    (2, "centered", 0, 0, False, False, False, 2),
    (1, "centered", 3, 5, False, False, False, 0),
]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261207)
    args = parser.parse_args()

    from importlib.metadata import version
    if version("neongammon") != "5.0.0":
        print(f"expected NeonGammon 5.0.0, found {version('neongammon')}", file=sys.stderr)
        return 1
    import bgbot_cpp
    import neongammon
    from neongammon.batch import BatchModels
    from neongammon.facade import BgBotAnalyzer

    rng = random.Random(args.seed)
    core = json.load(open(args.core))
    start = list(neongammon.STARTING_BOARD)
    live_bearoff = [c["board"] for c in core["bearoff"]
                    if bgbot_cpp.check_game_over(c["board"]) == 0]
    pre_roll = [p["board"] for p in core["positions"]] + [start]
    post_move = [p["post_move"] for p in core["positions"]]
    post_move.append(list(bgbot_cpp.possible_moves(start, 3, 1)[0]))
    models = {flag: BatchModels(bearoff_db=flag) for flag in (False, True)}

    def kwargs(ctx, cubeful):
        cv, owner, a1, a2, craw, jacoby, beaver, cap = CONTEXTS[ctx]
        if not cubeful:
            cap = 0
        return dict(cube_value=cv, cube_owner=owner, away1=a1, away2=a2, is_crawford=craw,
                    jacoby=jacoby, beaver=beaver, max_cube_value=cap)

    def analyzer(config, cubeful, threads):
        ply, depth, trials, bearoff, _ = config
        return BgBotAnalyzer(
            eval_level="rollout", n_trials=trials, truncation_depth=depth,
            decision_ply=ply, truncation_ply=ply, late_ply=ply, target_se=0.0,
            parallel_threads=threads, seed=rng_seed, models=models[bearoff],
            prefilter_threshold=0.0, cubeful=cubeful, cubeful_trial_moves=cubeful)

    def post_values(r):
        return f64([*r.probs.to_list(), r.cubeless_equity, r.cubeful_equity,
                    r.cubeless_se if r.cubeless_se is not None else float("nan"),
                    r.cubeful_se if r.cubeful_se is not None else float("nan")])

    def cube_values(r):
        return f64([*r.probs.to_list(), r.cubeless_equity, r.equity_nd, r.equity_dt,
                    r.equity_dp, r.optimal_equity, r.equity_dt_unbeavered,
                    r.cubeless_se, r.equity_nd_se, r.equity_dt_se, r.equity_dt_unbeavered_se])

    def run(config, operation, board, ctx):
        cubeful = operation != "post_cubeless"
        case = {}
        for threads, key in ((1, "serial"), (8, "threaded")):
            a = analyzer(config, cubeful, threads)
            reports = []
            cb = (lambda done, total, *_: reports.append([done, total]))
            if operation == "cube":
                r = a.cube_action(board, progress_callback=cb, **kwargs(ctx, True))
                case[key] = cube_values(r)
                flags = [r.should_double, r.should_take, r.is_beaver]
            else:
                r = a.post_move_analytics(board, progress_callback=cb, **kwargs(ctx, cubeful))
                case[key] = post_values(r)
                flags = []
            if threads == 1:
                case["flags"], case["progress"] = flags, reports
            elif flags != case["flags"]:
                raise SystemExit(f"thread-dependent decision: {config} {operation} {board} {ctx}")
        return case

    cases = []
    for index, config in enumerate(CONFIGS):
        per_op = config[4]
        rng_seed = rng.randrange(1 << 31)
        for operation in ("post_cubeful", "post_cubeless", "cube"):
            pool = pre_roll if operation == "cube" else post_move
            boards = rng.sample(pool, per_op - 1) + [rng.choice(live_bearoff)]
            for board in boards:
                ctx = rng.randrange(len(CONTEXTS))
                case = run(config, operation, board, ctx)
                cases.append({"config": index, "seed": rng_seed, "operation": operation,
                              "board": board, "ctx": ctx, **case})
        print(f"config {config[:4]} done", file=sys.stderr)

    names = ("cube_value", "owner", "away1", "away2", "is_crawford", "jacoby", "beaver",
             "max_cube_value")
    terminal = []
    rng_seed = 1
    for board in TERMINAL_BOARDS:
        if bgbot_cpp.check_game_over(board) == 0:
            raise SystemExit(f"not a finished game: {board}")
        for context in TERMINAL_CONTEXTS:
            cv, owner, a1, a2, craw, jacoby, beaver, cap = context
            r = analyzer(CONFIGS[0], True, 1).post_move_analytics(
                board, cube_value=cv, cube_owner=owner, away1=a1, away2=a2, is_crawford=craw,
                jacoby=jacoby, beaver=beaver, max_cube_value=cap)
            terminal.append({"board": board, "context": dict(zip(names, context)),
                             "values": post_values(r)})

    json.dump({
        "neongammon": "5.0.0",
        "configs": [list(c[:4]) for c in CONFIGS],
        "cases": cases,
        "terminal": terminal,
    }, open(args.output, "w"), separators=(",", ":"))
    print(f"{len(cases)} rollouts, {len(terminal)} finished games")
    return 0


if __name__ == "__main__":
    sys.exit(main())
