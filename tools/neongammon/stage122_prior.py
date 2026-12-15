"""Audit the sealed specialist sample against additional local PureTD banks."""

import argparse
import json
from pathlib import Path

from generate_stage12 import digest, write_json
from stage12_archive import PACK, key
from stage122_positions import checked, identities, native, read

FOLDERS = ("contact", "extreme", "gm", "pip-gap", "pre", "pre-split", "ranking")


def decode(x):
    """Reconstruct the checker counts from a PureTD perspective196 row."""
    import numpy as np

    if x.shape != (196,) or not np.isfinite(x).all():
        raise ValueError("Invalid feature vector")
    sides = x.reshape(2, 98)
    points = sides[:, :96].reshape(2, 24, 4)
    counts = np.rint(points[:, :, :3].sum(2) + 2 * points[:, :, 3]).astype(int)
    bar = np.rint(2 * sides[:, 96]).astype(int)
    off = np.rint(15 * sides[:, 97]).astype(int)
    if (
        np.any(counts[0] * counts[1])
        or np.any(counts < 0)
        or np.any(bar < 0)
        or np.any(off < 0)
        or not np.all(counts.sum(1) + bar + off == 15)
    ):
        raise ValueError("Invalid checker counts in archived bank")
    return [int(bar[1]), *(counts[0] - counts[1]).tolist(), int(bar[0])]


def collect(path, binary):
    import numpy as np

    sources, turns, keys = {}, {}, set()
    for name in FOLDERS:
        folder = path / name
        n_sources = len(sources)
        if not folder.is_dir():
            raise ValueError(f"Missing PureTD history {name}")
        for f in sorted(folder.rglob("*.npz")):
            with np.load(f, allow_pickle=False) as data:
                if "x" not in data:
                    continue
                sources[str(f.relative_to(path))] = digest(f)
                keys.update(key(decode(v)) for v in data["x"])
        for f in sorted(folder.rglob("*.jsonl")):
            for r in read(f):
                if not isinstance(r, dict) or "board" not in r:
                    continue
                b, dice = r["board"], r.get("dice")
                keys.add(key(b))
                if dice and all(dice):
                    turns[(tuple(b), tuple(dice))] = {"board": b, "dice": dice}
                sources[str(f.relative_to(path))] = None
        if len(sources) == n_sources:
            raise ValueError(f"No usable PureTD sources in {folder}")
    for name, value in sources.items():
        if value is None:
            sources[name] = digest(path / name)
    roots = list(turns.values())
    for i in range(0, len(roots), 256):
        chunk = roots[i : i + 256]
        for _, result in zip(chunk, native(binary, ["legal"], chunk), strict=True):
            keys.update(key(b) for b in result["candidates"])
    return keys, sources


def verify(data):
    path = data / "prior"
    meta = json.loads((path / "audit.json").read_bytes())
    checked(data / "special/freeze.json", meta["freeze"])
    keys = {
        bytes.fromhex(k) for k in checked(path / "keys.txt", meta["keys"]).read_text().splitlines()
    }
    if not keys or len(keys) != meta["count"] or any(len(k) != PACK.size for k in keys):
        raise ValueError("Invalid PureTD history")
    return keys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--runs", required=True, type=Path)
    args = parser.parse_args()
    keys, sources = collect(args.runs, args.binary)
    freeze = args.data / "special/freeze.json"
    frozen = json.loads(freeze.read_bytes())
    sample = read(checked(freeze.parent / "roots.jsonl", frozen["roots"]))
    conflicts = sum(not identities(r).isdisjoint(keys) for r in sample)
    print(len(keys), "identities from", len(sources), "PureTD files, overlaps", conflicts)
    if conflicts:
        raise ValueError("Previously used roots or alternatives in sample")
    out = args.data / "prior"
    out.mkdir(exist_ok=False)
    (out / "keys.txt").write_text("".join(k.hex() + "\n" for k in sorted(keys)))
    write_json(
        out / "audit.json",
        {
            "count": len(keys),
            "sources": sources,
            "freeze": digest(freeze),
            "keys": digest(out / "keys.txt"),
        },
    )


if __name__ == "__main__":
    main()
