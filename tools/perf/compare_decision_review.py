#!/usr/bin/env python3
"""Compare the release GPUI WC2014 workflow in fresh processes on one Mac."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import statistics
import subprocess
import sys
import time
from collections import Counter
from uuid import UUID
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "backend/tests/fixtures/WC2014.xg"
NOTE = "Recheck the final bearoff in game 10."
CUBE_NOTE = "Revisit the opening-game double before the drop."
FIELDS = ("ordinal", "game_no", "ply", "player", "dice", "board", "position_id",
          "gnubg_match_id", "notation")


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def run(*args, **kwargs):
    return subprocess.run(args, text=True, capture_output=True, check=True, **kwargs).stdout.strip()


def phase(driver, action, store, env, log, cube):
    start = time.monotonic_ns()
    result = subprocess.run([driver, action, store] + (["--cube"] if cube else []), env=env, text=True, capture_output=True,
                            timeout=45)
    wall_ms = (time.monotonic_ns() - start) / 1e6
    log.write_text(result.stdout + result.stderr)
    require(result.returncode == 0, f"GPUI {action} failed. See {log}")
    pid = re.search(r"Verified WC2014 selected decision and editor text in PID (\d+) editor_ready_us=(\d+)", result.stdout)
    require(pid, f"Missing UI assertion in {log}")
    events = {"editor_ready_ms": int(pid[2]) / 1000}
    runtime = re.search(r"Review SQLite runtime ([0-9.]+)", result.stdout)
    require(runtime, "Missing linked SQLite version")
    events["sqlite_version"] = runtime[1]
    for line in result.stdout.splitlines():
        if "elapsed_us=" in line:
            event = dict(re.findall(r'(\w+)="?([-\w]+)"?', line))
            events[event["operation"]] = event
    return events, pid[1], wall_ms


def sql_snapshot(path, cube):
    with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
        source, games = db.execute("SELECT original,games FROM matches").fetchone()
        require(source == FIXTURE.read_bytes() and len(json.loads(games)) == 10, "SQLite source/games")
        require(db.execute("PRAGMA integrity_check").fetchall() == [("ok",)], "SQLite integrity")
        require(not db.execute("PRAGMA foreign_key_check").fetchall(), "SQLite foreign keys")
        notes = db.execute("SELECT ordinal,comment,version FROM decisions WHERE version>0").fetchall()
        require(notes == ([] if cube else [(459, NOTE, 1)]), "SQLite checker note")
        cube_notes = db.execute("SELECT e.game_no,e.move_no,n.comment,n.version FROM cube_notes n "
                                "JOIN match_moves e ON e.id=n.move_id").fetchall()
        require(cube_notes == ([(1, 9, CUBE_NOTE, 1)] if cube else []), "SQLite cube note")
        rows = [json.loads(p) for p, in db.execute("SELECT position FROM decisions ORDER BY ordinal")]
        return [[row[k] for k in FIELDS] for row in rows]


def pg_snapshot(psql, cube):
    fingerprint = hashlib.sha256(FIXTURE.read_bytes()).hexdigest()
    require(psql("SELECT encode(sha256(original),'hex') FROM matches") == fingerprint,
            "PostgreSQL original XG")
    require(psql("SELECT count(*) FROM match_games") == "10", "PostgreSQL games")
    checker_note = psql("SELECT json_build_array(p.ordinal,a.comment,a.version) FROM annotations a "
                        "JOIN positions p ON p.id=a.position_uuid")
    cube_note = psql("SELECT json_build_array(e.game_no,e.move_no,a.comment,a.version) FROM annotations a "
                     "JOIN match_moves e ON e.id=a.move_uuid")
    if cube:
        require(not checker_note and json.loads(cube_note) == [1, 9, CUBE_NOTE, 1], "PostgreSQL cube note")
    else:
        require(not cube_note and json.loads(checker_note) == [459, NOTE, 1], "PostgreSQL checker note")
    return json.loads(psql("SELECT json_agg(json_build_array(" + ",".join(FIELDS) +
                           ") ORDER BY ordinal) FROM positions"))


def compare_catalogs(path, psql):
    move_fields = ("game_no", "move_no", "kind", "player", "notation", "board", "dice",
                   "position_id", "gnubg_match_id")
    with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
        moves = []
        for game, event, mid, match_id, target, ordinal, data in db.execute(
            "SELECT m.game_no,m.move_no,m.id,m.match_uuid,m.position_uuid,d.ordinal,m.data "
            "FROM match_moves m LEFT JOIN decisions d ON d.id=m.position_uuid ORDER BY m.game_no,m.move_no"
        ):
            move = json.loads(data)
            require((game, event) == (move["game_no"], move["move_no"]), "Move event key")
            require(move["id"] == str(UUID(bytes=mid)) and move["match_uuid"] == str(UUID(bytes=match_id))
                    and move["position_uuid"] == (str(UUID(bytes=target)) if target else None), "Move identity")
            moves.append([ordinal] + [move[k] for k in move_fields])
        analyses = [
            [order, game, event, ordinal, json.loads(data)]
            for order, game, event, ordinal, data in db.execute(
                "SELECT a.source_ordinal,a.game_no,a.source_move_no,d.ordinal,a.data "
                "FROM imported_analyses a LEFT JOIN decisions d ON d.id=a.position_uuid ORDER BY a.source_ordinal"
            )
        ]
    pg_moves = json.loads(psql(
        "SELECT json_agg(json_build_array(p.ordinal," + ",".join("m." + k for k in move_fields)
        + ") ORDER BY m.game_no,m.move_no) FROM match_moves m LEFT JOIN positions p ON p.id=m.position_uuid"
    ))
    pg_analyses = json.loads(psql(
        "SELECT json_agg(json_build_array(a.source_ordinal,a.game_no,a.source_move_no,p.ordinal,a.data) "
        "ORDER BY a.source_ordinal) FROM imported_analyses a LEFT JOIN positions p ON p.id=a.position_uuid"
    ))
    require(len(moves) == 487 and moves == pg_moves, "Played-event payload or occurrence mismatch")
    require(len(analyses) == 738 and analyses == pg_analyses, "Imported-analysis payload or occurrence mismatch")
    late = [row for row in analyses if row[3] == 459]
    require(len(late) == 1 and late[0][1:3] == [10, 67], "Final analysis event")
    record = late[0][-1]
    require(len(record["candidates"]) == 1, "Final candidate count")
    return {
        "move_kinds": dict(Counter(m[3] for m in moves)),
        "analysis_kinds": dict(Counter(a[-1]["kind"] for a in analyses)),
        "late_analysis": {k: record[k] for k in ("game_no","checker_ply","source_move_no","position_id",
                          "gnubg_match_id","played","dice","engine","engine_version","method","depth","depth_plies")},
        "late_candidate": {k: v for k,v in record["candidates"][0].items() if k != "raw"},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work-dir", type=Path, required=True, help="new directory on the test volume")
    parser.add_argument("--pg-bin", type=Path, required=True)
    parser.add_argument("--driver", type=Path, default=ROOT / "target/local-desktop/release/examples/decision_review_smoke")
    parser.add_argument("--cube", action="store_true", help="navigate to the opening-game double and recover its note")
    parser.add_argument("--pairs", type=int, default=5)
    options = parser.parse_args()
    require(sys.platform == "darwin" and options.pairs > 0, "Use a Mac and at least one pair")
    directory = options.work_dir.resolve()
    directory.mkdir(mode=0o700, exist_ok=False)
    pg = options.pg_bin.resolve()
    data = directory / "pgdata"
    socket = directory / "socket"
    socket.mkdir(mode=0o700)
    run(pg / "initdb", "-D", data, "-U", "review", "--auth-local=trust", "--auth-host=reject",
        "--locale=C", "--encoding=UTF8")
    # pg_ctl parses -o with the shell. Pass the private directory through PostgreSQL's config.
    with (data / "postgresql.conf").open("a") as conf:
        socket_setting = str(socket).replace("'", "''")
        conf.write(f"\nlisten_addresses = ''\nunix_socket_directories = '{socket_setting}'\n"
                   "synchronous_commit = on\nfsync = on\nwal_sync_method = fsync_writethrough\n")
    run(pg / "pg_ctl", "-D", data, "-l", directory / "postgres.log", "-w", "start")
    samples = []
    try:
        for index in range(options.pairs):
            dbname = f"review_{index + 1}"
            run(pg / "createdb", "-h", socket, "-U", "review", dbname)
            url = f"postgresql://review@localhost/{dbname}?host={quote(str(socket), safe='')}"
            env = dict(os.environ, DATABASE_URL=url)
            path = directory / f"{dbname}.sqlite3"
            order = ["SQLite", "PostgreSQL"] if index % 2 == 0 else ["PostgreSQL", "SQLite"]
            for engine in order:
                store = str(path) if engine == "SQLite" else "--postgres-review"
                prefix = f"{dbname}-{engine}"
                initial, first_pid, _ = phase(options.driver, "import", store, env, directory / f"{prefix}-import.log", options.cube)
                reopened, second_pid, wall_ms = phase(options.driver, "reopen", store, env, directory / f"{prefix}-reopen.log", options.cube)
                require(first_pid != second_pid, "Restart did not create a new process")
                saved, recovered = initial["save"], reopened["reopen"]
                keys = ("occurrence", "game", "kind", "version", "note_chars", "source_event", "analysis_records")
                for key in keys:
                    require(saved[key] == recovered[key], f"{engine} restart changed {key}")
                expected = ("1", "cube", "1", str(len(CUBE_NOTE)), "9", "1") if options.cube else (
                    "10", "checker", "1", str(len(NOTE)), "67", "1")
                require(tuple(recovered[k] for k in keys[1:]) == expected, "Unexpected recovered decision")
                if not options.cube:
                    require((recovered["ordinal"], recovered["ply"]) == ("459","65"), "Unexpected checker")
                sample = {"pair": index+1, "engine": engine}
                for key in ("open","import","select","save"):
                    sample[key+"_ms"] = int(initial[key]["elapsed_us"])/1000
                sample["restart_open_ms"] = int(reopened["open"]["elapsed_us"])/1000
                sample["reopen_ms"] = int(recovered["elapsed_us"])/1000
                sample["restart_editor_ms"] = reopened["editor_ready_ms"]
                sample["restart_process_ms"] = round(wall_ms, 3)
                samples.append(sample)
            def psql(query):
                return run(pg / "psql", "-XAt", "-v", "ON_ERROR_STOP=1",
                           "-h", socket, "-U", "review", "-d", dbname, "-c", query)
            positions = sql_snapshot(path, options.cube)
            require(len(positions) == 460 and positions == pg_snapshot(psql, options.cube), "Decision payload mismatch")
            require(positions[-1][-3:] == ["FAAAGAAAAAAAAA", "EQFuAZAASAAE", "1/off 1/off"], "Late decision IDs")
            catalogs = compare_catalogs(path, psql)
            if options.cube:
                with sqlite3.connect(f"{path.as_uri()}?mode=ro", uri=True) as db:
                    move, analysis = db.execute(
                        "SELECT e.data,a.data FROM resume r JOIN match_moves e ON e.id=r.move_id "
                        "JOIN imported_analyses a ON (a.match_uuid,a.game_no,a.source_move_no)=(e.match_uuid,e.game_no,e.move_no)"
                    ).fetchone()
                move, analysis = json.loads(move), json.loads(analysis)
                require((move["game_no"],move["move_no"],move["notation"],move["position_id"],move["gnubg_match_id"])
                        == (1,9,"Double","4NvBAWBjnikBMA","cAlgAQAAAAAE"), "Unexpected saved cube")
                catalogs["selected_cube"] = {key: move[key] for key in ("game_no","move_no","kind","player","notation",
                                                                       "board","dice","position_id","gnubg_match_id")}
                catalogs["selected_analysis"] = {key:analysis[key] for key in ("played","engine","method","depth","cube")}
            print(f"Pair {index+1} matched 460 decisions, 487 events and 738 complete analysis records", flush=True)
        report = {"fixture_sha256": hashlib.sha256(FIXTURE.read_bytes()).hexdigest(),
                  "postgres": run(pg/"postgres", "--version"), "sqlite": initial["sqlite_version"],
                  "macos": run("sw_vers", "-productVersion"), "chip": run("sysctl", "-n", "machdep.cpu.brand_string"),
                  "catalogs": catalogs, "samples": samples}
        (directory/"results.json").write_text(json.dumps(report, indent=2)+"\n")
        for engine in ("SQLite","PostgreSQL"):
            rows = [s for s in samples if s["engine"] == engine]
            print(engine, {k:round(statistics.median(r[k] for r in rows),3)
                           for k in rows[0] if k.endswith("_ms")})
    finally:
        run(pg/"pg_ctl","-D",data,"-m","fast","-w","stop")


if __name__ == "__main__":
    main()
