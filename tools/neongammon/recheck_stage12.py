#!/usr/bin/env python3
"""Check large Stage 12 losses one ply deeper, separately from the benchmark."""

import argparse
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def compare(row, moves, evaluate):
    scores = {}
    for move, board, equity in moves:
        original, deeper = evaluate(board)
        if not math.isclose(original, equity, abs_tol=1e-6) or not math.isfinite(deeper):
            raise ValueError(f"Referee mismatch at {row['position']} for {move}")
        if move in scores:
            raise ValueError(f"Ambiguous notation at {row['position']}")
        scores[move] = deeper
    best = max(scores, key=scores.get)
    pick = row["stage12"]["move"]
    return {
        **{k: row[k] for k in ("game", "turn", "position", "dice", "type")},
        "stage12": pick,
        "old_reference": row["reference"],
        "new_reference": best,
        "alternatives": len(scores),
        "native2_loss_meq": row["stage12"]["loss_meq"],
        "native3_loss_meq": 1000 * (scores[best] - scores[pick]),
    }


def worker():
    import gnubg

    sys.path.insert(0, os.environ["STAGE12_RECHECK_TOOLS"])
    from gnubg_stage12 import flip, native, setup

    setup(gnubg)
    cube = gnubg.cubeinfo(1, -1, 0, 0, (0, 0), 0, 0)
    contexts = [gnubg.evalcontext(0, depth, 1, 1, 0.0) for depth in (2, 3)]

    def evaluate(board):
        # The next player rolls, so GNUbg's cubeless equity has the opposite sign.
        position = native(flip(board))
        return [-gnubg.evaluate(position, cube, ec)[-1] for ec in contexts]

    cases = json.loads(Path("cases.json").read_bytes())
    rows = [compare(row, moves, evaluate) for row, moves in cases]
    Path("review.json").write_text(json.dumps(rows, allow_nan=False))


def main():
    from generate_stage12 import digest, write_json
    from stage12_archive import archive

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("results", type=Path)
    parser.add_argument("--gnubg", default="gnubg")
    args = parser.parse_args()
    output = args.results / "blunders-native3.json"
    if output.exists():
        parser.error(f"Existing review: {output}")
    report = json.loads((args.results / "report.json").read_bytes())
    ledger = args.results / "decisions.jsonl"
    binary = shutil.which(args.gnubg)
    if (
        not binary
        or digest(Path(binary)) != report["referee"]["binary_sha256"]
        or digest(args.archive / "manifest.json") != report["manifest_sha256"]
        or digest(ledger) != report["decisions_sha256"]
    ):
        parser.error("Use the original GNUbg binary, archive and decisions")
    threshold = 1000 * report["thresholds"]["blunder"]
    with ledger.open() as stream:
        selected = {
            (row["game"], row["turn"]): row
            for row in map(json.loads, stream)
            if row["stage12"]["loss_meq"] >= threshold
        }
    cases = []
    for game, turn in archive(args.archive):
        row = selected.get((game, turn["turn"]))
        if row is not None:
            cases.append((row, turn["moves"]))
    if len(cases) != report["all"]["at_or_above"]["blunder"]:
        raise ValueError("Missing or repeated blunder")
    cases.sort(key=lambda case: -case[0]["stage12"]["loss_meq"])
    script = Path(__file__).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        write_json(Path(tmp) / "cases.json", cases)
        proc = subprocess.run(
            [str(Path(binary).resolve()), "-tqr", "-p", script],
            env=dict(os.environ, STAGE12_RECHECK_TOOLS=str(script.parent)),
            cwd=tmp,
            capture_output=True,
            text=True,
            timeout=1800,
            check=False,
        )
        result = Path(tmp) / "review.json"
        if proc.returncode or not result.exists():
            raise RuntimeError(f"GNUbg recheck failed: {proc.stderr[-1500:]}")
        rows = json.loads(result.read_bytes())
    if len(rows) != len(cases):
        raise ValueError("Incomplete review")
    write_json(output, rows)
    retained = sum(r["native3_loss_meq"] >= threshold for r in rows)
    print(f"{retained}/{len(rows)} still lost at least {threshold:g} mEq. See {output}")


if __name__ == "__main__":
    if "STAGE12_RECHECK_TOOLS" in os.environ:
        worker()
    else:
        main()
