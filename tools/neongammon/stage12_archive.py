"""Validate independent Stage 12.1 games and exclude previously used positions."""

import gzip
import json
import math
import struct
from pathlib import Path

from generate_stage12 import digest
from gnubg_stage12 import CONTEXT, START, flip, rolls

PACK = struct.Struct("26b")


def key(board):
    """Ignore dice and identify a position in either player's orientation."""
    return PACK.pack(*min(tuple(board), flip(board)))


def known_positions(checkout, extra=()):
    """Block roots and recorded successors from earlier experiments, before scoring."""
    blocked = set()
    hashes = {}

    def remember(row):
        blocked.add(key(row["board"]))
        if row.get("played_board") is not None:
            blocked.add(key(row["played_board"]))
        for board in row.get("candidates", ()):
            blocked.add(key(board))
        for field in ("moves", "xg_moves"):
            for move in row.get(field, ()):
                blocked.add(key(move["board"]))

    def source(name):
        path = checkout / name
        if not path.stat().st_size:
            raise ValueError(f"Empty exclusion source: {name}")
        hashes[str(name)] = digest(path)
        return path

    for folder, fields in [
        ("benchmark_pr", ("decisions",)),
        ("benchmark_cubeful_pr", ("checker_decisions", "cube_decisions")),
    ]:
        data = json.loads(source(f"data/{folder}/decisions.json").read_bytes())
        for field in fields:
            for row in data[field]:
                remember(row)
    for folder in ("money_benchmark", "match_benchmark/5pt"):
        with gzip.open(source(f"data/{folder}/benchmark.json.gz")) as stream:
            for row in json.load(stream)["decisions"]:
                remember(row)

    # Include additional historical comparisons if present on this checkout.
    pasko = "data/pasko_money_benchmark/benchmark.json.gz"
    if (checkout / pasko).is_file():
        with gzip.open(source(pasko)) as stream:
            for row in json.load(stream)["decisions"]:
                remember(row)
    for path in sorted((checkout / "data/multi_ply_benchmark").glob("*.json")):
        for record in json.loads(source(path.relative_to(checkout)).read_bytes())["positions"]:
            remember(record["inputs"])
            if record.get("post_move_inputs"):
                remember(record["post_move_inputs"])
    for path in sorted((checkout / "data").rglob("*.sidecar.jsonl")):
        with source(path.relative_to(checkout)).open() as stream:
            for line in stream:
                if line.strip():
                    remember(json.loads(line))

    for part in ("contact_xg4ply", "race_xg4ply"):
        with source(f"data/benchmark_pr_xg/{part}/xg_reference.jsonl").open() as stream:
            for line in stream:
                remember(json.loads(line))
    specialists = Path("backgame_ref_positions/benchmark")
    names = {p.name for p in (checkout / specialists).glob("* rollout.jsonl")}
    required = {f"{a}{b} backgame" for a in range(2, 6) for b in range(1, a)}
    required.update(("containment", "massive backgame", "snake broad"))
    if not all(f"{name} rollout.jsonl" in names for name in required):
        raise ValueError("Missing prior backgame references")
    for name in sorted(names):
        with source(specialists / name).open() as stream:
            for line in stream:
                if line.strip():
                    remember(json.loads(line))

    # Standalone NeonGammon stores 26 checker counts followed by optional targets.
    files = sorted(
        p for p in (checkout / "data").iterdir() if p.name.endswith(("-data", "-rollout"))
    )
    if not any(p.name == "s11-bg-snake-rollout" for p in files):
        raise ValueError("Missing Stage 11R specialist training data")
    for path in files:
        with source(path.relative_to(checkout)).open("rb") as stream:
            for line in stream:
                if line.strip():
                    blocked.add(key(tuple(map(int, line.split()[:26]))))

    for index, path in enumerate(extra):
        if not path.stat().st_size:
            raise ValueError(f"Empty exclusion source: {path}")
        hashes[f"additional_{index}"] = digest(path)
        with path.open() as stream:
            for line in stream:
                remember(json.loads(line))
    return blocked, hashes


def check_game(game, seed, index):
    """Replay the dice and the referee's best line to a genuine terminal."""
    if game["game"] != index or game["seed"] != seed or not game["rows"]:
        raise ValueError(f"Incorrect game identity or empty game {index}")
    if game["rows"][0]["position"] != "4HPwATDgc/ABMA":
        raise ValueError(f"Nonstandard opening in game {index}")
    board = START
    rng = rolls(seed, index)
    for turn, row in enumerate(game["rows"]):
        if row["turn"] != turn or tuple(row["board"]) != board or tuple(row["dice"]) != next(rng):
            raise ValueError(f"Broken game sequence at {index}/{turn}")
        moves = row["moves"]
        if moves:
            scores = [m[2] for m in moves]
            if (
                not all(math.isfinite(x) and abs(x) <= 3.000001 for x in scores)
                or scores[0] != max(scores)
                or len({tuple(m[1]) for m in moves}) != len(moves)
            ):
                raise ValueError(f"Bad alternatives at {index}/{turn}")
            board = moves[0][1]
        over = not any(n > 0 for n in board[1:])
        if over != (turn == len(game["rows"]) - 1):
            raise ValueError(f"Premature or missing game end at {index}/{turn}")
        board = flip(board)


def archive(folder):
    manifest = folder / "manifest.json"
    data = json.loads(manifest.read_bytes())
    spec = data["config"]
    if (
        spec != json.loads((folder / "config.json").read_bytes())
        or spec["protocol"] != "stage12.1"
        or spec["context"] != CONTEXT
        or spec["generator_sha256"] != digest(folder / "generator.py.txt")
        or len(data["sha256"]) != spec["games"]
        or spec["games"] <= 0
    ):
        raise ValueError("Invalid archive or generation protocol")
    for index, expected in enumerate(data["sha256"]):
        path = folder / f"{index}.json"
        if digest(path) != expected:
            raise ValueError(f"Changed game {index}")
        game = json.loads(path.read_bytes())
        check_game(game, spec["seed"], index)
        for row in game["rows"]:
            yield index, row


def exclusion(row, blocked, seen):
    """One reason per turn. Never use the engines' choices to select the sample."""
    moves = row["moves"]
    if not moves:
        return "pass"
    if len(moves) == 1:
        return "forced"
    root = key(row["board"])
    if root in blocked:
        return "prior_root"
    if any(key(move[1]) in blocked for move in moves):
        return "prior_successor"
    if root in seen:
        return "duplicate_root"
    seen.add(root)
    return None
