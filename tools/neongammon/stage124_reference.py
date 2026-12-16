"""Generate independent controls. Never replace a missing XG equity with another referee."""

import argparse
import json
import math
import os
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from benchmark_stage12 import general, score
from generate_stage12 import digest, write_json
from holdout_stage12 import decision
from stage122_benchmark import input_row
from stage122_contact import sample
from stage122_positions import checked, native, read, write
from stage123_prepare import annotate
from stage124_prepare import PLAN, indices, settings


def fingerprint(executable):
    home = Path(os.environ.get("BGBLITZ_HOME", "/Applications/BGBlitz")) / "system"
    files = sorted((home / "bot/tachiai").glob("v6_192_nf.*"))
    if len(files) != 6:
        raise ValueError("Incomplete TachiAI weight set")
    return {
        "binary": digest(executable),
        "files": {p.name: digest(p) for p in [*files, home / "bebop/bebop.dat"]},
    }


def judge(binary, queries, workers, *, long=False):
    def batch(rows):
        results = native(binary, ["--long"] if long else [], rows)
        for (_, _, moves, _), values in zip(rows, results, strict=True):
            if len(values) != len(moves) or not all(math.isfinite(x) for x in values):
                raise ValueError("Invalid secondary coverage")
        return results

    batches = [queries[i : i + 16] for i in range(0, len(queries), 16)]
    with ThreadPoolExecutor(workers) as pool:
        for i, chunk in enumerate(pool.map(batch, batches), 1):
            yield from chunk
            if i % 16 == 0:
                print(i * 16, "secondary decisions", flush=True)


def special(data, lab, plan, workers):
    roots = list(read(checked(data / "reserved/special.jsonl", plan["special"])))
    if len(roots) != PLAN["per_group"] * 16:
        raise ValueError("Incomplete specialist sample")
    replies = native(lab.with_name("stage12"), [], map(input_row, roots))
    referee = checked(Path(shutil.which("gnubg")).resolve(), plan["referee"])
    for i, (root, ref, reply) in enumerate(
        zip(roots, annotate(roots, referee, workers), replies, strict=True)
    ):
        if root["slot"] != reply["slot"]:
            raise ValueError("Changed specialist slot")
        raw = dict(root, **ref, turn=0)
        decision(i, raw, reply)
        yield dict(sample(i, raw, reply), stratum=root["group"])


def test_sample(data):
    spec = json.loads((data / "splits/test.json").read_bytes())
    checked(data / "reserved/history.json", spec["history"])
    path = checked(data / "splits/test.jsonl", spec["sha256"])
    selected = indices(spec["summary"]["accepted"])
    wanted = set(selected)
    rows = {i: row for i, row in enumerate(read(path)) if i in wanted}
    return [(i, rows[i]) for i in selected]


def secondary(data, tachi, workers):
    rows = test_sample(data)
    queries = [[r["board"], r["dice"], r["candidates"], 0] for _, r in rows]
    for (idx, r), eq in zip(rows, judge(tachi, queries, workers), strict=True):
        yield {"index": idx, "game": r["game"], "turn": r["turn"], "eq": eq}


def missing_xg(lab, source, tachi, workers):
    records = list(general(source))
    queries = [
        {
            "board": r["board"],
            "dice": r["dice"],
            "candidates": sorted(set(refs["xg"]) | set(refs["rollout"])),
        }
        for r, _, refs in records
    ]
    replies = native(lab.with_name("stage12"), [], queries)
    cases, pairs = [], []
    for (r, _, refs), reply in zip(records, replies, strict=True):
        if "excluded" in reply:
            continue
        loss, absent = score(refs["xg"], reply["picks"])[2]
        if not absent:
            continue
        best = max(refs["xg"], key=refs["xg"].get)
        pick = reply["picks"][2]
        cases.append({"key": r["key"], "legacy_penalty": loss})
        pairs.append(
            [r["board"], r["dice"], [best, pick], 12400001 + len(pairs) * 1000]
        )
    if len(cases) != 26:
        raise ValueError(
            "Expected 26 missing parent choices in the historical XG export"
        )
    for item, query, eq in zip(cases, pairs, judge(tachi, pairs, workers), strict=True):
        yield {
            **item,
            "query": query,
            "equities": eq,
            "signed_gap_meq": 1000 * (eq[0] - eq[1]),
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("special", "secondary", "xg"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--tachi", required=True, type=Path)
    parser.add_argument("--source", type=Path)
    parser.add_argument("--workers", type=int, default=6)
    args = parser.parse_args()
    data = args.data
    plan = settings(data, args.binary)
    output = data / args.step
    if output.exists():
        raise FileExistsError(output)
    meta = {
        "history": digest(data / "reserved/history.json"),
        "tachi": fingerprint(args.tachi),
    }
    if args.step == "special":
        rows = special(data, args.binary, plan, args.workers)
    elif args.step == "secondary":
        meta["test"] = digest(data / "splits/test.json")
        rows = secondary(data, args.tachi, args.workers)
    else:
        if not args.source:
            parser.error("Provide the original NeonGammon checkout via --source")
        rows = missing_xg(args.binary, args.source, args.tachi, args.workers)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / args.step
        folder.mkdir()
        labels = folder / "labels.jsonl"
        write(labels, rows)
        if fingerprint(args.tachi) != meta["tachi"]:
            raise ValueError("Secondary evaluator changed")
        write_json(folder / "manifest.json", {**meta, "labels": digest(labels)})
        folder.rename(output)
    print("Sealed", args.step, flush=True)


if __name__ == "__main__":
    main()
