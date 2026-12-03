#!/usr/bin/env python3
"""Compare WC2014 imported practice against the native PostgreSQL practice service."""
import argparse
from pathlib import Path

from compare_decision_review import ROOT, require, run
from compare_large_match_library import ENGINES, Libraries
from compare_match_details import database, phase


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--driver", type=Path,
                        default=ROOT / "target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    libraries = Libraries(args.work_dir, args.pg_bin)
    libraries.initialize()
    plan = libraries.directory / "practice-plan.json"
    with libraries.server():
        url = database(libraries, "review")
        print(run(libraries.pg / "postgres", "--version"), flush=True)
        print(phase(args.driver, "practice-compare", libraries.sqlite, url,
                    libraries.directory / "practice-comparison.log", plan).strip(), flush=True)
        for engine in ENGINES:
            output = phase(args.driver, "practice-native", libraries.storage(engine), url,
                           libraries.directory / f"practice-{engine}.log", plan)
            completion = next((line for line in output.splitlines()
                               if line.startswith("Verified WC2014 imported practice results in PID")), None)
            require(completion, f"{engine} never finished the GPUI round. See practice-{engine}.log")
            print(engine, completion, flush=True)
        print(phase(args.driver, "practice-history-compare", libraries.sqlite, url,
                    libraries.directory / "practice-history.log").strip(), flush=True)


if __name__ == "__main__":
    main()
