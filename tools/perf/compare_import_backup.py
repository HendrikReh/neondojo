"""Measure overlapping foreground requests and verify every live backup in a private cluster."""
import argparse
import csv
import hashlib
import json
import math
import os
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

from trace_note_stalls import physical_writes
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


GROUP_WRITERS = ("sqlite-group", "sqlite-group-1k", "sqlite-group-grace")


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
        if op == "match":
            admitted, committed = int(r["start_ns"]), int(r["end_ns"])
            duration = committed - admitted
            check(windows["import"][0] <= admitted < committed <= windows["import"][1], "match outside import")
            check(sum(int(r[k]) for k in PHASES[1:]) == duration, "invalid writer hold")
            metrics[r["engine"], mode, "match", "hold"].append(duration)
            for phase in PHASES:
                metrics[r["engine"], mode, "match", phase[:-3]].append(int(r[phase]))
            continue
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
    env = None
    if args.io_probe and engine != "postgres" and mode != "seed":
        env = dict(os.environ, ND_TRACE_COMMIT_IO="1", DYLD_INSERT_LIBRARIES=str(args.io_probe))
    return subprocess.check_output([args.binary, "load", root, engine, mode, args.fixture,
                                    args.pg_bin, str(args.seed), str(args.count),
                                    *(["--trace"] if (args.trace_stalls or args.trace_managed or args.io_probe) and mode != "seed" else [])],
                                   text=True, timeout=180, env=env)


def trial(root, args, admin, fixture, block, engine, mode, raw, metrics):
    started = datetime.now(timezone.utc)
    pg = engine == "postgres"
    if pg:
        admin.execute("CREATE DATABASE trial TEMPLATE seed")
    else:
        seed_dir = root / "small-pages" if engine == "sqlite-group-1k" else root
        shutil.copyfile(seed_dir / "seed.sqlite", root / "trial.sqlite")
    lines = driver(args, root, engine, mode)
    rows = [dict(zip(COLUMNS, [block, engine, mode, *line], strict=True)) for line in csv.reader(lines.splitlines())]
    if engine in GROUP_WRITERS:
        for r in rows:
            if r["op"] == "save":
                r["durable_ns"] = int(r["start_ns"]) + sum(int(r[k]) for k in PHASES)
                check(r["durable_ns"] <= int(r["end_ns"]), "ack preceded group commit")
    windows, active = summarize(rows, mode, metrics)
    raw.writerows(rows)
    limit = args.seed + (args.count if "import" in windows else 0)
    with closing(connection(root, engine, "trial")) as db:
        state = verify(db, fixture, args.seed, limit)
        if (args.small_pages or args.group_soak) and not pg:
            page_size = db.execute("PRAGMA page_size").fetchone()[0]
            check(page_size == (1024 if engine == "sqlite-group-1k" else 4096), "wrong trial page size")
    check(state == (limit, sum(r["op"] == "save" for r in rows)), "lost source writes")
    report = dict(block=block, engine=engine, mode=mode, windows_ns=windows,
                  foreground_count=dict(active), final_matches_revision=state)
    if (args.small_pages or args.group_soak) and not pg:
        report["page_size"] = page_size
    if args.group_soak:
        report["started_utc"] = started.isoformat()
    if "import" in windows:
        check(sum(r["op"] == "match" for r in rows) == args.count, "missing match commits")
        lo, hi = windows["import"]
        report["matches_per_second"] = args.count * 1e9 / (hi - lo)
    if engine in ("sqlite-prepared", "sqlite-backpressure", "sqlite-managed", "sqlite-paced", *GROUP_WRITERS) and "import" in windows:
        path = root / "trial.checkpoints.json"
        report["checkpoints"] = json.loads(path.read_text())
        path.unlink()
    if (args.trace_stalls or args.trace_managed or args.io_probe) and not pg:
        wal = json.loads((root / "wal-trace.json").read_text())
        writes = sorted((r for r in rows if r["op"] in ("save", "match")), key=lambda r: int(r["end_ns"]))
        physical = physical_writes(writes)
        shared = []
        match_count = revision = 0
        check(len(physical) == len(wal["commits"]), "missing SQLite commit hook")
        for (end, members), commit in zip(physical, wal["commits"], strict=True):
            ops = sorted(r["op"] for r in members)
            check(len(ops) == 1 or (engine in GROUP_WRITERS and ops == ["match", "save"]),
                  "invalid physical commit members")
            match_count += "match" in ops
            revision += "save" in ops
            if len(ops) == 2:
                shared.append((args.seed + match_count, revision, commit["io"]["fullfsync"]["calls"]))
            starts = {end - int(r["commit_ns"]) for r in members}
            check(len(starts) == 1, "shared COMMIT has mismatched start times")
            check(starts.pop() <= commit["before_commit_ns"] <= commit["wal_hook_ns"]
                  <= commit["hook_exit_ns"] <= end, "commit hook outside transaction COMMIT")
            check((commit["inline_checkpoint_rc"] is not None) ==
                  (0 < wal["autocheckpoint_frames"] <= commit["frames"]), "incorrect fallback threshold")
            if args.io_probe:
                io = commit["io"]
                elapsed = commit["wal_hook_ns"] - commit["before_commit_ns"]
                check(sum(m["ns"] for m in io.values()) <= elapsed, "I/O exceeds native commit interval")
                check(sum(m["errors"] for m in io.values()) == 0, "macOS storage call failed")
                check(io["fullfsync"]["calls"] >= 1 and io["pwrite"]["bytes"] + io["write"]["bytes"] > 0,
                      "missing write or durable flush in committed WAL transaction")
        if engine in GROUP_WRITERS:
            report["shared_commits"] = shared
        passes = report.get("checkpoints")
        check(len(wal["checkpoints"]) == (len(passes["passive"]) + len(passes.get("recycle", [])) + 1 if passes else 0),
              "missing maintenance interval")
        dest = f"wal-{block}-{mode}-{engine}.json"
        shutil.move(root / "wal-trace.json", args.out / dest)
        report["wal_trace"] = dest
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
        for match_id, note_revision, _ in report.get("shared_commits", []):
            check((match_id <= n) == (note_revision <= rev), "snapshot split a shared transaction")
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
               import_only=args.import_only,
               started_utc=datetime.now(timezone.utc).isoformat(),
               driver_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
               parser_sha256=hashlib.sha256(args.fixture.read_bytes()).hexdigest())
    variants = ("sqlite-prepared", "postgres")
    if args.compare_writers:
        variants = ("sqlite-single", *variants)
    if args.trace_stalls:
        variants = ("sqlite-prepared", "sqlite-backpressure", "postgres")
    if args.trace_managed:
        variants = ("sqlite-prepared", "sqlite-managed", "postgres")
    if args.io_probe:
        variants = ("sqlite-prepared", "sqlite-group" if args.group_commit else "sqlite-paced", "postgres")
        env["probe_sha256"] = hashlib.sha256(args.io_probe.read_bytes()).hexdigest()
    if args.small_pages:
        variants = ("sqlite-group", "sqlite-group-1k", "postgres")
    if args.group_grace:
        variants = ("sqlite-group", "sqlite-group-grace", "postgres")
    if args.group_soak:
        variants = ("sqlite-group", "postgres")
    orders = [variants, variants[::-1]]
    if len(variants) == 3:
        # Rotate the first engine, then reverse direction for the next three blocks.
        forward = [variants[i:] + variants[:i] for i in range(3)]
        orders = forward + [order[::-1] for order in forward]
    env["variants"] = variants
    fixture = json.loads(subprocess.check_output([args.fixture, "1", "1"]))
    metrics = defaultdict(list)
    trials = []
    with private_server(root, args.pg_bin), closing(connection(root, "postgres", "postgres")) as admin:
        admin.execute("CREATE DATABASE seed")
        seeds = [(root, engine, None) for engine in ENGINES]
        if args.small_pages:
            small_seed = root / "small-pages"
            small_seed.mkdir()
            seeds.append((small_seed, "sqlite-single", 1024))
        for seed_dir, engine, page_size in seeds:
            with closing(connection(seed_dir, engine, "seed")) as db:
                if page_size:
                    db.execute(f"PRAGMA page_size={page_size}")
                for sql in SCHEMA:
                    db.execute(sql)
            driver(args, seed_dir, engine, "seed")
            with closing(connection(seed_dir, engine, "seed")) as db:
                db.execute("INSERT INTO note VALUES(1,1,0,'Study note 0')")
                if engine == "sqlite-single":
                    check(db.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()[0] == 0, "seed checkpoint")
                check(verify(db, fixture, args.seed, args.seed) == (args.seed, 0), "seed state")
        with (args.out / "samples.csv").open("x") as f:
            raw = csv.DictWriter(f, fieldnames=[*COLUMNS, "durable_ns"])
            raw.writeheader()
            modes = ("import", "midpoint") if args.io_probe else MODES
            if args.midpoint:
                modes = ("midpoint",)
            elif args.import_only:
                modes = ("import",)
            for block in range(args.blocks):
                for i in range(len(modes)):
                    mode = modes[(i + block) % len(modes)]
                    order = block + modes.index(mode)
                    for engine in orders[order % len(orders)]:
                        trials.append(trial(root, args, admin, fixture, block, engine, mode, raw, metrics))
                        f.flush()
                        (args.out / "trials.json").write_text(json.dumps(trials, indent=2) + "\n")
    env["finished_utc"] = datetime.now(timezone.utc).isoformat()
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
    modes = p.add_mutually_exclusive_group()
    modes.add_argument("--midpoint", action="store_true", help="only run backups starting halfway through import")
    modes.add_argument("--import-only", action="store_true", help="only run the import without backup")
    variants = p.add_mutually_exclusive_group()
    variants.add_argument("--trace-stalls", action="store_true",
                          help="trace commits and compare checkpoint backpressure, prepared SQLite and PostgreSQL")
    variants.add_argument("--trace-managed", action="store_true",
                          help="compare off-writer WAL recycling, prepared SQLite and PostgreSQL with tracing")
    variants.add_argument("--io-probe", type=lambda s: Path(s).resolve(),
                          help="trace macOS commit I/O and compare paced imports, prepared SQLite and PostgreSQL")
    variants.add_argument("--compare-writers", action="store_true",
                   help="compare the original and revised SQLite writer against native PostgreSQL")
    grouping = p.add_mutually_exclusive_group()
    grouping.add_argument("--group-soak", action="store_true", help="repeat only the immediate 4 KiB group writer and native PostgreSQL")
    grouping.add_argument("--group-grace", action="store_true", help="compare immediate dispatch and a 1 ms group-commit window")
    grouping.add_argument("--small-pages", action="store_true", help="compare 1 KiB and 4 KiB group writers with --io-probe")
    grouping.add_argument("--group-commit", action="store_true", help="compare shared note and match commits with --io-probe")
    args = p.parse_args()
    if (args.group_commit or args.small_pages or args.group_grace or args.group_soak) and not args.io_probe:
        p.error("group writer comparisons require --io-probe to verify physical flushes")
    check(args.seed > 0 and args.count >= 2 and args.blocks > 0, "invalid dimensions")
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="nd-load-", dir="/private/tmp") as tmp:
        run(Path(tmp), args)
