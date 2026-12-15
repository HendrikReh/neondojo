"""Check Stage 12.3 paired differences one GNUbg ply deeper."""

import argparse
import json
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from generate_stage12 import digest, write_json
from stage122_benchmark import paired
from stage122_positions import checked, read
from stage122_review import cases_for, evaluate, reviewed
from stage123_evaluate import groups
from stage123_prepare import PRIMING


def join(decisions, plays, snake):
    for r, ref in zip(decisions, plays, strict=True):
        expected = {"parent", "candidate"}
        if snake:
            expected.update(("prob5", "snake_v3"))
        elif r["slot"] == PRIMING:
            expected.add("broad")
        if ref["picks"] != {m: r["picks"][m] for m in expected}:
            raise ValueError("Selected moves do not match test decisions")
        yield {**r, "picks": ref["picks"]}, ref


def differences(scored, snake):
    # The unobserved best move cancels out of all pairwise comparisons.
    # Absolute PR would require fresh scores for *every* legal move.
    results = {}
    for group, rows in groups(scored, snake):
        anchors = ["parent"]
        if snake:
            anchors.extend(("prob5", "snake_v3"))
        elif group == "priming":
            anchors.append("broad")
        result = {"decisions": len(rows)}
        for anchor in anchors:
            pairs = [
                {**r, "loss_meq": {m: r["loss_meq"][m] for m in ("candidate", anchor)}}
                for r in rows
            ]
            stats = paired(pairs, anchor)["models"]["candidate"]
            result[anchor] = {k: v for k, v in stats.items() if k.startswith("delta")}
        results[group] = result
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sample", choices=("snake", "test"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--gnubg", default="gnubg")
    args = parser.parse_args()
    folder = args.data / args.sample
    dest = folder / "review"
    if dest.exists():
        raise FileExistsError(dest)
    report = folder / "report.json"
    cfg = json.loads(report.read_bytes())
    checked(args.data / "selection.json", cfg["selection"])
    path = shutil.which(args.gnubg)
    if not path or args.workers < 1:
        parser.error("Provide GNUbg and a positive worker count")
    binary = checked(Path(path).resolve(), cfg["referee"])
    snake = args.sample == "snake"
    decisions = read(checked(folder / "decisions.jsonl", cfg["decisions"]))
    selected = read(checked(folder / "selected.jsonl", cfg["selected"]))
    records = list(join(decisions, selected, snake))
    cases = list(cases_for(records))
    print(len(records), "decisions,", len(cases), "choices to review", flush=True)
    values = []
    with ThreadPoolExecutor(args.workers) as pool:
        chunks = [cases[i : i + 16] for i in range(0, len(cases), 16)]
        for batch in pool.map(lambda x: evaluate(binary, x), chunks):
            values.extend(batch)
            if len(values) % 320 == 0:
                print(len(values), flush=True)
    results = differences(list(reviewed(records, values)), snake)
    with tempfile.TemporaryDirectory(dir=folder) as tmp:
        out = Path(tmp) / "review"
        out.mkdir()
        write_json(out / "scores.json", values)
        write_json(
            out / "differences.json",
            {
                "report": digest(report),
                "scores": digest(out / "scores.json"),
                "native_plies": 3,
                "plays": len(cases),
                "results": results,
            },
        )
        out.rename(dest)
    print(results["all"])


if __name__ == "__main__":
    main()
