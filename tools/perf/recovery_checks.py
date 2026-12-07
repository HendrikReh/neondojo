"""Shared checks for SQLite restore and library-switch rehearsals."""
import hashlib
from pathlib import Path
import re
import sqlite3
import subprocess

ROOT = Path(__file__).resolve().parents[2]


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def run(*args, **kwargs):
    return subprocess.run(args, text=True, capture_output=True, check=True, **kwargs).stdout.strip()


def events(log):
    return [dict(re.findall(r'(\w+)="?([-\w]+)"?', line))
            for line in log.splitlines() if "elapsed_us=" in line]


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
