#!/usr/bin/env python3
"""Verify GPUI match edits and compare durable saves during XG folder import."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess

from compare_decision_review import FIXTURE, ROOT, require, run
from compare_large_match_library import ENGINES, Libraries


def phase(driver, action, storage, url, log, *args):
    process = subprocess.run(
        [driver, action, storage, *args], env=dict(os.environ, DATABASE_URL=url),
        text=True, capture_output=True, timeout=120,
    )
    log.write_text(process.stdout + process.stderr)
    require(process.returncode == 0, f"{action} failed. See {log}")
    return process.stdout


def database(libraries, name):
    run(libraries.pg/"createdb", "-h", libraries.socket, "-U", "review", name)
    return libraries.url.replace("/review?", f"/{name}?", 1)


def smoke(libraries, driver):
    url = database(libraries, "review")
    archive = libraries.directory/"edited.neondojo-sqlite"
    for engine in ENGINES:
        storage = libraries.storage(engine)
        backup = [archive] if engine == "SQLite" else []
        phase(driver, "metadata-edit", storage, url,
              libraries.directory/f"edit-{engine}.log", *backup)
        phase(driver, "metadata-reopen", storage, url,
              libraries.directory/f"reopen-{engine}.log")
        print(f"Verified GPUI edit and restart on {engine}", flush=True)
    restored = libraries.directory/"restored.sqlite3"
    phase(driver, "metadata-restore", restored, url, libraries.directory/"restore.log", archive)
    phase(driver, "metadata-reopen", restored, url, libraries.directory/"reopen-restored.log")
    print("Verified SQLite backup, restore and restart", flush=True)


def bench(libraries, driver, folder, blocks):
    engine_samples = {engine: [] for engine in ENGINES}
    sqlite_versions = set()
    for number in range(1, blocks + 1):
        url = database(libraries, f"bench_{number}")
        order = ENGINES if number % 2 else tuple(reversed(ENGINES))
        for engine in order:
            storage = libraries.directory/f"bench-{number}.sqlite3" if engine == "SQLite" else libraries.storage(engine)
            output = phase(driver, "metadata-bench", storage, url,
                           libraries.directory/f"bench-{number}-{engine}.log", folder)
            lines = output.splitlines()
            prefix = "Review SQLite runtime "
            require(lines[0].startswith(prefix), "Missing linked SQLite version")
            sqlite_versions.add(lines[0].removeprefix(prefix))
            data = json.loads(lines[-1])
            engine_samples[engine].append(data)
            print(f"Block {number} {engine}, {data['imported']} imports and {len(data['save_us'])} saves", flush=True)
    summary = {}
    for engine, runs in engine_samples.items():
        samples = sorted(sample for block in runs for sample in block["save_us"])
        summary[engine] = {
            "samples": len(samples),
            "p50_ms": statistics.median(samples) / 1000,
            "p95_ms": samples[math.ceil(0.95 * len(samples)) - 1] / 1000,
            "max_ms": samples[-1] / 1000,
            "stalls_over_250_ms": sum(sample > 250_000 for sample in samples),
            "median_import_matches_per_second": statistics.median(
                block["imported"] * 1_000_000 / block["import_us"] for block in runs
            ),
        }
    require(len(sqlite_versions) == 1, "SQLite version changed between runs")
    return summary, engine_samples, sqlite_versions.pop()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--xg-folder", type=Path)
    parser.add_argument("--blocks", type=int, default=4)
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    require(args.blocks > 0, "Use at least one benchmark block")
    fingerprint = None
    if args.xg_folder:
        hashes = [hashlib.sha256(path.read_bytes()).digest()
                  for path in sorted(args.xg_folder.iterdir()) if path.suffix.lower() == ".xg"]
        require(hashes and len(hashes) == len(set(hashes)), "Supply distinct XG matches")
        require(hashlib.sha256(FIXTURE.read_bytes()).digest() not in hashes,
                "Keep WC2014 out of the concurrent import folder")
        fingerprint = hashlib.sha256(b"".join(hashes)).hexdigest()
    libraries = Libraries(args.work_dir, args.pg_bin)
    libraries.initialize()
    with libraries.server():
        smoke(libraries, args.driver)
        if args.xg_folder:
            summary, samples, sqlite_version = bench(libraries, args.driver, args.xg_folder, args.blocks)
            results = {
                "macos": run("sw_vers", "-productVersion"),
                "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
                "postgres": run(libraries.pg/"postgres", "--version"),
                "sqlite": sqlite_version,
                "corpus_sha256": fingerprint,
                "summary": summary,
                "samples": samples,
            }
            (libraries.directory/"results.json").write_text(json.dumps(results, indent=2) + "\n")
            print(json.dumps(summary, indent=2), flush=True)


if __name__ == "__main__":
    main()
