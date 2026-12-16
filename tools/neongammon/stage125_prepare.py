"""Freeze independent Stage 12.5 benchmarks before opening the contact test."""

import argparse
import json
import random
import shutil
import tempfile
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import decision, engine_input, evaluate
from stage12_archive import archive, exclusion, key
from stage122_benchmark import input_row
from stage122_contact import sample
from stage122_positions import blocked, checked, freeze, identities, native, read, write
from stage123_prepare import annotate
from stage124_prepare import settings
from stage124_reference import fingerprint, judge

PLAN = {
    "protocol": "stage12.5",
    "games": 512,
    "seed": 12520261216,
    "synthetic_seed": 1250313,
    "per_group": 50,
    "control_seed": 1257919,
    "control": 4096,
    "batch": 1024,
    "targets": [1, 11],
}


def load(p):
    return json.loads(p.read_bytes())


def history(old, lab):
    plan = settings(old, lab)
    report = load(old / "evaluation/results.json")
    lock = load(checked(old / "selection.json", report["selection"]))["inputs"]
    checked(old / "reserved/history.json", lock["plan"])
    fit = load(checked(old / "fit.json", lock["fit"]))
    training = load(checked(old / "development/training.json", fit["development"]))
    split = load(checked(old / "splits/split.json", training["splits"]))
    checked(old / "games/manifest.json", split["manifest"])
    if fit["export"] != lock["models"]["candidate"] or split["history"] != lock["plan"]:
        raise ValueError("Inconsistent Stage 12.4 lineage")
    reserved = blocked(old / "reserved")
    for _, row in archive(old / "games"):
        reserved.update(identities(engine_input(row)))
    return reserved, {
        **PLAN,
        "models": lock["models"],
        "fit": lock["fit"],
        "history": split["manifest"],
        "referee": plan["referee"],
        "lab": plan["lab"],
        "baseline": plan["baseline"],
        "fingerprint": plan["fingerprint"],
        "prior_count": len(reserved),
    }


def independent_xg(folder, lab, reserved):
    # The sample was frozen by game and turn in the older XG comparison.
    meta = load(folder / "manifest.json")
    roots = list(
        read(
            checked(folder / "frozen_positions.jsonl", meta["frozen_positions_sha256"])
        )
    )
    if len(roots) != meta["sample_size"] or len({r["id"] for r in roots}) != len(roots):
        raise ValueError("Invalid frozen XG sample")
    seen, pending = set(), set()
    for r, legal in zip(roots, native(lab, ["legal"], roots), strict=True):
        row = {**r, **legal}
        states = identities(row)
        pending.update(states)
        root = key(row["board"])
        if (
            len(legal["candidates"]) >= 2
            and root not in seen
            and reserved.isdisjoint(states)
        ):
            seen.add(root)
            yield row
    reserved.update(pending)


def labelled(roots, lab, referee, workers, special):
    raw = native(lab.with_name("stage12"), [], map(input_row, roots))
    for i, (r, ref, reply) in enumerate(
        zip(roots, annotate(roots, referee, workers), raw, strict=True)
    ):
        if r["slot"] != reply["slot"]:
            raise ValueError("Changed route")
        game = i if special else r["seed"]
        turn = {**r, **ref, "turn": r.get("turn", 0)}
        decision(game, turn, reply)
        yield {
            **sample(game, turn, reply),
            **({"stratum": r["group"]} if special else {"id": r["id"]}),
        }


def reserve(data, old, source, lab, workers):
    reserved, plan = history(old, lab)
    referee = checked(Path(shutil.which("gnubg")).resolve(), plan["referee"])
    folder = source / "logs/puretd_xg"
    xg = list(independent_xg(folder, lab, reserved))
    print("New archived XG decisions", len(xg), flush=True)
    special = list(
        freeze(lab, reserved, PLAN["per_group"], seed=PLAN["synthetic_seed"])
    )
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        dest = Path(tmp) / "reserved"
        dest.mkdir()
        with (dest / "blocked.bin").open("xb") as f:
            f.writelines(sorted(reserved))
        for name, rows in [("special", special), ("xg", xg)]:
            path = dest / f"{name}.jsonl"
            write(path, labelled(rows, lab, referee, workers, name == "special"))
            plan[name] = digest(path)
        checked(referee, plan["referee"])
        write_json(
            dest / "history.json",
            {
                **plan,
                "count": len(reserved),
                "sha256": digest(dest / "blocked.bin"),
                "xg_source": digest(folder / "manifest.json"),
                "xg_eligible": len(xg),
            },
        )
        dest.rename(data / "reserved")


def load_plan(data, lab):
    path = data / "reserved/history.json"
    cfg = load(path)
    if not PLAN.items() <= cfg.items():
        raise ValueError("Wrong Stage 12.5 plan")
    checked(lab, cfg["lab"])
    checked(lab.with_name("stage12"), cfg["baseline"])
    return cfg


def test_games(data, lab, tachi, workers):
    plan = load_plan(data, lab)
    ref = fingerprint(tachi)
    games = data / "games"
    cfg = load(games / "config.json")
    if (cfg["seed"], cfg["games"], cfg["binary_sha256"]) != (
        PLAN["seed"],
        PLAN["games"],
        plan["referee"],
    ):
        raise ValueError("Unexpected game stream")
    previous = blocked(data / "reserved")
    model, replies = evaluate(games, lab.with_name("stage12"))
    if model != plan["fingerprint"]:
        raise ValueError("Different engine assets")
    rows, seen = [], set()
    for (game, r), reply in zip(archive(games), replies, strict=True):
        decision(game, r, reply)
        if not exclusion(r, previous, seen):
            rows.append(sample(game, r, reply))
    if len(rows) < 15000 or len({r["game"] for r in rows}) != PLAN["games"]:
        raise ValueError("Incomplete new games")
    print("Fresh decisions", len(rows), flush=True)
    ids = random.Random(PLAN["control_seed"]).sample(range(len(rows)), PLAN["control"])
    queries = [
        [rows[i]["board"], rows[i]["dice"], rows[i]["candidates"], 0] for i in ids
    ]
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / "test"
        out.mkdir()
        write(out / "primary.jsonl", rows)
        write(
            out / "secondary.jsonl",
            (
                {"index": i, "eq": eq}
                for i, eq in zip(ids, judge(tachi, queries, workers), strict=True)
            ),
        )
        if ref != fingerprint(tachi):
            raise ValueError("Changed TachiAI")
        write_json(
            out / "manifest.json",
            {
                "history": digest(data / "reserved/history.json"),
                "games": digest(games / "manifest.json"),
                "decisions": len(rows),
                "referee": ref,
                **{
                    name: digest(out / f"{name}.jsonl")
                    for name in ("primary", "secondary")
                },
            },
        )
        out.rename(data / "test")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("step", choices=("reserve", "test"))
    p.add_argument("data", type=Path)
    p.add_argument("--old", type=Path, required=True)
    p.add_argument("--source", type=Path)
    p.add_argument("--workers", type=int, default=4)
    args = p.parse_args()
    args.data.mkdir(parents=True, exist_ok=True)
    lab = args.old / "examples/stage12_lab"
    if args.step == "reserve":
        if not args.source:
            p.error("Supply the local NeonGammon checkout via --source")
        reserve(args.data, args.old, args.source, lab, args.workers)
    else:
        test_games(args.data, lab, args.old / "examples/stage124_referee", args.workers)
