"""Paired sensitivity checks for Stage 12.4. No partial scores enter absolute PR."""

import argparse
import json
import random
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import repeat
from pathlib import Path

from generate_stage12 import digest, write_json
from stage122_benchmark import paired
from stage122_positions import checked, read, write
from stage122_review import cases_for, evaluate, reviewed
from stage124_prepare import PLAN, indices
from stage124_reference import fingerprint, judge


def records(data, report):
    folder = data / "evaluation"
    checked(data / "selection.json", report["selection"])
    scores = checked(folder / "primary.jsonl", report["primary"]["sha256"])
    roots = checked(data / "splits/test.jsonl", report["test"])
    for decision, row in zip(read(scores), read(roots), strict=True):
        if (
            decision["cluster"],
            decision["turn"],
            decision["position"],
            decision["dice"],
        ) != (row["game"], row["turn"], row["position"], row["dice"]):
            raise ValueError("Reference and choices are misaligned")
        yield decision, row


def delta(rows, anchor):
    # The unknown best legal equity cancels. Retain the signed difference only.
    comparison = paired(rows, anchor)
    return {
        "decisions": comparison["decisions"],
        "games": comparison["clusters"],
        "models": {
            name: {k: v for k, v in result.items() if k.startswith("delta")}
            for name, result in comparison["models"].items()
            if name != anchor
        },
    }


def deeper(data, report, workers, out):
    history = json.loads((data / "reserved/history.json").read_bytes())
    binary = checked(Path(shutil.which("gnubg")).resolve(), history["referee"])
    pairs = []
    for decision, row in records(data, report):
        picks = {k: decision["picks"][k] for k in ("parent", "candidate")}
        moves = []
        if picks["parent"] != picks["candidate"]:
            moves = [
                m
                for m in zip(row["names"], row["candidates"], row["eq"], strict=True)
                if m[0] in picks.values()
            ]
        pairs.append(
            (
                {"picks": picks, "cluster": row["game"], "turn": row["turn"]},
                {"moves": moves},
            )
        )
    cases = list(cases_for(pairs))
    print(len(cases), "plays to score at native GNUbg 3-ply", flush=True)
    values = []
    with ThreadPoolExecutor(workers) as pool:
        batches = [cases[i : i + 16] for i in range(0, len(cases), 16)]
        for chunk in pool.map(evaluate, repeat(binary), batches):
            values.extend(chunk)
    checked(binary, history["referee"])
    scores = list(reviewed(pairs, values))
    write_json(out / "scores.json", values)
    return {
        "plays": len(cases),
        "vs_parent": delta(scores, "parent"),
        "scores": digest(out / "scores.json"),
    }


def query(decision, row, sample, seed):
    picks = {k: decision["picks"][k] for k in ("parent", "candidate")}
    if sample:
        # The comparator is fixed by GNUbg, before any rollout scores exist.
        picks.update(
            gnubg=decision["reference"], stage11r=decision["picks"]["stage11r"]
        )
    names = sorted(set(picks.values()))
    boards = [row["candidates"][row["names"].index(n)] for n in names]
    job = [row["board"], row["dice"], boards, seed] if len(names) > 1 else None
    return {
        "game": row["game"],
        "turn": row["turn"],
        "names": names,
        "picks": picks,
        "query": job,
    }


def rollout_scores(requests, values):
    scores = iter(values)
    for r in requests:
        eq = next(scores, None) if r["query"] else [0.0]
        if eq is None or len(eq) != len(r["names"]):
            raise ValueError("Incomplete paired rollout")
        table = dict(zip(r["names"], eq, strict=True))
        yield {
            **r,
            "cluster": r["game"],
            "eq": eq if r["query"] else None,
            "loss_meq": {k: 1000 * (max(eq) - table[v]) for k, v in r["picks"].items()},
        }
    if next(scores, None) is not None:
        raise ValueError("Unexpected rollout")


def rollout(data, report, workers, out, tachi):
    if fingerprint(tachi) != report["referee"]:
        raise ValueError("Different rollout referee")
    subset = set(indices(report["primary"]["all"]["decisions"])[: PLAN["rollout_size"]])
    sample, changed = [], []
    for i, (d, row) in enumerate(records(data, report)):
        if i in subset:
            sample.append(query(d, row, True, 124000000 + i * 500))
        if d["picks"]["candidate"] != d["picks"]["parent"]:
            changed.append(query(d, row, False, 324000000 + i * 500))
    # Report the preselected random sample and a separate diagnostic sample
    # of disagreements. Never pool them or substitute one for the other.
    n = len(changed)
    diagnostic = random.Random(1249301).sample(changed, min(n, PLAN["review_size"]))
    result = {"total_changed": n, "trials": 144, "truncation": 6, "checker_ply": 1}
    for name, requests in (("uniform", sample), ("changed", diagnostic)):
        if not requests:
            continue
        jobs = [r["query"] for r in requests if r["query"]]
        print(
            name, len(requests), "decisions,", len(jobs), "paired rollouts", flush=True
        )
        scores = list(rollout_scores(requests, judge(tachi, jobs, workers)))
        path = out / f"{name}.jsonl"
        write(path, scores)
        stats = {
            "sha256": digest(path),
            "jobs": len(jobs),
            "vs_parent": delta(scores, "parent"),
        }
        if name == "uniform":
            stats["vs_gnubg"] = delta(scores, "gnubg")
        result[name] = stats
    if fingerprint(tachi) != report["referee"]:
        raise ValueError("Rollout referee changed")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("deep", "rollout"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--tachi", type=Path)
    parser.add_argument("--workers", type=int, default=8)
    args = parser.parse_args()
    data = args.data
    source = data / "evaluation/results.json"
    report = json.loads(source.read_bytes())
    dest = data / "evaluation" / args.step
    if dest.exists():
        raise FileExistsError(dest)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / args.step
        out.mkdir()
        if args.step == "deep":
            result = deeper(data, report, args.workers, out)
        else:
            if not args.tachi:
                parser.error("Provide the TachiAI binary")
            result = rollout(data, report, args.workers, out, args.tachi)
        write_json(out / "results.json", {"source": digest(source), **result})
        out.rename(dest)
        print(result)


if __name__ == "__main__":
    main()
