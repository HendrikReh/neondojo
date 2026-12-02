#!/usr/bin/env python3
"""Compare WC2014 decision ordering, grades, and navigation with native PostgreSQL."""
import argparse
from pathlib import Path

from compare_decision_review import ROOT, run
from compare_large_match_library import Libraries
from compare_match_details import database, phase


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--storage-only", action="store_true",
                        help="compare every row and open target without launching a GPUI window")
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    libraries = Libraries(args.work_dir, args.pg_bin)
    libraries.initialize()
    plan = libraries.directory/"navigation.json"
    with libraries.server():
        url = database(libraries, "review")
        print(run(libraries.pg/"postgres", "--version"), flush=True)
        result = phase(args.driver, "decision-list-compare", libraries.sqlite, url,
                       libraries.directory/"comparison.log", plan)
        print(result.strip(), flush=True)
    if args.storage_only:
        return
    result = phase(args.driver, "decision-list-native", libraries.sqlite, url,
                   libraries.directory/"native.log", plan)
    print(result.strip().splitlines()[-1], flush=True)


if __name__ == "__main__":
    main()
