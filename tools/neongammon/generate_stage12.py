#!/usr/bin/env python3
"""Build a resumable, model-independent Stage 12.1 referee archive."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

from gnubg_stage12 import CONTEXT

GENERATOR = Path(__file__).with_name("gnubg_stage12.py").resolve()
GAMES = 800
SEED = 12120261215


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_json(path, value):
    tmp = path.with_suffix(".tmp")
    tmp.write_text(
        json.dumps(value, allow_nan=False, sort_keys=True, indent=2) + "\n", encoding="utf-8"
    )
    tmp.replace(path)


def generate(folder, binary, seed, games):
    env = dict(os.environ, STAGE12_SEED=str(seed), STAGE12_GAMES=json.dumps(games))
    result = subprocess.run(
        [binary, "-tqr", "-p", GENERATOR],
        env=env,
        cwd=folder,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        check=False,
        text=True,
        timeout=600,
    )
    missing = [g for g in games if not (folder / f"{g}.json").is_file()]
    # Embedded Python exceptions don't always change the GNUbg exit code.
    if result.returncode or missing:
        raise RuntimeError(f"GNUbg failed for games {missing}: {result.stderr[-1500:]}")
    return len(games)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--gnubg", default="gnubg")
    parser.add_argument("--workers", type=int, default=6)
    parser.add_argument("--games", type=int, default=GAMES)
    parser.add_argument("--seed", type=int, default=SEED)
    args = parser.parse_args()
    binary = shutil.which(args.gnubg)
    if not binary or args.games < 1 or args.workers < 1:
        parser.error("Provide GNUbg with embedded Python and positive game/worker counts")
    binary = Path(binary).resolve()
    version = subprocess.check_output([binary, "--version"], text=True).splitlines()[0]
    spec = {
        "protocol": "stage12.1",
        "seed": args.seed,
        "games": args.games,
        "gnubg": version,
        "context": CONTEXT,
        "binary_sha256": digest(binary),
        "generator_sha256": digest(GENERATOR),
    }
    folder = args.folder
    folder.mkdir(parents=True, exist_ok=True)
    config = folder / "config.json"
    snapshot = folder / "generator.py.txt"
    if not any(folder.iterdir()):
        # Keep the exact source with its data. Only the checkout's code is executed.
        shutil.copyfile(GENERATOR, snapshot)
        write_json(config, spec)
    elif not config.exists() or json.loads(config.read_text()) != spec:
        parser.error("Use a new directory for different generation settings")
    if digest(snapshot) != spec["generator_sha256"]:
        parser.error("Archived generator changed")
    manifest = folder / "manifest.json"
    pending = [g for g in range(args.games) if not (folder / f"{g}.json").exists()]
    if manifest.exists() and pending:
        parser.error("Incomplete sealed archive")
    done = args.games - len(pending)
    print(f"{version}, {done}/{args.games} games present")
    with ThreadPoolExecutor(args.workers) as pool:
        tasks = [
            pool.submit(generate, folder, binary, args.seed, pending[i : i + 8])
            for i in range(0, len(pending), 8)
        ]
        for task in as_completed(tasks):
            done += task.result()
            print(f"{done}/{args.games} games")
    if digest(GENERATOR) != spec["generator_sha256"] or digest(binary) != spec["binary_sha256"]:
        raise RuntimeError("Generator or GNUbg changed during generation")
    hashes = [digest(folder / f"{g}.json") for g in range(args.games)]
    data = {"config": spec, "sha256": hashes}
    if manifest.exists():
        if json.loads(manifest.read_text()) != data:
            raise ValueError("Sealed reference changed")
    else:
        write_json(manifest, data)
    print("Manifest SHA-256", digest(manifest))


if __name__ == "__main__":
    main()
