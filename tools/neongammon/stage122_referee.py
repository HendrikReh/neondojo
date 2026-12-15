"""Score frozen Snake and backgame alternatives with an independent GNUbg referee."""

import argparse
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def referee():
    import gnubg

    sys.path.insert(0, os.environ["STAGE122_TOOLS"])
    from gnubg_stage12 import CONTEXT, after, native, setup

    setup(gnubg)
    with Path("roots.json").open() as roots, Path("labels.jsonl").open("x") as stream:
        for root in json.load(roots):
            board, dice = root["board"], root["dice"]
            pos = gnubg.positionid(native(board))
            gnubg.command("set board " + pos)
            gnubg.command(f"set dice {dice[0]} {dice[1]}")
            info = gnubg.posinfo()
            if gnubg.board() != native(board) or info["turn"] or info["dice"] != tuple(dice):
                raise ValueError(f"Bad root at {pos}")
            hints = gnubg.hint(10000)
            if hints["hinttype"] != "chequer":
                raise ValueError(f"Bad hint at {pos}")
            moves = []
            for item in hints["hint"]:
                if item["type"] != "eval" or item["context"] != CONTEXT:
                    raise ValueError(f"Wrong depth at {pos}")
                name = item["move"]
                moves.append([name, after(board, gnubg.parsemove(name)), item["equity"]])
            gnubg.command("clear hint")
            validate(root, moves)
            print(
                json.dumps(
                    {"position": pos, "moves": moves}, allow_nan=False, separators=(",", ":")
                ),
                file=stream,
            )


def validate(root, moves):
    scores = [m[2] for m in moves]
    expected = sorted(map(tuple, root["candidates"]))
    if (
        len(moves) < 2
        or len(set(expected)) != len(moves)
        or sorted(tuple(m[1]) for m in moves) != expected
        or not all(math.isfinite(x) and abs(x) <= 3.000001 for x in scores)
        or scores[0] != max(scores)
    ):
        raise ValueError("Incomplete, unordered or invalid reference")


def label(gnubg, rows):
    script = Path(__file__).resolve()
    with tempfile.TemporaryDirectory() as temp:
        (Path(temp) / "roots.json").write_text(json.dumps(rows))
        proc = subprocess.run(
            [gnubg, "-tqr", "-p", script],
            cwd=temp,
            env=dict(os.environ, STAGE122_TOOLS=str(script.parent)),
            capture_output=True,
            timeout=600,
            text=True,
            check=False,
        )
        path = Path(temp) / "labels.jsonl"
        labels = list(map(json.loads, path.read_text().splitlines())) if path.exists() else []
        if proc.returncode or len(labels) != len(rows):
            raise RuntimeError(f"GNUbg label failure: {proc.stderr[-1500:]}")
        for root, ref in zip(rows, labels, strict=True):
            validate(root, ref["moves"])
        return labels


def main():
    from generate_stage12 import digest, write_json
    from gnubg_stage12 import CONTEXT
    from stage122_positions import checked, read, write

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--gnubg", default="gnubg")
    args = parser.parse_args()
    binary = shutil.which(args.gnubg)
    if not binary or args.workers < 1:
        parser.error("Provide GNUbg and a positive worker count")
    executable = Path(binary).resolve()
    freeze = args.folder / "freeze.json"
    frozen = json.loads(freeze.read_bytes())
    roots = list(read(checked(args.folder / "roots.jsonl", frozen["roots"])))
    if len(roots) != 16 * frozen["per_group"]:
        raise ValueError("Incomplete special sample")
    config = {
        "freeze": digest(freeze),
        "referee": digest(executable),
        "context": CONTEXT,
        "version": subprocess.check_output([executable, "--version"], text=True).splitlines()[0],
        "worker": digest(Path(__file__)),
    }
    dest = args.folder / "reference"
    dest.mkdir(exist_ok=False)
    shutil.copyfile(Path(__file__), dest / "worker.py.txt")
    batch = [roots[i : i + 32] for i in range(0, len(roots), 32)]

    def run():
        total = 0
        with ThreadPoolExecutor(args.workers) as pool:
            for labels in pool.map(lambda rows: label(executable, rows), batch):
                yield from labels
                total += len(labels)
                if total % 320 == 0 or total == len(roots):
                    print(f"{total}/{len(roots)} roots", flush=True)

    write(dest / "labels.jsonl", run())
    checked(executable, config["referee"])
    checked(freeze, config["freeze"])
    checked(Path(__file__), config["worker"])
    write_json(dest / "manifest.json", dict(**config, labels=digest(dest / "labels.jsonl")))


if __name__ == "__main__":
    if "STAGE122_TOOLS" in os.environ:
        referee()
    else:
        main()
