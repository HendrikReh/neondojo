#!/usr/bin/env python3
"""Measure a supplied XG archive in the release GPUI reviewer on macOS."""
import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import random
import re
import sqlite3
import statistics
import subprocess
import sys
import time
from urllib.parse import quote

from compare_decision_review import ROOT, require, run

ENGINES = ("SQLite", "PostgreSQL")
PAGE_SIZE = 25
OPERATIONS = ("browse", "next_page", "filename_search", "player_search", "open")


class Libraries:
    def __init__(self, directory, pg):
        self.directory = directory.resolve()
        self.pg = pg.resolve()
        self.socket = self.directory / "socket"
        self.data = self.directory / "pgdata"
        self.sqlite = self.directory / "library.sqlite3"
        self.url = f"postgresql://review@localhost/review?host={quote(str(self.socket), safe='')}"

    def initialize(self):
        self.directory.mkdir(mode=0o700, exist_ok=False)
        self.socket.mkdir(mode=0o700)
        run(self.pg/"initdb", "-D", self.data, "-U", "review", "--auth-local=trust",
            "--auth-host=reject", "--locale=C", "--encoding=UTF8")
        with (self.data/"postgresql.conf").open("a") as conf:
            socket_setting = str(self.socket).replace("'", "''")
            conf.write(f"\nlisten_addresses = ''\nunix_socket_directories = '{socket_setting}'\n"
                       "synchronous_commit = on\nfsync = on\nwal_sync_method = fsync_writethrough\n")

    @contextmanager
    def server(self):
        run(self.pg/"pg_ctl", "-D", self.data, "-l", self.directory/"postgres.log", "-w", "start")
        try:
            yield
        finally:
            run(self.pg/"pg_ctl", "-D", self.data, "-m", "fast", "-w", "stop")

    def storage(self, engine):
        return self.sqlite if engine == "SQLite" else "--postgres-review"

    def psql(self, query):
        return run(self.pg/"psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                   "-h", self.socket, "-U", "review", "-d", "review", "-c", query)


def events(log):
    return [dict(re.findall(r'(\w+)="?([-\w]+)"?', line))
            for line in log.splitlines() if "elapsed_us=" in line]


def seed(libraries, app, folder):
    run(libraries.pg/"createdb", "-h", libraries.socket, "-U", "review", "review")
    for engine in ENGINES:
        args = ["--sqlite-library", libraries.sqlite] if engine == "SQLite" else ["--postgres-review"]
        path = libraries.directory/f"seed-{engine}.log"
        env = dict(os.environ, DATABASE_URL=libraries.url, RUST_LOG="neondojo_desktop=info", NO_COLOR="1")
        with path.open("w") as log:
            process = subprocess.Popen([app, *args, folder], stdout=log, stderr=subprocess.STDOUT, env=env)
            try:
                deadline = time.monotonic() + 300
                while time.monotonic() < deadline and process.poll() is None:
                    trace = events(path.read_text())
                    if any(event["operation"] == "search" for event in trace):
                        imported, = [event for event in trace if event["operation"] == "folder_import"]
                        print(engine, {k: imported[k] for k in ("imported", "duplicates", "failed")}, flush=True)
                        break
                    time.sleep(0.25)
                else:
                    raise RuntimeError(f"Folder import did not complete. See {path}")
            finally:
                if process.poll() is None:
                    process.terminate()
                    process.wait(timeout=10)


def inventory(libraries):
    with sqlite3.connect(f"{libraries.sqlite.as_uri()}?mode=ro", uri=True) as db:
        sqlite = db.execute(
            "SELECT filename,white,black,decision_count,lower(hex(hash)),"
            "json_extract(d.position,'$.position_id'),json_extract(d.position,'$.gnubg_match_id'),lower(hex(d.id)) "
            "FROM matches m JOIN decisions d ON d.match_id=m.id AND d.ordinal=0 ORDER BY m.rowid DESC"
        ).fetchall()
        require(db.execute("PRAGMA quick_check").fetchone() == ("ok",), "SQLite quick check")
        require(db.execute("PRAGMA foreign_key_check").fetchall() == [], "SQLite foreign keys")
    postgres = json.loads(libraries.psql(
        "SELECT json_agg(json_build_array(m.filename,m.white,m.black,m.position_count,m.sha256,"
        "p.position_id,p.gnubg_match_id,p.id) ORDER BY m.match_no DESC) "
        "FROM matches m JOIN positions p ON p.match_uuid=m.id AND p.ordinal=0"
    ))
    require(len(sqlite) >= 2*PAGE_SIZE and [list(row[:-1]) for row in sqlite] == [row[:-1] for row in postgres],
            "The engines must have the same ordered library, source hashes and first positions")
    return [(*s[:-1], {ENGINES[0]: s[-1], ENGINES[1]: p[-1].replace("-", "")})
            for s, p in zip(sqlite, postgres)]


def workload(rows, rounds):
    # Avoid locale-dependent case folding when comparing the C-locale test server with SQLite.
    def matching_rows(query):
        return [row for row in rows if query in " ".join((row[1], row[2], row[0])).lower()]

    ascii_names = Counter(word for row in rows for word in {
        token.lower() for token in re.findall(r"\b[A-Za-z]{4,}\b", row[1] + " " + row[2], flags=re.ASCII)
    })
    players = [(query, matching_rows(query)) for query in sorted(ascii_names) if ascii_names[query] >= 3]
    players = [(query, hits) for query, hits in players if len(hits) >= 3]
    require(players, "The library needs recurring player names for this workload")
    names = [(row[0].lower(), [row[0]]) for row in rows if row[0].isascii() and
             3 <= len(row[0]) <= 200 and len(matching_rows(row[0].lower())) == 1]
    require(names, "The library needs selective filename searches")
    rng = random.Random(20261202)
    rng.shuffle(names)
    rng.shuffle(players)
    browse = [row[0] for row in rows[:2*PAGE_SIZE]]
    cases = []
    for index in range(rounds):
        filename, filename_hits = names[index % len(names)]
        player, player_hits = players[index % len(players)]
        target = player_hits[0]
        cases.append({
            "filename_query": filename,
            "filename_hits": filename_hits,
            "player_query": player,
            "player_hits": [row[0] for row in player_hits[:PAGE_SIZE]],
            "player_total": len(player_hits),
            "open_ids": f"GNUbg   {target[5]}:{target[6]}",
            "occurrences": target[7],
        })
    return browse, cases


def measure(libraries, driver, rows, blocks, per_block, warmups):
    browse, cases = workload(rows, blocks*per_block + warmups)
    warmup_cases, rounds = cases[:warmups], cases[warmups:]
    samples = []
    env = dict(os.environ, DATABASE_URL=libraries.url)
    for block in range(blocks):
        first = block*per_block
        measured = rounds[first:first+per_block]
        cases = warmup_cases + measured
        plan = libraries.directory/f"workload-{block+1}.json"
        plan.write_text(json.dumps({"browse": browse, "rounds": cases}))
        for engine in (ENGINES if block % 2 == 0 else ENGINES[::-1]):
            completed = subprocess.run([driver, "library-bench", libraries.storage(engine), plan],
                                       env=env, text=True, capture_output=True, timeout=45)
            log = libraries.directory/f"block-{block+1}-{engine}.log"
            log.write_text(completed.stdout + completed.stderr)
            require(completed.returncode == 0 and "Verified large match library in PID" in completed.stdout,
                    f"GPUI benchmark stopped. See {log}")
            trace = [e for e in events(completed.stdout) if e["operation"] in ("search", "match_open")]
            require(len(trace) == len(cases)*6, f"Unexpected operation count. See {log}")
            for index in range(warmups, len(cases)):
                _, browse_event, next_event, filename, player, opened = trace[index*6:(index+1)*6]
                expected = [PAGE_SIZE, PAGE_SIZE, 1, len(cases[index]["player_hits"])]
                require([int(e["results"]) for e in (browse_event, next_event, filename, player)] == expected,
                        f"Unexpected search counts. See {log}")
                require(opened["operation"] == "match_open" and opened["ordinal"] == "0" and
                        opened["occurrence"].replace("-", "") == cases[index]["occurrences"][engine],
                        f"Unexpected match open. See {log}")
                timings = [int(e["elapsed_us"])/1000 for e in (browse_event, next_event, filename, player, opened)]
                samples.append(dict(zip(OPERATIONS, timings), engine=engine, block=block+1,
                                    round=first+index-warmups+1, player_hits=cases[index]["player_total"]))
            print(f"Block {block+1} {engine} verified {per_block} measured cycles", flush=True)
    stats = {}
    for engine in ENGINES:
        stats[engine] = {}
        for op in OPERATIONS:
            values = sorted(sample[op] for sample in samples if sample["engine"] == engine)
            stats[engine][op] = {"p50_ms": statistics.median(values),
                                 "p95_ms": values[math.ceil(0.95*len(values))-1]}
    report = {
        "macos": run("sw_vers", "-productVersion"), "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
        "postgres": run(libraries.pg/"postgres", "--version"),
        "sqlite": re.search(r"Review SQLite runtime ([0-9.]+)", completed.stdout)[1],
        "matches": len(rows), "checker_decisions": sum(row[3] for row in rows),
        "corpus_sha256": hashlib.sha256("".join(sorted(row[4] for row in rows)).encode()).hexdigest(),
        "blocks": blocks, "samples_per_engine": blocks*per_block, "warmups_per_block": warmups,
        "distinct_filename_queries": len({case["filename_query"] for case in rounds}),
        "distinct_player_queries": len({case["player_query"] for case in rounds}),
        "distinct_opened_matches": len({case["player_hits"][0] for case in rounds}),
        "stats": stats,
    }
    (libraries.directory/"results.json").write_text(json.dumps({**report, "samples": samples}, indent=2) + "\n")
    print(json.dumps(report, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", required=True, type=Path)
    parser.add_argument("--pg-bin", required=True, type=Path)
    parser.add_argument("--xg-folder", type=Path, help="populate fresh paired libraries via GPUI")
    parser.add_argument("--seed-only", action="store_true")
    parser.add_argument("--blocks", type=int, default=6)
    parser.add_argument("--per-block", type=int, default=20)
    parser.add_argument("--warmups", type=int, default=3)
    parser.add_argument("--driver", type=Path, default=ROOT/"target/local-desktop/release/examples/decision_review_smoke")
    parser.add_argument("--app", type=Path, default=ROOT/"target/local-desktop/NeonDojo Standalone.app/Contents/MacOS/neondojo-desktop")
    args = parser.parse_args()
    require(sys.platform == "darwin" and args.blocks > 0 and args.per_block > 0 and
            0 <= args.warmups <= args.blocks*args.per_block, "Use a Mac and positive sample counts")
    libraries = Libraries(args.work_dir, args.pg_bin)
    if args.xg_folder:
        require(args.xg_folder.is_dir(), "Choose an XG folder")
        libraries.initialize()
    with libraries.server():
        if args.xg_folder:
            seed(libraries, args.app, args.xg_folder)
            libraries.psql("VACUUM (ANALYZE)")
            with sqlite3.connect(libraries.sqlite) as db:
                busy, _, _ = db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()
                require(busy == 0, "SQLite benchmark library checkpoint did not finish")
        rows = inventory(libraries)
        print(f"Verified the same {len(rows)} matches and {sum(row[3] for row in rows)} checker decisions", flush=True)
        if not args.seed_only:
            measure(libraries, args.driver, rows, args.blocks, args.per_block, args.warmups)


if __name__ == "__main__":
    main()
