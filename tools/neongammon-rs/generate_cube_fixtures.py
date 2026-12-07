#!/usr/bin/env python3
"""Generate 1-ply cubeful golden fixtures for the Rust NeonGammon port.

Run with the NeonGammon 5.0.0 interpreter after `generate_fixtures.py`, for
example:

    local-data/neongammon-5.0.0/venv/bin/python -I \
        tools/neongammon-rs/generate_cube_fixtures.py \
        crates/neongammon-engine/tests/fixtures/core-5.0.0.json \
        crates/neongammon-engine/tests/fixtures/cube-1ply-5.0.0.json

The positions come from the core fixture: its pre-roll boards with their
dice for checker play and cube action, its post-move boards for post-move
analysis, and a sample of its bearoff boards. Each case draws cube contexts
from a fixed list covering money play (Jacoby, beaver, cube caps), match
scores, Crawford and post-Crawford games and every cube owner. Checker play,
cube action and post-move results come from the public analyzer
(`BgBotAnalyzer` at 1-ply); the scalar cube functions from the native module.
Floats are stored as IEEE-754 bit patterns (f32 or f64, as the wheel returns
them).
"""

from __future__ import annotations

import argparse
import json
import random
import struct
import sys

# (cube_value, owner, away1, away2, is_crawford, jacoby, beaver, max_cube_value)
CONTEXTS = [
    (1, "centered", 0, 0, False, True, True, 0),
    (1, "centered", 0, 0, False, False, False, 0),
    (1, "centered", 0, 0, False, True, False, 0),
    (1, "centered", 0, 0, False, False, True, 0),
    (2, "player", 0, 0, False, True, True, 0),
    (2, "opponent", 0, 0, False, True, True, 0),
    (4, "player", 0, 0, False, False, True, 0),
    (1, "centered", 0, 0, False, True, True, 2),
    (1, "centered", 0, 0, False, True, True, 4),
    (2, "player", 0, 0, False, True, True, 16),
    (4, "opponent", 0, 0, False, True, True, 8),
    (8, "opponent", 0, 0, False, True, True, 8),
    (1, "centered", 3, 5, False, False, False, 0),
    (1, "centered", 5, 3, False, False, False, 0),
    (2, "player", 4, 7, False, False, False, 0),
    (2, "opponent", 7, 4, False, False, False, 0),
    (1, "centered", 1, 4, True, False, False, 0),
    (1, "centered", 4, 1, True, False, False, 0),
    (1, "centered", 1, 4, False, False, False, 0),
    (1, "centered", 4, 1, False, False, False, 0),
    (2, "player", 5, 1, False, False, False, 0),
    (2, "opponent", 1, 5, False, False, False, 0),
    (1, "centered", 2, 2, False, False, False, 0),
    (1, "centered", 1, 1, False, False, False, 0),
    (1, "centered", 11, 11, False, False, False, 0),
    (1, "centered", 25, 25, False, False, False, 0),
    (1, "centered", 2, 25, False, False, False, 0),
    (4, "opponent", 9, 13, False, False, False, 0),
    (1, "centered", 7, 7, False, False, False, 4),
    (2, "player", 3, 2, False, False, False, 2),
]


def f32(values) -> str:
    return struct.pack(f"<{len(values)}f", *[float(v) for v in values]).hex()


def f64(values) -> str:
    return struct.pack(f"<{len(values)}d", *[float(v) for v in values]).hex()


def round32(x: float) -> float:
    return struct.unpack("<f", struct.pack("<f", x))[0]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core")
    parser.add_argument("output")
    parser.add_argument("--seed", type=int, default=20261205)
    parser.add_argument("--bearoff-positions", type=int, default=48)
    args = parser.parse_args()

    from importlib.metadata import version
    if version("neongammon") != "5.0.0":
        print(f"expected NeonGammon 5.0.0, found {version('neongammon')}", file=sys.stderr)
        return 1
    import bgbot_cpp
    from neongammon.facade import BgBotAnalyzer
    from neongammon.strategies import contact_cube_life, contact_cube_slope

    owners = {
        "centered": bgbot_cpp.CubeOwner.CENTERED,
        "player": bgbot_cpp.CubeOwner.PLAYER,
        "opponent": bgbot_cpp.CubeOwner.OPPONENT,
    }
    analyzer = BgBotAnalyzer(eval_level="1ply", cubeful=True)
    rng = random.Random(args.seed)
    core = json.load(open(args.core))

    def kwargs(ctx):
        cv, owner, a1, a2, craw, jacoby, beaver, cap = CONTEXTS[ctx]
        return dict(cube_value=cv, cube_owner=owner, away1=a1, away2=a2, is_crawford=craw,
                    jacoby=jacoby, beaver=beaver, max_cube_value=cap)

    def pick(n):
        return rng.sample(range(len(CONTEXTS)), n)

    pre_roll = [(p["board"], p["dice"]) for p in core["positions"]]
    post_move = [p["post_move"] for p in core["positions"]]
    live = [c["board"] for c in core["bearoff"] if bgbot_cpp.check_game_over(c["board"]) == 0]
    bearoff = rng.sample(live, args.bearoff_positions)
    pre_roll += [(b, [rng.randint(1, 6), rng.randint(1, 6)]) for b in bearoff]
    post_move += bearoff

    checker_play = []
    for board, (d1, d2) in pre_roll:
        for ctx in pick(2):
            result = analyzer.checker_play(board, d1, d2, **kwargs(ctx))
            checker_play.append({
                "board": board, "dice": [d1, d2], "ctx": ctx,
                "moves": [{
                    "board": m.board,
                    "equity": f64([m.equity, m.cubeless_equity, m.equity_diff]),
                    "probs": f32(m.probs.to_list()),
                } for m in result.moves],
            })

    cube_action = []
    for board, _dice in pre_roll:
        for ctx in pick(3):
            r = analyzer.cube_action(board, **kwargs(ctx))
            cube_action.append({
                "board": board, "ctx": ctx,
                "probs": f32(r.probs.to_list()),
                "values": f32([r.cubeless_equity, r.equity_nd, r.equity_dt, r.equity_dp,
                               r.optimal_equity, r.equity_dt_unbeavered]),
                "flags": [r.should_double, r.should_take, r.is_beaver],
                "action": r.optimal_action,
            })

    post = []
    for board in post_move:
        for ctx in pick(3):
            r = analyzer.post_move_analytics(board, **kwargs(ctx))
            post.append({
                "board": board, "ctx": ctx,
                "probs": f32(r.probs.to_list()),
                "equity": f64([r.cubeless_equity, r.cubeful_equity]),
            })

    # Scalar cube functions on network probabilities and edge cases.
    probs_pool = [bytes.fromhex(p["post_move_probs"]) for p in core["positions"]]
    probs_pool = [list(struct.unpack("<5f", b)) for b in probs_pool]
    probs_pool += [
        [1.0, 1.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0, 1.0], [0.5, 0.0, 0.0, 0.0, 0.0],
        [0.5, 0.25, 0.05, 0.2, 0.02], [0.9999999, 0.6, 0.1, 0.0, 0.0],
        [1e-8, 0.0, 0.0, 0.7, 0.2], [0.72, 0.3, 0.01, 0.05, 0.0], [0.28, 0.05, 0.0, 0.3, 0.01],
    ]
    # The native functions see float32 inputs; so must the Python-side equity.
    probs_pool = [[round32(v) for v in probs] for probs in probs_pool]
    scalars = []
    for probs in probs_pool:
        for ctx in pick(4):
            cv, owner, a1, a2, craw, jacoby, _beaver, cap = CONTEXTS[ctx]
            x = rng.choice([0.0, 0.6, 0.68, 0.7375, 1.0, round32(rng.random())])
            entry = {"probs": f32(probs), "ctx": ctx, "x": f32([x]),
                     "cl2cf": f32([bgbot_cpp.cl2cf(probs, cv, owners[owner], x, a1, a2, craw,
                                                   jacoby=jacoby, max_cube_value=cap)])}
            if a1 == 0:
                entry["money"] = f32([bgbot_cpp.cl2cf_money(probs, owners[owner], x, jacoby_active=j)
                                      for j in (False, True)])
            else:
                mwc = bgbot_cpp.cubeless_mwc(probs, a1, a2, cv, craw)
                eq = 2 * probs[0] - 1 + probs[1] - probs[3] + probs[2] - probs[4]
                entry["mwc"] = f32([mwc, bgbot_cpp.mwc2eq(mwc, a1, a2, cv, craw),
                                    bgbot_cpp.eq2mwc(eq, a1, a2, cv, craw)])
                p = probs[0]
                ratios = [round32(r) for r in (
                    (probs[1] - probs[2]) / p if p > 1e-7 else 0.0,
                    probs[2] / p if p > 1e-7 else 0.0,
                    (probs[3] - probs[4]) / (1 - p) if p < 1 - 1e-7 else 0.0,
                    probs[4] / (1 - p) if p < 1 - 1e-7 else 0.0,
                )]
                entry["ratios"] = f32(ratios)
                entry["points"] = f32(bgbot_cpp.match_live_cash_points(a1, a2, cv, craw, *ratios, cap))
            scalars.append(entry)

    efficiency = []
    for _ in range(400):
        pp, op = rng.randint(0, 200), rng.randint(0, 200)
        race = rng.random() < 0.5
        life, slope = contact_cube_life(1), contact_cube_slope(1)
        efficiency.append([pp, op, race, f32([
            bgbot_cpp.cube_efficiency([0.5, 0.1, 0.0, 0.1, 0.0], race, pp, op),
            bgbot_cpp.contact_cube_x(life, slope, pp, op),
            bgbot_cpp.contact_cube_x(contact_cube_life(2), contact_cube_slope(2), pp, op),
        ])])

    met = [bgbot_cpp.get_met(a1, a2, post_crawford)
           for a1 in range(1, 26) for a2 in range(1, 26) for post_crawford in (False, True)]

    json.dump({
        "neongammon": "5.0.0",
        "contexts": [dict(zip(("cube_value", "owner", "away1", "away2", "is_crawford",
                               "jacoby", "beaver", "max_cube_value"), c)) for c in CONTEXTS],
        "met": f32(met),
        "efficiency": efficiency,
        "scalars": scalars,
        "checker_play": checker_play,
        "cube_action": cube_action,
        "post_move": post,
    }, open(args.output, "w"), separators=(",", ":"))
    print(f"{len(checker_play)} checker plays, {len(cube_action)} cube actions, "
          f"{len(post)} post-move evaluations, {len(scalars)} scalar cases")
    return 0


if __name__ == "__main__":
    sys.exit(main())
