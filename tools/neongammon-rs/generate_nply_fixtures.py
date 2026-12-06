#!/usr/bin/env python3
"""Generate 2-4 ply golden fixtures for the Rust NeonGammon port.

Run with the NeonGammon 4.1.1 interpreter after `generate_fixtures.py`, for
example:

    local-data/neongammon-4.1.1/venv/bin/python -I \
        tools/neongammon-rs/generate_nply_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-4.1.1.json \
        crates/neongammon-engine/tests/fixtures/nply-4.1.1.json

Positions come from the core fixture (pre-roll boards with their dice, their
post-move boards) plus a sample of its live bearoff boards; cube contexts
from the 1-ply cube fixture generator. Each depth gets a deterministic
sample, smaller at 3 and 4 ply. The oracle is the public analyzer
(`BgBotAnalyzer`) for cubeful and cubeless checker play (some 2-ply cases
with a forced board the filter would drop), cube action and post-move
analysis, and the native `score_checker_endpoints` at 3-ply for the two
leading 2-ply plays, as `top_two_promote` calls it. Floats are stored as
IEEE-754 bit patterns.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import random
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from generate_cube_fixtures import CONTEXTS, f32, f64  # noqa: E402

# Positions per depth: (cubeful checker, cubeless checker, cube action, post move).
SAMPLES = {2: (None, None, None, None), 3: (48, 24, 64, 48), 4: (12, 6, 20, 12)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261206)
    parser.add_argument("--bearoff-positions", type=int, default=24)
    parser.add_argument("--endpoints", type=int, default=32)
    args = parser.parse_args()

    from importlib.metadata import version
    if version("neongammon") != "4.1.1":
        print(f"expected NeonGammon 4.1.1, found {version('neongammon')}", file=sys.stderr)
        return 1
    import bgbot_cpp
    from neongammon.facade import BgBotAnalyzer
    from neongammon.strategies import contact_cube_life, contact_cube_slope

    owners = {
        "centered": bgbot_cpp.CubeOwner.CENTERED,
        "player": bgbot_cpp.CubeOwner.PLAYER,
        "opponent": bgbot_cpp.CubeOwner.OPPONENT,
    }
    flip_owner = {"centered": "centered", "player": "opponent", "opponent": "player"}
    rng = random.Random(args.seed)
    core = json.load(open(args.core))

    def kwargs(ctx):
        cv, owner, a1, a2, craw, jacoby, beaver, cap = CONTEXTS[ctx]
        return dict(cube_value=cv, cube_owner=owner, away1=a1, away2=a2, is_crawford=craw,
                    jacoby=jacoby, beaver=beaver, max_cube_value=cap)

    pre_roll = [(p["board"], p["dice"]) for p in core["positions"]]
    post_move = [p["post_move"] for p in core["positions"]]
    live = [c["board"] for c in core["bearoff"] if bgbot_cpp.check_game_over(c["board"]) == 0]
    bearoff = rng.sample(live, args.bearoff_positions)
    pre_roll += [(b, [rng.randint(1, 6), rng.randint(1, 6)]) for b in bearoff]
    post_move += bearoff

    def sample(pool, n):
        return list(pool) if n is None else rng.sample(pool, n)

    def moves_of(result):
        return [{
            "board": m.board,
            "equity": f64([m.equity, m.cubeless_equity, m.equity_diff]),
            "probs": f64(m.probs.to_list()),
            "level": m.eval_level,
        } for m in result.moves]

    checker_play, cubeless_play, cube_action, post = [], [], [], []
    endpoints = []
    one_ply = BgBotAnalyzer(eval_level="1ply", cubeful=True)
    for plies, (n_cf, n_cl, n_cube, n_post) in SAMPLES.items():
        cubeful = BgBotAnalyzer(eval_level=f"{plies}ply", cubeful=True)
        cubeless = BgBotAnalyzer(eval_level=f"{plies}ply", cubeful=False)

        for board, (d1, d2) in sample(pre_roll, n_cf):
            ctx = rng.randrange(len(CONTEXTS))
            force = []
            if plies == 2 and rng.random() < 0.3:
                # The 1-ply filter's last play is never a survivor in a long list.
                first = one_ply.checker_play(board, d1, d2, **kwargs(ctx)).moves
                if len(first) > 6:
                    force = [first[-1].board]
            r = cubeful.checker_play(board, d1, d2, force_boards=force or None, **kwargs(ctx))
            checker_play.append({"board": board, "dice": [d1, d2], "ctx": ctx, "plies": plies,
                                 "force": force, "moves": moves_of(r)})
            if (plies == 2 and len(endpoints) < args.endpoints and len(r.moves) >= 2
                    and not bgbot_cpp.is_race(board)):
                cv, owner, a1, a2, craw, jacoby, beaver, cap = CONTEXTS[ctx]
                money = a1 == 0
                opponent = bgbot_cpp.CubeInfo(
                    cv, owners[flip_owner[owner]], a2, a1, craw, jacoby and money,
                    beaver and money, cap, contact_cube_life(3, a1, a2),
                    contact_cube_slope(3, a1, a2))
                inner = cubeful._analyzer._inner
                ends = [r.moves[0].board, r.moves[1].board]
                scores = bgbot_cpp.score_checker_endpoints(
                    board, ends, opponent, inner._strategy_1ply, 3, inner._parallel_threads)
                endpoints.append({"board": board, "ctx": ctx, "endpoints": ends, "moves": [{
                    "board": s["board"],
                    "equity": f64([s["equity"], s["cubeless_equity"], s["equity_diff"]]),
                    "probs": f64(s["probs"]),
                    "level": s["eval_level"],
                } for s in scores]})

        for board, (d1, d2) in sample(pre_roll, n_cl):
            force = []
            if plies == 2 and rng.random() < 0.3:
                first = one_ply.checker_play(board, d1, d2).moves
                if len(first) > 6:
                    force = [first[-1].board]
            r = cubeless.checker_play(board, d1, d2, force_boards=force or None)
            cubeless_play.append({"board": board, "dice": [d1, d2], "plies": plies,
                                  "force": force, "moves": moves_of(r)})

        for board, _dice in sample(pre_roll, n_cube):
            ctx = rng.randrange(len(CONTEXTS))
            r = cubeful.cube_action(board, **kwargs(ctx))
            cube_action.append({
                "board": board, "ctx": ctx, "plies": plies,
                "probs": f32(r.probs.to_list()),
                "values": f32([r.cubeless_equity, r.equity_nd, r.equity_dt, r.equity_dp,
                               r.optimal_equity, r.equity_dt_unbeavered]),
                "flags": [r.should_double, r.should_take, r.is_beaver],
            })

        for board in sample(post_move, n_post):
            ctx = rng.randrange(len(CONTEXTS))
            r = cubeful.post_move_analytics(board, **kwargs(ctx))
            post.append({
                "board": board, "ctx": ctx, "plies": plies,
                "probs": f32(r.probs.to_list()),
                "equity": f64([r.cubeless_equity, r.cubeful_equity]),
            })
        print(f"{plies}-ply done", file=sys.stderr)

    json.dump({
        "neongammon": "4.1.1",
        "checker_play": checker_play,
        "cubeless_play": cubeless_play,
        "cube_action": cube_action,
        "post_move": post,
        "endpoints": endpoints,
    }, open(args.output, "w"), separators=(",", ":"))
    print(f"{len(checker_play)} cubeful and {len(cubeless_play)} cubeless checker plays, "
          f"{len(cube_action)} cube actions, {len(post)} post-move evaluations, "
          f"{len(endpoints)} endpoint pairs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
