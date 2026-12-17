"""Intersect a specific unlabelled proposal with the suite's frozen history."""

import argparse
import hashlib
import json
import subprocess
from pathlib import Path

import numpy as np
from generate_stage12 import write_json
from gnubg_stage12 import flip
from stage12_archive import PACK, archive, key
from stage12_cube_history import exclusions, history
from stage12_strength import prior_paths
from stage122_positions import blocked, checked, read
from stage122_prior import decode, verify
from suite_replay import LOCKS

LIVE = "354e0d42569824893b1b1eadadd12e9f05c084dd89c7b1329da2edcb0822edba"
SCREEN = "ab330871820ccab2e4893779c149b5616ebfa954dcbced23d1124f7dfe59e6fa"
SNAKE = "5bda9fad51593c2eee25db82b44a549ff6ee53d750b8403a1a5bdee323df74a7"
SAGE = "4e7aec455ea93764a2ab42d845d2390fc07a062a20f0c213ab6da440448d6672"
PURE = "3939378fa31376de1e52248e7535d3b24b9b882c503d43b17cfee8aa16f910c0"
RANKING = {
    "840201": "325cf4a7c57d7261479155a0589bd82c25731209dc5a354012137d9f7665ec55",
    "840202": "696ca919c82903948fb1f18afd5364a9e8e1735095a5f34a740f9578c46c27f6",
}


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def load(path):
    return json.loads(path.read_bytes())


def packet(path):
    with path.open("rb") as f:
        keys = set(iter(lambda: f.read(PACK.size), b""))
    if not keys or len(keys) * PACK.size != path.stat().st_size:
        raise ValueError(f"Truncated or repeated keys in {path.name}")
    return keys


def streams(archives, data, out):
    folder = data / "streams"
    meta = load(folder / "manifest.json")
    if (
        meta["sources"] != {str(k): list(v) for k, v in LOCKS.items()}
        or meta["runner"] != sha(data / "replay")
        or meta["games"] != 325184
    ):
        raise ValueError("Unexpected replay provenance")
    expected = set()
    for study, (inputs, _) in LOCKS.items():
        src = archives / f"centered-cube-126-{study:02d}"
        for *_, start, n in load(checked(src / "inputs.json", inputs))["arms"].values():
            expected.update(range(start, start + n))
    seen = set()
    for name, digest in meta["files"].items():
        path = folder / name
        record = load(path.with_suffix(".json"))
        spec = record["inputs"]
        first, count = spec["spec"][-2:]
        seeds = set(range(first, first + count))
        if (
            not seeds
            or seen & seeds
            or name != f"{first}-{count}.bin"
            or spec["runner"] != meta["runner"]
            or record["sha256"] != digest
            or not record["roots"]
            or record["roots"] * PACK.size != path.stat().st_size
        ):
            raise ValueError("Replay coverage mismatch")
        out.write(checked(path, digest).read_bytes())
        seen.update(seeds)
    if seen != expected or len(seen) != 81296 or meta["streams"] != len(seen):
        raise ValueError("Missing or repeated replay seeds")
    return len(seen)


def legacy(archives, sage, runs, snake, protected, out):
    old = archives / "stage12.2-2026-12-15"
    sources = load(checked(old / "history/history.json", SAGE))["sources"]
    for name, expected in sources.items():
        if name == "stage121":
            path = archives / "stage12.1-2026-12-15/standard/manifest.json"
        elif name.startswith("snake"):
            path = snake / (name + ".jsonl")
        else:
            path = sage / name
        checked(path, expected)
    banks = load(checked(old / "prior/audit.json", PURE))["sources"]
    for name, expected in banks.items():
        checked(runs / name, expected)
    earlier = blocked(old / "history")
    # One verified Stage 12.2 key has no checkers on either side. Keep it
    # protected, but there is no possible mover or legal expansion.
    earlier.remove(bytes(PACK.size))
    earlier.update(verify(old))
    if not earlier <= protected:
        raise ValueError("Legacy keys missing from inherited history")
    # These derived plans contain perspective196 features instead of x.
    ranking = set()
    for seed, expected in RANKING.items():
        for folder in ("fit-initial", "fit"):
            path = checked(runs / "ranking" / folder / seed / "plan.npz", expected)
        with np.load(path, allow_pickle=False) as data:
            ranking.update(key(decode(v)) for v in data["features"])
    # Some earlier banks preserved only the canonical key or a shortlist.
    # Conservatively regenerate alternatives for both possible movers.
    earlier.update(ranking)
    for k in sorted(earlier):
        out.write(k)
        out.write(PACK.pack(*flip(PACK.unpack(k))))
    return {
        "sources": len(sources),
        "puretd": len(banks),
        "derived": len(ranking),
        "additional": len(ranking - protected),
        "legacy_keys": len(earlier),
        "empty_legacy_keys": 1,
    }


def append_boards(out, rows):
    count = 0
    for row in rows:
        out.write(PACK.pack(*row["board"]))
        count += 1
    return count


def prepare(archives, sage, runs, snake, data, additional, private_manifest):
    query = load(data / "queries.json")
    if (
        query["keys"] != sha(data / "queries.bin")
        or query["raw"] != sha(data / "proposed.jsonl")
        or query["unique"] * PACK.size != (data / "queries.bin").stat().st_size
    ):
        raise ValueError("Proposal digest mismatch")
    earlier, previous, live = prior_paths(archives)
    meta = load(checked(live / "frozen/manifest.json", LIVE))
    checked(earlier / "test/manifest.json", meta["earlier"])
    checked(
        earlier / "review/results.json",
        "46ffa3d6a4ee022500e6b54bbfb8ab2ddc9eccf85deaa709f4a2711451117cab",
    )
    checked(live / "histories/manifest.json", meta["history"])
    for name, digest in meta["previous"].items():
        checked(previous / name / "results.json", digest)
    checked(previous / "screen-500k.jsonl", SCREEN)
    protected = exclusions(earlier, previous)
    if len(protected) != meta["protected"]:
        raise ValueError("Incomplete inherited exclusions")
    proposals = packet(data / "queries.bin")
    with (data / "inherited.hits").open("xb") as f:
        f.writelines(sorted(protected & proposals))
    del proposals
    print("Verified inherited history", len(protected), flush=True)
    spec = {
        "queries": sha(data / "queries.json"),
        "inherited": len(protected),
        "replay": sha(data / "streams/manifest.json"),
        "driver": sha(Path(__file__)),
        "binary": sha(data / "suite_contacts"),
        "live": LIVE,
        "stage122": SAGE,
        "prior": PURE,
        "ranking": RANKING,
        "snake_manifest": SNAKE,
        "screen_source": SCREEN,
    }
    with (data / "roots.bin").open("xb") as out:
        spec["streams"] = streams(archives, data, out)
        spec["cross_project"] = legacy(archives, sage, runs, snake, protected, out)
        del protected
        spec["live_turns"] = append_boards(out, history(live))
        for name in ("games", "cube-games"):
            spec[name] = append_boards(out, (r for _, r in archive(previous / name)))
        folder = snake / "snake-independent-7200"
        selection = load(checked(folder / "freeze.json", SNAKE))
        spec["snake"] = append_boards(
            out, read(checked(folder / "roots.jsonl", selection["roots"]))
        )
        extra = load(checked(data / "additional-roots.json", additional))
        checked(data / "additional.json", extra["sources"])
        extra_boards = checked(data / "additional.bin", extra["sha256"])
        if (
            not extra["keys"]
            or extra_boards.stat().st_size != PACK.size * 2 * extra["keys"]
        ):
            raise ValueError("Invalid additional bank coverage")
        out.write(extra_boards.read_bytes())
        spec["additional"] = additional
        private = load(checked(data / "private.json", private_manifest))
        raw = checked(data / "private.bin", private["sha256"])
        if (
            not private["rows"]
            or not private["active"]
            or not private["roots"]
            or raw.stat().st_size != PACK.size * private["roots"]
        ):
            raise ValueError("Invalid local coverage")
        out.write(raw.read_bytes())
        spec["private"] = sha(data / "private.json")
    if spec["live_turns"] != meta["turns"] or spec["snake"] != 7200:
        raise ValueError("Missing live or specialist histories")
    spec["roots"] = sha(data / "roots.bin")
    spec["inherited_hits"] = sha(data / "inherited.hits")
    write_json(data / "prepared.json", spec)
    print("Verified archived inputs", spec["cross_project"], flush=True)


def intersect(archives, data, expected):
    spec = load(checked(data / "prepared.json", expected))
    _, previous, _ = prior_paths(archives)
    query = load(checked(data / "queries.json", spec["queries"]))
    probes = checked(data / "queries.bin", query["keys"])
    binary = checked(data / "suite_contacts", spec["binary"])
    screen = checked(previous / "screen-500k.jsonl", SCREEN)
    roots = checked(data / "roots.bin", spec["roots"])
    checked(data / "inherited.hits", spec["inherited_hits"])
    for name, mode, source in (("screen", "screen", screen), ("cube", "expand", roots)):
        with (data / f"{name}.hits").open("xb") as f:
            subprocess.run([binary, mode, probes, source], stdout=f, check=True)
    checked(binary, spec["binary"])
    checked(probes, query["keys"])
    checked(screen, SCREEN)
    checked(roots, spec["roots"])
    union = set()
    hits = {}
    for name in ("inherited", "screen", "cube"):
        path = data / f"{name}.hits"
        keys = packet(path)
        hits[name] = {"sha256": sha(path), "keys": len(keys)}
        union.update(keys)
    if not union <= packet(probes):
        raise ValueError("Out-of-scope hit")
    with (data / "blocked.bin").open("xb") as f:
        f.writelines(sorted(union))
    write_json(
        data / "history.json",
        {
            **spec,
            "prepared": expected,
            "hits": hits,
            "unique": len(union),
            "screen_games": 500000,
            "blocked": sha(data / "blocked.bin"),
        },
    )
    print("Excluded identities", len(union), sha(data / "history.json"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archives", type=Path)
    parser.add_argument("data", type=Path)
    commands = parser.add_subparsers(dest="action", required=True)
    sources = commands.add_parser("prepare")
    for arg in ("sage", "runs", "snake"):
        sources.add_argument(arg, type=Path)
    sources.add_argument("additional", help="SHA-256 of additional-roots.json")
    sources.add_argument("private_manifest", help="SHA-256 of the local board receipt")
    commands.add_parser("intersect").add_argument(
        "expected", help="SHA-256 of prepared.json"
    )
    options = vars(parser.parse_args())
    {"prepare": prepare, "intersect": intersect}[options.pop("action")](**options)
