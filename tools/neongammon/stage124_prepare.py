"""Freeze the Stage 12.4 benchmark before passing development games to PureTD."""

import argparse
import json
import os
import random
import tempfile
import time
from collections import Counter
from pathlib import Path

from generate_stage12 import GENERATOR, digest, write_json
from gnubg_stage12 import CONTEXT
from holdout_stage12 import decision, engine_input
from stage12_archive import archive, check_game, exclusion, key
from stage122_contact import PARENT, sample
from stage122_positions import blocked, checked, freeze, identities, native, write
from stage123_prepare import load_plan

SEED = 12420261215
CONTACT = tuple(range(1, 17))
PARTS = {"test": (0, 2900), "valid": (2900, 3300), "train": (3300, 5300)}
PLAN = {
    "protocol": "stage12.4",
    "seed": SEED,
    "partitions": {k: list(v) for k, v in PARTS.items()},
    "targets": list(CONTACT),
    "secondary_seed": 1244101,
    "secondary_size": 8192,
    "rollout_size": 1024,
    "review_size": 192,
    "special_seed": 1240107,
    "per_group": 100,
    "expert_rollouts": 256,
    "training_seeds": [1246709, 1246719, 1246729],
    "min_test": 100000,
    "min_train": 50000,
}


def settings(data, lab):
    plan = json.loads((data / "reserved/history.json").read_bytes())
    if not PLAN.items() <= plan.items():
        raise ValueError("Unexpected Stage 12.4 protocol")
    checked(lab, plan["lab"])
    checked(lab.with_name("stage12"), plan["baseline"])
    checked(Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT, plan["parent"])
    return plan


def reserve(data, previous, lab):
    cfg = load_plan(previous, lab)
    report = json.loads((previous / "test/report.json").read_bytes())
    lock = checked(previous / "selection.json", report["selection"])
    inputs = json.loads(lock.read_bytes())["inputs"]
    checked(previous / "reserved/history.json", inputs["plan"])
    checked(previous / "games/manifest.json", report["manifest"])
    known = blocked(previous / "reserved")
    for _, row in archive(previous / "games"):
        known.add(key(row["board"]))
        known.update(key(m[1]) for m in row["moves"])
    print("Historical identities", len(known), flush=True)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "reserved"
        folder.mkdir()
        roots = freeze(lab, known, PLAN["per_group"], seed=PLAN["special_seed"])
        write(folder / "special.jsonl", roots)
        with (folder / "blocked.bin").open("xb") as out:
            out.writelines(sorted(known))
        write_json(
            folder / "history.json",
            {
                **PLAN,
                "count": len(known),
                "sha256": digest(folder / "blocked.bin"),
                "special": digest(folder / "special.jsonl"),
                "lab": cfg["binary"],
                "baseline": cfg["baseline"],
                "parent": cfg["parent"],
                "referee": cfg["referee"],
                "previous": inputs,
                "manifest123": report["manifest"],
                "fingerprint": report["fingerprint"],
            },
        )
        folder.rename(data / "reserved")


def wait_for(path, wait):
    # The generator publishes each complete file by atomic rename. Validate all
    # hashes against the final manifest before releasing any training material.
    deadline = time.monotonic() + 900
    while wait and not path.exists():
        if time.monotonic() > deadline:
            raise TimeoutError(f"Waiting for {path}")
        time.sleep(3)
    return path


def batches(folder, start, stop, wait, hashes):
    for first in range(start, stop, 32):
        chunk = []
        for game in range(first, min(first + 32, stop)):
            path = wait_for(folder / f"{game}.json", wait)
            hashes.append(digest(path))
            obj = json.loads(path.read_bytes())
            check_game(obj, SEED, game)
            chunk.extend((game, r) for r in obj["rows"])
        yield chunk


def keep(name, turns, protected, stats):
    pending, seen, games = set(), set(), set()
    for (game, row), reply in turns:
        decision(game, row, reply)
        pending.update(identities(engine_input(row)))
        if name != "test" and len(row["moves"]) > 1 and reply["slot"] not in CONTACT:
            stats["other"] += 1
            continue
        reason = exclusion(row, protected, seen)
        if reason:
            stats[reason] += 1
            continue
        kept = sample(game, row, reply)
        if len(set(kept["names"])) != len(kept["names"]):
            raise ValueError("Ambiguous move notation")
        stats["accepted"] += 1
        games.add(game)
        yield kept
    protected.update(pending)
    stats.update(games=len(games), identities=len(pending))


def indices(count):
    return random.Random(PLAN["secondary_seed"]).sample(
        range(count), PLAN["secondary_size"]
    )


def split(data, lab, wait):
    plan = settings(data, lab)
    games = data / "games"
    cfg = json.loads((games / "config.json").read_bytes())
    if (
        cfg["seed"],
        cfg["games"],
        cfg["binary_sha256"],
        cfg["context"],
        cfg["generator_sha256"],
    ) != (SEED, PARTS["train"][1], plan["referee"], CONTEXT, digest(GENERATOR)):
        raise ValueError("Wrong game stream or referee")
    checked(games / "generator.py.txt", digest(GENERATOR))
    protected = blocked(data / "reserved")
    dest = data / "splits"
    dest.mkdir(exist_ok=True)
    hashes, files, summary = [], {}, {}
    history = digest(data / "reserved/history.json")
    for name, (start, stop) in PARTS.items():
        path = dest / f"{name}.jsonl"
        spec = path.with_suffix(".json")
        if spec.exists():
            existing = json.loads(spec.read_bytes())
            if existing["history"] != history or existing["prefix"] != files:
                raise ValueError("Changed earlier split")
            checked(path, existing["sha256"])
            for chunk in batches(games, start, stop, False, hashes):
                for _, row in chunk:
                    protected.update(identities(engine_input(row)))
            if existing["hashes"] != hashes[start:stop]:
                raise ValueError("Changed game prefix")
            summary[name] = existing["summary"]
        else:

            def turns(start=start, stop=stop):
                for chunk in batches(games, start, stop, wait, hashes):
                    replies = native(
                        lab.with_name("stage12"),
                        [],
                        (engine_input(r) for _, r in chunk),
                    )
                    yield from zip(chunk, replies, strict=True)
                    if len(hashes) % 320 == 0:
                        print(len(hashes), "games verified", flush=True)

            counts = Counter()
            with tempfile.TemporaryDirectory(dir=dest) as tmp:
                output = Path(tmp) / path.name
                write(output, keep(name, turns(), protected, counts))
                if (
                    counts["accepted"]
                    < {
                        "test": PLAN["min_test"],
                        "valid": 5000,
                        "train": PLAN["min_train"],
                    }[name]
                ):
                    raise ValueError(f"Insufficient {name} coverage: {counts}")
                output.replace(path)
            summary[name] = dict(counts)
            write_json(
                spec,
                {
                    "history": history,
                    "prefix": files,
                    "summary": summary[name],
                    "sha256": digest(path),
                    "hashes": hashes[start:stop],
                },
            )
        files[name] = digest(path)
        print(name, summary[name], flush=True)
    manifest = wait_for(games / "manifest.json", wait)
    if json.loads(manifest.read_bytes()) != {"config": cfg, "sha256": hashes}:
        raise ValueError("Sealed games do not match split")
    settings(data, lab)
    checked(data / "reserved/history.json", history)
    write_json(
        dest / "split.json",
        {
            "files": files,
            "summary": summary,
            "history": history,
            "manifest": digest(manifest),
        },
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("reserve", "split"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument(
        "--wait", action="store_true", help="Consume complete games as generated"
    )
    args = parser.parse_args()
    args.data.mkdir(parents=True, exist_ok=True)
    if args.step == "reserve":
        if not args.previous:
            parser.error("Provide the complete Stage 12.3 archive")
        reserve(args.data, args.previous, args.binary)
    else:
        split(args.data, args.binary, args.wait)


if __name__ == "__main__":
    main()
