"""Validate and lock one export before running the Stage 12.4 independent comparison."""

import argparse
import json
import os
import tempfile
from collections import defaultdict
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import SLOTS
from stage122_benchmark import input_row, paired
from stage122_contact import PARENT
from stage122_positions import TARGETS, checked, native, read, write
from stage123_evaluate import route_scores
from stage124_prepare import CONTACT, PARTS, PLAN, indices, settings
from stage124_reference import fingerprint


def fit_files(data, plan, fit, broad, priming, v3):
    audit = data / "splits/split.json"
    cfg = json.loads(audit.read_bytes())
    checked(data / "reserved/history.json", cfg["history"])
    checked(data / "games/manifest.json", cfg["manifest"])
    spec = data / "development/training.json"
    dev = json.loads(spec.read_bytes())
    checked(audit, dev["splits"])
    for name in ("valid", "train"):
        checked(spec.parent / f"{name}.jsonl", dev[name])
    for name in ("special", "secondary"):
        checked(data / name / "manifest.json", dev["controls"][name])
    report = fit / "fit.json"
    result = json.loads(report.read_bytes())
    checked(spec, result["development"])
    checked(fit / "selected.pt", result["checkpoint"])
    if (
        dev["protocol"] != PLAN["protocol"]
        or result["protocol"] != PLAN["protocol"]
        or result["parent"] != plan["parent"]
        or dev["parent"] != plan["parent"]
        or result["targets"] != PLAN["targets"]
        or result["seeds"] != PLAN["training_seeds"]
        or dev["valid"] != cfg["files"]["valid"]
        or dev["teacher"] != plan["referee"]
        or result["train_parent"]["decisions"] != cfg["summary"]["train"]["accepted"]
        or [(s["seed"], s["epoch"]) for s in result["curve"]]
        != [(s, i) for s in PLAN["training_seeds"] for i in range(1, 5)]
        or result["selected"]
        != min(result["curve"], key=lambda s: (s["pr"], s["probability_rmse"]))
    ):
        raise ValueError("Invalid training protocol or selection")
    old = plan["previous"]
    models = {
        "parent": checked(
            Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT, plan["parent"]
        ),
        "broad": checked(broad, old["broad"]),
        "priming": checked(priming, old["export"]),
        "v3": checked(v3, old["v3"]),
        "candidate": checked(fit / "selected.bin", result["export"]),
    }
    inputs = {
        "plan": cfg["history"],
        "fit": digest(report),
        "models": {k: digest(v) for k, v in models.items()},
    }
    return inputs, models, cfg


def prob5(rows, lab, path, slots):
    targets = [r for r in rows if r["slot"] in slots]
    if not targets:
        return
    replies = native(lab, ["prob5", path], map(input_row, targets))
    for row, reply in zip(targets, replies, strict=True):
        (pick,) = reply["picks"]
        if reply["slot"] != row["slot"] or not 0 <= pick < len(row["eq"]):
            raise ValueError("Invalid native trial choice")
        yield pick


def choices(rows, lab, models, validation=False):
    contacts = prob5(rows, lab, models["candidate"], CONTACT)
    if validation:
        parent = prob5(rows, lab, models["parent"], CONTACT)
    else:
        broad = prob5(rows, lab, models["broad"], TARGETS)
        subset = [r for r in rows if r["slot"] in (10, 22)]
        old = iter(
            native(
                lab,
                ["stage123", models["v3"], models["priming"]],
                map(input_row, subset),
            )
            if subset
            else []
        )
    for r in rows:
        slot, original = r["slot"], r["parent"]
        if slot != 22 and original != r["prob5"]:
            raise ValueError("Wrong baseline route")
        trial = next(contacts) if slot in CONTACT else original
        picks = {"parent": original, "candidate": trial}
        if validation:
            if slot not in CONTACT or next(parent) != original:
                raise ValueError("Parent validation differs in Rust")
        else:
            previous = next(broad) if slot in TARGETS else original
            selective = original
            if slot in (10, 22):
                reply = next(old)
                route_scores(r, reply, previous)
                selective = reply["selected"]
            picks.update(stage11r=r["stage11r"], stage122=previous, stage123=selective)
        yield picks
    streams = (contacts, parent) if validation else (contacts, broad, old)
    if any(next(it, None) is not None for it in streams):
        raise ValueError("Unexpected extra choices")


def record(row, picks, scores):
    if len(scores) != len(row["candidates"]) or len(set(row["names"])) != len(scores):
        raise ValueError("Incomplete or ambiguous comparison")
    best = max(scores)
    return {
        "cluster": row["game"],
        "turn": row["turn"],
        "position": row["position"],
        "dice": row["dice"],
        "slot": row["slot"],
        "stratum": row.get("stratum"),
        "reference": row["names"][scores.index(best)],
        "picks": {m: row["names"][i] for m, i in picks.items()},
        "loss_meq": {m: 1000 * (best - scores[i]) for m, i in picks.items()},
    }


def secondary_scores(rows, picks, refs):
    order = indices(len(rows))
    for i, ref in zip(order, refs, strict=True):
        r = rows[i]
        if (ref["index"], ref["game"], ref["turn"]) != (i, r["game"], r["turn"]):
            raise ValueError("Secondary reference does not match test turn")
        yield record(r, picks[i], ref["eq"])


def stats(rows):
    results = paired(rows, "parent")
    for model, result in results["models"].items():
        losses = [r["loss_meq"][model] for r in rows]
        result["errors"] = sum(x >= 20 for x in losses)
        result["blunders"] = sum(x >= 80 for x in losses)
        result["changed"] = sum(r["picks"][model] != r["picks"]["parent"] for r in rows)
        result["contribution_pr"] = {
            label: sum(x for x in losses if lo <= x < hi) / (2 * len(rows))
            for label, lo, hi in (
                ("<5", 0, 5),
                ("5-20", 5, 20),
                ("20-80", 20, 80),
                ("80+", 80, float("inf")),
            )
        }
    return results


def breakdown(rows):
    groups = defaultdict(list)
    for r in rows:
        groups[SLOTS[r["slot"]]].append(r)
        if r["stratum"]:
            groups[r["stratum"]].append(r)
        else:
            groups["contact" if r["slot"] in CONTACT else "protected"].append(r)
            groups[
                "turns_1_10"
                if r["turn"] < 10
                else "turns_11_30"
                if r["turn"] < 30
                else "turns_31_plus"
            ].append(r)
            groups["double" if r["dice"][0] == r["dice"][1] else "non_double"].append(r)
    return {k: stats(v) for k, v in groups.items()}


def load_control(data, name, tachi):
    folder = data / name
    control = json.loads((folder / "manifest.json").read_bytes())
    checked(data / "reserved/history.json", control["history"])
    if name == "secondary":
        spec = checked(data / "splits/test.json", control["test"])
        checked(data / "splits/test.jsonl", json.loads(spec.read_bytes())["sha256"])
    if fingerprint(tachi) != control["tachi"]:
        raise ValueError("Changed independent referee")
    return read(checked(folder / "labels.jsonl", control["labels"]))


def evaluate(data, lab, models, cfg, tachi):
    lock = data / "selection.json"
    dest = data / "evaluation"
    if dest.exists():
        raise FileExistsError(dest)
    test = checked(data / "splits/test.jsonl", cfg["files"]["test"])
    rows = list(read(test))
    if (
        len(rows) < PLAN["min_test"]
        or len(rows) != cfg["summary"]["test"]["accepted"]
        or {r["game"] for r in rows} != set(range(*PARTS["test"]))
    ):
        raise ValueError("Incomplete independent games")
    picks = list(choices(rows, lab, models))
    main = [record(r, p, r["eq"]) for r, p in zip(rows, picks, strict=True)]
    second = list(secondary_scores(rows, picks, load_control(data, "secondary", tachi)))
    roots = list(load_control(data, "special", tachi))
    special = [
        record(r, p, r["eq"])
        for r, p in zip(roots, choices(roots, lab, models), strict=True)
    ]
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "evaluation"
        folder.mkdir()
        result = {
            "selection": digest(lock),
            "test": digest(test),
            "referee": fingerprint(tachi),
        }
        for name, records in (
            ("primary", main),
            ("secondary", second),
            ("special", special),
        ):
            path = folder / f"{name}.jsonl"
            write(path, records)
            summary = stats(records)
            result[name] = {
                "all": summary,
                "by_type": breakdown(records),
                "sha256": digest(path),
            }
            print(
                name,
                {k: round(v["pr"], 6) for k, v in summary["models"].items()},
                flush=True,
            )
        write_json(folder / "results.json", result)
        folder.rename(dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("lock", "test"))
    parser.add_argument("data", type=Path)
    for name in ("binary", "tachi", "fit", "broad", "priming", "v3"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    data, lab = args.data, args.binary
    plan = settings(data, lab)
    inputs, models, cfg = fit_files(
        data, plan, args.fit, args.broad, args.priming, args.v3
    )
    lock = data / "selection.json"
    if args.step == "lock":
        if lock.exists():
            raise FileExistsError(lock)
        valid = list(read(data / "development/valid.jsonl"))
        if any(r["game"] not in range(*PARTS["valid"]) for r in valid):
            raise ValueError("Wrong validation games")
        picks = choices(valid, lab, models, validation=True)
        result = stats(
            [record(r, p, r["eq"]) for r, p in zip(valid, picks, strict=True)]
        )
        print("Native validation", result, flush=True)
        write_json(lock, {"inputs": inputs, "validation": result})
    else:
        if json.loads(lock.read_bytes())["inputs"] != inputs:
            raise ValueError("Selection changed after locking")
        evaluate(data, lab, models, cfg, args.tachi)


if __name__ == "__main__":
    main()
