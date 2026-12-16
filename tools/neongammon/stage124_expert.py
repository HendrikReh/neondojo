"""Generate next-roller Prob5 labels and selected training-only Stage 11R rollouts."""

import argparse
import json
import math
import os
import random
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def probabilities():
    # GNUbg embeds Python. Import only the standalone board conversion there.
    import gnubg

    sys.path.insert(0, os.environ["STAGE124_TOOLS"])
    from gnubg_stage12 import flip, native, setup

    setup(gnubg)
    cube = gnubg.cubeinfo(1, -1, 0, 0, (0, 0), 0, 0)
    context = gnubg.evalcontext(0, 2, 1, 1, 0.0)
    queries = json.loads(Path("queries.json").read_bytes())
    labels = [gnubg.evaluate(native(flip(b)), cube, context)[:5] for b in queries]
    Path("probs.json").write_text(json.dumps(labels, allow_nan=False))


def shortlist(row):
    # Always retain the parent's actual choice, even outside the expert's top four.
    order = sorted(range(len(row["eq"])), key=row["eq"].__getitem__, reverse=True)[:4]
    if row["parent"] not in order:
        order[-1] = row["parent"]
    pick = order.index(row["parent"])
    return {
        **row,
        **{k: [row[k][i] for i in order] for k in ("eq", "candidates", "names")},
        "parent": pick,
        "prob5": pick,
    }


def check_probs(values, reference):
    win, wg, wb, lg, lb = values

    # GNUbg's float32 complements can land just outside the unit interval.
    # Require the original and the corrected values to reproduce the same grade.
    def equity(w, g, b, l, d):
        return 1 - 2 * w - g - b + l + d

    w = min(1.0, max(0.0, win))
    g = min(w, max(0.0, wg))
    l = min(1 - w, max(0.0, lg))
    clean = [w, g, min(g, max(0.0, wb)), l, min(l, max(0.0, lb))]
    if not (
        all(abs(a - b) <= 1e-6 for a, b in zip(values, clean, strict=True))
        and abs(equity(*values) - reference) <= 1e-6
        and abs(equity(*clean) - reference) <= 1e-6
    ):
        raise ValueError(f"Invalid next-roller probabilities {values} for {reference}")
    return clean


def label(gnubg, rows):
    script = Path(__file__).resolve()
    queries = [board for row in rows for board in row["candidates"]]
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "probs.json"
        (path.parent / "queries.json").write_text(json.dumps(queries))
        proc = subprocess.run(
            [gnubg, "-tqr", "-p", script],
            cwd=tmp,
            timeout=600,
            env=dict(os.environ, STAGE124_TOOLS=str(script.parent)),
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode or not path.exists():
            raise RuntimeError(f"GNUbg probability query failed: {proc.stderr[-1500:]}")
        labels = json.loads(path.read_bytes())
    if len(labels) != len(queries):
        raise ValueError("Incomplete expert scores")
    offset = 0
    for row in rows:
        stop = offset + len(row["eq"])
        row["teacher"] = labels[offset:stop]
        for i, (values, eq) in enumerate(zip(row["teacher"], row["eq"], strict=True)):
            clean = check_probs(values, eq)
            if clean != values:
                row.setdefault("roundoff", []).append({"move": i, "original": values})
                row["teacher"][i] = clean
        offset = stop
    return rows


def rollouts(rows, workers):
    # A separate, legacy model is used only for training. The TachiAI control
    # stays outside this module and never contributes a training label.
    import bgbot_cpp as cpp
    from generate_stage12 import digest
    from neongammon.weights import WeightConfig

    weights = WeightConfig.default()
    weights.validate(verify_hashes=True)
    cpp.init_escape_tables()
    model = cpp.create_strategy(
        weights.strategy_type, weights.weight_paths_list, weights.hidden_sizes_list
    )
    config = {
        "n_trials": 324,
        "truncation_depth": 8,
        "decision_ply": 1,
        "n_threads": workers,
        "enable_vr": True,
        "cubeful_trial_moves": False,
    }
    for i, row in enumerate(rows):
        seed = 12480000 + 1000 * i
        estimates = []
        for board in row["candidates"]:
            # Restart the same random stream for the alternatives of one roll.
            engine = cpp.create_rollout_from_base(model, seed=seed, **config)
            result = engine.rollout_position(board)
            if not math.isfinite(result.equity) or not 0 <= result.std_error < 1:
                raise ValueError("Invalid expert rollout")
            estimates.append([result.equity, result.std_error])
        row["rollout"] = estimates
        row["rollout_seed"] = seed
        if (i + 1) % 32 == 0:
            print(i + 1, "training rollouts", flush=True)
    return {
        "config": config,
        "binary": digest(Path(cpp.__file__)),
        "weights": {Path(p).name: digest(Path(p)) for p in weights.weight_paths_list},
    }


def prepare(data, lab, workers):
    from generate_stage12 import digest, write_json
    from stage122_positions import checked, read, write
    from stage124_prepare import PLAN, settings

    plan = settings(data, lab)
    splits = data / "splits"
    spec = splits / "split.json"
    cfg = json.loads(spec.read_bytes())
    checked(data / "reserved/history.json", cfg["history"])
    checked(data / "games/manifest.json", cfg["manifest"])
    # Enforce completed, separate references before the first fit. Only their
    # digests go into the training manifest.
    controls = {}
    for step in ("special", "secondary"):
        path = data / step / "manifest.json"
        meta = json.loads(path.read_bytes())
        checked(data / "reserved/history.json", meta["history"])
        checked(path.parent / "labels.jsonl", meta["labels"])
        if step == "secondary":
            checked(splits / "test.json", meta["test"])
            if (
                json.loads((splits / "test.json").read_bytes())["sha256"]
                != cfg["files"]["test"]
            ):
                raise ValueError("Different test bank")
        controls[step] = digest(path)
    valid = checked(splits / "valid.jsonl", cfg["files"]["valid"])
    training = checked(splits / "train.jsonl", cfg["files"]["train"])
    binary = checked(Path(shutil.which("gnubg")).resolve(), plan["referee"])
    rows = [shortlist(r) for r in read(training)]
    if len(rows) < PLAN["min_train"]:
        raise ValueError("Too few contact examples")
    hard = [r for r in rows if 0.005 <= r["eq"][0] - r["eq"][r["parent"]] < 0.080]
    selected = random.Random(1247131).sample(hard, PLAN["expert_rollouts"])
    batches = [rows[i : i + 128] for i in range(0, len(rows), 128)]
    with ThreadPoolExecutor(workers) as pool:
        for i, _ in enumerate(pool.map(lambda chunk: label(binary, chunk), batches), 1):
            if i % 32 == 0:
                print(i * 128, "training decisions", flush=True)
    checked(binary, plan["referee"])
    estimates = rollouts(selected, workers)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / "development"
        out.mkdir()
        shutil.copyfile(valid, out / "valid.jsonl")
        write(out / "train.jsonl", rows)
        write_json(
            out / "training.json",
            {
                "protocol": PLAN["protocol"],
                "targets": PLAN["targets"],
                "parent": plan["parent"],
                "seeds": PLAN["training_seeds"],
                "splits": digest(spec),
                "controls": controls,
                "train": digest(out / "train.jsonl"),
                "valid": cfg["files"]["valid"],
                "teacher": plan["referee"],
                "teacher_script": digest(Path(__file__)),
                "rollouts": estimates,
                "reviewed": len(selected),
                "roundoff": sum(len(r.get("roundoff", [])) for r in rows),
                "decisions": len(rows),
            },
        )
        out.rename(data / "development")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--workers", type=int, default=8)
    args = parser.parse_args()
    if args.workers <= 0 or (args.data / "development").exists():
        parser.error("Use positive workers and a fresh development directory")
    prepare(args.data, args.binary, args.workers)


if __name__ == "__main__":
    if "STAGE124_TOOLS" in os.environ:
        probabilities()
    else:
        main()
