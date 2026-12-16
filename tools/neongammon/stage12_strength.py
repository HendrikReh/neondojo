"""Paired, uncapped Jacoby money games and deeper checks of the opt-in policy."""

import argparse
import hashlib
import json
import math
import subprocess
from concurrent.futures import ThreadPoolExecutor
from itertools import batched
from pathlib import Path

import numpy as np
from generate_stage12 import digest
from stage12_archive import key
from stage12_cube_history import DICE, exclusions, history
from stage122_positions import checked, native, read, write
from stage124_reference import fingerprint

# (opponent, opponent ply, tested ply, starting seed, number of common dice streams)
ARMS = {
    "stage11r": ("stage11r", 1, 1, 1260500000, 4096),
    "stage12": ("stage12", 1, 1, 1260510000, 4096),
    "stronger": ("stage12", 2, 1, 1260520000, 256),
    "control": ("stage12", 2, 2, 1260530000, 16),
}
TEST = "engines::native::cash_strength::cash_strength"
DEPTHS = {1: 64, 2: 64, 3: 64, 4: 12}
REPEATS = [16, 215, 344]
REF_SEED = 1600000001


def invoke(binary, job):
    p = subprocess.run(
        [binary, TEST, "--exact", "--ignored", "--nocapture"],
        input=json.dumps(job),
        capture_output=True,
        text=True,
        timeout=3600,
        check=False,
    )
    if p.returncode or "1 passed" not in p.stdout:
        raise RuntimeError(p.stderr[-1000:] + p.stdout[-500:])
    return [json.loads(line) for line in p.stdout.splitlines() if line.startswith("{")]


def save(path, obj):
    with path.open("x") as f:
        print(json.dumps(obj, indent=2, allow_nan=False), file=f)


def validate(row, seed, seat):
    if (row["seed"], row["seat"]) != (seed, seat):
        raise ValueError("Unexpected game order")
    old, new = row["old"], row["new"]
    for game in [old, new]:
        cube = game["cube"]
        if not (0 < game["turns"] <= 512 and cube > 0 and not cube & (cube - 1)):
            raise ValueError("Bad terminal state")
        multiples = (1,) if game["dropped"] or cube == 1 else (1, 2, 3)
        if abs(game["points"]) not in [cube * n for n in multiples]:
            raise ValueError("Bad Jacoby payout")
    if old["correction"] or (not new["correction"] and old != new):
        raise ValueError("Unexplained policy difference")
    if new["correction"]:
        turn, board, take = new["correction"]
        if not (0 < turn < old["turns"] and turn % 2 == seat and len(board) == 26):
            raise ValueError("Illegal correction")
        if (take and new["cube"] < 2) or (
            not take
            and not (
                new["turns"] == turn
                and new["dropped"]
                and new["points"] == 1 - 2 * seat
            )
        ):
            raise ValueError("Wrong offer settlement")


def games(data, binary, name, workers, *, arms=ARMS):
    opponent, depth, tested, start, n = arms[name]
    out = data / name
    out.mkdir(exist_ok=True)
    spec = {
        "mode": "games",
        "opponent": opponent,
        "depth": depth,
        "tested_depth": tested,
    }

    def run(chunk):
        path = out / f"{chunk[0]}.jsonl"
        job = dict(spec, seeds=chunk)
        rows = list(read(path)) if path.exists() else invoke(binary, job)
        order = [(s, k) for s in chunk for k in range(2)]
        for row, (s, k) in zip(rows, order, strict=True):
            validate(row, s, k)
            if tested > 1 and row["new"] != row["old"]:
                raise ValueError("Deeper profile drift")
        if not path.exists():
            temp = path.with_suffix(".partial")
            write(temp, rows)
            temp.rename(path)
        return len(chunk)

    total = 0
    size = 128 if depth == 1 else 4
    with ThreadPoolExecutor(workers) as pool:
        for count in pool.map(run, batched(range(start, start + n), size)):
            total += count
            if total % (512 if depth == 1 else 16) == 0:
                print(name, total, "of", n, flush=True)
    if total != n:
        raise ValueError("Missing dice streams")


def records(data, name, *, arms=ARMS):
    *_, start, n = arms[name]
    paths = sorted((data / name).glob("*.jsonl"))
    stream = (row for path in paths for row in read(path))
    order = ((s, k) for s in range(start, start + n) for k in range(2))
    for row, (s, k) in zip(stream, order, strict=True):
        validate(row, s, k)
        yield row


def intervals(values, rng):
    n = len(values)
    draws = [values[rng.integers(0, n, (100, n))].mean(axis=1) for _ in range(100)]
    return np.concatenate(draws)


def endpoints(draws):
    return np.quantile(draws, [0.025, 0.975]).tolist()


def summarize(data, *, arms=ARMS, combined=("stage11r", "stage12"), seed=12605):
    result, samples = {}, []
    rng = np.random.default_rng(seed)
    for name in arms:
        rows = list(records(data, name, arms=arms))
        scores = np.array(
            [
                [(1 - 2 * r["seat"]) * r[k]["points"] for k in ["old", "new"]]
                for r in rows
            ]
        )
        diffs = scores[:, 1] - scores[:, 0]
        if name in ("stage12", "control") and scores[:, 0].sum() != 0:
            raise ValueError("Mirror baseline must cancel exactly")
        draws = intervals(diffs.reshape(-1, 2).mean(axis=1), rng)
        if name in combined:
            samples.append(draws)
        changed = [r["new"]["correction"] for r in rows if r["new"]["correction"]]
        result[name] = {
            "pairs": len(rows),
            "changed": len(changed),
            "takes": sum(r[2] for r in changed),
            "points": scores.sum(axis=0).tolist(),
            "means": scores.mean(axis=0).tolist(),
            "wins": (scores > 0).sum(axis=0).tolist(),
            "delta": float(diffs.mean()),
            "ci": endpoints(draws),
            "better": int(sum(diffs > 0)),
            "worse": int(sum(diffs < 0)),
            "max_cube": max(r[k]["cube"] for k in ["old", "new"] for r in rows),
        }
    result["primary"] = {
        "delta": sum(result[name]["delta"] for name in combined) / len(combined),
        "ci": endpoints(np.mean(samples, axis=0)),
    }
    return result


def prior_paths(root):
    return (
        root / "stage12.5-2026-12-16",
        root / "stage12.6-2026-12-16",
        root / "centered-cube-126-02",
    )


def tools(root):
    _, _, live = prior_paths(root)
    meta = json.loads((live / "frozen/manifest.json").read_text())
    lab = checked(live / "examples/stage12_lab", meta["lab"])
    referee = live / "examples/stage12_cube_referee"
    stamp = fingerprint(referee)
    if stamp != json.loads((live / "review.json").read_text())["referee"]:
        raise ValueError("Unexpected referee")
    return lab, referee, stamp


def successors(lab, boards):
    for group in batched(boards, 128):
        jobs = ({"board": b, "dice": d} for b in group for d in DICE)
        rows = native(lab, ["legal"], jobs)
        for b, sub in zip(group, batched(rows, 21, strict=True), strict=True):
            keys = {key(b)}
            for row in sub:
                keys.update(map(key, row["candidates"]))
            yield keys


def freeze(data, root):
    lab, _, _ = tools(root)
    earlier, previous, live = prior_paths(root)
    protected = exclusions(earlier, previous)
    expected = json.loads((live / "frozen/manifest.json").read_text())["protected"]
    if len(protected) != expected:
        raise ValueError("Earlier split mismatch")
    print("Earlier protected positions", expected, flush=True)
    games = list(history(live))
    for r in games:
        protected.add(key(r["board"]))
        if "played" in r:
            protected.add(key(r["played"]))
    for keys in successors(lab, (r["board"] for r in games if "marks" in r)):
        protected.update(keys)
    print("Including live histories", len(protected), flush=True)
    selected, seen = [], set()
    for group, name in [
        (g, n) for g in ("sample", "correction") for n in ("stage11r", "stage12")
    ]:
        cases = []
        for r in records(data, name):
            if (r["seed"] - ARMS[name][3] < 2048) != (group == "sample"):
                continue
            root = r["old"]["sample"] if group == "sample" else r["new"]["correction"]
            if root:
                turn, board = root[:2]
                cases.append(
                    {
                        "arm": name,
                        "group": group,
                        "seed": r["seed"],
                        "seat": r["seat"],
                        "turn": turn,
                        "board": board,
                    }
                )
        cases.sort(
            key=lambda c: hashlib.sha256(f"{c['seed']}/{c['seat']}".encode()).digest()
        )
        count = 0
        for c, keys in zip(cases, successors(lab, (c["board"] for c in cases))):
            if c["seed"] in seen or not keys.isdisjoint(protected):
                continue
            protected.update(keys)
            seen.add(c["seed"])
            selected.append(c)
            count += 1
            if count == 32:
                break
        if count != 32:
            raise ValueError("Insufficient independent changed positions")
    # Interleave opponents before taking the smaller, expensive 4-ply subset.
    roots = [
        c
        for i in [0, 64]
        for pair in zip(selected[i : i + 32], selected[i + 32 : i + 64], strict=True)
        for c in pair
    ]
    regressions = [
        {"arm": "regression", "seed": r["game"], "turn": r["turn"], "board": r["board"]}
        for r in read(live / "actions.jsonl")
        if r["game"] in REPEATS and r["cash"] != r["stage12"]
    ]
    if [r["seed"] for r in regressions] != REPEATS:
        raise ValueError("Unexpected regression cases")
    write(data / "roots.jsonl", roots + regressions)
    save(
        data / "frozen.json",
        {
            "roots": digest(data / "roots.jsonl"),
            "lab": digest(lab),
            "sources": {
                str(p.relative_to(data)): digest(p)
                for name in ARMS
                for p in (data / name).glob("*.jsonl")
            },
        },
    )


def roots_for(data):
    spec = json.loads((data / "frozen.json").read_text())
    for name, sha in spec["sources"].items():
        checked(data / name, sha)
    rows = list(read(checked(data / "roots.jsonl", spec["roots"])))
    if (
        len(rows) != 131
        or [r["group"] for r in rows[:128]] != ["sample"] * 64 + ["correction"] * 64
    ):
        raise ValueError("Unexpected depth coverage")
    return rows


def review(data, root, binary, workers):
    cases = roots_for(data)
    _, referee, stamp = tools(root)
    if not (data / "referee.jsonl").exists():

        def judge(batch):
            jobs = [[r["board"], REF_SEED + i * 10000] for i, r in batch]
            return native(referee, [], jobs)

        with ThreadPoolExecutor(workers) as pool:
            rows = [
                r
                for group in pool.map(judge, batched(enumerate(cases[:128]), 2))
                for r in group
            ]
        if stamp != fingerprint(referee):
            raise ValueError("Changed referee")
        write(data / "referee.jsonl", rows)
        print("Completed independent rollouts", len(rows), flush=True)
    for depth, n in DEPTHS.items():
        path = data / f"depth-{depth}.jsonl"
        if path.exists():
            continue
        boards = [c["board"] for c in cases[:n] + cases[64 : 64 + n] + cases[128:]]

        def probe(group, depth=depth):
            return invoke(binary, {"mode": "search", "depth": depth, "roots": group})

        with ThreadPoolExecutor(min(workers, 3)) as pool:
            futures = [pool.submit(probe, boards[i::3]) for i in range(3)]
            groups = [iter(f.result()) for f in futures]
            results = [next(groups[i % 3]) for i in range(len(boards))]
        if any(list(g) for g in groups):
            raise ValueError("Extra depth decisions")
        write(path, results)
        print("Completed search", depth, len(results), flush=True)


def audit(data):
    result = summarize(data)
    cases = roots_for(data)
    rows = list(read(data / "referee.jsonl"))
    edges = []
    for i, (_, r) in enumerate(zip(cases[:128], rows, strict=True)):
        nd, dt, dp = r["marks"]
        if (r["seed"], r["trials"], dp) != (REF_SEED + i * 10000, 1296, 1) or not all(
            map(math.isfinite, r["marks"])
        ):
            raise ValueError("Bad rollout results")
        edges.append(1000 * (min(dt, dp) - nd))
    x = np.array(edges[64:])
    rng = np.random.default_rng(126051)
    result["referee"] = {
        "roots": len(x),
        "gain_meq": float(x.mean()),
        "better": int(sum(x > 0)),
        "worse": int(sum(x < 0)),
        "ties": int(sum(x == 0)),
        "ci": endpoints((intervals(x[::2], rng) + intervals(x[1::2], rng)) / 2),
    }
    for depth, n in DEPTHS.items():
        probes = list(read(data / f"depth-{depth}.jsonl"))
        for case, r in zip(
            cases[:n] + cases[64 : 64 + n] + cases[128:], probes, strict=True
        ):
            nd, dt, dp = r["values"]
            if (
                r["board"] != case["board"]
                or r["depth"] != depth
                or not all(map(math.isfinite, r["values"]))
                or dp != 1
                or r["double"]
                != (
                    min(dt, dp) > nd
                    or (depth == 1 and nd == dp and dt > dp and not r["old"])
                )
                or r["take"] != (dt <= dp)
            ):
                raise ValueError("Wrong depth, root, units or tie rule")
        sample = np.array([r["double"] for r in probes[:n]])
        picked = np.array([r["double"] for r in probes[n : 2 * n]])
        if depth == 1:
            if not all(picked) or any(r["old"] for r in probes[n : 2 * n]):
                raise ValueError(
                    "Selected offers do not reproduce the observed changes"
                )
            baseline = sample
            original = np.array([r["old"] for r in probes[:n]])
            result["sample_delta_1ply_meq"] = float(
                np.mean(np.array(edges[:n]) * (sample.astype(int) - original))
            )
        else:
            if any(r["double"] != r["old"] for r in probes):
                raise ValueError("Deeper profile drift")
        result[f"depth{depth}"] = {
            "roots_per_group": n,
            "selected_doubles": int(picked.sum()),
            "sample_doubles": int(sample.sum()),
            "sample_changed": sum(r["old"] != r["double"] for r in probes[:n]),
            "sample_delta_vs_cash_1ply_meq": float(
                np.mean(np.array(edges[:n]) * (sample.astype(int) - baseline[:n]))
            ),
            "selected_delta_vs_cash_1ply_meq": float(np.mean(-x[:n] * (~picked))),
            "regression_doubles": [r["double"] for r in probes[2 * n :]],
        }
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=["games", "freeze", "review", "audit"])
    parser.add_argument("data", type=Path)
    parser.add_argument("archives", type=Path)
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    data, root, binary = args.data, args.archives, args.binary.resolve()
    lab, _, stamp = tools(root)
    spec = {
        "binary": digest(binary),
        "driver": digest(Path(__file__)),
        "lab": digest(lab),
        "referee": stamp,
        "arms": ARMS,
        "depths": DEPTHS,
    }
    spec = json.loads(json.dumps(spec))
    meta = data / "inputs.json"
    if args.step == "games" and not meta.exists():
        save(meta, spec)
    if json.loads(meta.read_text()) != spec:
        raise ValueError("Input manifest changed")
    if args.step == "games":
        for name in ARMS:
            games(data, binary, name, 6 if ARMS[name][1] == 1 else 3)
    elif args.step == "freeze":
        freeze(data, root)
    elif args.step == "review":
        review(data, root, binary, 6)
    else:
        results = audit(data)
        if (data / "results.json").exists():
            if json.loads((data / "results.json").read_text()) != results:
                raise ValueError("Results changed")
        else:
            save(data / "results.json", results)
        print(json.dumps(results, indent=2))


if __name__ == "__main__":
    main()
