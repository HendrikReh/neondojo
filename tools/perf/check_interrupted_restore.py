#!/usr/bin/env python3
"""Kill the native reviewer at deterministic stages of a standalone restore."""
import argparse
from contextlib import closing
import hashlib
import json
from pathlib import Path
import re
import shutil
import signal
import sqlite3
import subprocess
import tempfile
import time
from uuid import UUID, uuid4

from compare_decision_review import ROOT, require, run
from compare_large_match_library import events
from compare_library_restore import sqlite_manifest

PHASES = ("copying", "staged", "before-publish", "after-publish", "synced")
PUBLISHED = {"after-publish", "synced"}
PREVIOUS_NOTES = {
    "checker_note": "Newer checker note in the previous library.",
    "cube_note": "Newer cube note in the previous library.",
}


def read_only(path):
    return sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro", uri=True)


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def prepare_previous(source, destination):
    with closing(read_only(source)) as incoming, closing(sqlite3.connect(destination)) as db:
        incoming.backup(db)
        require(db.execute("PRAGMA journal_mode=WAL").fetchone() == ("wal",), "Prepare WAL fixture")
        checker = db.execute("UPDATE decisions SET comment=?,version=version+1 WHERE version>0",
                             (PREVIOUS_NOTES["checker_note"],))
        cube = db.execute("UPDATE cube_notes SET comment=?,version=version+1",
                          (PREVIOUS_NOTES["cube_note"],))
        require(checker.rowcount == cube.rowcount == 1, "Previous test library needs both notes")
        db.commit()
        require(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0, "Previous fixture checkpoint")


def reopen_plan(path, archive):
    with closing(read_only(path)) as db:
        checker, = db.execute("""
            SELECT comment,version,json_extract(position,'$.position_id'),
                   json_extract(position,'$.gnubg_match_id'),hex(id)
            FROM decisions WHERE version>0
        """).fetchall()
        cube, = db.execute("""
            SELECT note.comment,note.version,json_extract(move.data,'$.position_id'),
                   json_extract(move.data,'$.gnubg_match_id'),hex(move.id)
            FROM resume JOIN match_moves move ON move.id=resume.move_id
                        JOIN cube_notes note ON note.move_id=move.id
        """).fetchall()
    plan = {"path": str(archive)}
    expected = {}
    for kind, note in (("checker", checker), ("cube", cube)):
        plan[f"{kind}_note"], version, position, match, occurrence = note
        plan[f"{kind}_ids"] = f"GNUbg   {position}:{match}"
        expected[kind] = (str(version), occurrence.lower())
    return plan, expected


def library_selection(root):
    selector = root.with_suffix(".sqlite3.current")
    if not selector.exists():
        return root, None
    paths = [root if token == "root" else
             root.with_suffix(".sqlite3.generations")/str(UUID(token))/"library.sqlite3"
             for token in selector.read_text().splitlines()]
    require(len(paths) in (1, 2), "Invalid standalone library selector")
    return paths[0], paths[1] if len(paths) == 2 else None


def previous_generation(root, template, layout):
    if layout == "root":
        shutil.copyfile(template, root)
        return root
    identifier = uuid4()
    path = root.with_suffix(".sqlite3.generations")/str(identifier)/"library.sqlite3"
    path.parent.mkdir(parents=True)
    shutil.copyfile(template, path)
    root.with_suffix(".sqlite3.current").write_text(str(identifier))
    return path


def interrupt(command, phase, log):
    with log.open("w") as stream:
        process = subprocess.Popen([*command, phase], stdout=stream, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 30
            while process.poll() is None and time.monotonic() < deadline:
                if f"Restore paused at {phase}" in log.read_text():
                    break
                time.sleep(0.01)
            else:
                raise RuntimeError(f"Native app did not pause at {phase}. See {log}")
        finally:
            if process.poll() is None:
                process.kill()
            process.wait(timeout=10)
        require(process.returncode == -signal.SIGKILL, "The restore process must die by SIGKILL")
    trace = log.read_text()
    require('operation="restore"' not in trace, "Restore reached app acknowledgement before interruption")
    if phase == "copying":
        pages = re.search(r"remaining_pages=(\d+)", trace)
        require(pages and int(pages[1]) > 0, "The staging copy must still have pages left")
        return int(pages[1])
    return None


def verify_reopen(driver, root, plan, expected, log):
    child = subprocess.run([driver, "recovery-reopen", root, plan], text=True, capture_output=True,
                           timeout=40)
    log.write_text(child.stdout + child.stderr)
    require(child.returncode == 0 and "Verified backup and restore in PID" in child.stdout,
            f"Fresh native process did not recover both notes. See {log}")
    trace = [e for e in events(child.stdout) if e["operation"] in ("reopen", "select")]
    require([(e["kind"], e["operation"]) for e in trace] == [("cube", "reopen"), ("checker", "select")],
            "Unexpected reopened decisions")
    for event in trace:
        require((event["version"], event["occurrence"].replace("-", "")) == expected[event["kind"]],
                "Restored note revision or occurrence differs")


def upgrade_previous_fixture(driver, template, plan, expected, work):
    # Apply startup migrations before using the database as a byte-for-byte baseline.
    verify_reopen(driver, template, plan, expected, work/"prepare-previous.log")
    with closing(sqlite3.connect(template)) as db:
        require(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0,
                "Could not checkpoint the migrated previous test library")


def scenario(args, work, template, plans, expected, manifests, layout, phase, attempt):
    label = f"{layout}-{phase}-{attempt}"
    with tempfile.TemporaryDirectory(prefix=label+"-", dir=work) as directory:
        root = Path(directory)/"library.sqlite3"
        previous = previous_generation(root, template, layout)
        before = digest(previous)
        remaining = interrupt([args.driver, "recovery-restore", root, plans["snapshot"]],
                              phase, work/f"{label}-killed.log")
        active, retained = library_selection(root)
        state = "snapshot" if phase in PUBLISHED else "previous"
        require(active.is_file() and (active != previous) == (state == "snapshot"),
                f"Wrong selector state after {label}")
        generations = root.with_suffix(".sqlite3.generations")
        marker, = list((generations/".staging").iterdir())
        candidate = generations/str(UUID(marker.name))/"library.sqlite3"
        require(candidate.parent.is_dir(), "Restore did not create its staging directory")
        require((candidate == active) == (state == "snapshot"), "Unexpected staging ownership")
        if state == "snapshot":
            require(retained == previous, "Activation did not record the previous library")
        verify_reopen(args.driver, root, plans[state], expected[state], work/f"{label}-reopen.log")
        require(library_selection(root) == (active, retained), "Restart changed the selection")
        with closing(read_only(active)) as db:
            require(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "Active library integrity")
        require(sqlite_manifest(active) == manifests[state], "Active library differs from its expected manifest")
        require(digest(previous) == before == digest(template), "Previous library bytes changed")
        if active != previous:
            require(sqlite_manifest(previous) == manifests["previous"], "Previous library data changed")
        require(not marker.exists(), "Restart left the restore staging marker")
        require(candidate.parent.exists() == (state == "snapshot"),
                "Restart failed to reap the abandoned copy or removed the active snapshot")
        print(f"{label} opens {state}, verifies both notes and preserves the previous library", flush=True)
        return {
            "previous_layout": layout,
            "phase": phase,
            "attempt": attempt,
            "restart_opened": state,
            "matches": len(manifests[state][0]),
            "checker_revision": int(expected[state]["checker"][0]),
            "cube_revision": int(expected[state]["cube"][0]),
            "previous_sha256_matches": True,
            "abandoned_stage_removed": state == "previous",
            "staging_marker_removed": True,
            "remaining_copy_pages": remaining,
        }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archive", required=True, type=Path, help="standalone backup with both test notes")
    parser.add_argument("--previous", required=True, type=Path, help="stopped library with both notes and newer imports")
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--repeats", type=int, default=2)
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    require(args.repeats > 0, "Use a positive repeat count")
    archive, previous = args.archive.resolve(), args.previous.resolve()
    work = args.work_dir.resolve()
    work.mkdir(mode=0o700, exist_ok=False)
    template = work/"previous-template.sqlite3"
    prepare_previous(previous, template)
    archive_hash = digest(archive)
    plans, expected, manifests = {}, {}, {}
    for state, path in (("snapshot", archive), ("previous", template)):
        payload, expected[state] = reopen_plan(path, archive)
        plans[state] = work/f"{state}-plan.json"
        plans[state].write_text(json.dumps(payload))
        manifests[state] = sqlite_manifest(path)
    require(set(manifests["snapshot"][0]) < set(manifests["previous"][0]),
            "The previous library must contain extra imports beyond the backup")
    require(all(expected["snapshot"][kind][0] != expected["previous"][kind][0]
                for kind in ("checker", "cube")), "The note revisions must distinguish both libraries")
    upgrade_previous_fixture(args.driver, template, plans["previous"], expected["previous"], work)
    require(sqlite_manifest(template) == manifests["previous"], "Previous fixture changed during migration")
    results = [scenario(args, work, template, plans, expected, manifests, layout, phase, attempt)
               for layout in ("root", "generation")
               for phase in PHASES
               for attempt in range(1, args.repeats+1)]
    require(digest(archive) == archive_hash, "Restore altered the input backup")
    runtime = re.search(r"Review SQLite runtime ([0-9.]+)", (work/"root-copying-1-reopen.log").read_text())
    report = {
        "macos": run("sw_vers", "-productVersion"),
        "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
        "sqlite": runtime[1],
        "backup_matches": len(manifests["snapshot"][0]),
        "previous_matches": len(manifests["previous"][0]),
        "archive_sha256_matches": True,
        "trials": results,
    }
    (work/"results.json").write_text(json.dumps(report, indent=2)+"\n")
    print(f"Verified all {len(results)} interrupted restores", flush=True)


if __name__ == "__main__":
    main()
