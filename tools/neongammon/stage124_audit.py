"""Replay the frozen Stage 12.4 test, check disjointness and compare with Stage 12.2."""

import argparse
import json
from pathlib import Path

from stage12_archive import archive, exclusion
from stage122_benchmark import paired
from stage122_positions import blocked, checked, identities, read
from stage124_prepare import CONTACT, PARTS, indices
from stage124_review import records


def verify_turn(game, original, row, decision, development):
    if not development.isdisjoint(identities(row)):
        raise ValueError("Test position or successor found in development")
    if row["game"] != game or any(
        row[k] != original[k] for k in ("turn", "position", "board", "dice")
    ):
        raise ValueError("Unexpected test turn")
    moves = sorted(original["moves"], key=lambda move: move[1])
    if list(zip(row["names"], row["candidates"], row["eq"], strict=True)) != [
        tuple(m) for m in moves
    ]:
        raise ValueError("Reference play or grade differs from the original game")
    best = max(row["eq"])
    grades = dict(zip(row["names"], row["eq"], strict=True))
    picks = decision["picks"]
    if decision["loss_meq"] != {
        name: 1000 * (best - grades[move]) for name, move in picks.items()
    }:
        raise ValueError("Incorrect recorded loss")
    if row["slot"] not in CONTACT and picks["candidate"] != picks["parent"]:
        raise ValueError("Changed a protected choice")


def replay(data, result):
    spec = json.loads((data / "splits/split.json").read_bytes())
    checked(data / "reserved/history.json", spec["history"])
    checked(data / "games/manifest.json", spec["manifest"])
    if spec["files"]["test"] != result["test"]:
        raise ValueError("Different test bank")
    development = set()
    for name in ("valid", "train"):
        path = checked(data / f"splits/{name}.jsonl", spec["files"][name])
        for row in read(path):
            development.update(identities(row))
    prior, seen = blocked(data / "reserved"), set()
    original = (
        (g, r)
        for g, r in archive(data / "games")
        if g in range(*PARTS["test"]) and not exclusion(r, prior, seen)
    )
    count = total = 0
    for (g, source), (d, row) in zip(original, records(data, result), strict=True):
        verify_turn(g, source, row, d, development)
        count += 1
        total += len(row["names"])
    if count != result["primary"]["all"]["decisions"]:
        raise ValueError("Unexpected test size")
    return {
        "test_replayed": count,
        "test_alternatives": total,
        "dev_identities": len(development),
        "conflicts": 0,
    }


def compare(rows):
    models = ("candidate", "stage122", "parent")
    subset = [
        {"cluster": r["cluster"], "loss_meq": {k: r["loss_meq"][k] for k in models}}
        for r in rows
    ]
    diff = [r["loss_meq"]["candidate"] - r["loss_meq"]["parent"] for r in rows]
    return {
        "stats": paired(subset, "stage122"),
        "better": sum(x < 0 for x in diff),
        "worse": sum(x > 0 for x in diff),
    }


def audit(data):
    folder = data / "evaluation"
    report = json.loads((folder / "results.json").read_bytes())
    result = replay(data, report)

    def scores(name):
        return list(read(checked(folder / f"{name}.jsonl", report[name]["sha256"])))

    primary, control = scores("primary"), scores("secondary")
    sample = [primary[i] for i in indices(len(primary))]
    for a, b in zip(control, sample, strict=True):
        if any(a[k] != b[k] for k in ("cluster", "turn", "position", "dice", "picks")):
            raise ValueError("Secondary referee saw a different sample")
    result.update(gnu=compare(primary), same=compare(sample), tachi=compare(control))
    by_type = report["primary"]["by_type"]
    result["snake"] = (
        {k: by_type["snake"][k] for k in ("decisions", "clusters")}
        if "snake" in by_type
        else {"decisions": 0, "clusters": 0}
    )
    result["protected"] = by_type["protected"]["decisions"]
    meta = json.loads((data / "xg/manifest.json").read_bytes())
    checked(data / "reserved/history.json", meta["history"])
    if meta["tachi"] != report["referee"]:
        raise ValueError("Unexpected referee for historical comparison")
    xg = list(read(checked(data / "xg/labels.jsonl", meta["labels"])))
    result["xg"] = {
        "historic_pr": sum(r["legacy_penalty"] for r in xg) / 5109,
        "signed_gap_meq": sum(r["signed_gap_meq"] for r in xg) / len(xg),
    }
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    print(
        json.dumps(
            audit(parser.parse_args().data), indent=2, sort_keys=True, allow_nan=False
        )
    )
