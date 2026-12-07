#!/usr/bin/env python3
"""Time the NeonGammon 5.0.0 wheel's 2-4 ply search on the positions the
Rust port's `search_bench` example times, for a like-for-like comparison.

Run with the 5.0.0 interpreter and single-threaded Accelerate, as NeonDojo's
sidecar runs it, for example:

    VECLIB_MAXIMUM_THREADS=1 local-data/neongammon-5.0.0/venv/bin/python -I \
        tools/neongammon-rs/bench_search.py \
        crates/neongammon-engine/tests/fixtures/core-5.0.0.json 3 8 20

and compare with

    cargo run --release -p neongammon-engine --example search_bench -- \
        "$PWD/local-data/neongammon-5.0.0/venv/lib/python3.12/site-packages/neongammon/_assets/models" 3 8 20

Both take every n-th pre-roll position of the core fixture, score its checker
play cubeful at money and then its cube action, and report wall and CPU time.
"""

from __future__ import annotations

import argparse
import json
import resource
import time


def cpu_seconds() -> float:
    usage = resource.getrusage(resource.RUSAGE_SELF)
    return usage.ru_utime + usage.ru_stime


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("core", help="core-5.0.0.json fixture")
    parser.add_argument("plies", type=int, choices=[2, 3, 4])
    parser.add_argument("threads", type=int)
    parser.add_argument("count", type=int, nargs="?", default=20)
    args = parser.parse_args()

    from neongammon import BgBotAnalyzer

    with open(args.core) as f:
        positions = [(p["board"], p["dice"]) for p in json.load(f)["positions"]]
    chosen = positions[:: len(positions) // args.count][: args.count]
    analyzer = BgBotAnalyzer(
        eval_level=f"{args.plies}ply", cubeful=True, parallel_threads=args.threads
    )
    analyzer.checker_play(chosen[0][0], *chosen[0][1])  # load the networks

    wall, cpu = time.perf_counter(), cpu_seconds()
    moves = sum(len(analyzer.checker_play(b, d[0], d[1]).moves) for b, d in chosen)
    checker_wall, checker_cpu = time.perf_counter() - wall, cpu_seconds() - cpu
    wall, cpu = time.perf_counter(), cpu_seconds()
    for board, _ in chosen:
        analyzer.cube_action(board)
    cube_wall, cube_cpu = time.perf_counter() - wall, cpu_seconds() - cpu
    print(
        f"wheel {args.plies}-ply threads={args.threads}: checker {args.count} positions "
        f"({moves} moves) {checker_wall:.2f} s (cpu {checker_cpu:.2f} s), "
        f"cube {cube_wall:.2f} s (cpu {cube_cpu:.2f} s)"
    )


if __name__ == "__main__":
    main()
