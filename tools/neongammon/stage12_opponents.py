"""Fixed cross-family and deeper opponents for the 1-ply Jacoby correction."""

import argparse
import json
import os
from pathlib import Path

import stage12_strength as paired
from generate_stage12 import digest
from stage124_reference import fingerprint

# Opponent, opponent ply, tested ply, first dice seed, number of streams.
ARMS = {
    "tachiai1": ("tachiai", 1, 1, 1260700000, 32768),
    "tachiai2": ("tachiai", 2, 1, 1260740000, 4096),
    "stage12deep": ("stage12", 2, 1, 1260750000, 2048),
    "tachiai3": ("tachiai", 3, 1, 1260760000, 128),
}
DEEP = ("tachiai2", "stage12deep")
SEED = 12607


def inputs(data, archives, binary):
    # The earlier referee and the app have different home variable names.
    # Fingerprint exactly the installation the app's opponent will open.
    home = os.environ.get("NEONDOJO_BGBLITZ_HOME") or "/Applications/BGBlitz"
    if (
        Path(os.environ.get("BGBLITZ_HOME", "/Applications/BGBlitz")).resolve()
        != Path(home).resolve()
    ):
        raise ValueError("Set both BGBlitz home variables to the same installation")
    stamp = fingerprint(binary)
    prior = archives / "centered-cube-126-02/review.json"
    if stamp["files"] != json.loads(prior.read_text())["referee"]["files"]:
        raise ValueError("TachiAI weights or bearoff data changed")
    return {
        **stamp,
        "arms": {k: list(v) for k, v in ARMS.items()},
        "deep": list(DEEP),
        "bootstrap_seed": SEED,
        "plan": digest(data / "plan.md"),
        "driver": digest(Path(__file__)),
        "paired": digest(Path(paired.__file__)),
    }


def shards(data):
    return {
        str(path.relative_to(data)): digest(path)
        for name in ARMS
        for path in sorted((data / name).glob("*.jsonl"))
    }


def lock(path, expected, *, create):
    if create and not path.exists():
        paired.save(path, expected)
    if json.loads(path.read_text()) != expected:
        raise ValueError(f"Study inputs or results changed in {path}")


def run(data, archives, binary, *, generate):
    manifest = data / "inputs.json"
    if (
        generate
        and not manifest.exists()
        and any((data / arm).exists() for arm in ARMS)
    ):
        raise ValueError("Refusing to adopt games without frozen inputs")
    stamp = inputs(data, archives, binary)
    lock(manifest, stamp, create=generate)
    if generate and not (data / "shards.json").exists():
        for name, (opponent, *_) in ARMS.items():
            workers = 3 if opponent == "stage12" else 6
            paired.games(data, binary, name, workers, arms=ARMS)
        lock(manifest, inputs(data, archives, binary), create=False)
    lock(data / "shards.json", shards(data), create=generate)
    results = paired.summarize(data, arms=ARMS, combined=DEEP, seed=SEED)
    results["equal_2ply"] = results.pop("primary")
    lock(data / "results.json", results, create=generate)
    print(json.dumps(results, indent=2, allow_nan=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("games", "audit"))
    for name in ("data", "archives", "binary"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    run(args.data, args.archives, args.binary, generate=args.step == "games")


if __name__ == "__main__":
    main()
