"""Direct Jacoby money cube control on held-out, non-Snake contact decisions."""

import argparse
import json
import math
import os
import random
import shutil
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path


def referee():
    import gnubg

    sys.path.insert(0, os.environ["STAGE126_REFEREE"])
    from gnubg_stage12 import native

    # GNUbg copies Jacoby into the session at creation time.
    for cmd in (
        "set player both human",
        "set automatic roll off",
        "set threads 1",
        "set jacoby on",
        "set beavers 0",
        "new session",
        "set turn 0",
    ):
        gnubg.command(cmd)
    depth = int(os.environ["STAGE126_CUBE_PLIES"])
    context = gnubg.evalcontext(1, depth, 1, 1, 0.0)
    if context["cubeful"] != 1 or context["plies"] != depth:
        raise ValueError("Unexpected cubeful depth")
    with Path("scores.jsonl").open("x") as out:
        for i, row in enumerate(json.loads(Path("cases.json").read_bytes())):
            value = row["cube_value"]
            owner = {"centered": -1, "player": 0}[row["cube_owner"]]
            ci = gnubg.cubeinfo(value, owner, 0, 0, (0, 0), 0, 0)
            if (
                ci["move"],
                ci["matchto"],
                ci["jacoby"],
                ci["beavers"],
                ci["cubeowner"],
                ci["cube"],
            ) != (0, 0, 1, 0, owner, value):
                raise ValueError("Unexpected money rules")
            _, nd, dt, dp, *_ = gnubg.cfevaluate(native(row["board"]), ci, context)
            print(json.dumps([i, nd, dt, dp], allow_nan=False), file=out)


def cases(rows):
    by_game = defaultdict(list)
    for r in rows:
        if 1 <= r["slot"] <= 16 and r["turn"] > 0:
            by_game[r["game"]].append(r)
    rng = random.Random(1261301)
    for game in sorted(by_game):
        r = rng.choice(by_game[game])
        for owner, value in [("centered", 1), ("player", 2)]:
            yield {
                "game": game,
                "turn": r["turn"],
                "board": r["board"],
                "dice": None,
                "cube_value": value,
                "cube_owner": owner,
                "beaver": False,
            }


def grade(row, marks, picks):
    nd, dt, dp = marks
    if not all(map(math.isfinite, marks)) or dp != 1.0:
        raise ValueError("Invalid money equity or cube units")
    if len(picks) != 2 or any(
        len(p) != 2 or any(type(v) is not bool for v in p) for p in picks
    ):
        raise ValueError("Incomplete cube response")
    offer = min(dt, dp)
    labels = ("stage11r", "stage12")
    for action in ["offer", "response"] if offer > nd else ["offer"]:
        loss = {}
        for label, (double, take) in zip(labels, picks, strict=True):
            if action == "offer":
                gap = max(nd, offer) - (offer if double else nd)
            else:
                gap = (dt if take else dp) - offer
            loss[label] = 1000 * gap
        yield {
            "cluster": row["game"],
            "turn": row["turn"],
            "owner": row["cube_owner"],
            "action": action,
            "marks": marks,
            "picks": picks,
            "loss_meq": loss,
        }


def cash_on_pass(offer):
    """Replay only the centered Jacoby offer. Never change the receiver's choice."""
    if offer["owner"] != "centered" or offer["action"] != "offer":
        raise ValueError("Expected a centered offer")
    double, take = offer["picks"][1]
    changed = not double and not take
    before = offer["loss_meq"]["stage12"]
    nd, dt, dp = offer["marks"]
    after = 1000 * max(0.0, nd - min(dt, dp)) if changed else before
    return {
        **offer,
        "changed": changed,
        "loss_meq": {**offer["loss_meq"], "cash": after},
    }


def run(data, engine, depth, holdout):
    from generate_stage12 import digest, write_json
    from stage122_benchmark import paired
    from stage122_positions import checked, native, read, write
    from stage125_prepare import load

    source = data / ("cube-test" if holdout else "games-test")
    report = load(source / "results.json")
    rows = read(checked(source / "roots.jsonl", report["files"]["roots.jsonl"]))
    points = list(cases(rows))
    gnubg = checked(Path(shutil.which("gnubg")).resolve(), report["inputs"]["gnubg"])
    base = "money-holdout" if holdout else "money"
    destination = data / (base if depth == 2 else base + "-deep")
    if destination.exists():
        raise FileExistsError(destination)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        path = Path(tmp)
        write_json(path / "cases.json", points)
        if depth == 3:
            baseline = load(data / base / "results.json")
            checked(path / "cases.json", baseline["cases"])
            checked(engine, baseline["engine"])
        script = Path(__file__).resolve()
        proc = subprocess.run(
            [gnubg, "-tqr", "-p", script],
            cwd=path,
            text=True,
            timeout=1800,
            env=dict(
                os.environ,
                STAGE126_REFEREE=str(script.parent),
                STAGE126_CUBE_PLIES=str(depth),
            ),
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            check=False,
        )
        scores = path / "scores.jsonl"
        if proc.returncode or not scores.is_file() or proc.stderr.strip():
            raise RuntimeError(proc.stderr[-1500:])
        choices = native(engine, ["--cubeful"], points)
        if depth == 3:
            prior = checked(data / base / "decisions.jsonl", baseline["decisions"])
            if choices != [d["picks"] for d in read(prior) if d["action"] == "offer"]:
                raise ValueError("Changed native 1-ply cube decisions")
        decisions = []
        for i, (row, result, picks) in enumerate(
            zip(points, read(scores), choices, strict=True)
        ):
            if result[0] != i:
                raise ValueError("Misaligned reference")
            decisions.extend(grade(row, result[1:], picks))
        write(path / "decisions.jsonl", decisions)
        results = {
            "plies": depth,
            "source": digest(source / "results.json"),
            "engine": digest(engine),
            "gnubg": digest(gnubg),
            "cases": digest(path / "cases.json"),
            "scores": digest(scores),
            "decisions": digest(path / "decisions.jsonl"),
        }
        for owner in ("centered", "player"):
            results[owner] = {}
            for action in ("offer", "response"):
                subset = [
                    r
                    for r in decisions
                    if r["owner"] == owner and r["action"] == action
                ]
                results[owner][action] = paired(subset, "stage11r") if subset else None
        offers = [
            cash_on_pass(r)
            for r in decisions
            if r["owner"] == "centered" and r["action"] == "offer"
        ]
        results["cash_on_pass"] = {
            "changed": sum(r["changed"] for r in offers),
            "worse": sum(
                r["loss_meq"]["cash"] > r["loss_meq"]["stage12"] for r in offers
            ),
            "vs_stage12": paired(offers, "stage12"),
            "vs_stage11r": paired(offers, "stage11r"),
        }
        write_json(path / "results.json", results)
        path.rename(destination)


if __name__ == "__main__":
    if "STAGE126_REFEREE" in os.environ:
        referee()
    else:
        p = argparse.ArgumentParser(description=__doc__)
        p.add_argument("data", type=Path)
        p.add_argument("engine", type=Path)
        p.add_argument("--plies", type=int, choices=(2, 3), default=2)
        p.add_argument("--holdout", action="store_true")
        a = p.parse_args()
        run(a.data, a.engine, a.plies, a.holdout)
