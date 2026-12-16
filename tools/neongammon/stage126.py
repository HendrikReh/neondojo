"""Offline Stage 12.6. A bar-only raw checker rule, never an application profile."""

import argparse
import hashlib
import json
import math
import os
import random
import shutil
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import repeat
from pathlib import Path

from generate_stage12 import GENERATOR, digest, write_json
from holdout_stage12 import SLOTS, decision, engine_input, evaluate
from stage12_archive import archive, exclusion, key
from stage122_benchmark import input_row
from stage122_contact import PARENT, sample
from stage122_positions import blocked, checked, freeze, identities, native, read, write
from stage122_review import cases_for, reviewed
from stage122_review import evaluate as deeper
from stage123_evaluate import route_scores
from stage124_evaluate import prob5, record, stats
from stage124_prepare import CONTACT
from stage124_reference import fingerprint, judge
from stage124_review import delta, rollout_scores
from stage125_prepare import labelled, load, load_plan

PLAN = {
    "games": 1024,
    "seed": 12620261216,
    "per_group": 200,
    "synthetic_seed": 1260317,
    "control": 2048,
    "control_seed": 1267901,
    "rollout_seed": 426000000,
}


def use_prob5(slot, board):
    # The opponent is on index 0. Preserve the parent on own-bar and mixed bars.
    return slot == 22 and board[0] > 0 and board[25] == 0


def pick(row):
    return row["prob5"] if use_prob5(row["slot"], row["board"]) else row["parent"]


def prior(old, spec):
    review = load(old / "review/results.json")
    checked(old / "evaluation/results.json", review["source"])
    checked(old / "games/manifest.json", spec["games"])
    checked(old / "reserved/history.json", spec["history"])
    protected = blocked(old / "reserved")
    for _, row in archive(old / "games"):
        protected.update(identities(engine_input(row)))
    for name in ("snake-roots.jsonl", "priming-roots.jsonl"):
        for row in read(checked(old / "review" / name, review[name])):
            protected.update(identities(row))
    return protected


def select(rows, lab, models):
    contact = prob5(rows, lab, models["candidate"], CONTACT)
    snakes = [input_row(r) for r in rows if r["slot"] == 22]
    replay = iter(
        native(lab, ["stage123", models["v3"], models["priming"]], snakes)
        if snakes
        else []
    )
    for r in rows:
        slot = r["slot"]
        parent = r["parent"]
        if slot != 22 and parent != r["prob5"]:
            raise ValueError("Unexpected Stage 12 route")
        p = {k: r[k] for k in ("parent", "stage11r", "prob5")}
        p["stage124"] = next(contact) if slot in CONTACT else parent
        p["candidate"] = pick(r)
        # Reproduce just the previous Snake selector, without its contact model.
        p["selector"] = parent
        if slot == 22:
            reply = next(replay)
            route_scores(r, reply)
            p["selector"] = reply["selected"]
        yield p
    if next(contact, None) is not None or next(replay, None) is not None:
        raise ValueError("Unexpected extra picks")


def review_pair(row, picks, seed):
    names = sorted(set(picks.values()))
    indexes = [row["names"].index(n) for n in names]
    boards = [row["candidates"][i] for i in indexes]
    job = [row["board"], row["dice"], boards, seed] if len(names) > 1 else None
    return (
        {
            "picks": picks,
            "names": names,
            "cluster": row["game"],
            "game": row["game"],
            "turn": row["turn"],
            "stratum": row.get("stratum"),
            "query": job,
        },
        {
            "moves": [
                (row["names"][i], row["candidates"][i], row["eq"][i]) for i in indexes
            ]
        },
    )


def long_rollouts(binary, jobs, workers, cache):
    """Keep independently seeded batches across interruptions, bound to the exact inputs."""
    cache.mkdir(exist_ok=True)
    identity = fingerprint(binary)

    def checksum(value):
        return hashlib.sha256(
            json.dumps(value, sort_keys=True, allow_nan=False).encode()
        ).hexdigest()

    def batch(queries):
        token = checksum([identity, "--long", queries])
        path = cache / f"{token}.json"
        if not path.exists():
            values = list(judge(binary, queries, 1, long=True))
            write_json(path, {"scores": values, "check": checksum([token, values])})
        saved = load(path)
        values = saved["scores"]
        if saved["check"] != checksum([token, values]):
            raise ValueError("Invalid cached rollout digest")
        for job, scores in zip(queries, values, strict=True):
            if len(job[2]) != len(scores) or not all(map(math.isfinite, scores)):
                raise ValueError("Incomplete cached rollout")
        return values

    with ThreadPoolExecutor(workers) as pool:
        batches = [jobs[i : i + 4] for i in range(0, len(jobs), 4)]
        for i, values in enumerate(pool.map(batch, batches), 1):
            yield from values
            if i % 5 == 0 or i == len(batches):
                print(
                    "Long rollouts", min(i * 4, len(jobs)), "of", len(jobs), flush=True
                )


def review(rows, scores, out, args, *, special):
    pairs = []
    start = {
        "special": PLAN["rollout_seed"],
        "games-test": 436000000,
        "screen": 536000000,
    }
    for i, (row, score) in enumerate(zip(rows, scores, strict=True)):
        if special and row["stratum"] not in ("bar", "holder"):
            continue
        keys = ["parent", "candidate", "selector" if special else "stage124"]
        picks = {k: score["picks"][k] for k in keys}
        seed = start[args.step] + 500 * i
        pairs.append(review_pair(row, picks, seed))
    jobs = [r["query"] for r, _ in pairs if r["query"]]
    print("Paired review", len(jobs), "disagreements", flush=True)
    cases = list(cases_for(pairs))
    values = []
    with ThreadPoolExecutor(args.workers) as pool:
        batches = [cases[i : i + 16] for i in range(0, len(cases), 16)]
        for chunk in pool.map(deeper, repeat(args.gnubg), batches):
            values.extend(chunk)
    deep = list(reviewed(pairs, values))
    write(out / "deep.jsonl", deep)
    estimates = (
        long_rollouts(args.tachi, jobs, args.workers, args.data / "long-rollouts")
        if special
        else judge(args.tachi, jobs, args.workers)
    )
    rolled = list(rollout_scores((r for r, _ in pairs), estimates))
    write(out / "rollout.jsonl", rolled)
    report = {}
    for group in ("holder", "bar") if special else (None,):
        deep_group = [r for r in deep if r["stratum"] == group]
        roll_group = [r for r in rolled if r["stratum"] == group]
        report[group or "games"] = {
            "disagreements": sum(r["query"] is not None for r in roll_group),
            "gnubg3": delta(deep_group, "parent"),
            "rollout": delta(roll_group, "parent"),
        }
    return report


def fresh(args, cfg, protected):
    cube = args.step == "cube-test"
    games = args.data / ("cube-games" if cube else "games")
    count, seed = (512, 12620261219) if cube else (PLAN["games"], PLAN["seed"])
    generation = load(games / "config.json")
    if (
        generation["games"],
        generation["seed"],
        generation["binary_sha256"],
        generation["generator_sha256"],
    ) != (count, seed, cfg["referee"], digest(GENERATOR)):
        raise ValueError("Unexpected game stream")
    model, replies = evaluate(games, args.lab.with_name("stage12"))
    if model != cfg["fingerprint"]:
        raise ValueError("Changed baseline")
    seen, rows, excluded = set(), [], Counter()
    for (game, row), reply in zip(archive(games), replies, strict=True):
        decision(game, row, reply)
        reason = exclusion(row, protected, seen)
        if reason:
            excluded[reason] += 1
        else:
            rows.append(sample(game, row, reply))
    if (
        len(rows) < (15000 if cube else 30000)
        or len({r["game"] for r in rows}) != count
    ):
        raise ValueError("Incomplete new games")
    return rows, dict(excluded)


def screen(games, protected, count):
    seen, roots = set(), []
    summary = Counter()
    for i, g in zip(range(count), games, strict=True):
        if g["game"] != i or not 1 <= g["turns"] <= 1024:
            raise ValueError("Invalid self-play game")
        summary["games"] += 1
        summary["turns"] += g["turns"]
        summary["with_snake"] += bool(g["roots"])
        last = -1
        for r in g["roots"]:
            if (
                not last < r["turn"] < g["turns"]
                or r["slot"] != 22
                or len(r["candidates"]) < 2
            ):
                raise ValueError("Unexpected Snake record")
            last = r["turn"]
            summary["decisions"] += 1
            summary["routes"] += use_prob5(22, r["board"])
            root = key(r["board"])
            if root in seen or not protected.isdisjoint(identities(r)):
                summary["excluded"] += 1
                continue
            seen.add(root)
            roots.append({**r, "seed": i, "id": f"{i}-{last}"})
    return roots, dict(summary)


def score(args, cfg, spec, models, out):
    protected = prior(args.old, spec)
    special = args.step == "special"
    meta = {
        "plan": PLAN,
        "test": digest(args.old / "test/manifest.json"),
        "models": {k: digest(v) for k, v in models.items()},
        "referee": fingerprint(args.tachi),
        "gnubg": cfg["referee"],
        "fingerprint": cfg["fingerprint"],
        "history": len(protected),
    }
    if meta["referee"]["files"] != spec["referee"]["files"]:
        raise ValueError("Changed TachiAI assets")
    # Replay the same deterministic reservation on either path. This updates
    # protected with every specialist root and legal successor, and lets the
    # game comparison run without reading specialist scores or rollout results.
    roots = list(
        freeze(args.lab, protected, PLAN["per_group"], seed=PLAN["synthetic_seed"])
    )
    if args.step in ("screen", "cube-test"):
        first = load(args.data / "games-test/results.json")
        checked(args.data / "games/manifest.json", first["games"])
        for _, row in archive(args.data / "games"):
            protected.update(identities(engine_input(row)))
    if special:
        del protected
        rows = list(labelled(roots, args.lab, args.gnubg, args.workers, True))
    elif args.step == "screen":
        path = args.data / "screen-500k.jsonl"
        selected, summary = screen(read(path), protected, 500000)
        del protected
        meta["screen"] = {**summary, "sha256": digest(path)}
        if not selected:
            write_json(out / "results.json", {"inputs": meta, "routes": 0})
            return
        rows = list(labelled(selected, args.lab, args.gnubg, args.workers, False))
    else:
        rows, excluded = fresh(args, cfg, protected)
        del protected
    write(out / "roots.jsonl", rows)
    if args.step == "cube-test":
        write_json(
            out / "results.json",
            {
                "inputs": meta,
                "excluded": excluded,
                "games": digest(args.data / "cube-games/manifest.json"),
                "files": {"roots.jsonl": digest(out / "roots.jsonl")},
            },
        )
        return
    picks = list(select(rows, args.lab, models))
    scores = [record(r, p, r["eq"]) for r, p in zip(rows, picks, strict=True)]
    write(out / "decisions.jsonl", scores)
    report = {
        "inputs": meta,
        "primary": stats(scores),
        "groups": {},
        "routes": sum(use_prob5(r["slot"], r["board"]) for r in rows),
    }
    if special:
        for name in sorted({r["stratum"] for r in rows}):
            report["groups"][name] = stats([r for r in scores if r["stratum"] == name])
    elif args.step == "screen":
        eligible = [
            s for r, s in zip(rows, scores, strict=True) if use_prob5(22, r["board"])
        ]
        if eligible:
            report["groups"]["opponent_bar"] = stats(eligible)
    else:
        report.update(
            excluded=excluded, games=digest(args.data / "games/manifest.json")
        )
        for slot in range(17, 24):
            group = [r for r in scores if r["slot"] == slot]
            if group:
                report["groups"][SLOTS[slot]] = stats(group)
        ids = random.Random(PLAN["control_seed"]).sample(
            range(len(rows)), PLAN["control"]
        )
        queries = [
            [rows[i]["board"], rows[i]["dice"], rows[i]["candidates"], 0] for i in ids
        ]
        eq = judge(args.tachi, queries, args.workers)
        controls = [record(rows[i], picks[i], v) for i, v in zip(ids, eq, strict=True)]
        write(out / "control.jsonl", controls)
        report["control"] = stats(controls)
        report["matched"] = stats([scores[i] for i in ids])
    report["review"] = review(rows, scores, out, args, special=special)
    checked(args.gnubg, cfg["referee"])
    if fingerprint(args.tachi) != meta["referee"]:
        raise ValueError("Changed independent referee")
    report["files"] = {p.name: digest(p) for p in out.glob("*.jsonl")}
    write_json(out / "results.json", report)


def run(args):
    args.lab = args.old / "examples/stage12_lab"
    cfg = load_plan(args.old, args.lab)
    args.gnubg = checked(Path(shutil.which("gnubg")).resolve(), cfg["referee"])
    previous = load(args.old / "evaluation/results.json")
    spec = load(checked(args.old / "test/manifest.json", previous["test"]))
    paths = {
        "candidate": args.runs / "stage124/selected.bin",
        "parent": Path(os.environ["NEONDOJO_PURETD_HOME"]) / PARENT,
        "priming": args.runs / "stage123/selected.bin",
        "v3": args.v3,
    }
    models = {k: checked(p, cfg["models"][k]) for k, p in paths.items()}
    dst = args.data / args.step
    if dst.exists():
        raise FileExistsError(dst)
    args.data.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.data) as tmp:
        # Cargo can replace the example during a concurrent workspace check.
        original = digest(args.tachi)
        snapshot = Path(tmp) / "stage124_referee"
        shutil.copy2(args.tachi, snapshot)
        args.tachi = checked(snapshot, original)
        folder = Path(tmp) / args.step
        folder.mkdir()
        score(args, cfg, spec, models, folder)
        folder.rename(dst)
    print(dst / "results.json")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "step", choices=("special", "games-test", "screen", "cube-test")
    )
    for name in ("data", "old", "runs", "v3", "tachi"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--workers", type=int, default=5)
    run(parser.parse_args())
