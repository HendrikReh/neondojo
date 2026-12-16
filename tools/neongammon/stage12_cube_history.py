"""Freeze and audit live cube histories independently of the policies being tested."""

import json
import os
import shutil
import subprocess
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import batched
from pathlib import Path

from generate_stage12 import digest, write_json
from gnubg_cube_history import CONTEXT, GAMES, SEED, choice
from gnubg_stage12 import START, flip, rolls
from holdout_stage12 import engine_input
from stage12_archive import archive, key
from stage122_positions import checked, identities, native, read, write
from stage125_prepare import load
from stage126 import prior

GENERATOR = Path(__file__).with_name("gnubg_cube_history.py").resolve()
DICE = [(a, b) for a in range(1, 7) for b in range(1, a + 1)]


def generate(data, workers):
    binary = Path(shutil.which("gnubg")).resolve()
    inputs = {
        "gnubg": digest(binary),
        "generator": digest(GENERATOR),
        "dice": digest(GENERATOR.with_name("gnubg_stage12.py")),
        "context": CONTEXT,
        "seed": SEED,
        "games": GAMES,
    }
    out = data / "histories"
    out.mkdir()
    sources = data / "sources"
    sources.mkdir(exist_ok=True)
    for path in (GENERATOR, GENERATOR.with_name("gnubg_stage12.py")):
        with (sources / path.name).open("xb") as snapshot:
            snapshot.write(path.read_bytes())

    def run(ids):
        proc = subprocess.run(
            [binary, "-tqr", "-p", GENERATOR],
            cwd=out,
            env=dict(
                os.environ,
                HISTORY_TOOLS=str(GENERATOR.parent),
                HISTORY_IDS=json.dumps(ids),
            ),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            check=False,
            timeout=900,
        )
        if proc.returncode or proc.stderr.strip():
            raise RuntimeError(proc.stderr[-1500:])
        return [digest(out / f"{i}.json") for i in ids]

    hashes = []
    with ThreadPoolExecutor(workers) as pool:
        for chunk in pool.map(run, batched(range(GAMES), 16)):
            hashes.extend(chunk)
            if len(hashes) % 64 == 0:
                print(len(hashes), "games", flush=True)
    checked(binary, inputs["gnubg"])
    checked(GENERATOR, inputs["generator"])
    checked(GENERATOR.with_name("gnubg_stage12.py"), inputs["dice"])
    write_json(out / "manifest.json", {"inputs": inputs, "sha256": hashes})


def replay(game, rows):
    """Rebuild the pre-roll context before consulting any policy under test."""
    board, owner, value = START, None, 1
    stream = rolls(SEED, game)
    done = False
    for turn, row in enumerate(rows):
        player = turn % 2
        if done or (
            row["game"],
            row["turn"],
            row["player"],
            tuple(row["board"]),
            row["owner"],
            row["value"],
        ) != (game, turn, player, board, owner, value):
            raise ValueError("Broken game chain or cube ownership")
        eligible = turn > 0 and owner in (None, player)
        if eligible != ("marks" in row):
            raise ValueError("Illegal offer opportunity")
        action = (
            choice(row["marks"]) if eligible else ("unavailable" if turn else "opening")
        )
        if action != row["action"]:
            raise ValueError("Wrong cube action")
        if action == "pass":
            if "dice" in row or "played" in row:
                raise ValueError("Dice after a pass")
            done = True
        else:
            if tuple(row["dice"]) != next(stream):
                raise ValueError("Bad dice history")
            if action == "take":
                owner, value = 1 - player, 2 * value
            done = not any(n > 0 for n in row["played"][1:])
            board = flip(row["played"])
        yield row
    if not done:
        raise ValueError("Truncated game")


def exclusions(earlier, previous):
    spec = load(earlier / "test/manifest.json")
    protected = prior(earlier, spec)
    for games, name in (("games", "games-test"), ("cube-games", "cube-test")):
        report = load(previous / name / "results.json")
        checked(previous / games / "manifest.json", report["games"])
        for _, row in archive(previous / games):
            protected.update(identities(engine_input(row)))
    for name in ("screen", "special"):
        folder = previous / name
        info = load(folder / "results.json")
        for r in read(checked(folder / "roots.jsonl", info["files"]["roots.jsonl"])):
            protected.update(identities(r))
    return protected


def history(data):
    src = data / "histories"
    spec = load(src / "manifest.json")
    info = spec["inputs"]
    if (info["context"], info["seed"], info["games"]) != (CONTEXT, SEED, GAMES):
        raise ValueError("Unexpected history protocol")
    # Verify the original source without executing code from the archive.
    checked(data / "sources" / GENERATOR.name, info["generator"])
    checked(data / "sources/gnubg_stage12.py", info["dice"])
    for game, sha in zip(range(GAMES), spec["sha256"], strict=True):
        yield from replay(game, load(checked(src / f"{game}.json", sha)))


def audit_histories(data, offers):
    eligible = (r for r in history(data) if "marks" in r)
    for turn, row in zip(eligible, offers, strict=True):
        if (
            any(turn[k] != row[k] for k in ("game", "turn", "board", "action"))
            or turn["value"] != row["cube_value"]
            or row["cube_owner"] != ("centered" if turn["owner"] is None else "player")
        ):
            raise ValueError("Frozen offer differs from the original history")


def scopes(lab, rows, protected):
    # Check the played board even on ineligible turns, including forced passes.
    # A cube choice comes before the dice, so check all 21 unordered rolls for leakage.
    probes = []
    for r in rows:
        dice = DICE if "marks" in r else [r["dice"]]
        for pair in dice:
            probes.append({"board": r["board"], "dice": pair})
    replies = iter(native(lab, ["legal"], probes))
    for r in rows:
        known = key(r["board"]) in protected
        slot = None
        for pair in DICE if "marks" in r else [r["dice"]]:
            reply = next(replies)
            if slot is not None and slot != reply["slot"]:
                raise ValueError("Slot depends on future dice")
            slot = reply["slot"]
            if (
                tuple(r.get("dice", ())) == tuple(pair)
                and r["played"] not in reply["candidates"]
            ):
                raise ValueError("Illegal checker play")
            if not known and any(key(b) in protected for b in reply["candidates"]):
                known = True
        if "marks" in r:
            yield {
                "game": r["game"],
                "turn": r["turn"],
                "board": r["board"],
                "cube_owner": "centered" if r["owner"] is None else "player",
                "cube_value": r["value"],
                "action": r["action"],
                "slot": slot,
                "prior": known,
            }
    if next(replies, None) is not None:
        raise ValueError("Extra legal sets")


def freeze(data, earlier, previous):
    lab = data / "examples/stage12_lab"
    before = digest(lab)
    manifest = data / "histories/manifest.json"
    frozen = digest(manifest)
    protected = exclusions(earlier, previous)
    print("Protected boards", len(protected), flush=True)
    rows = list(history(data))
    counts = Counter(r["action"] for r in rows)
    decisions = []
    for batch in batched(rows, 128):
        decisions.extend(scopes(lab, batch, protected))
    if counts["opening"] != GAMES or len(decisions) != sum(
        counts[k] for k in ("pass", "hold", "take")
    ):
        raise ValueError("Incomplete records")
    checked(lab, before)
    checked(manifest, frozen)
    out = data / "frozen"
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "frozen"
        folder.mkdir()
        path = folder / "offers.jsonl"
        write(path, decisions)
        report = {
            "history": frozen,
            "lab": before,
            "games": GAMES,
            "turns": len(rows),
            "actions": counts,
            "protected": len(protected),
            "offers": digest(path),
            "earlier": digest(earlier / "test/manifest.json"),
            "previous": {
                k: digest(previous / k / "results.json")
                for k in ("games-test", "cube-test", "screen", "special")
            },
        }
        write_json(folder / "manifest.json", report)
        folder.rename(out)
    print(report, flush=True)
