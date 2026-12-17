"""Freeze the local pilot and benchmark banks outside the Stage 12.2 catalogue."""

import argparse
import gzip
import json
from pathlib import Path

import numpy as np
from generate_stage12 import write_json
from gnubg_stage12 import flip
from stage12_archive import PACK, key
from stage122_positions import checked, read
from stage122_prior import decode
from suite_history import SAGE, load, sha

PILOTS = (
    "bank-proof-prob5",
    "bank-proof-cubeful",
    "prob5-bank",
    "grouped",
    "pair-91",
    "pair-92",
    "pair-93",
    "pair-94",
)


def catalogue(archives, sage, one_ply, pilot):
    original = load(
        checked(archives / "stage12.2-2026-12-15/history/history.json", SAGE)
    )["sources"]
    paths = {"neongammon": {}, "one_ply": {}, "pilot": {}}
    for base in ("data", "logs"):
        for path in sorted((sage / base).rglob("*.jsonl")):
            name = str(path.relative_to(sage))
            if name in original or not path.stat().st_size:
                continue
            with path.open() as stream:
                row = json.loads(stream.readline())
            if isinstance(row, dict) and (
                "board" in row
                or "post" in row
                or "board" in row.get("inputs", {})
                or path.name == "sage_cache.jsonl"
            ):
                paths["neongammon"][name] = sha(path)
    mined = "logs/rank_distill/mined.npz"
    paths["neongammon"][mined] = sha(sage / mined)
    for name in ("mined.npz", "fresh.npz"):
        paths["one_ply"][name] = sha(one_ply / name)
    if paths["neongammon"][mined] != paths["one_ply"]["mined.npz"]:
        raise ValueError("Unexpected one-ply training bank")
    for name in PILOTS:
        path = pilot / (name + ".npz")
        paths["pilot"][path.name] = sha(path)
    return paths


def parent(record):
    # PureTD CacheKey::pack_board stores fixed-colour points, bars, off and turn.
    points = record[:24]
    for i, sign in enumerate((1, -1)):
        if (
            record[i + 24]
            + record[i + 26]
            + sum(n * sign for n in points if n * sign > 0)
            != 15
        ):
            raise ValueError("Invalid pilot parent")
    if len(record) != 29 or record[28] not in (0, 1):
        raise ValueError("Invalid packed parent")
    return [record[25], *points, record[24]]


def positions(path, cube):
    if path.suffix == ".jsonl":
        for row in read(path):
            if path.name == "sage_cache.jsonl":
                yield list(map(int, row["key"].split("|")[1].split(",")))
            elif set(row) == {"trials", "summary"}:
                continue
            elif row.get("kind") == "cube" and "board" not in row:
                yield cube[row["key"]]
            else:
                yield row.get("inputs", row).get("board", row.get("post"))
        return
    with np.load(path, allow_pickle=False) as data:
        if "x" in data:
            for vector in data["x"]:
                yield decode(vector[:196])
            if "parent" in data:
                for record in data["parent"].tolist():
                    yield parent(record)
        else:
            for field in ("pre", "cands"):
                yield from data[field]


def collect(data, sage, one_ply, pilot, expected):
    sources = load(checked(data / "additional.json", expected))
    # The difficulty manifest stores only keys for five-point cube decisions.
    path = checked(
        sage / "data/match_benchmark/5pt/benchmark.json.gz",
        "edee2128999f5ba6641f05df6944dfcd1637849d93b9c004cc8982e013940a27",
    )
    cube = {}
    with gzip.open(path) as f:
        for row in json.load(f)["decisions"]:
            if (
                row["kind"] == "cube"
                and cube.setdefault(row["key"], row["board"]) != row["board"]
            ):
                raise ValueError("Ambiguous cube benchmark key")
    seen = set()
    roots = set()
    counts = {}
    empty = 0
    for group, folder in (("neongammon", sage), ("one_ply", one_ply), ("pilot", pilot)):
        counts[group] = 0
        for name, digest in sources[group].items():
            path = checked(folder / name, digest)
            if digest not in seen:
                for b in positions(path, cube):
                    if b is None or len(b) != PACK.size:
                        raise ValueError(f"Bad position in {name}")
                    if name == "data/benchmark_pr/rollouts.jsonl" and not any(b):
                        empty += 1
                        continue
                    roots.add(key(b))
                    counts[group] += 1
                seen.add(digest)
    if not all(counts.values()) or empty != 1:
        raise ValueError("Unexpected additional collection or empty-board count")
    path = data / "additional.bin"
    with path.open("xb") as out:
        for record in sorted(roots):
            out.write(record)
            out.write(PACK.pack(*flip(PACK.unpack(record))))
    meta = {
        "sources": expected,
        "keys": len(roots),
        "counts": counts,
        "empty_rollout_boards": empty,
        "sha256": sha(path),
        "driver": sha(Path(__file__)),
    }
    write_json(data / "additional-roots.json", meta)
    print(meta)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("data", "sage", "one_ply", "pilot"):
        parser.add_argument(name, type=Path)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("inventory").add_argument("archives", type=Path)
    sub.add_parser("collect").add_argument("expected")
    args = parser.parse_args()
    if args.action == "inventory":
        path = args.data / "additional.json"
        if path.exists():
            raise FileExistsError(path)
        sources = catalogue(args.archives, args.sage, args.one_ply, args.pilot)
        write_json(path, sources)
        print({k: len(v) for k, v in sources.items()}, sha(path))
    else:
        collect(args.data, args.sage, args.one_ply, args.pilot, args.expected)
