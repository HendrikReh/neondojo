"""Reserve fresh Snake roots and augment the Stage 12.2 priming development boards."""

import argparse
import json
import random
import shutil
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import islice
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import decision
from stage12_archive import archive, key
from stage122_benchmark import input_row
from stage122_contact import partition, sample
from stage122_positions import (
    blocked,
    checked,
    freeze,
    identities,
    native,
    read,
    write,
)
from stage122_prior import verify as puretd_history
from stage122_referee import label

PRIMING = 10
SNAKE_SEED = 1230107
ROLL_SEED = 1236709
GAME_SEED = 12320261215
GAMES = 1600
PER_GROUP = 400
EXTRA = 3
PROTOCOL = "stage12.3"


def prior_data(previous):
    """Reuse only development decisions. Every previous game contributes exclusions."""
    folder = previous / "splits"
    audit = json.loads((folder / "split.json").read_bytes())
    spec = checked(folder / "development/training.json", audit["development"])
    config = json.loads(spec.read_bytes())
    if config["protocol"] != "stage12.2":
        raise ValueError("Expected the Stage 12.2 development bank")
    old = previous / "special"
    bench = checked(old / "scores/benchmark.json", config["benchmark"])
    base = json.loads(bench.read_bytes())
    checked(previous / "prior/audit.json", base["prior"])
    manifest = checked(old / "reference/manifest.json", base["reference"])
    reference = json.loads(manifest.read_bytes())
    frozen = json.loads(checked(old / "freeze.json", reference["freeze"]).read_bytes())
    checked(previous / "history/history.json", frozen["history"])
    protected = blocked(previous / "history")
    protected.update(puretd_history(previous))
    for root in read(checked(old / "roots.jsonl", frozen["roots"])):
        protected.update(identities(root))
    checked(previous / "games/manifest.json", config["games"])
    for _, row in archive(previous / "games"):
        protected.add(key(row["board"]))
        protected.update(key(b) for _, b, _ in row["moves"])
    dev = {}
    for split in ("valid", "train"):
        path = checked(spec.parent / f"{split}.jsonl", config[split])
        dev[split] = [r for r in read(path) if r["slot"] == PRIMING]
        if not dev[split] or any(partition(r["game"]) != split for r in dev[split]):
            raise ValueError("Wrong development game or empty split")
    return (
        protected,
        dev,
        {
            "previous": digest(spec),
            "parent": config["parent"],
            "referee": reference["referee"],
        },
    )


def extra_rolls(rows, rng):
    for row in rows:
        used = {tuple(row["dice"])}
        while len(used) <= EXTRA:
            roll = tuple(sorted((rng.randint(1, 6), rng.randint(1, 6)), reverse=True))
            if roll not in used:
                used.add(roll)
                yield {k: row[k] for k in ("board", "game", "turn", "position")} | {"dice": roll}


def augment(dev, binary, protected):
    # The root is deliberately shared within a split. Protect every new
    # afterstate against history, then against subsequent splits and tests.
    rng = random.Random(ROLL_SEED)
    for split in ("valid", "train"):
        proposals = iter(extra_rolls(dev[split], rng))
        while batch := list(islice(proposals, 256)):
            for r, reply in zip(batch, native(binary, ["legal"], batch), strict=True):
                if reply["slot"] != PRIMING:
                    raise ValueError("Wrong contact direction")
                boards = reply["candidates"]
                keys = {key(b) for b in boards}
                if len(boards) < 2 or not protected.isdisjoint(keys):
                    continue
                protected.update(keys)
                yield {**r, **reply, "split": split}


def reserve(data, previous, binary):
    protected, dev, meta = prior_data(previous)
    print("Previously known boards", len(protected), flush=True)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "reserved"
        folder.mkdir()
        extra = list(augment(dev, binary, protected))
        counts = Counter(r["split"] for r in extra)
        if set(counts) != {"train", "valid"}:
            raise ValueError("No eligible extra rolls")
        write(folder / "extra.jsonl", extra)
        print("Additional decisions", counts, flush=True)
        snake = list(freeze(binary, protected, PER_GROUP, seed=SNAKE_SEED, special=()))
        write(folder / "snake.jsonl", snake)
        with (folder / "blocked.bin").open("xb") as out:
            out.writelines(sorted(protected))
        write_json(
            folder / "history.json",
            {
                **meta,
                "protocol": PROTOCOL,
                "binary": digest(binary),
                "baseline": digest(binary.with_name("stage12")),
                "count": len(protected),
                "sha256": digest(folder / "blocked.bin"),
                "extra": digest(folder / "extra.jsonl"),
                "snake": digest(folder / "snake.jsonl"),
                "roll_seed": ROLL_SEED,
                "snake_seed": SNAKE_SEED,
                "per_group": PER_GROUP,
                "game_seed": GAME_SEED,
                "games": GAMES,
                "augmentation": counts,
            },
        )
        folder.rename(data / "reserved")


def load_plan(data, binary):
    folder = data / "reserved"
    cfg = json.loads((folder / "history.json").read_bytes())
    if (
        cfg["protocol"],
        cfg["game_seed"],
        cfg["games"],
        cfg["snake_seed"],
        cfg["roll_seed"],
        cfg["per_group"],
    ) != (PROTOCOL, GAME_SEED, GAMES, SNAKE_SEED, ROLL_SEED, PER_GROUP):
        raise ValueError("Unexpected Stage 12.3 plan")
    checked(binary, cfg["binary"])
    checked(binary.with_name("stage12"), cfg["baseline"])
    return cfg


def annotate(roots, referee, workers):
    if workers < 1:
        raise ValueError("Expected positive worker count")
    with ThreadPoolExecutor(workers) as pool:
        batches = [roots[i : i + 32] for i in range(0, len(roots), 32)]
        for i, batch in enumerate(pool.map(lambda part: label(referee, part), batches)):
            yield from batch
            if (i + 1) % 16 == 0:
                print("Annotated", 32 * (i + 1), flush=True)


def prepare(data, previous, binary, referee, workers):
    cfg = load_plan(data, binary)
    checked(referee, cfg["referee"])
    old = checked(previous / "splits/development/training.json", cfg["previous"])
    spec = json.loads(old.read_bytes())
    dev = {}
    for split in ("valid", "train"):
        path = checked(old.parent / f"{split}.jsonl", spec[split])
        dev[split] = [r for r in read(path) if r["slot"] == PRIMING]
    roots = list(read(checked(data / "reserved/extra.jsonl", cfg["extra"])))
    raw = native(binary.with_name("stage12"), [], map(input_row, roots))
    for r, reply, ref in zip(roots, raw, annotate(roots, referee, workers), strict=True):
        if (
            r["position"] != ref["position"]
            or r["split"] != partition(r["game"])
            or reply["slot"] != PRIMING
        ):
            raise ValueError("Incorrect priming row")
        turn = {**r, **ref}
        decision(r["game"], turn, reply)
        dev[r["split"]].append(sample(r["game"], turn, reply))
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / "development"
        out.mkdir()
        files = {}
        for name, rows in dev.items():
            path = out / f"{name}.jsonl"
            write(path, rows)
            files[name] = digest(path)
            print(name, len(rows), "priming decisions", flush=True)
        write_json(
            out / "training.json",
            {
                **files,
                "protocol": PROTOCOL,
                "targets": [PRIMING],
                "parent": cfg["parent"],
                "plan": digest(data / "reserved/history.json"),
                "previous": cfg["previous"],
            },
        )
        out.rename(data / "development")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("reserve", "prepare"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--previous", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--gnubg", default="gnubg")
    parser.add_argument("--workers", type=int, default=3)
    args = parser.parse_args()
    args.data.mkdir(parents=True, exist_ok=True)
    output = args.data / ("reserved" if args.step == "reserve" else "development")
    if output.exists():
        raise FileExistsError(output)
    if args.step == "reserve":
        reserve(args.data, args.previous, args.binary)
    else:
        path = shutil.which(args.gnubg)
        if not path:
            parser.error("Provide GNUbg with embedded Python")
        prepare(args.data, args.previous, args.binary, Path(path).resolve(), args.workers)


if __name__ == "__main__":
    main()
