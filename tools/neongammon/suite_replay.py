"""Recover complete pre-roll exclusion sets from the frozen centered-cube games."""

import argparse
import json
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import batched
from pathlib import Path

import stage12_strength as paired
from generate_stage12 import digest, write_json
from gnubg_stage12 import START
from stage12_archive import PACK
from stage122_positions import checked, read

# Inputs bind the engine, seeds and rules. Each second digest commits to every
# result shard including both seats and the two independent SHA-256 traces.
LOCKS = {
    5: (
        "12fc677dd5417f9e3317a8b2d6f306b753ed5da6fee4a0230ab5b734891fdb2b",
        "073bb42faf34a36fd08eda28e7a24f7b485bb8308099b3d4563e681847e9be26",
    ),
    6: (
        "7d8de6f5653a6f360045098d349c29eb30c971e56f24aa32c942c396ad035130",
        "1c0668ce2de4963f0fac8d9885c8f2eccf184b43f17dc604e82002dccd7d2fd5",
    ),
    7: (
        "9ddc7b1d01992eb4ae86016a401cc59d27335f559172776f64e2e86d5974d387",
        "6104f12c1ac7165ffb7a74286cb3ae13396c8ef7edb88520cdab80b77498daa3",
    ),
    8: (
        "3bab39f8395f5656199605065931d57c2a1d08271c8d1aa96a0857b2ba2b425f",
        "41acdab1ab0a704760de0e784abb5e8e0a306de85662c9e896cc00946dafd50d",
    ),
}


def unpack(actual, expected):
    roots = set()
    for field in ("old", "new"):
        game = actual[field]
        boards = game.pop("roots")
        if (
            len(boards) != game["turns"] + int(game["dropped"])
            or tuple(boards[0]) != START
        ):
            raise ValueError("Incomplete pre-roll history")
        roots.update(PACK.pack(*board) for board in boards)
    if actual != expected:
        raise ValueError(
            f"Trace or outcome drift at {expected['seed']}/{expected['seat']}"
        )
    return roots


def recover(binary, runner_sha, directory, source, paths, spec):
    opponent, depth, tested, first, count = spec
    key = f"{first}-{count}"
    packet = directory / (key + ".bin")
    receipt = directory / (key + ".json")
    inputs = {"source": paths, "spec": list(spec), "runner": runner_sha}
    if receipt.exists():
        record = json.loads(receipt.read_bytes())
        if inputs != record["inputs"]:
            raise ValueError("Changed inputs on replay resume")
        for name, sha in paths.items():
            checked(source / name, sha)
        checked(packet, record["sha256"])
        return record
    expected = [
        row for name, sha in paths.items() for row in read(checked(source / name, sha))
    ]
    seeds = list(range(first, first + count))
    actual = paired.invoke(
        binary,
        {
            "mode": "games",
            "opponent": opponent,
            "depth": depth,
            "tested_depth": tested,
            "seeds": seeds,
            "history": True,
        },
    )
    roots = set()
    order = ((seed, seat) for seed in seeds for seat in range(2))
    for (seed, seat), row, prior in zip(order, actual, expected, strict=True):
        paired.validate(prior, seed, seat)
        roots.update(unpack(row, prior))
    with tempfile.TemporaryDirectory(dir=directory) as tmp:
        tmp = Path(tmp)
        data = tmp / packet.name
        data.write_bytes(b"".join(sorted(roots)))
        record = {"inputs": inputs, "sha256": digest(data), "roots": len(roots)}
        write_json(tmp / receipt.name, record)
        data.replace(packet)
        (tmp / receipt.name).replace(receipt)
    return record


def replay(archives, binary, out):
    out.mkdir(parents=True, exist_ok=True)
    runner_sha = digest(binary)
    records = {}
    seen = set()
    for study, (input_sha, file_sha) in LOCKS.items():
        src = archives / f"centered-cube-126-{study:02d}"
        inputs = json.loads(checked(src / "inputs.json", input_sha).read_bytes())
        lock = "frozen.json" if study in (5, 6) else "shards.json"
        files = json.loads(checked(src / lock, file_sha).read_bytes())
        if study == 5:
            files = files["sources"]
        elif study == 8:
            # stage12_timing records paths relative to its sole development arm.
            files = {f"development/{name}": sha for name, sha in files.items()}
        pending = set(files)
        for arm, (opponent, depth, tested, start, n) in inputs["arms"].items():
            seeds = set(range(start, start + n))
            if seen & seeds:
                raise ValueError("Reused stream in the archive")
            seen.update(seeds)
            stride = 128 if depth == 1 else 4
            parts = range(start, start + n, stride)
            workers = 3 if opponent == "stage12" and depth > 1 else 6

            jobs = []
            for chunk in batched(parts, 1 if depth == 1 else 4):
                names = {f"{arm}/{i}.jsonl": files[f"{arm}/{i}.jsonl"] for i in chunk}
                spec = (
                    opponent,
                    depth,
                    tested,
                    chunk[0],
                    min(start + n - chunk[0], len(chunk) * stride),
                )
                jobs.append((binary, runner_sha, out, src, names, spec))

            total = 0
            with ThreadPoolExecutor(workers) as pool:
                for record in pool.map(lambda args: recover(*args), jobs):
                    for name in record["inputs"]["source"]:
                        pending.remove(name)
                    first, count = record["inputs"]["spec"][-2:]
                    records[f"{first}-{count}.bin"] = record["sha256"]
                    total += count
                    if total % (4096 if depth == 1 else 256) == 0 or total == n:
                        print(study, arm, total, "of", n, flush=True)
        if pending:
            raise ValueError("Unaccounted game shards")
    if len(seen) != 81296:
        raise ValueError("Wrong number of historical streams")
    checked(binary, runner_sha)
    write_json(
        out / "manifest.json",
        {
            "streams": len(seen),
            "games": 4 * len(seen),
            "runner": digest(binary),
            "sources": LOCKS,
            "files": records,
        },
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    replay(args.archives, args.binary.resolve(), args.out)
