"""Freeze Stage 12.2 checker roots without consulting any model's choices."""

import argparse
import json
import random
import subprocess
import tempfile
from pathlib import Path

import snake_v2
from generate_stage12 import digest, write_json
from gnubg_stage12 import flip
from holdout_stage12 import SLOTS
from stage12_archive import PACK, archive, key, known_positions

SEED = 1220107
SNAKE = ("holder", "runner", "tight", "bar")
SPECIAL = (17, 18, 19, 20, 21, 23)
TARGETS = (1, 8, 10, 13, 14)
VERSIONS = (2, 3, 4, 5)


def read(path):
    with path.open() as stream:
        for line in stream:
            yield json.loads(line)


def write(path, rows):
    with path.open("x") as stream:
        for row in rows:
            print(json.dumps(row, separators=(",", ":"), allow_nan=False), file=stream)


def checked(path, expected):
    if digest(path) != expected:
        raise ValueError(f"Changed input {path}")
    return path


def native(binary, mode, rows):
    # File-backed input also handles large double rolls without a pipe deadlock.
    with tempfile.TemporaryFile(mode="w+") as buf:
        for row in rows:
            print(json.dumps(row, separators=(",", ":")), file=buf)
        buf.seek(0)
        run = subprocess.run(
            [binary, *mode], stdin=buf, capture_output=True, text=True, timeout=1800, check=False
        )
    if run.returncode:
        raise RuntimeError(run.stderr[-1500:])
    return list(map(json.loads, run.stdout.splitlines()))


def identities(row):
    return {key(row["board"]), *(key(b) for b in row["candidates"])}


def weight_paths(folder):
    return [
        folder / ("snake" if v == 2 else f"snake-v{v}") / f"snake-v{v}.weights" for v in VERSIONS
    ]


def history(output, binary, old, source, snake):
    report = json.loads((old / "results/report.json").read_bytes())
    if report["pilot"] or report["all"]["decisions"] < 25000:
        raise ValueError("Expected the complete Stage 12.1 reference")
    # Use only the earlier aggregate error counts to fix training priorities.
    labels = sorted(
        range(1, 17), key=lambda k: -report["by_type"][SLOTS[k]]["at_or_above"]["error"]
    )
    if tuple(sorted(labels[:5])) != TARGETS:
        raise ValueError("Unexpected Stage 12.1 contact priorities")
    checked(old / "standard/manifest.json", report["manifest_sha256"])
    known, sources = known_positions(source)
    if not report["exclusions_sha256"].items() <= sources.items():
        raise ValueError("Missing or modified Stage 12.1 exclusion sources")
    print("Prior boards", len(known))
    for _, row in archive(old / "standard"):
        known.add(key(row["board"]))
        known.update(key(m[1]) for m in row["moves"])
    sources["stage121"] = report["manifest_sha256"]
    # Reconstruct all legal alternatives even when a prior experiment retained
    # only a shortlist. v5 reuses the v4 training and validation reply trees.
    roots = [
        "snake",
        "snake/tight",
        "snake/bar",
        "snake-v5/benchmark",
        "snake-v3/train",
        "snake-v3/valid",
        "snake-v3/test",
        "snake-v4/train",
        "snake-v4/valid",
        "snake-v4/benchmark",
    ]
    for folder in roots:
        path = snake / folder / "roots.jsonl"
        batch = list(read(path))
        if not batch:
            raise ValueError(f"Empty Snake history {path}")
        sources[f"{folder}/roots"] = digest(path)
        for row, reply in zip(batch, native(binary, ["legal"], batch), strict=True):
            known.update(identities({**row, **reply}))
    for split in ("train", "valid"):
        path = snake / "snake-v4" / split / "replies.jsonl"
        sources[f"snake-v4/{split}/replies"] = digest(path)
        for row in read(path):
            for turn in row["turns"]:
                known.update(key(b) for b in turn["replies"])
    print("Including Stage 12.1 games and Snake v2–v5", len(known))
    output.mkdir(parents=True, exist_ok=False)
    with (output / "blocked.bin").open("xb") as stream:
        stream.writelines(sorted(known))
    write_json(
        output / "history.json",
        {
            "sources": sources,
            "count": len(known),
            "sha256": digest(output / "blocked.bin"),
            "targets": TARGETS,
        },
    )


def blocked(folder):
    meta = json.loads((folder / "history.json").read_bytes())
    raw = checked(folder / "blocked.bin", meta["sha256"]).read_bytes()
    keys = {raw[i : i + PACK.size] for i in range(0, len(raw), PACK.size)}
    if len(keys) != meta["count"] or len(raw) != PACK.size * len(keys):
        raise ValueError("Truncated or repeated historical identities")
    return keys


def backgame(rng, slot, holder):
    # A trailing player holds two or more anchors in the opponent's home.
    anchors = {
        17: [(1, 2), (1, 3), (2, 3)],
        18: [(1, 4), (2, 5), (1, 6), (2, 4)],
        19: [(3, 4), (3, 6), (4, 5), (5, 6)],
    }
    widths = 3 if slot == 23 else 2
    depths = rng.choice(anchors[slot]) if slot in anchors else rng.sample(range(1, 7), widths)
    b = [0] * 26
    for d in depths:
        b[25 - d] = 2
    if slot == 23:
        b[25 - rng.choice(depths)] += rng.randint(1, 3)
    # Early containment and containment leave a runner behind the prime.
    off = rng.randint(3, 8) if slot == 21 else 0
    runners = rng.randint(1, 2) if slot in (20, 21) else 0
    for _ in range(runners):
        b[rng.randint(1, 6)] -= 1
    zone = [i for i in range(1, rng.randint(10, 17)) if not b[i]]
    for _ in range(15 - sum(max(0, v) for v in b)):
        b[rng.choice(zone)] += 1
    home = [i for i in range(19, 25) if not b[i]]
    outer = [i for i in range(12, 19) if not b[i]]
    for _ in range(15 - off - runners):
        b[rng.choice(home if off or rng.random() < 0.65 else outer)] -= 1
    return b if holder else list(flip(b))


def proposals(rng, group, n):
    for _ in range(n):
        if group == "bar":
            b = snake_v2.bar_stress(rng, rng.randint(1, 4))
        elif group == "tight":
            b = snake_v2.tight(rng)
        elif group in SNAKE:
            b = snake_v2.generate(rng, rng.randint(4, 6), group == "holder")
        else:
            slot, holder = group
            b = backgame(rng, slot, holder)
        yield {"board": b, "dice": sorted([rng.randint(1, 6), rng.randint(1, 6)], reverse=True)}


def freeze(binary, protected, count, *, seed=SEED, special=SPECIAL):
    rng = random.Random(seed)
    groups = [*SNAKE, *((s, h) for s in special for h in (True, False))]
    for group in groups:
        slot = 22 if group in SNAKE else group[0]
        label = group if slot == 22 else SLOTS[slot] + (" holder" if group[1] else " opponent")
        kept = 0
        for _ in range(80):
            batch = list(proposals(rng, group, min(256, 2 * (count - kept) + 16)))
            for root, reply in zip(batch, native(binary, ["legal"], batch), strict=True):
                if reply["slot"] != slot or len(reply["candidates"]) < 2:
                    continue
                row = dict(**root, **reply, group=label)
                keys = identities(row)
                if not protected.isdisjoint(keys):
                    continue
                protected.update(keys)
                yield row
                kept += 1
                if kept == count:
                    break
            if kept == count:
                break
        if kept != count:
            raise ValueError(f"Only {kept} usable roots for {label}")
        print(label, kept, flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    for name in ("history", "freeze"):
        p = sub.add_parser(name)
        p.add_argument("folder", type=Path)
        p.add_argument("--binary", type=Path, required=True)
        if name == "history":
            for arg in ("old", "source", "snake"):
                p.add_argument("--" + arg, type=Path, required=True)
        else:
            p.add_argument("--history", required=True, type=Path)
            p.add_argument("--count", type=int, default=200)
    args = parser.parse_args()
    if args.action == "history":
        history(args.folder, args.binary, args.old, args.source, args.snake)
        return
    if args.count < 1:
        parser.error("Use a positive sample size")
    rows = list(freeze(args.binary, blocked(args.history), args.count))
    args.folder.mkdir(parents=True, exist_ok=False)
    out = args.folder / "roots.jsonl"
    write(out, rows)
    write_json(
        args.folder / "freeze.json",
        {
            "seed": SEED,
            "per_group": args.count,
            "history": digest(args.history / "history.json"),
            "roots": digest(out),
            "legal": sum(len(r["candidates"]) for r in rows),
        },
    )
    print("Root digest", digest(out))


if __name__ == "__main__":
    main()
