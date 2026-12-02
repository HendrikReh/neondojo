#!/usr/bin/env python3
"""Compare standalone GPUI match deletion with native PostgreSQL retention."""
import argparse
from pathlib import Path

from compare_decision_review import ROOT, run
from compare_large_match_library import Libraries
from compare_match_details import database, phase


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True)
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    libraries = Libraries(args.work_dir, args.pg_bin)
    libraries.initialize()

    for action in ("delete-match", "delete-reopen"):
        result = phase(args.driver, action, libraries.sqlite, libraries.url,
                       libraries.directory/f"{action}-sqlite.log")
        print(result.strip().splitlines()[-1], flush=True)

    plan = libraries.directory/"postgres-plan.json"
    with libraries.server():
        url = database(libraries, "review")
        print(run(libraries.pg/"postgres", "--version"), flush=True)
        for action in ("delete-postgres", "delete-postgres-reopen"):
            result = phase(args.driver, action, libraries.storage("PostgreSQL"), url,
                           libraries.directory/f"{action}.log", plan)
            print(result.strip().splitlines()[-1], flush=True)


if __name__ == "__main__":
    main()
