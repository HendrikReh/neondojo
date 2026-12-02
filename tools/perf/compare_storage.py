"""Small native PostgreSQL / SQLite screen. See the accompanying performance report."""
import argparse
import csv
import hashlib
import json
import math
import platform
import sqlite3
import statistics
import subprocess
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing, contextmanager
from pathlib import Path

import psycopg

ROWS = 20_000
BLOCKS = 6
SAMPLES = 120
NAMES = ("Müller", "Über", "Straße", "Jensen", "Ito")
CLOCK = time.perf_counter_ns


def check(condition, message):
    if not condition:
        raise RuntimeError(message)


def open_db(engine, root, sqlite_filename="library.sqlite"):
    if engine == "postgres":
        db = psycopg.connect(host=str(root), dbname="postgres", user="probe",
                             autocommit=True, prepare_threshold=0)
        db.execute("SET jit=off")
        return db
    db = sqlite3.connect(root / sqlite_filename, isolation_level=None)
    db.execute("PRAGMA journal_mode=WAL")
    db.execute("PRAGMA synchronous=FULL")
    db.execute("PRAGMA fullfsync=ON")
    db.execute("PRAGMA foreign_keys=ON")
    return db


def seed(db, engine):
    db.execute("CREATE TABLE occurrence(id INTEGER PRIMARY KEY, board TEXT NOT NULL, context TEXT NOT NULL, name TEXT NOT NULL, folded TEXT NOT NULL)")
    db.execute("CREATE INDEX occurrence_key ON occurrence(board,context)")
    db.execute("CREATE TABLE note(id INTEGER PRIMARY KEY, revision INTEGER NOT NULL)")
    db.execute("INSERT INTO note VALUES (1,0)")
    db.execute("CREATE TABLE event(block INTEGER, seq INTEGER, PRIMARY KEY(block,seq))")
    records = [(i, f"B{i % 401}", f"C{i // 401}", NAMES[i % 5], NAMES[i % 5].lower())
               for i in range(ROWS)]
    ph = "%s" if engine == "postgres" else "?"
    with closing(db.cursor()) as cursor:
        db.execute("BEGIN")
        cursor.executemany("INSERT INTO occurrence VALUES (" + ",".join([ph] * 5) + ")", records)
        db.execute("COMMIT")
    db.execute("ANALYZE")
    actual = db.execute("SELECT id,board,context,name,folded FROM occurrence ORDER BY id").fetchall()
    check(actual == records, "occurrence mismatch")
    if engine == "postgres":
        check(db.execute("SELECT count(*) FROM occurrence WHERE lower(name)<>folded").fetchone() == (0,),
              "PostgreSQL and fixture Unicode lowercase disagree")
    return hashlib.sha256(json.dumps(actual, ensure_ascii=False).encode()).hexdigest()


def cancel_check(db, engine):
    # A short timer interrupts an intentionally long read on the same connection.
    interrupt = db.cancel if engine == "postgres" else db.interrupt
    db.execute("BEGIN")
    with ThreadPoolExecutor(1) as pool:
        def cancel():
            time.sleep(.05)
            interrupt()
        future = pool.submit(cancel)
        try:
            db.execute("SELECT count(*) FROM occurrence a CROSS JOIN occurrence b CROSS JOIN occurrence c").fetchone()
        except (psycopg.errors.QueryCanceled, sqlite3.OperationalError) as error:
            if engine == "sqlite":
                check(error.sqlite_errorcode == sqlite3.SQLITE_INTERRUPT, str(error))
        else:
            raise RuntimeError("read completed before cancellation")
        future.result()
    db.execute("ROLLBACK")
    check(db.execute("UPDATE note SET revision=revision+1 RETURNING revision").fetchone() == (1,),
          "cancelled connection could not commit")


def checkpoint_writer(engine, root, block, start, samples):
    with closing(open_db(engine, root)) as writer:
        ph = "%s" if engine == "postgres" else "?"
        sql = f"INSERT INTO event VALUES ({ph},{ph})"
        start.wait(timeout=10)
        epoch = time.monotonic()
        for seq in range(SAMPLES):
            time.sleep(max(0, epoch + seq * .01 - time.monotonic()))
            t = CLOCK()
            writer.execute(sql, (block, seq))
            samples.append((engine, block, "mixed", "event", seq, (CLOCK() - t) / 1e6))


def run_block(db, engine, root, block, mixed, samples):
    ph = "%s" if engine == "postgres" else "?"
    search = ("strpos(folded, " + ph + ")" if engine == "postgres"
              else "instr(folded, " + ph + ")")
    trace = [
        ("lookup", f"SELECT id FROM occurrence WHERE board={ph} AND context={ph}"),
        ("substring", f"SELECT count(*) FROM occurrence WHERE {search}>0"),
        ("note", "UPDATE note SET revision=revision+1 WHERE id=1 RETURNING revision"),
    ]
    revision, = db.execute("SELECT revision FROM note").fetchone()
    mode = "mixed" if mixed else "idle"
    events = []
    with ThreadPoolExecutor(1) as pool:
        if mixed:
            start = threading.Barrier(2)
            future = pool.submit(checkpoint_writer, engine, root, block, start, events)
            start.wait(timeout=10)
        epoch = time.monotonic()
        for seq in range(SAMPLES):
            if mixed:
                time.sleep(max(0, epoch + seq * .01 - time.monotonic()))
            idx = (seq * 313 + block * 659) % ROWS
            term = ("mü", "ß", "üb", "xyz")[seq % 4]
            revision += 1
            cases = [((f"B{idx % 401}", f"C{idx // 401}"), idx),
                     ((term,), 0 if term == "xyz" else ROWS // 5), ((), revision)]
            for (name, sql), (args, expected) in zip(trace, cases, strict=True):
                t = CLOCK()
                # Exhaust RETURNING so an implicit transaction has completed on SQLite.
                rows = db.execute(sql, args).fetchall()
                elapsed = (CLOCK() - t) / 1e6
                check(rows == [(expected,)], f"{engine} {name}: {rows} vs {expected}")
                samples.append((engine, block, mode, name, seq, elapsed))
            if mixed:
                scheduled = epoch + seq * .01
                samples.append((engine, block, mode, "tick_response", seq,
                                (time.monotonic() - scheduled) * 1000))
        if mixed:
            future.result()
            samples.extend(events)


@contextmanager
def private_server(root, pg_bin):
    pgdata = root / "pgdata"
    subprocess.run([pg_bin / "initdb", "-D", pgdata, "-U", "probe", "--locale=en_US.UTF-8",
                    "--encoding=UTF8", "--auth-local=trust", "--auth-host=reject"],
                   check=True, stdout=subprocess.DEVNULL)
    ctl = [pg_bin / "pg_ctl", "-D", pgdata, "-w"]
    # mkdtemp in /private/tmp provides a short, owner-only socket path.
    subprocess.run(ctl + ["-l", root / "postgres.log", "-o",
                   f"-k {root} -c listen_addresses='' -c wal_sync_method=fsync_writethrough", "start"],
                   check=True)
    try:
        yield
    finally:
        subprocess.run(ctl + ["stop", "-m", "fast"], check=True)


def host_environment(root):
    return {"macOS": platform.mac_ver()[0], "arch": platform.machine(),
           "python": platform.python_version(), "psycopg": psycopg.__version__,
           "cpu": subprocess.check_output(["sysctl","-n","machdep.cpu.brand_string"], text=True).strip(),
           "ram_bytes": int(subprocess.check_output(["sysctl","-n","hw.memsize"])),
           "volume": subprocess.check_output(["df","-k",root],text=True).splitlines()[-1].split()[0]}


def run(root, out, pg_bin):
    samples = []
    env = host_environment(root)
    with private_server(root, pg_bin):
        for engine in ("postgres", "sqlite"):
            with closing(open_db(engine, root)) as db:
                digest = seed(db, engine)
                check(env.setdefault("seed_sha256", digest) == digest, "seed mismatch")
                if engine == "postgres":
                    env[engine] = dict(db.execute("SELECT name,setting FROM pg_settings WHERE name IN ('server_version','jit','fsync','synchronous_commit','wal_sync_method','lc_ctype','TimeZone','shared_buffers')").fetchall())
                else:
                    env[engine] = {k: db.execute("PRAGMA " + k).fetchone()[0] for k in
                                   ("journal_mode","fullfsync","synchronous","foreign_keys","busy_timeout","wal_autocheckpoint")}
                    env[engine]["version"] = sqlite3.sqlite_version
                lookup = "SELECT id FROM occurrence WHERE board='B1' AND context='C1'"
                predicate = "strpos(folded, 'mü')" if engine == "postgres" else "instr(folded, 'mü')"
                search = f"SELECT count(*) FROM occurrence WHERE {predicate}>0"
                explain = "EXPLAIN (ANALYZE, BUFFERS) " if engine == "postgres" else "EXPLAIN QUERY PLAN "
                env[engine]["plans"] = {name: db.execute(explain + sql).fetchall()
                                        for name, sql in (("lookup", lookup), ("substring", search))}
                cancel_check(db, engine)
        for block in range(BLOCKS):
            order = ("postgres","sqlite") if block % 2 == 0 else ("sqlite","postgres")
            for engine in order:
                with closing(open_db(engine, root)) as db:
                    run_block(db, engine, root, block, False, samples)
                    run_block(db, engine, root, block, True, samples)
        for engine in ("postgres","sqlite"):
            with closing(open_db(engine, root)) as db:
                check(db.execute("SELECT revision FROM note").fetchone()[0] == 1 + 2 * BLOCKS * SAMPLES, "revision after reopen")
                rows = db.execute("SELECT block,seq FROM event ORDER BY block,seq").fetchall()
                check(rows == [(b,s) for b in range(BLOCKS) for s in range(SAMPLES)], "event replay")
        with (out / "samples.csv").open("x") as f:
            writer = csv.writer(f)
            writer.writerow(("engine","block","mode","operation","seq","ms"))
            writer.writerows(samples)
        (out / "environment.json").write_text(json.dumps(env, indent=2) + "\n")
        for mode, name in sorted({(r[2],r[3]) for r in samples}):
            for engine in ("postgres","sqlite"):
                values = sorted(r[-1] for r in samples if r[0]==engine and r[2:4]==(mode,name))
                print(mode, name, engine, len(values), f"p50 {statistics.median(values):.4f} p95 {values[math.ceil(.95*len(values))-1]:.4f} ms")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="nd-screen-", dir="/private/tmp") as tmp:
        run(Path(tmp), args.out, args.pg_bin.resolve())
