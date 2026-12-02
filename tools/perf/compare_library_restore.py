#!/usr/bin/env python3
"""Exercise live backup and timed restore of the paired GPUI XG libraries."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import sqlite3
import statistics
import subprocess

from compare_decision_review import ROOT, require, run
from compare_large_match_library import ENGINES, Libraries, events


def copy_libraries(original, scratch):
    require(not (original/"pgdata/postmaster.pid").exists(), "Stop the source benchmark server first")
    require((original/"library.sqlite3-wal").stat().st_size == 0
            if (original/"library.sqlite3-wal").exists() else True, "Checkpoint the source SQLite library first")
    scratch.directory.mkdir(mode=0o700, exist_ok=False)
    scratch.socket.mkdir(mode=0o700)
    shutil.copyfile(original/"library.sqlite3", scratch.sqlite)
    shutil.copytree(original/"pgdata", scratch.data)
    with (scratch.data/"postgresql.conf").open("a") as conf:
        socket = str(scratch.socket).replace("'", "''")
        conf.write(f"\nunix_socket_directories = '{socket}'\n")


def note_targets(path):
    with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
        records = db.execute("""
            SELECT e.kind, json_extract(e.data,'$.position_id'), json_extract(e.data,'$.gnubg_match_id')
            FROM match_moves e JOIN decisions d ON d.match_id=e.match_uuid AND d.ordinal=0
            WHERE e.match_uuid=(SELECT id FROM matches ORDER BY rowid DESC LIMIT 1)
              AND (e.position_uuid=d.id OR e.kind='cube')
            ORDER BY e.game_no,e.move_no LIMIT 2
        """).fetchall()
    require([row[0] for row in records] == ["checker", "cube"], "Expected checker and cube targets")
    return {f"{kind}_ids": f"GNUbg   {position}:{match}" for kind, position, match in records}


def review(libraries, driver, phase, engine, database, path, plan):
    env = dict(os.environ, DATABASE_URL=libraries.url.replace("/review?", f"/{database}?"))
    storage = path if engine == "SQLite" else "--postgres-review"
    log = libraries.directory/f"{database}-{engine}-{phase}.log"
    result = subprocess.run([driver, f"recovery-{phase}", storage, plan], env=env, text=True,
                            capture_output=True, timeout=60)
    log.write_text(result.stdout + result.stderr)
    require(result.returncode == 0 and "Verified backup and restore in PID" in result.stdout,
            f"GPUI {phase} failed. See {log}")
    return result.stdout


def sqlite_manifest(path):
    with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
        hashes = sorted(hashlib.sha256(source).hexdigest() for source, in db.execute("SELECT original FROM matches"))
        counts = db.execute("""
            SELECT (SELECT count(*) FROM decisions), (SELECT count(*) FROM match_moves),
                   (SELECT count(*) FROM imported_analyses)
        """).fetchone()
        notes = db.execute("""
            SELECT 'checker',comment,version FROM decisions WHERE version>0
            UNION ALL SELECT 'cube',comment,version FROM cube_notes
        """).fetchall()
        require(db.execute("PRAGMA foreign_key_check").fetchall() == [], "Restored SQLite foreign keys")
    return hashes, list(counts), list(map(list, sorted(notes)))


def pg_manifest(libraries, database):
    return tuple(json.loads(run(
        libraries.pg/"psql", "-XAt", "-v", "ON_ERROR_STOP=1",
        "-h", libraries.socket, "-U", "review", "-d", database, "-c", """
        SELECT json_build_array(
            (SELECT json_agg(hash ORDER BY hash) FROM (SELECT encode(sha256(original),'hex') AS hash FROM matches) m),
            json_build_array((SELECT count(*) FROM positions),(SELECT count(*) FROM match_moves),
                             (SELECT count(*) FROM imported_analyses)),
            (SELECT json_agg(json_build_array(kind,comment,version) ORDER BY kind,comment)
             FROM (SELECT CASE WHEN position_uuid IS NOT NULL THEN 'checker' ELSE 'cube' END AS kind,
                          comment,version
                   FROM annotations WHERE position_uuid IS NOT NULL OR move_uuid IS NOT NULL) notes)
        )
        """,
    )))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-run", required=True, type=Path, help="stopped library archive benchmark directory")
    parser.add_argument("--live-import", required=True, type=Path)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--pg-bin", required=True, type=Path)
    parser.add_argument("--pairs", type=int, default=5)
    parser.add_argument("--driver", type=Path,
                        default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    args = parser.parse_args()
    require(args.live_import.is_dir() and args.pairs > 0, "Provide a live import folder and positive pair count")
    libraries = Libraries(args.work_dir, args.pg_bin)
    copy_libraries(args.source_run, libraries)
    targets = note_targets(libraries.sqlite)
    backups = {engine: libraries.directory / f"snapshot-{engine}{suffix}"
               for engine, suffix in zip(ENGINES, (".neondojo-sqlite", ".neondojo-backup"))}
    plans = {}
    base_hashes, _, _ = sqlite_manifest(libraries.sqlite)
    backup_stats = {}
    samples = []
    manifests = {}
    with libraries.server():
        for engine in ENGINES:
            plan = libraries.directory/f"{engine}-plan.json"
            plan.write_text(json.dumps(dict(targets, path=str(backups[engine]), folder=str(args.live_import.resolve()))))
            plans[engine] = plan
            output = review(libraries, args.driver, "backup", engine, "review", libraries.sqlite, plan)
            trace = events(output)
            folder, = [e for e in trace if e["operation"] == "folder_import"]
            backup, = [e for e in trace if e["operation"] == "backup"]
            require(int(folder["imported"]) > 0 and folder["failed"] == "0", f"{engine} folder import")
            if engine == "SQLite":
                pin = re.search(r"SQLite backup snapshot pinned matches=(\d+)", output)
                require(pin and int(pin[1]) == len(base_hashes), "Expected SQLite backup to contain the 112 starting matches")
                before_completion = output[pin.end():output.index('operation="backup"')]
                require("Folder match committed" in before_completion, "Expected an import commit during live SQLite backup")
            backup_stats[engine] = {
                "backup_ms": int(backup["elapsed_us"])/1000,
                "backup_bytes": backups[engine].stat().st_size,
                "imported": int(folder["imported"]),
            }
            print(f"{engine} live backup and folder import verified", flush=True)

        for index in range(args.pairs):
            name = f"restored_{index+1}"
            path = libraries.directory/f"{name}.sqlite3"
            run(libraries.pg/"createdb", "-h", libraries.socket, "-U", "review", name)
            for engine in (ENGINES if index % 2 == 0 else ENGINES[::-1]):
                output = review(libraries, args.driver, "restore", engine, name, path, plans[engine])
                event, = [e for e in events(output) if e["operation"] == "restore"]
                reopened = review(libraries, args.driver, "reopen", engine, name, path, plans[engine])
                saved, = [e for e in events(reopened) if e["operation"] == "reopen"]
                require((event["kind"],event["version"],event["occurrence"]) ==
                        ("cube","1",saved["occurrence"]), f"{engine} resume identity")
                pid = lambda log: re.search(r"Verified backup and restore in PID (\d+)", log)[1]
                require(pid(output) != pid(reopened), "Restart must use a fresh process")
                samples.append(dict(engine=engine,pair=index+1,restore_ms=int(event["elapsed_us"])/1000))
                if engine == "SQLite":
                    generation = path.with_suffix(".sqlite3.current").read_text().splitlines()[0]
                    active = path.with_suffix(".sqlite3.generations")/generation/"library.sqlite3"
                    manifest = sqlite_manifest(active)
                    require(path.is_file(), "The previous SQLite generation was retained")
                else:
                    manifest = pg_manifest(libraries, name)
                require(manifest[0] == base_hashes and len(manifest[2]) == 2, f"{engine} sources and notes")
                manifests[engine] = manifest
            require(manifests["SQLite"] == manifests["PostgreSQL"], "Restored library parity")
            print(f"Pair {index+1} verified originals, catalogs and both notes after restart", flush=True)
    stats = {engine: dict(backup_stats[engine],
                          restore_p50_ms=statistics.median(s["restore_ms"] for s in samples if s["engine"]==engine))
             for engine in ENGINES}
    report = {
        "macos": run("sw_vers", "-productVersion"), "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
        "postgres": run(libraries.pg/"postgres", "--version"),
        "sqlite": re.search(r"Review SQLite runtime ([0-9.]+)", output)[1],
        "matches": len(base_hashes), "checker_decisions": manifests["SQLite"][1][0],
        "played_events": manifests["SQLite"][1][1], "analyses": manifests["SQLite"][1][2],
        "stats": stats, "samples": samples,
    }
    (libraries.directory/"results.json").write_text(json.dumps(report,indent=2)+"\n")
    print(json.dumps(report,indent=2))


if __name__ == "__main__":
    main()
