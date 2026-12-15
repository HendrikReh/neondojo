"""Confirm paired checker differences one ply deeper without imputing a new absolute PR."""

import argparse
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def worker():
    import gnubg

    sys.path.insert(0, os.environ["STAGE122_REVIEW"])
    from gnubg_stage12 import flip, native, setup

    setup(gnubg)
    cube = gnubg.cubeinfo(1, -1, 0, 0, (0, 0), 0, 0)
    contexts = [gnubg.evalcontext(0, d, 1, 1, 0.0) for d in (2, 3)]
    result = []
    for board, reference in json.loads(Path("cases.json").read_bytes()):
        old, new = [-gnubg.evaluate(native(flip(board)), cube, c)[-1] for c in contexts]
        if (
            not math.isclose(old, reference, abs_tol=1e-6, rel_tol=0)
            or not -3.000001 <= new <= 3.000001
        ):
            raise ValueError(f"Unexpected referee equity {old}, {reference}, {new}")
        result.append(new)
    Path("scores.json").write_text(json.dumps(result, allow_nan=False))


def evaluate(binary, cases):
    script = Path(__file__).resolve()
    with tempfile.TemporaryDirectory() as tmp:
        (Path(tmp) / "cases.json").write_text(json.dumps(cases))
        proc = subprocess.run(
            [binary, "-tqr", "-p", script],
            cwd=tmp,
            capture_output=True,
            text=True,
            timeout=600,
            check=False,
            env=dict(os.environ, STAGE122_REVIEW=str(script.parent)),
        )
        path = Path(tmp) / "scores.json"
        if proc.returncode or not path.is_file():
            raise RuntimeError(f"GNUbg review failed: {proc.stderr[-1500:]}")
        values = json.loads(path.read_bytes())
        if len(values) != len(cases):
            raise ValueError("Missing review scores")
        return values


def cases_for(rows):
    for row, ref in rows:
        names = set(row["picks"].values())
        # An agreement contributes exactly zero to every paired difference.
        if len(names) == 1:
            continue
        scores = {m[0]: m[1:] for m in ref["moves"] if m[0] in names}
        if set(scores) != names or len(scores) != sum(m[0] in names for m in ref["moves"]):
            raise ValueError("Ambiguous move notation")
        for name in sorted(names):
            yield scores[name]


def reviewed(rows, values):
    scores = iter(values)
    for row, _ in rows:
        names = sorted(set(row["picks"].values()))
        table = {n: next(scores, None) if len(names) > 1 else 0.0 for n in names}
        if any(v is None or not -3.000001 <= v <= 3.000001 for v in table.values()):
            raise ValueError("Missing or invalid review scores")
        # Only paired deltas survive subtraction of the best *selected* play.
        best = max(table.values())
        yield {**row, "loss_meq": {m: 1000 * (best - table[n]) for m, n in row["picks"].items()}}
    if next(scores, None) is not None:
        raise ValueError("Surplus review scores")


def review_rows(decisions, labels, contact):
    for row, label in zip(decisions, labels, strict=True):
        if row["position"] != label["position"]:
            raise ValueError("Misaligned reference")
        if contact:
            if (row["cluster"], row["turn"], row["slot"], row["dice"]) != (
                label["game"],
                label["turn"],
                label["slot"],
                label["dice"],
            ):
                raise ValueError("Misaligned contact turn")
            # Restrict the comparison to the candidate and the unchanged parent.
            picks = {name: row["picks"][name] for name in ("parent", "contact")}
            moves = list(zip(label["names"], label["candidates"], label["eq"], strict=True))
            yield {**row, "picks": picks}, {"moves": moves}
        elif row["type"] == "snake":
            yield row, label


def comparisons(scored, contact):
    from holdout_stage12 import SLOTS
    from stage122_benchmark import paired
    from stage122_positions import SNAKE, TARGETS

    def deltas(sample, base):
        stats = paired(sample, base)["models"]
        return {m: {k: v for k, v in s.items() if k.startswith("delta")} for m, s in stats.items()}

    if contact:
        targeted = [r for r in scored if r["slot"] in TARGETS]
        return {
            "vs_parent": deltas(scored, "parent"),
            "targeted": deltas(targeted, "parent"),
            "by_type": {
                SLOTS[slot]: deltas([r for r in targeted if r["slot"] == slot], "parent")["contact"]
                for slot in TARGETS
            },
        }
    return {
        "vs_stage12": deltas(scored, "stage12"),
        "vs_snake_v3": deltas(scored, "snake_v3")["prob5"],
        "by_snake": {
            group: deltas([r for r in scored if r["stratum"] == group], "stage12")
            for group in SNAKE
        },
    }


def main():
    from generate_stage12 import digest, write_json
    from stage122_positions import checked, read

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "folder", type=Path, help="Specialist folder, or experiment root with --contact"
    )
    parser.add_argument("--contact", action="store_true")
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--gnubg", default="gnubg")
    args = parser.parse_args()
    folder = args.folder
    if args.contact:
        dst = folder / "evaluation"
        benchmark = dst / "comparison.json"
        cfg = json.loads(benchmark.read_bytes())
        decisions = read(checked(dst / "decisions.jsonl", cfg["decisions"]))
        labels = read(checked(folder / "splits/test.jsonl", cfg["test"]))
        referee = cfg["referee"]
    else:
        dst = folder
        benchmark = folder / "scores/benchmark.json"
        cfg = json.loads(benchmark.read_bytes())
        ref = checked(folder / "reference/manifest.json", cfg["reference"])
        manifest = json.loads(ref.read_bytes())
        decisions = read(checked(folder / "scores/decisions.jsonl", cfg["decisions"]))
        labels = read(checked(folder / "reference/labels.jsonl", manifest["labels"]))
        referee = manifest["referee"]
    path = shutil.which(args.gnubg)
    if not path or args.workers < 1:
        parser.error("Provide GNUbg and a positive worker count")
    binary = checked(Path(path).resolve(), referee)
    rows = list(review_rows(decisions, labels, args.contact))
    cases = list(cases_for(rows))
    dst = dst / "review"
    if dst.exists():
        raise FileExistsError(dst)
    print(len(rows), "decisions,", len(cases), "distinct selected plays to review", flush=True)
    values = []
    with ThreadPoolExecutor(args.workers) as pool:
        chunks = [cases[i : i + 16] for i in range(0, len(cases), 16)]
        for batch in pool.map(lambda batch: evaluate(binary, batch), chunks):
            values.extend(batch)
            if len(values) % 160 == 0:
                print(len(values), flush=True)
    deltas = comparisons(list(reviewed(rows, values)), args.contact)
    dst.mkdir(exist_ok=False)
    write_json(dst / "scores.json", values)
    write_json(
        dst / "differences.json",
        {
            "decisions": len(rows),
            "plays": len(cases),
            "native_plies": 3,
            "benchmark": digest(benchmark),
            "scores": digest(dst / "scores.json"),
            **deltas,
        },
    )
    print(deltas)


if __name__ == "__main__":
    if "STAGE122_REVIEW" in os.environ:
        worker()
    else:
        main()
