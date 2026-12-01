"""Provision the matched fixture, run the Rust release binary, and verify persisted results."""
import argparse
import csv
import hashlib
import itertools
import json
import math
import statistics
import subprocess
import tempfile
from collections import Counter
from contextlib import closing
from pathlib import Path

from compare_storage import (
    BLOCKS, SAMPLES, cancel_check, check, host_environment, open_db, private_server, seed,
)

VARIANTS = ("postgres", "sqlite-single", "sqlite-direct")
COLUMNS = ["variant", "block", "mode", "op", "seq", "total_ns",
           "queue_ns", "begin_ns", "statement_ns", "commit_ns"]


def connection(root, variant):
    return open_db("postgres" if variant == "postgres" else "sqlite",
                   root, f"{variant}.sqlite")


def verify_samples(path):
    counts = Counter()
    with path.open() as file:
        for row in csv.DictReader(file):
            counts[row["variant"], row["block"], row["mode"], row["op"]] += 1
            phases = [row[k] for k in COLUMNS[-4:]]
            if row["op"] in ("note", "event"):
                check(sum(map(int, phases)) == int(row["total_ns"]), "phase accounting")
            else:
                check(not any(phases), "unexpected transaction phases")
    expected = {(variant, str(block), mode, op): SAMPLES
                for variant in VARIANTS for block in range(BLOCKS) for mode in ("mixed", "idle")
                for op in (("lookup", "substring", "note", "event", "tick_response")
                           if mode == "mixed" else ("lookup", "substring", "note"))}
    check(counts == expected, "incomplete sample series")


def summarize(path, destination):
    with path.open() as file:
        rows = list(csv.DictReader(file))
    with destination.open("x") as file:
        writer = csv.writer(file)
        writer.writerow(["variant", "mode", "op", "phase", "n", "median_ms", "p95_ms"])
        for variant, mode, op in sorted({(r["variant"], r["mode"], r["op"]) for r in rows}):
            group = [r for r in rows if (r["variant"], r["mode"], r["op"]) == (variant, mode, op)]
            for phase in COLUMNS[5:]:
                if group[0][phase]:
                    values = sorted(int(r[phase]) / 1e6 for r in group)
                    writer.writerow([variant, mode, op, phase.removesuffix("_ns"), len(values),
                                     statistics.median(values), values[math.ceil(.95 * len(values)) - 1]])


def run(root, args):
    env = host_environment(root)
    env["release_binary_sha256"] = hashlib.sha256(args.binary.read_bytes()).hexdigest()
    with private_server(root, args.pg_bin.resolve()):
        for variant in VARIANTS:
            with closing(connection(root, variant)) as db:
                engine = "postgres" if variant == "postgres" else "sqlite"
                digest = seed(db, engine)
                check(env.setdefault("seed_sha256", digest) == digest, "seed mismatch")
                cancel_check(db, engine)
        orders = list(itertools.permutations(VARIANTS))
        if args.reverse:
            orders.reverse()
        env["block_order"] = orders
        sample_path = args.out / "samples.csv"
        with sample_path.open("x") as file:
            csv.writer(file).writerow(COLUMNS)
            file.flush()
            for block, variants in enumerate(orders):
                for variant in variants:
                    subprocess.run([args.binary.resolve(), root, variant, str(block)],
                                   check=True, stdout=file, timeout=90)
        verify_samples(sample_path)
        summarize(sample_path, args.out / "summary.csv")
        for variant in VARIANTS:
            with closing(connection(root, variant)) as db:
                check(db.execute("SELECT revision FROM note").fetchone() ==
                      (1 + 2 * BLOCKS * SAMPLES,), "revision after reconnect")
                check(db.execute("SELECT block,seq FROM event ORDER BY block,seq").fetchall() ==
                      list(itertools.product(range(BLOCKS), range(SAMPLES))), "durable event replay")
        (args.out / "environment.json").write_text(json.dumps(env, indent=2) + "\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pg-bin", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--reverse", action="store_true")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="nd-rust-", dir="/private/tmp") as tmp:
        run(Path(tmp), args)
