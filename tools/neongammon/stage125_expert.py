"""Regrade Stage 12.4 training errors in two contact groups. Never read test labels."""

import argparse
import math
import random
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from generate_stage12 import digest, write_json
from stage122_positions import checked, read, write
from stage124_evaluate import prob5
from stage124_expert import label, shortlist
from stage125_prepare import PLAN, load

TARGETS = PLAN["targets"]
SEED = 1257001
REVIEWS = 320


def subset(path, expected, games, lab, parent):
    rows = [r for r in read(checked(path, expected)) if r["slot"] in TARGETS]
    if not rows or any(r["game"] not in games for r in rows):
        raise ValueError("Unexpected development split")
    picks = prob5(rows, lab, parent, TARGETS)
    return [dict(r, parent=i, prob5=i) for r, i in zip(rows, picks, strict=True)]


def errors(rows):
    # Balance the two categories up to the number of eligible errors.
    rng = random.Random(SEED)
    by_slot = {s: [] for s in TARGETS}
    for r in rows:
        if 0.005 <= r["eq"][0] - r["eq"][r["parent"]] < 0.080:
            by_slot[r["slot"]].append(r)
    for group in by_slot.values():
        rng.shuffle(group)
    chosen = []
    while len(chosen) < REVIEWS and any(by_slot.values()):
        for group in by_slot.values():
            if group and len(chosen) < REVIEWS:
                chosen.append(group.pop())
    if len(chosen) != REVIEWS:
        raise ValueError("Not enough contact errors")
    return chosen


def review(rows, workers):
    import bgbot_cpp as cpp
    from neongammon.weights import WeightConfig

    cfg = WeightConfig.default()
    cfg.validate(verify_hashes=True)
    cpp.init_escape_tables()
    model = cpp.create_strategy(
        cfg.strategy_type, cfg.weight_paths_list, cfg.hidden_sizes_list
    )
    opts = {
        "n_trials": 648,
        "truncation_depth": 10,
        "decision_ply": 1,
        "enable_vr": True,
        "cubeful_trial_moves": False,
        "n_threads": workers,
    }
    for i, r in enumerate(rows):
        seed = 12580000 + 1000 * i
        samples = []
        for board in r["candidates"]:
            trial = cpp.create_rollout_from_base(
                model, seed=seed, **opts
            ).rollout_position(board)
            if not math.isfinite(trial.equity) or not 0 <= trial.std_error < 1:
                raise ValueError("Invalid training rollout")
            samples.append([trial.equity, trial.std_error])
        r.update(rollout=samples, rollout_seed=seed)
        if (i + 1) % 32 == 0:
            print("Reviews", i + 1, flush=True)
    return {
        "config": opts,
        "binary": digest(Path(cpp.__file__)),
        "weights": {Path(p).name: digest(Path(p)) for p in cfg.weight_paths_list},
    }


def prepare(old, fit, data, workers):
    info = load(old / "fit.json")
    checked(fit / "fit.json", digest(old / "fit.json"))
    parent = checked(fit / "selected.bin", info["export"])
    checked(fit / "selected.pt", info["checkpoint"])
    dev = load(checked(old / "development/training.json", info["development"]))
    split = load(checked(old / "splits/split.json", dev["splits"]))
    hist = load(checked(old / "reserved/history.json", split["history"]))
    lab = checked(old / "examples/stage12_lab", hist["lab"])
    engine = checked(Path(shutil.which("gnubg")).resolve(), hist["referee"])

    def source(name, games):
        return subset(
            old / f"splits/{name}.jsonl", split["files"][name], games, lab, parent
        )

    valid = source("valid", range(2900, 3300))
    train = [shortlist(r) for r in source("train", range(3300, 5300))]
    selected = errors(train)
    print(
        len(train),
        "training",
        len(valid),
        "validation",
        len(selected),
        "rollouts",
        flush=True,
    )
    with ThreadPoolExecutor(workers) as pool:
        list(
            pool.map(
                lambda chunk: label(engine, chunk),
                [train[i : i + 128] for i in range(0, len(train), 128)],
            )
        )
    checked(engine, hist["referee"])
    rollouts = review(selected, workers)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "development"
        folder.mkdir()
        write(folder / "train.jsonl", train)
        write(folder / "valid.jsonl", valid)
        write_json(
            folder / "training.json",
            {
                "protocol": PLAN["protocol"],
                "targets": TARGETS,
                "parent": info["export"],
                "checkpoint": info["checkpoint"],
                "previous": digest(old / "fit.json"),
                "splits": dev["splits"],
                "teacher": hist["referee"],
                "script": digest(Path(__file__)),
                "rollouts": rollouts,
                "reviewed": len(selected),
                "alternatives": sum(len(r["candidates"]) for r in selected),
                **{
                    name: digest(folder / f"{name}.jsonl")
                    for name in ("train", "valid")
                },
            },
        )
        folder.rename(data / "development")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ["old", "fit", "data"]:
        p.add_argument(name, type=Path)
    p.add_argument("--workers", type=int, default=4)
    args = p.parse_args()
    if args.workers < 1 or (args.data / "development").exists():
        p.error("Use positive workers and a fresh development directory")
    prepare(args.old, args.fit, args.data, args.workers)
