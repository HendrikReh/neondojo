#!/usr/bin/env python3
"""Compare library-wide imported-error search in the release GPUI reviewer."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import random
import statistics
import subprocess

from compare_decision_review import ROOT, require, run
from compare_large_match_library import ENGINES, Libraries, events, inventory, seed


def phase(libraries, driver, command, storage, plan, name, timeout):
    log = libraries.directory / f"{name}.log"
    result = subprocess.run([driver, command, storage, plan], env=dict(os.environ, DATABASE_URL=libraries.url),
                            capture_output=True, text=True, timeout=timeout)
    log.write_text(result.stdout + result.stderr)
    require(result.returncode == 0, f"{command} failed. See {log}")
    return result.stdout


def summarize(samples):
    stats = {}
    for engine in ENGINES:
        stats[engine] = {}
        for op in ("search", "open"):
            values = sorted(sample[op] for sample in samples if sample["engine"] == engine)
            stats[engine][op] = {"p50_ms": statistics.median(values), "p95_ms": values[math.ceil(0.95 * len(values)) - 1]}
    return stats


def measure(libraries, driver, cases, blocks, per_block, warmups):
    random.Random(20261202).shuffle(cases)
    samples = []
    for block in range(blocks):
        start = block * per_block
        plan = [cases[i % len(cases)] for i in range(start, start + warmups + per_block)]
        plan_path = libraries.directory / f"error-workload-{block + 1}.json"
        plan_path.write_text(json.dumps(plan))
        for engine in ENGINES if block % 2 == 0 else ENGINES[::-1]:
            tag = f"error-block-{block + 1}-{engine}"
            output = phase(libraries, driver, "error-search-native", libraries.storage(engine), plan_path, tag, 45)
            trace = [e for e in events(output) if e["operation"] in ("error_search", "error_open")]
            require(len(trace) == len(plan) * 3 and "Verified library-wide error search" in output,
                    f"Expected search, open and return for every cycle. See {tag}.log")
            for i, case in enumerate(plan):
                search, opened, returned = trace[i * 3:i * 3 + 3]
                require([e["operation"] for e in (search, opened, returned)] == ["error_search", "error_open", "error_search"]
                        and [int(e["results"]) for e in (search, returned)] == [len(case["labels"])] * 2
                        and opened["kind"] == case["kind"], f"Unexpected GPUI trace. See {tag}.log")
                if i >= warmups:
                    samples.append({"engine": engine, "block": block + 1, "cycle": i - warmups + 1,
                                    "filter": case["filter"], "kind": case["kind"], "pre_roll": case["preview"],
                                    "search": int(search["elapsed_us"]) / 1000, "open": int(opened["elapsed_us"]) / 1000})
            print(f"Block {block + 1} {engine} verified {per_block} measured cycles", flush=True)
    return samples


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--pg-bin", required=True, type=Path)
    parser.add_argument("--xg-folder", type=Path, help="seed fresh libraries instead of using paired benchmark copies")
    parser.add_argument("--blocks", type=int, default=6)
    parser.add_argument("--per-block", type=int, default=20)
    parser.add_argument("--warmups", type=int, default=3)
    parser.add_argument("--driver", type=Path,
                        default=ROOT / "target/local-desktop/release/examples/decision_review_smoke")
    parser.add_argument("--app", type=Path,
                        default=ROOT / "target/local-desktop/NeonDojo Standalone.app/Contents/MacOS/neondojo-desktop")
    args = parser.parse_args()
    require(args.blocks > 0 and args.per_block > 0 and args.warmups >= 0, "Use positive sample counts")
    libraries = Libraries(args.work_dir, args.pg_bin)
    if args.xg_folder:
        libraries.initialize()
    with libraries.server():
        if args.xg_folder:
            seed(libraries, args.app, args.xg_folder)
        rows = inventory(libraries)
        plan = libraries.directory / "error-cases.json"
        verified = phase(libraries, args.driver, "error-search-compare", libraries.sqlite, plan, "error-comparison", 240)
        parity = json.loads(verified.strip().splitlines()[-1])
        print(json.dumps(parity), flush=True)
        libraries.psql("ANALYZE decision_index")
        samples = measure(libraries, args.driver, json.loads(plan.read_text()), args.blocks, args.per_block, args.warmups)
    report = {
        "macos": run("sw_vers", "-productVersion"), "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
        "postgres": run(libraries.pg / "postgres", "--version"),
        "sqlite": verified.split("Review SQLite runtime ", 1)[1].splitlines()[0],
        "matches": len(rows), "checker_decisions": sum(row[3] for row in rows),
        "corpus_sha256": hashlib.sha256("".join(sorted(row[4] for row in rows)).encode()).hexdigest(),
        "parity": parity, "blocks": args.blocks, "samples_per_engine": args.blocks * args.per_block,
        "warmups_per_block": args.warmups, "stats": summarize(samples),
    }
    (libraries.directory / "error-results.json").write_text(json.dumps({**report, "samples": samples}, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
