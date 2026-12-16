"""Lock validation-only contact routes and compare the combined checker policies."""

import argparse
import os
import random
import tempfile
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import SLOTS
from stage122_contact import PARENT
from stage122_positions import checked, read, write
from stage124_evaluate import choices, prob5, record, stats
from stage124_reference import fingerprint, judge
from stage124_review import delta
from stage125_prepare import PLAN, load, load_plan

TARGETS = PLAN["targets"]


def inputs(data, old, fit, prior, v3):
    lab = old / "examples/stage12_lab"
    plan = load_plan(data, lab)
    dev = data / "development/training.json"
    cfg = load(dev)
    summary = load(fit / "fit.json")
    checked(dev, summary["development"])
    for name in ("valid", "train"):
        checked(dev.parent / f"{name}.jsonl", cfg[name])
    checked(fit / "selected.pt", summary["checkpoint"])
    if (
        cfg["protocol"] != PLAN["protocol"]
        or summary["protocol"] != PLAN["protocol"]
        or cfg["previous"] != plan["fit"]
        or summary["previous"] != plan["fit"]
        or summary["parent"] != plan["models"]["candidate"]
        or cfg["parent"] != summary["parent"]
        or cfg["targets"] != TARGETS
        or summary["targets"] != TARGETS
        or [(s["seed"], s["epoch"]) for s in summary["curve"]]
        != [(s, i) for s in [1256709, 1256719, 1256729] for i in range(1, 7)]
        or summary["selected"]
        != min(summary["curve"], key=lambda s: (s["pr"], s["probability_rmse"]))
    ):
        raise ValueError("Invalid training provenance")
    paths = {
        "parent": Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT,
        "broad": prior / "stage122/selected.bin",
        "priming": prior / "stage123/selected.bin",
        "v3": v3,
        "candidate": fit.parent / "stage124/selected.bin",
        "repair": fit / "selected.bin",
    }
    hashes = {**plan["models"], "repair": summary["export"]}
    for name, path in paths.items():
        checked(path, hashes[name])
    return (
        lab,
        paths,
        {
            "history": digest(data / "reserved/history.json"),
            "models": hashes,
            "fit": digest(fit / "fit.json"),
            "test": digest(data / "test/manifest.json"),
            "archive": digest(data / "archived/manifest.json"),
            "evaluation": digest(Path(__file__)),
        },
    )


def select(valid, base, trial):
    scores = {s: [] for s in TARGETS}
    for r, b, t in zip(valid, base, trial, strict=True):
        if (
            r["game"] not in range(2900, 3300)
            or r["parent"] != b
            or r["slot"] not in scores
        ):
            raise ValueError("Unexpected validation decision")
        scores[r["slot"]].append(record(r, {"parent": b, "candidate": t}, r["eq"]))
    summary = {str(s): stats(rows) for s, rows in scores.items()}
    active = [
        s for s in TARGETS if summary[str(s)]["models"]["candidate"]["delta_pr"] < 0
    ]
    return {"slots": active, "validation": summary}


def combine(slot, policies, repair, active):
    # Stage 12.3 also had a priming expert. Reuse its selector on Snake alone.
    base = policies["candidate"]
    merged = policies["stage123"] if slot == 22 else base
    if (repair is not None) != (slot in TARGETS) or not set(active) <= set(TARGETS):
        raise ValueError("Invalid contact route")
    attempt = merged if repair is None else repair
    return {
        "parent": policies["parent"],
        "stage11r": policies["stage11r"],
        "stage122": policies["stage122"],
        "stage123": policies["stage123"],
        "stage124": base,
        "combined": merged,
        "all_targets": attempt,
        "candidate": attempt if slot in active else merged,
    }


def predict(rows, lab, models, active):
    trial = prob5(rows, lab, models["repair"], TARGETS)
    for r, p in zip(rows, choices(rows, lab, models), strict=True):
        yield combine(
            r["slot"], p, next(trial) if r["slot"] in TARGETS else None, active
        )
    if next(trial, None) is not None:
        raise ValueError("Too many repair evaluations")


def report(folder, name, rows):
    path = folder / f"{name}.jsonl"
    write(path, rows)
    groups = {}
    for s in (*TARGETS, 22):
        subset = [r for r in rows if r["slot"] == s]
        if subset:
            groups[SLOTS[s]] = stats(subset)
    print(name, len(rows), flush=True)
    return {
        "sha256": digest(path),
        "all": stats(rows),
        "groups": groups,
        "vs_124": delta(rows, "stage124"),
        "vs_122": delta(rows, "stage122"),
        "vs_combined": delta(rows, "combined"),
    }


def grade(rows, picks, values):
    return [record(r, p, eq) for r, p, eq in zip(rows, picks, values, strict=True)]


def score(data, old, lab, models, lock, workers):
    folder = data / "test"
    spec = load(folder / "manifest.json")
    plan = load_plan(data, lab)
    checked(data / "reserved/history.json", spec["history"])
    checked(data / "games/manifest.json", spec["games"])
    tachi = old / "examples/stage124_referee"
    if fingerprint(tachi) != spec["referee"]:
        raise ValueError("Changed control")
    rows = list(read(checked(folder / "primary.jsonl", spec["primary"])))
    if len(rows) != spec["decisions"] or len(rows) < 15000:
        raise ValueError("Incomplete test bank")
    ids = random.Random(PLAN["control_seed"]).sample(range(len(rows)), PLAN["control"])
    control = list(read(checked(folder / "secondary.jsonl", spec["secondary"])))
    if ids != [c["index"] for c in control]:
        raise ValueError("Wrong secondary sample")
    active = load(lock)["slots"]
    picks = list(predict(rows, lab, models, active))
    test = grade(rows, picks, (r["eq"] for r in rows))
    same = [test[i] for i in ids]
    secondary = grade(
        [rows[i] for i in ids], [picks[i] for i in ids], (c["eq"] for c in control)
    )
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / "evaluation"
        out.mkdir()
        result = {
            "lock": digest(lock),
            "test": digest(folder / "manifest.json"),
            "slots": active,
        }
        for name, records in [
            ("primary", test),
            ("matched", same),
            ("secondary", secondary),
        ]:
            result[name] = report(out, name, records)
        for group in ("special", "xg"):
            bank = list(read(checked(data / f"reserved/{group}.jsonl", plan[group])))
            if not bank and group == "xg":
                continue
            policies = list(predict(bank, lab, models, active))
            result[group] = report(
                out, group, grade(bank, policies, (r["eq"] for r in bank))
            )
            if group == "xg":
                queries = [[r["board"], r["dice"], r["candidates"], 0] for r in bank]
                result["xg_tachi"] = report(
                    out,
                    "xg_tachi",
                    grade(bank, policies, judge(tachi, queries, workers)),
                )
        if fingerprint(tachi) != spec["referee"]:
            raise ValueError("Changed TachiAI")
        write_json(out / "results.json", result)
        out.rename(data / "evaluation")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("lock", "test"))
    for name in ("data", "old", "fit", "prior", "v3"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--workers", type=int, default=5)
    a = parser.parse_args()
    lab, models, cfg = inputs(a.data, a.old, a.fit, a.prior, a.v3)
    lock = a.data / "selection.json"
    rows = list(read(a.data / "development/valid.jsonl"))
    result = select(
        rows,
        prob5(rows, lab, models["candidate"], TARGETS),
        prob5(rows, lab, models["repair"], TARGETS),
    )
    if a.step == "lock":
        if lock.exists():
            raise FileExistsError(lock)
        expected = load(a.fit / "fit.json")["selected"]["pr"]
        actual = sum(
            q["models"]["candidate"]["pr"] * q["decisions"]
            for q in result["validation"].values()
        ) / len(rows)
        if abs(actual - expected) > 1e-6:
            raise ValueError("Validation PR mismatch")
        write_json(lock, {"inputs": cfg, **result})
        print("Active contact groups", result["slots"])
    else:
        if load(lock) != {"inputs": cfg, **result} or (a.data / "evaluation").exists():
            raise ValueError("Changed inputs or previous test")
        score(a.data, a.old, lab, models, lock, a.workers)


if __name__ == "__main__":
    main()
