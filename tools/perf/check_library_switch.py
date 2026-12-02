#!/usr/bin/env python3
"""Verify the standalone GPUI restore, switch-back, and restart on paired snapshots."""
import argparse
from contextlib import closing
import json
from pathlib import Path
import subprocess

from compare_decision_review import ROOT, require, run
from compare_large_match_library import events
from compare_library_restore import sqlite_manifest
from check_interrupted_restore import (
    digest,
    library_selection,
    prepare_previous,
    previous_generation,
    read_only,
    reopen_plan,
    verify_reopen,
    upgrade_previous_fixture,
)


def review(driver, stage, root, plan, log):
    app = subprocess.run([driver, f"recovery-{stage}", root, plan], text=True,
                         capture_output=True, timeout=40)
    log.write_text(app.stdout + app.stderr)
    require(app.returncode == 0 and "Verified backup and restore in PID" in app.stdout,
            f"Native reviewer did not complete {stage}. See {log}")
    return events(app.stdout)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--previous", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    work = args.work_dir.resolve()
    work.mkdir(mode=0o700, exist_ok=False)
    archive = args.archive.resolve()
    template = work/"previous-template.sqlite3"
    prepare_previous(args.previous, template)
    archive_hash = digest(archive)
    manifests = {key: sqlite_manifest(path) for key, path in (("snapshot", archive), ("previous", template))}
    plans, expected = {}, {}
    for key, path in (("snapshot", archive), ("previous", template)):
        payload, expected[key] = reopen_plan(path, archive)
        plans[key] = work/f"{key}-plan.json"
        plans[key].write_text(json.dumps(payload))
    require(set(manifests["snapshot"][0]) < set(manifests["previous"][0]),
            "Use the archived snapshot and the live library with additional matches")
    require(expected["snapshot"] != expected["previous"], "Use distinguishable versions of both notes")

    upgrade_previous_fixture(args.driver, template, plans["previous"], expected["previous"], work)
    require(sqlite_manifest(template) == manifests["previous"], "Previous fixture changed during migration")
    prior_hash = digest(template)

    results = []
    for layout in ("root", "generation"):
        folder = work/layout
        folder.mkdir()
        root = folder/"library.sqlite3"
        prior = previous_generation(root, template, layout)
        restored_events = review(args.driver, "restore", root, plans["snapshot"], folder/"restore.log")
        restored, retained = library_selection(root)
        require(restored != prior and retained == prior, "Restore did not record its predecessor")
        require(sqlite_manifest(restored) == manifests["snapshot"], "Restored snapshot data changed")
        restored_hash = digest(restored)
        restored_trace, = [e for e in restored_events if e["operation"] == "restore"]
        require((restored_trace["version"], restored_trace["occurrence"].replace("-", "")) ==
                expected["snapshot"]["cube"], "Restore reopened the wrong cube note")

        switched_events = review(args.driver, "switch", root, plans["previous"], folder/"switch.log")
        switched_trace, = [e for e in switched_events if e["operation"] == "switch_previous"]
        require((switched_trace["version"], switched_trace["occurrence"].replace("-", "")) ==
                expected["previous"]["cube"], "Switch did not reopen the previous cube note")
        require(library_selection(root) == (prior, restored), "Switch did not swap library roles")
        verify_reopen(args.driver, root, plans["previous"], expected["previous"], folder/"reopen.log")
        require(library_selection(root) == (prior, restored), "Restart changed the selected library")

        review(args.driver, "switch", root, plans["snapshot"], folder/"return-to-snapshot.log")
        verify_reopen(args.driver, root, plans["snapshot"], expected["snapshot"], folder/"snapshot-reopen.log")
        require(library_selection(root) == (restored, prior), "Snapshot was not available after restart")
        review(args.driver, "switch", root, plans["previous"], folder/"return-to-previous.log")
        require(library_selection(root) == (prior, restored), "Previous library was not available after restart")
        verify_reopen(args.driver, root, plans["previous"], expected["previous"], folder/"final-reopen.log")
        require(library_selection(root) == (prior, restored), "Final restart changed the selected library")

        require(digest(prior) == prior_hash and digest(restored) == restored_hash and
                digest(archive) == archive_hash, "A database or the input snapshot changed")
        for library in (prior, restored):
            with closing(read_only(library)) as db:
                require(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "Library integrity")
        require(sqlite_manifest(prior) == manifests["previous"] and
                sqlite_manifest(restored) == manifests["snapshot"], "Final library data changed")
        print(f"{layout}: restored, switched back, restarted and verified both libraries", flush=True)
        results.append({"previous_layout": layout,
                        "restored_matches": len(manifests["snapshot"][0]),
                        "active_matches_after_restart": len(manifests["previous"][0]),
                        "previous_checker_revision": int(expected["previous"]["checker"][0]),
                        "previous_cube_revision": int(expected["previous"]["cube"][0]),
                        "snapshot_checker_revision": int(expected["snapshot"]["checker"][0]),
                        "snapshot_cube_revision": int(expected["snapshot"]["cube"][0]),
                        "both_libraries_byte_identical": True,
                        "round_trip": "passed"})

    report = {"macos": run("sw_vers", "-productVersion"),
              "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
              "trials": results}
    (work/"results.json").write_text(json.dumps(report,indent=2)+"\n")


if __name__ == "__main__":
    main()
