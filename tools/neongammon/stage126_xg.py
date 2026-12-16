"""Audit the Stage 12.5 batch, including positions never sent because all picks agreed."""

import argparse
from collections import Counter, defaultdict
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import SLOTS
from stage122_positions import checked, read
from stage125_prepare import load
from stage125_xg import compare, fresh, request_rows


def audit(old, analyzed):
    folder = old / "xg"
    spec = load(folder / "manifest.json")
    results = load(folder / "results.json")
    labels = fresh(old, analyzed)
    requests = list(request_rows(old, False))
    expected, actual = Counter(), Counter()
    for r in requests:
        distinct = set(map(tuple, r["picks"].values()))
        if len(distinct) > 1 or "gnubg" in r["picks"]:
            expected.update(
                (r["id"], tuple(r["board"]), tuple(r["dice"]), b) for b in distinct
            )
    for name, info in spec["files"].items():
        checked(folder / "batch" / name, info["original"])
        checked(analyzed / name, results["source"][name])
        for r in read(checked(folder / (name + ".jsonl"), info["sidecar"])):
            actual[r["id"], tuple(r["board"]), tuple(r["dice"]), tuple(r["post"])] += 1
    if (
        expected != actual
        or len(labels) != spec["positions"]
        or sum(actual.values()) != spec["records"]
        or results["evaluation"] != spec["evaluation"]
    ):
        raise ValueError("Incomplete XG coverage")

    groups = defaultdict(list)
    for r, decision in zip(
        requests, read(old / "evaluation/primary.jsonl"), strict=True
    ):
        groups[SLOTS[decision["slot"]]].append(r)
    report = {"batch": digest(folder / "results.json")}
    for left, right in [("candidate", "parent"), ("gnubg", "tachi")]:
        key = f"{left}_vs_{right}"
        if compare(requests, labels, left, right) != results[key]:
            raise ValueError("Unexpected paired result")
        total = results[key]["paired"]["decisions"]
        output = {}
        for group, rows in groups.items():
            covered = [r for r in rows if left in r["picks"] and right in r["picks"]]
            if not any(r["picks"][left] != r["picks"][right] for r in covered):
                continue
            result = compare(covered, labels, left, right)
            if result["coverage"].get("missing"):
                raise ValueError("Missing common-depth scores")
            paired = result["paired"]
            result["contribution"] = (
                paired["models"][left]["delta_pr"] * len(covered) / total
            )
            output[group] = result
        report[key] = output
    return report


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("old", "analyzed", "out"):
        p.add_argument(name, type=Path)
    a = p.parse_args()
    write_json(a.out, audit(a.old, a.analyzed))
