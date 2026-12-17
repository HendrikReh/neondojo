"""Independently re-enumerate P1 decisions with the archived Stage 12 legal lab."""

import argparse
import hashlib
import json
from collections import Counter
from itertools import batched
from pathlib import Path

from generate_stage12 import write_json
from stage12_archive import key
from stage12_strength import prior_paths
from stage122_positions import checked, identities, native, read
from suite_history import LIVE, load, packet, sha

FILES = {
    "test": ("sealed/test.jsonl", 0, 3072),
    "valid": ("valid.jsonl", 3072, 3712),
    "train": ("train.jsonl", 3712, 7808),
}


def exclusions(data, manifest):
    history = load(checked(data / "history.json", manifest["history"]))
    if sha(data / "proposed.jsonl") != manifest["query"]["raw"]:
        raise ValueError("Changed original games")
    if load(checked(data / "queries.json", history["queries"])) != manifest["query"]:
        raise ValueError("Different query set")
    blocked = set()
    for name in ("inherited", "cube", "screen"):
        hit = history["hits"][name]
        keys = packet(checked(data / f"{name}.hits", hit["sha256"]))
        if len(keys) != hit["keys"]:
            raise ValueError("Wrong number of historical hits")
        blocked.update(keys)
    if blocked != packet(checked(data / "blocked.bin", history["blocked"])):
        raise ValueError("Incomplete history union")
    return blocked


def raw_rows(stream, stage, first, end):
    for index, digest in zip(range(first, end), stage["game_sha256"], strict=True):
        line = stream.readline()
        game = json.loads(line)
        if (
            hashlib.sha256(line).hexdigest() != digest
            or game["game"] != index
            or game["seed"] != 13_100_000_000 + index
        ):
            raise ValueError("Wrong game assignment or hash")
        for t, row in enumerate(game["rows"]):
            if row["turn"] != t:
                raise ValueError("Out-of-order turn")
            yield {"game": index, "seed": game["seed"], "player": t % 2, **row}


def partition(lab, rows, accepted, earlier, history):
    scope, roots = set(), set()
    counts = Counter()
    slots = Counter()
    alternatives = 0
    for batch in batched(rows, 1024):
        requests = ({"board": r["board"], "dice": r["dice"]} for r in batch)
        for row, legal in zip(batch, native(lab, ["legal"], requests), strict=True):
            if row["slot"] != legal["slot"] or row["candidates"] != legal["candidates"]:
                raise ValueError("Different legal set or route")
            positions = identities(row)
            root = key(row["board"])
            scope.update(positions)
            if legal["slot"] not in range(1, 17):
                counts["other"] += 1
            elif len(legal["candidates"]) < 2:
                counts["forced"] += 1
            elif positions & history:
                counts["historical"] += 1
            elif positions & earlier:
                counts["earlier_split"] += 1
            elif root in roots:
                counts["duplicate"] += 1
            else:
                if next(accepted, None) != row:
                    raise ValueError("Missing or leaking bank record")
                roots.add(root)
                counts["kept"] += 1
                alternatives += len(legal["candidates"])
                slots[str(row["slot"])] += 1
    if next(accepted, None) is not None:
        raise ValueError("Surplus bank records")
    return scope, dict(counts), dict(slots), alternatives


def audit(archives, data, bank, expected):
    _, _, live = prior_paths(archives)
    source = load(checked(live / "frozen/manifest.json", LIVE))
    lab = checked(live / "examples/stage12_lab", source["lab"])
    manifest = load(checked(bank / "manifest.json", expected))
    history = exclusions(data, manifest)
    earlier = set()
    summaries = {}
    with (data / "proposed.jsonl").open("rb") as stream:
        for name, (path, first, end) in FILES.items():
            stage = manifest["parts"][name]
            rows = raw_rows(stream, stage, first, end)
            accepted = read(checked(bank / path, stage["sha256"]))
            scope, counts, slots, n = partition(lab, rows, accepted, earlier, history)
            if (
                stage["first_game"] != first
                or stage["games"] != end - first
                or counts != stage["counts"]
                or len(scope) != stage["identities"]
                or stage["turns"] != sum(counts.values())
                or (name != "test" and stage["slots"] != slots)
            ):
                raise ValueError("Different coverage")
            earlier.update(scope)
            summaries[name] = {
                "turns": stage["turns"],
                "kept": counts["kept"],
                "legal": n,
            }
            print(name, summaries[name], flush=True)
        if stream.read(1):
            raise ValueError("Extra raw games")
    probes = packet(checked(data / "queries.bin", manifest["query"]["keys"]))
    if earlier != probes or not history <= probes:
        raise ValueError("Missing or extraneous queries")
    report = {
        "manifest": expected,
        "lab": source["lab"],
        "auditor": sha(Path(__file__)),
        "history": manifest["history"],
        "partitions": summaries,
        "protected_overlaps": 0,
        "cross_split_overlaps": 0,
        "queries": len(earlier),
    }
    write_json(data / "audit.json", report)
    print(sha(data / "audit.json"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archives", "data", "bank"):
        parser.add_argument(name, type=Path)
    parser.add_argument("expected", help="SHA-256 of manifest.json")
    audit(**vars(parser.parse_args()))
