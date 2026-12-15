"""Paired raw 1-ply comparison on the frozen Stage 12.2 specialist sample."""

import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path

from generate_stage12 import digest, write_json
from gnubg_stage12 import CONTEXT
from holdout_stage12 import MODELS, SLOTS
from stage122_positions import (
    SNAKE,
    SPECIAL,
    VERSIONS,
    blocked,
    checked,
    identities,
    native,
    read,
    weight_paths,
    write,
)
from stage122_prior import verify as puretd_history
from stage122_referee import validate


def paired(rows, baseline, *, draws=10000):
    """Resample game clusters within each stratum with shared draws for every model."""
    import numpy as np

    if not rows:
        raise ValueError("No observations")
    names = list(rows[0]["loss_meq"])
    anchor = names.index(baseline)
    strata = defaultdict(dict)
    for row in rows:
        if set(row["loss_meq"]) != set(names) or any(v < 0 for v in row["loss_meq"].values()):
            raise ValueError("Incomplete paired comparison")
        cluster = strata[row.get("stratum")].setdefault(row["cluster"], np.zeros(1 + len(names)))
        cluster[0] += 1
        cluster[1:] += np.array([row["loss_meq"][m] for m in names]) / 2
    data = [np.array(list(s.values())) for s in strata.values()]
    totals = sum(a.sum(0) for a in data)
    if not np.isfinite(totals).all() or (totals < 0).any():
        raise ValueError("Invalid losses")
    means = totals[1:] / totals[0]
    rng = np.random.default_rng(122)
    samples = np.zeros((draws, len(names) + 1))
    for a in data:
        for i in range(0, draws, 128):
            batch = samples[i : i + 128]
            idx = rng.integers(len(a), size=(len(batch), len(a)))
            batch += a[idx].sum(1)
    pr = samples[:, 1:] / samples[:, 0:1]
    result = {"decisions": len(rows), "clusters": sum(map(len, data)), "models": {}}
    for i, name in enumerate(names):
        stats = {"pr": float(means[i]), "delta_pr": float(means[i] - means[anchor])}
        if all(len(a) > 1 for a in data):
            stats["ci95"] = np.quantile(pr[:, i], [0.025, 0.975]).tolist()
            stats["delta_ci95"] = np.quantile(pr[:, i] - pr[:, anchor], [0.025, 0.975]).tolist()
        result["models"][name] = stats
    return result


def frozen(folder, history):
    freeze = folder / "freeze.json"
    frozen = json.loads(freeze.read_bytes())
    checked(history / "history.json", frozen["history"])
    ref = folder / "reference"
    manifest = json.loads((ref / "manifest.json").read_bytes())
    checked(freeze, manifest["freeze"])
    checked(ref / "worker.py.txt", manifest["worker"])
    if manifest["context"] != CONTEXT:
        raise ValueError("Unexpected referee depth")
    banned = blocked(history)
    banned.update(puretd_history(folder.parent))
    roots = list(read(checked(folder / "roots.jsonl", frozen["roots"])))
    labels = read(checked(ref / "labels.jsonl", manifest["labels"]))
    counts = Counter()
    for root, label in zip(roots, labels, strict=True):
        keys = identities(root)
        if not banned.isdisjoint(keys):
            raise ValueError("Repeated or previously known position")
        banned.update(keys)
        validate(root, label["moves"])
        root.update(label)
        counts[root["group"]] += 1
    expected = {*SNAKE, *(SLOTS[s] + side for s in SPECIAL for side in (" holder", " opponent"))}
    if set(counts) != expected or set(counts.values()) != {frozen["per_group"]}:
        raise ValueError("Incorrect stratum counts")
    return roots


def input_row(row):
    return {
        "board": row["board"],
        "dice": row["dice"],
        "candidates": row["candidates"],
        "complete": True,
    }


def snake_scores(roots, binary, snake):
    paths = weight_paths(snake)
    inputs = [input_row(r) for r in roots]
    base = native(binary.with_name("stage12"), [], inputs)
    snake_inputs = [r for r, root in zip(inputs, roots, strict=True) if root["slot"] == 22]
    experts = iter(native(binary, ["specialists", *paths], snake_inputs))
    for i, (r, b) in enumerate(zip(roots, base, strict=True)):
        if r["slot"] != b["slot"] or len(r["candidates"]) != b["legal_count"]:
            raise ValueError("Routing or legal set mismatch")
        picks = dict(zip(MODELS, b["picks"], strict=True))
        if b["slot"] == 22:
            reply = next(experts)
            if reply["slot"] != 22 or picks["stage12"] != picks["stage11r"]:
                raise ValueError("Original Snake route was not retained")
            for version, index in zip(VERSIONS, reply["picks"], strict=True):
                if not 0 <= index < len(r["candidates"]):
                    raise ValueError("Invalid specialist pick")
                picks[f"snake_v{version}"] = r["candidates"][index]
        elif picks["stage12"] != picks["prob5"]:
            raise ValueError("Bad generalist route")
        table = {tuple(board): (name, value) for name, board, value in r["moves"]}
        best = r["moves"][0]
        yield {
            "cluster": i,
            "stratum": r["group"],
            "type": SLOTS[r["slot"]],
            "position": r["position"],
            "dice": r["dice"],
            "reference": best[0],
            "picks": {name: table[tuple(p)][0] for name, p in picks.items()},
            "loss_meq": {name: 1000 * (best[2] - table[tuple(p)][1]) for name, p in picks.items()},
        }
    if next(experts, None) is not None:
        raise ValueError("Surplus specialist replies")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--snake", required=True, type=Path)
    args = parser.parse_args()
    folder = args.data / "special"
    roots = frozen(folder, args.data / "history")
    rows = list(snake_scores(roots, args.binary, args.snake))
    by_type = {
        name: paired([r for r in rows if r["type"] == name], "stage12")
        for name in sorted({r["type"] for r in rows})
    }
    by_type["backgames_and_containment"] = paired(
        [r for r in rows if r["type"] != "snake"], "stage12"
    )
    by_snake = {
        name: paired([r for r in rows if r["stratum"] == name], "stage12") for name in SNAKE
    }
    result = folder / "scores"
    result.mkdir(exist_ok=False)
    write(result / "decisions.jsonl", rows)
    manifest = folder / "reference/manifest.json"
    write_json(
        result / "benchmark.json",
        {
            "by_type": by_type,
            "by_snake": by_snake,
            "reference": digest(manifest),
            "decisions": digest(result / "decisions.jsonl"),
            "prior": digest(args.data / "prior/audit.json"),
            "weights": {p.name: digest(p) for p in weight_paths(args.snake)},
            "stage12": digest(args.binary.with_name("stage12")),
            "lab": digest(args.binary),
        },
    )
    for group, stats in by_type.items():
        print(group, stats["decisions"], {k: round(v["pr"], 3) for k, v in stats["models"].items()})
    print("Paired Snake v2 vs Stage 12.1", by_type["snake"]["models"]["snake_v2"])


if __name__ == "__main__":
    main()
