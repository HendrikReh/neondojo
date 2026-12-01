"""Measure overlapping foreground requests and verify every live backup in a private cluster."""
import argparse
import csv
import hashlib
import json
import math
import shutil
import sqlite3
import statistics
import subprocess
import tempfile
from datetime import datetime, timezone
from collections import defaultdict
from contextlib import closing
from pathlib import Path

import psycopg

from compare_storage import check, host_environment, private_server

ENGINES = ("sqlite-single", "postgres")
MODES = ("idle", "import", "backup", "both")
PHASES = ["queue_ns", "begin_ns", "statement_ns", "commit_ns"]
COLUMNS = ["block", "engine", "mode", "op", "start_ns", "end_ns", *PHASES]
SCHEMA = [
    "CREATE TABLE match_record(id integer PRIMARY KEY, sgf text NOT NULL)",
    """CREATE TABLE decision(match_key integer REFERENCES match_record(id),ordinal integer,
       board text NOT NULL, context text NOT NULL, payload text NOT NULL, PRIMARY KEY(match_key,ordinal))""",
    "CREATE INDEX position_context ON decision(board,context,match_key,ordinal)",
    """CREATE TABLE note(id integer PRIMARY KEY, match_key integer REFERENCES match_record(id),
       revision integer NOT NULL, body text NOT NULL)""",
]


def connection(root, engine, name):
    if engine == "postgres":
        return psycopg.connect(host=str(root), port=5432, user="probe", dbname=name, autocommit=True)
    return sqlite3.connect(root / f"{name}.sqlite", isolation_level=None)


def verify(db, fixture, seed, limit):
    _, template, expected = fixture
    matches = db.execute("SELECT id,sgf FROM match_record ORDER BY id").fetchall()
    n = len(matches)
    check(seed <= n <= limit, "match count out of range")
    for seq, (key, sgf) in enumerate(matches, start=1):
        check(key == seq and sgf == template.replace("EV[Storage trial 1]", f"EV[Storage trial {seq}]"),
              "match sequence or source changed")
    groups = db.execute("""SELECT ordinal,board,context,payload,count(*) FROM decision
        GROUP BY ordinal,board,context,payload ORDER BY ordinal""").fetchall()
    check(len(groups) == 460, "position variety")
    for seq, (i, board, context, payload, copies) in enumerate(groups):
        check(i == seq and json.loads(payload) == expected[i] and [board, context] == expected[i][3:5]
              and copies == n, "incomplete match or altered decision")
    notes = db.execute("SELECT id,match_key,revision,body FROM note").fetchall()
    check(len(notes) == 1, "note count")
    key, match_key, rev, body = notes[0]
    check((key, match_key, body) == (1, 1, f"Study note {rev}"), "note body/revision")
    return n, rev


def summarize(rows, mode, metrics):
    windows = {r["op"]: (int(r["start_ns"]), int(r["end_ns"])) for r in rows
               if r["op"] in ("import", "backup", "idle")}
    required = ("import", "backup") if mode in ("both", "midpoint") else (mode,)
    start = max(windows[k][0] for k in required)
    end = min(windows[k][1] for k in required)
    check(end > start, "no overlap")
    counts = defaultdict(int)
    for r in rows:
        op = r["op"]
        if op not in ("browse", "save"):
            continue
        begin, finish = int(r["start_ns"]), int(r["end_ns"])
        total = finish - begin
        check(total > 0, "invalid response time")
        if op == "save":
            check(0 < sum(int(r[k]) for k in PHASES) <= total, "invalid phase times")
        if start <= begin < end:
            counts[op] += 1
            key = (r["engine"], mode, op)
            metrics[key + ("total",)].append(total)
            if op == "save":
                for k in PHASES:
                    metrics[key + (k[:-3],)].append(int(r[k]))
    check(counts["browse"] > 0 and counts["save"] > 0, "no foreground observations in window")
    return windows, counts


def driver(args, root, engine, mode):
    return subprocess.check_output([args.binary, "load", root, engine, mode, args.fixture,
                                    args.pg_bin, str(args.seed), str(args.count)], text=True, timeout=180)


def trial(root, args, admin, fixture, block, engine, mode, raw, metrics):
    pg = engine == "postgres"
    if pg:
        admin.execute("CREATE DATABASE trial TEMPLATE seed")
    else:
        shutil.copyfile(root / "seed.sqlite", root / "trial.sqlite")
    lines = driver(args, root, engine, mode)
    rows = [dict(zip(COLUMNS, [block, engine, mode, *line], strict=True)) for line in csv.reader(lines.splitlines())]
    windows, active = summarize(rows, mode, metrics)
    raw.writerows(rows)
    limit = args.seed + (args.count if "import" in windows else 0)
    with closing(connection(root, engine, "trial")) as db:
        state = verify(db, fixture, args.seed, limit)
    check(state == (limit, sum(r["op"] == "save" for r in rows)), "lost source writes")
    report = dict(block=block, engine=engine, mode=mode, windows_ns=windows,
                  foreground_count=dict(active), final_matches_revision=state)
    if "backup" in windows:
        archive = root / ("snapshot.dump" if pg else "snapshot.sqlite")
        report["backup_bytes"] = archive.stat().st_size
        if pg:
            admin.execute("CREATE DATABASE restored TEMPLATE template0")
            subprocess.run([args.pg_bin / "pg_restore", "-h", root, "-p", "5432", "-U", "probe",
                            "--single-transaction", "-d", "restored", archive], check=True)
        else:
            with closing(sqlite3.connect(archive)) as source, closing(connection(root, engine, "restored")) as dest:
                source.backup(dest)
        with closing(connection(root, engine, "restored")) as db:
            if not pg:
                check(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity")
                check(not db.execute("PRAGMA foreign_key_check").fetchall(), "SQLite references")
            n, rev = verify(db, fixture, args.seed, limit)
        submitted_at_snapshot = sum(r["op"] == "save" and int(r["start_ns"]) <= windows["backup"][0] for r in rows)
        check(0 < rev <= submitted_at_snapshot <= state[1], "snapshot note outside live revisions")
        if mode in ("both", "midpoint"):
            threshold = args.count // 2 if mode == "midpoint" else 1
            check(args.seed + threshold <= n < limit, "snapshot missed the import")
        report["restored_matches_revision"] = (n, rev)
        archive.unlink()
        if pg:
            admin.execute("DROP DATABASE restored")
        else:
            (root / "restored.sqlite").unlink()
    if pg:
        admin.execute("DROP DATABASE trial")
    else:
        (root / "trial.sqlite").unlink()
    print(block, engine, mode, dict(active), flush=True)
    return report


def run(root, args):
    env = host_environment(root)
    env.update(seed=args.seed, imported=args.count, blocks=args.blocks, midpoint=args.midpoint,
               started_utc=datetime.now(timezone.utc).isoformat(),
               driver_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
               parser_sha256=hashlib.sha256(args.fixture.read_bytes()).hexdigest())
    fixture = json.loads(subprocess.check_output([args.fixture, "1", "1"]))
    metrics = defaultdict(list)
    trials = []
    with private_server(root, args.pg_bin), closing(connection(root, "postgres", "postgres")) as admin:
        admin.execute("CREATE DATABASE seed")
        for engine in ENGINES:
            with closing(connection(root, engine, "seed")) as db:
                for sql in SCHEMA:
                    db.execute(sql)
            driver(args, root, engine, "seed")
            with closing(connection(root, engine, "seed")) as db:
                db.execute("INSERT INTO note VALUES(1,1,0,'Study note 0')")
                if engine == "sqlite-single":
                    check(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0, "seed checkpoint")
                check(verify(db, fixture, args.seed, args.seed) == (args.seed, 0), "seed state")
        with (args.out / "samples.csv").open("x") as f:
            raw = csv.DictWriter(f, fieldnames=COLUMNS)
            raw.writeheader()
            modes = ("midpoint",) if args.midpoint else MODES
            for block in range(args.blocks):
                for i in range(len(modes)):
                    mode = modes[(i + block) % len(modes)]
                    for engine in (ENGINES if (block + modes.index(mode)) % 2 == 0 else ENGINES[::-1]):
                        trials.append(trial(root, args, admin, fixture, block, engine, mode, raw, metrics))
                        f.flush()
                        (args.out / "trials.json").write_text(json.dumps(trials, indent=2) + "\n")
    (args.out / "environment.json").write_text(json.dumps(env, indent=2) + "\n")
    with (args.out / "summary.csv").open("x") as f:
        out = csv.writer(f)
        out.writerow(["engine", "mode", "operation", "phase", "n", "median_ms", "p95_ms", "max_ms"])
        for key, values in sorted(metrics.items()):
            v = sorted(x / 1e6 for x in values)
            out.writerow([*key, len(v), statistics.median(v), v[math.ceil(.95 * len(v)) - 1], v[-1]])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("binary", "fixture", "pg-bin", "out"):
        p.add_argument("--" + name, type=lambda s: Path(s).resolve(), required=True)
    p.add_argument("--seed", type=int, default=512)
    p.add_argument("--count", type=int, default=384)
    p.add_argument("--blocks", type=int, default=4)
    p.add_argument("--midpoint", action="store_true", help="only run paired backups starting halfway through import")
    args = p.parse_args()
    check(args.seed > 0 and args.count >= 2 and args.blocks > 0, "invalid dimensions")
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="nd-load-", dir="/private/tmp") as tmp:
        run(Path(tmp), args)
