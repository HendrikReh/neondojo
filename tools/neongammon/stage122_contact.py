"""Separate development data by game, then evaluate one fixed PureTD contact export."""

import argparse
import json
import os
import tempfile
from collections import Counter
from itertools import groupby
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import MIN_DECISIONS, SLOTS, decision, engine_input, evaluate
from stage12_archive import archive, exclusion
from stage122_benchmark import input_row, paired
from stage122_positions import (
    TARGETS,
    blocked,
    checked,
    identities,
    native,
    read,
    write,
)
from stage122_prior import verify as puretd_history

GAMES = 2600
SEED = 12220261215
PARENT = "cubeless_prob5_768_768_512_256_256.bin"


def partition(game):
    # Reserve test games first. Any overlap costs a development example.
    if not 0 <= game < GAMES:
        raise ValueError("Unexpected game")
    return "test" if game < 850 else "valid" if game < 1100 else "train"


def sample(game, row, reply):
    plays = sorted((board, name, eq) for name, board, eq in row["moves"])
    boards = [b for b, _, _ in plays]
    p11, prob5, p12 = [boards.index(b) for b in reply["picks"]]
    return {
        "game": game,
        "turn": row["turn"],
        "slot": reply["slot"],
        "position": row["position"],
        "board": row["board"],
        "dice": row["dice"],
        "candidates": boards,
        "eq": [v for _, _, v in plays],
        "names": [n for _, n, _ in plays],
        "stage11r": p11,
        "prob5": prob5,
        "parent": p12,
    }


def split(turns, protected, summary):
    for name, group in groupby(turns, key=lambda x: partition(x[0][0])):
        if name in summary:
            raise ValueError("Non-contiguous game partition")
        pending, seen, games = set(), set(), set()
        counts = Counter()
        for (game, row), reply in group:
            decision(game, row, reply)
            # Even excluded turns can leak a test or validation board through a
            # different root and roll. Protect every legal successor across splits.
            pending.update(identities(engine_input(row)))
            if len(row["moves"]) > 1 and name != "test" and reply["slot"] not in TARGETS:
                counts["outside_target"] += 1
                continue
            reason = exclusion(row, protected, seen)
            if reason:
                counts[reason] += 1
                continue
            kept = sample(game, row, reply)
            games.add(game)
            counts["accepted"] += 1
            yield name, kept
        # A played successor is naturally the next turn in the same game.
        # Apply the full embargo only at the boundary between data sets.
        protected.update(pending)
        summary[name] = dict(counts, games=len(games), identities=len(pending))


def prepare(data, binary):
    games = data / "games"
    output = data / "splits"
    if output.exists():
        raise FileExistsError(output)
    benchmark = data / "special/scores/benchmark.json"
    previous = json.loads(benchmark.read_bytes())
    ref = checked(data / "special/reference/manifest.json", previous["reference"])
    checked(benchmark.parent / "decisions.jsonl", previous["decisions"])
    freeze = checked(data / "special/freeze.json", json.loads(ref.read_bytes())["freeze"])
    spec = json.loads(freeze.read_bytes())
    if (
        spec["per_group"] < 200
        or previous["by_type"]["snake"]["decisions"] != 4 * spec["per_group"]
        or previous["by_type"]["backgames_and_containment"]["decisions"] != 12 * spec["per_group"]
    ):
        raise ValueError("Complete the full specialist benchmark before training")
    checked(binary, previous["lab"])
    checked(data / "history/history.json", spec["history"])
    protected = blocked(data / "history")
    checked(data / "prior/audit.json", previous["prior"])
    protected.update(puretd_history(data))
    for root in read(checked(data / "special/roots.jsonl", spec["roots"])):
        protected.update(identities(root))
    config = json.loads((games / "config.json").read_bytes())
    if (config["seed"], config["games"]) != (SEED, GAMES):
        raise ValueError("Wrong contact game stream")
    if config["binary_sha256"] != json.loads(ref.read_bytes())["referee"]:
        raise ValueError("Different referee executable")
    manifest = digest(games / "manifest.json")
    print("Blocked identities", len(protected), flush=True)
    stage12 = checked(binary.with_name("stage12"), previous["stage12"])
    fingerprint, replies = evaluate(games, stage12)
    summary = {}
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "splits"
        dev = folder / "development"
        dev.mkdir(parents=True)
        stream = split(zip(archive(games), replies, strict=True), protected, summary)
        paths = {}
        for name, records in groupby(stream, key=lambda x: x[0]):
            path = (folder if name == "test" else dev) / f"{name}.jsonl"
            write(path, (r for _, r in records))
            print(name, summary[name], flush=True)
            paths[name] = digest(path)
        if set(paths) != {"train", "valid", "test"} or summary["test"]["accepted"] < MIN_DECISIONS:
            raise ValueError("Insufficient independent games")
        checked(games / "manifest.json", manifest)
        parent = digest(Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT)
        write_json(
            dev / "training.json",
            {
                "protocol": "stage12.2",
                "targets": TARGETS,
                "parent": parent,
                "train": paths["train"],
                "valid": paths["valid"],
                "benchmark": digest(benchmark),
                "games": manifest,
            },
        )
        write_json(
            folder / "split.json",
            {
                "files": paths,
                "summary": summary,
                "fingerprint": fingerprint,
                "referee": config["binary_sha256"],
                "development": digest(dev / "training.json"),
                "benchmark": digest(benchmark),
            },
        )
        folder.rename(output)


def score(row, base, candidate):
    slot = row["slot"]
    if (
        slot != candidate["slot"]
        or slot != base["slot"]
        or base["picks"] != [row["prob5"]]
        or len(candidate["picks"]) != 1
        or not 0 <= candidate["picks"][0] < len(row["eq"])
    ):
        raise ValueError("Native parent pick or routing mismatch")
    trial = candidate["picks"][0]
    picks = {
        "stage11r": row["stage11r"],
        "parent": row["parent"],
        "contact": trial if slot in TARGETS else row["parent"],
    }
    best = max(row["eq"])
    return {
        "cluster": row["game"],
        "turn": row["turn"],
        "slot": slot,
        "position": row["position"],
        "dice": row["dice"],
        "reference": row["names"][row["eq"].index(best)],
        "picks": {m: row["names"][p] for m, p in picks.items()},
        "loss_meq": {m: 1000 * (best - row["eq"][p]) for m, p in picks.items()},
    }


def compare(data, binary, fit):
    folder = data / "splits"
    audit = json.loads((folder / "split.json").read_bytes())
    benchmark = checked(data / "special/scores/benchmark.json", audit["benchmark"])
    checked(binary, json.loads(benchmark.read_bytes())["lab"])
    selection = json.loads((fit / "fit.json").read_bytes())
    if selection["development"] != audit["development"] or tuple(selection["targets"]) != TARGETS:
        raise ValueError("Candidate belongs to another split")
    dev = checked(folder / "development/training.json", audit["development"])
    parent = checked(
        Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT, json.loads(dev.read_bytes())["parent"]
    )
    if selection["protocol"] != "stage12.2" or selection["parent"] != digest(parent):
        raise ValueError("Unexpected parent or training protocol")
    trial = checked(fit / "selected.bin", selection["export"])

    def rescore(rows):
        def picks(path):
            return native(binary, ["prob5", path], (input_row(r) for r in rows))

        return [score(*items) for items in zip(rows, picks(parent), picks(trial), strict=True)]

    valid_path = checked(folder / "development/valid.jsonl", audit["files"]["valid"])
    valid = list(read(valid_path))
    if any(partition(r["game"]) != "valid" or r["slot"] not in TARGETS for r in valid):
        raise ValueError("Invalid validation partition")
    validation = paired(rescore(valid), "parent")
    native_gain = validation["models"]["contact"]["delta_pr"] < 0
    print("Native validation", validation, flush=True)
    test = checked(folder / "test.jsonl", audit["files"]["test"])
    original = list(read(test))
    if len(original) < MIN_DECISIONS or any(partition(r["game"]) != "test" for r in original):
        raise ValueError("Invalid held-out partition")

    rows = rescore(original)
    groups = {
        "all": rows,
        "targeted": [r for r in rows if r["slot"] in TARGETS],
        "unchanged": [r for r in rows if r["slot"] not in TARGETS],
    }
    groups.update({SLOTS[k]: [r for r in rows if r["slot"] == k] for k in TARGETS})
    results = {}
    for name, subset in groups.items():
        stats = paired(subset, "parent")
        for model, result in stats["models"].items():
            result["errors"] = sum(r["loss_meq"][model] >= 20 for r in subset)
            result["blunders"] = sum(r["loss_meq"][model] >= 80 for r in subset)
        diff = [r["loss_meq"]["contact"] - r["loss_meq"]["parent"] for r in subset]
        stats.update(better=sum(d < 0 for d in diff), worse=sum(d > 0 for d in diff))
        results[name] = stats
        print(
            name, len(subset), round(stats["models"]["parent"]["pr"], 4), stats["models"]["contact"]
        )
    dest = data / "evaluation"
    dest.mkdir(exist_ok=False)
    write(dest / "decisions.jsonl", rows)
    passed = (
        selection["validation_improved"]
        and native_gain
        and results["targeted"]["models"]["contact"]["delta_ci95"][1] < 0
    )
    write_json(
        dest / "comparison.json",
        {
            "results": results,
            "export": selection["export"],
            "selection": digest(fit / "fit.json"),
            "test": digest(test),
            "binary": digest(binary),
            "referee": audit["referee"],
            "native_validation": validation,
            "decisions": digest(dest / "decisions.jsonl"),
            "evidence_of_gain": passed,
        },
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "compare"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--fit", type=Path)
    args = parser.parse_args()
    if args.action == "prepare":
        prepare(args.data, args.binary)
    elif args.fit:
        compare(args.data, args.binary, args.fit)
    else:
        parser.error("Pass --fit with the selected export")


if __name__ == "__main__":
    main()
