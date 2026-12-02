#!/usr/bin/env python3
"""Exercise the GPUI folder importer, filename/player searches, and match opening on one Mac."""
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
import sys
from urllib.parse import quote

from compare_decision_review import ROOT, require, run


def prepare_folder(directory):
    folder = directory / "matches"
    nested = folder / "zz-Nested"
    nested.mkdir(parents=True)
    fixtures = ROOT / "backend/tests/fixtures"
    for filename, destination in (
        ("WC2014.xg", folder / "WC2014.xg"),
        ("WC2014.xg", nested / "WC2014-copy.xg"),
        ("xg-rollout.xg", nested / "xg-rollout.XG"),
    ):
        shutil.copyfile(fixtures / filename, destination)
    (nested / "invalid.xg").write_bytes(b"Invalid XG for error reporting\n")
    (nested / "readme.txt").write_text("Folder import fixture\n")
    (nested / ".hidden.xg").write_bytes(b"Hidden files are ignored\n")
    return folder


def run_review(driver, storage, folder, env, log):
    completed = subprocess.run(
        [driver, "library", storage, folder], env=env, text=True, capture_output=True, timeout=45
    )
    log.write_text(completed.stdout + completed.stderr)
    require(completed.returncode == 0 and "Verified match library in PID" in completed.stdout,
            f"Native library workflow failed. See {log}")
    events = [dict(re.findall(r'(\w+)="?([-\w]+)"?', line))
              for line in completed.stdout.splitlines() if "elapsed_us=" in line]
    searches = [event for event in events if event["operation"] == "search"]
    require([event["results"] for event in searches] == ["2", "1", "1"], "Browse/search parity")
    imported, = [event for event in events if event["operation"] == "folder_import"]
    opened, = [event for event in events if event["operation"] == "match_open"]
    require((opened["ordinal"], opened["game"], opened["source_event"]) == ("0", "1", "1"),
            "Expected the first WC2014 decision")
    sample = {"import_ms": int(imported["elapsed_us"])/1000,
              "open_ms": int(opened["elapsed_us"])/1000}
    for operation, event in zip(("browse", "filename_search", "player_search"), searches):
        sample[operation + "_ms"] = int(event["elapsed_us"])/1000
    return sample, re.search(r"Review SQLite runtime ([0-9.]+)", completed.stdout)[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--pg-bin", required=True, type=Path)
    parser.add_argument("--driver", type=Path,
                        default=ROOT / "target/local-desktop/release/examples/decision_review_smoke")
    parser.add_argument("--pairs", type=int, default=10)
    options = parser.parse_args()
    require(sys.platform == "darwin" and options.pairs > 0, "Use a Mac and at least one pair")
    directory = options.work_dir.resolve()
    directory.mkdir(mode=0o700, exist_ok=False)
    folder = prepare_folder(directory)
    pg = options.pg_bin.resolve()
    data = directory / "pgdata"
    socket = directory / "socket"
    socket.mkdir(mode=0o700)
    run(pg/"initdb", "-D", data, "-U", "review", "--auth-local=trust", "--auth-host=reject",
        "--locale=C", "--encoding=UTF8")
    with (data/"postgresql.conf").open("a") as conf:
        socket_setting = str(socket).replace("'", "''")
        conf.write(f"\nlisten_addresses = ''\nunix_socket_directories = '{socket_setting}'\n"
                   "synchronous_commit = on\nfsync = on\nwal_sync_method = fsync_writethrough\n")
    run(pg/"pg_ctl", "-D", data, "-l", directory/"postgres.log", "-w", "start")
    samples = []
    try:
        for index in range(options.pairs):
            name = f"library_{index + 1}"
            path = directory / f"{name}.sqlite3"
            run(pg/"createdb", "-h", socket, "-U", "review", name)
            url = f"postgresql://review@localhost/{name}?host={quote(str(socket), safe='')}"
            env = dict(os.environ, DATABASE_URL=url)
            engines = [("SQLite", path), ("PostgreSQL", "--postgres-review")]
            for engine, storage in (engines[::-1] if index % 2 else engines):
                sample, version = run_review(options.driver, storage, folder, env,
                                             directory / f"{name}-{engine}.log")
                samples.append(dict(sample, pair=index + 1, engine=engine))

            def psql(query):
                return run(pg/"psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                           "-h", socket, "-U", "review", "-d", name, "-c", query)
            with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
                rows = db.execute("SELECT filename,white,black,decision_count,lower(hex(hash)) "
                                  "FROM matches ORDER BY filename").fetchall()
                require(db.execute("PRAGMA integrity_check").fetchone() == ("ok",), "SQLite integrity")
            pg_rows = json.loads(psql("SELECT json_agg(json_build_array(filename,white,black,position_count,sha256) "
                                      "ORDER BY filename COLLATE \"C\") FROM matches"))
            require(len(rows) == 2 and list(map(list, rows)) == pg_rows, "Imported match metadata differs")
            if index == 0:
                plan = psql("EXPLAIN (ANALYZE, BUFFERS) SELECT id,filename,white,black,position_count,match_no "
                            "FROM matches WHERE database_id=(SELECT id FROM databases WHERE is_default) "
                            "AND format='xg' AND NOT collection_only AND position_count>0 "
                            "AND search_text LIKE '%mayfield%' ORDER BY match_no DESC LIMIT 26")
                (directory / "postgres-search-plan.txt").write_text(plan + "\n")
            print(f"Pair {index + 1} verified folder report, match metadata, two searches and match-open", flush=True)
    finally:
        run(pg/"pg_ctl", "-D", data, "-m", "fast", "-w", "stop")
    report = {"postgres": run(pg/"postgres", "--version"), "sqlite": version,
              "macos": run("sw_vers", "-productVersion"), "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
              "matches": [dict(zip(("filename", "white", "black", "decisions", "sha256"), row))
                          for row in rows], "samples": samples}
    for row in report["matches"]:
        source, = list(folder.rglob(row["filename"]))
        require(hashlib.sha256(source.read_bytes()).hexdigest() == row["sha256"], "Source checksum")
    (directory/"results.json").write_text(json.dumps(report, indent=2) + "\n")
    for engine in ("SQLite", "PostgreSQL"):
        subset = [sample for sample in samples if sample["engine"] == engine]
        print(engine, {key: round(statistics.median(sample[key] for sample in subset), 3)
                       for key in subset[0] if key.endswith("_ms")})


if __name__ == "__main__":
    main()
