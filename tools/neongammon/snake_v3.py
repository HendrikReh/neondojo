"""Disjoint Stage 12 samples and paired, full-game money rollouts for Snake v3."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import random

from . import snake_v2 as prior

COUNTS = {"train": 320, "valid": 80, "test": 200}


def stratum(i):
    return ("tight", "holder", "bar", "tight", "holder",
            "tight", "runner", "bar", "holder", "tight")[i % 10]


def ordered(boards, plays):
    values = {tuple(b): equity for b, equity, _ in plays}
    if (len(plays) != len(values) or set(map(tuple, boards)) != set(values)
            or not all(map(math.isfinite, values.values()))):
        raise ValueError("Invalid or incomplete rollout grades")
    return [values[tuple(b)] for b in boards]


def grades(root, boards, ref, expected):
    if (root != ref["root"] or ref["referee"] != expected or root["trials"] != ref["trials"]
            or any(not math.isfinite(se) or se < 0 for _, _, se in ref["plays"])):
        raise ValueError("Wrong reference, root, trial count or standard error")
    return ordered(boards, ref["plays"])


def training_data(out, split):
    if split not in ("train", "valid"):
        raise ValueError("Only development data allowed in fitting")
    folder = out / split
    roots, choices, neon_rows, pure_rows = (
        prior.read(folder / (name + ".jsonl"))
        for name in ("roots", "choices", "neon", "puretd"))
    if len(roots) != COUNTS[split]:
        raise ValueError("Incorrect development sample size")
    for r, decision, ng, pt in zip(roots, choices, neon_rows, pure_rows, strict=True):
        if (r != decision["root"] or r["split"] != split or r["cube_value"] != 1
                or r["cube_owner"] != "centered" or r["beaver"]):
            raise ValueError("Misaligned or unsupported training data")
        boards = moves(decision)
        if len(boards) != 2:
            raise ValueError("Expected distinct paired plays")
        yield boards, [grades(r, boards, ref, name)
                       for ref, name in [(ng, "stage11r"), (pt, "puretd")]]


def jacoby(y, x, mask):
    """1-ply centered Jacoby equity and its derivatives by probability.

    The Janowski centered window has width 1.5 / (W + L + .5).
    Expanding its linear segment cancels the win and loss denominators.
    """
    import numpy as np

    p, gw, bw, gl, bl = (y * mask).T
    dead = 2 * p - 1
    line = (5 * dead + 4 * (gw + bw - gl - bl)) / 3
    live = np.clip(line, -1, 1)
    grad = np.zeros_like(y)
    grad[:, 0] = 2 * (1 - x)
    slope = x * (abs(line) < 1) / 3
    grad += slope[:, None] * np.array([10, 4, 4, -4, -4], dtype=y.dtype)
    return dead + x * (live - dead), grad * mask


def previously_seen(root, old, extra):
    from neongammon import possible_moves

    banned = prior.forbidden(root)
    for folder in (old, old / "tight", old / "bar", *extra):
        for r in prior.read(folder / "roots.jsonl"):
            b = r["board"]
            banned.update(prior.states(b, possible_moves(b, *r["dice"])))
    return banned


def freeze(root, old, out, *, counts=COUNTS, seed=34976312, stream=3100000,
           extra=(), known=None, admit=None):
    from neongammon import possible_moves
    from snake_rule import holder_is_p1

    rng = random.Random(seed)
    banned = previously_seen(root, old, extra) if known is None else set(known)
    print("Previously seen board identities", len(banned))
    for j, (split, count) in enumerate(counts.items()):
        folder = out / split
        folder.mkdir(parents=True, exist_ok=True)
        path = folder / "roots.jsonl"
        with path.open("x") as dest:
            for i in range(count):
                group = stratum(i)
                holder = group != "runner"
                for _ in range(1000):
                    if group == "bar":
                        b = prior.bar_stress(rng, 1 + (i // 5) % 4)
                    elif group == "tight":
                        b = prior.tight(rng)
                    else:
                        b = prior.generate(rng, rng.choice([4, 5, 6]), holder)
                    dice = [rng.randint(1, 6), rng.randint(1, 6)]
                    plays = possible_moves(b, *dice)
                    current = prior.states(b, plays)
                    if (len(plays) >= 2 and banned.isdisjoint(current)
                            and holder_is_p1(b) == holder and (admit is None or admit(plays))):
                        break
                else:
                    raise RuntimeError("Unable to find disjoint position")
                banned.update(current)
                row = dict(split=split, group=group, board=b, dice=dice, holder=holder,
                           cube_value=1, cube_owner="centered", beaver=False,
                           seed=stream + j * 10000 + i, trials=144 if split == 'train' else 216)
                print(json.dumps(row), file=dest)
        print(split, count, hashlib.sha256(path.read_bytes()).hexdigest())


def moves(row):
    return sorted({tuple(b) for arm in row["arms"] for b in arm["plays"]})


def cached_plays(root, ref):
    plays = ref["plays"]
    grades(root, [b for b, _, _ in plays], ref, "stage11r")
    return {tuple(entry[0]): entry for entry in plays}


def losses(decision, ref):
    arms = decision["arms"]
    values = ref["values"]
    if len(values) != 3 or not all(map(math.isfinite, values)):
        raise ValueError("Invalid cube grades")
    scores = {"offer": [prior.offer_loss(values, arm["double"]) for arm in arms]}
    if min(values[1:]) > values[0]:
        scores["take"] = [prior.take_loss(values, arm["take"]) for arm in arms]
    boards = moves(decision)
    equities = dict(zip(boards, ordered(boards, ref["plays"]), strict=True))
    best = max(equities.values())
    for i in (0, 1):
        scores[f"checker{i+1}"] = [best - equities[tuple(arm["plays"][i])] for arm in arms]
    return scores


REPEAT_OFFSET = 1000000


def repeat_rows(decisions):
    """Reuse the frozen original and v3 choices with an independent dice stream."""
    for decision in decisions:
        a, _, b = decision["arms"]
        if a["plays"] != b["plays"]:
            root = dict(decision["root"], split="repeat", seed=decision["root"]["seed"] + REPEAT_OFFSET)
            yield dict(root=root, arms=[a, b], models=decision["models"][::2])


def repeat_deltas(decisions, table):
    """Signed loss differences, with zero for every unchanged play."""
    result = []
    for decision in decisions:
        a, _, b = decision["arms"]
        if a["plays"] == b["plays"]:
            result.append([[0., 0.], [0., 0.]])
            continue
        scores = table.get(decision["root"]["seed"])
        if scores is None:
            raise ValueError("Missing second rollouts")
        boards = moves({"arms": [a, b]})
        row = []
        for values in scores:
            cf = dict(zip(boards, values, strict=True))
            row.append([cf[tuple(old)] - cf[tuple(new)]
                        for old, new in zip(a["plays"], b["plays"], strict=True)])
        result.append(row)
    return result


def repeat(out, summarize):
    decisions = prior.read(out / "test" / "choices.jsonl")
    folder = out / "repeat"
    path = folder / "choices.jsonl"
    if not summarize:
        folder.mkdir(exist_ok=True)
        with path.open("x") as dest:
            for row in repeat_rows(decisions):
                print(json.dumps(row), file=dest)
        return
    if len(decisions) != COUNTS["test"]:
        raise ValueError("Wrong number of test roots")
    table = {}
    for expected, row, ng, pt in zip(repeat_rows(decisions), prior.read(path),
                                     prior.read(folder / "neon.jsonl"),
                                     prior.read(folder / "puretd.jsonl"), strict=True):
        if row != expected:
            raise ValueError("The frozen choices changed")
        root = row["root"]
        table[root["seed"] - REPEAT_OFFSET] = [
            grades(root, moves(row), ref, name) for ref, name in [(ng, "stage11r"), (pt, "puretd")]]
    rows = repeat_deltas(decisions, table)
    result = {"rerolled": len(table), "n": len(rows)}
    for depth in (0, 1):
        for i, name in enumerate(("stage11r", "puretd", "mean")):
            diffs = [r[i][depth] if i < 2 else (r[0][depth] + r[1][depth]) / 2 for r in rows]
            stats = prior.summarize([[0., delta] for delta in diffs], ["v1", "v3"])
            result[f"{name}_checker{depth+1}"] = stats["v3 minus v1"]
    print(json.dumps(result, indent=2, allow_nan=False))


def report(folder):
    from collections import defaultdict

    roots, decisions, ng_rows, pt_rows = (
        prior.read(folder / (name + ".jsonl"))
        for name in ("roots", "choices", "neon", "puretd"))
    if len(roots) != COUNTS["test"] or len({prior.identity(r["board"]) for r in roots}) != len(roots):
        raise ValueError("Invalid test sample")
    models = decisions[0]["models"]
    if len(set(models)) != 3 or len(models) != 3:
        raise ValueError("Expected three different model fingerprints")
    tables = defaultdict(lambda: defaultdict(list))
    for root, d, ng, pt in zip(roots, decisions, ng_rows, pt_rows, strict=True):
        if (root != d["root"] or root["split"] != "test" or d["models"] != models
                or len(d["arms"]) != 3 or any(a["review"] is not None for a in d["arms"])):
            raise ValueError("Misaligned inputs or enabled double review")
        results = {}
        for name, row in (("stage11r", ng), ("puretd", pt)):
            grades(root, moves(d), row, name)
            results[name] = losses(d, row)
        # One bootstrap unit per root. Each referee contributes half the
        # regret, even if they prefer different moves. Take samples can differ.
        results["mean"] = {
            k: [(a + b) / 2 for a, b in zip(results["stage11r"][k], results["puretd"][k], strict=True)]
            for k in ("checker1", "checker2", "offer")
        }
        for name, data in results.items():
            for kind, values in data.items():
                tables[name][kind].append(values)
                if name == "mean":
                    tables[root["group"]][kind].append(values)
    names = ["v1", "v2", "v3"]
    result = {key: {k: prior.summarize(rows, names) for k, rows in groups.items()}
              for key, groups in tables.items()}
    result["models"] = dict(zip(names, models, strict=True))
    result["graded_plays"] = sum(len(r["plays"]) for r in ng_rows)
    print(json.dumps(result, indent=2, allow_nan=False))


def neon(folder, threads, reuse=None):
    from neongammon import BgBotAnalyzer
    from neongammon.weights import WeightConfig

    rows = prior.read(folder / "choices.jsonl")
    cached = prior.read(reuse) if reuse else []
    if reuse and len(cached) != len(rows):
        raise ValueError("Incomplete reference cache")
    trials = rows[0]["root"]["trials"]
    model = BgBotAnalyzer(weights=WeightConfig.from_model("stage11r"), eval_level="rollout",
                          n_trials=trials, truncation_depth=0, decision_ply=1, cubeful=True,
                          cubeful_trial_moves=True, ultra_late_threshold=9999,
                          parallel_threads=threads)
    ctx = dict(cube_value=1, cube_owner="centered", jacoby=True, beaver=False)
    path = folder / "neon.jsonl"
    done = prior.read(path) if path.exists() else []
    with path.open("a") as dest:
        for i, decision in enumerate(rows):
            r = decision["root"]
            if r["trials"] != trials or any(r[k] != ctx[k] for k in ("cube_owner", "cube_value", "beaver")):
                raise ValueError("Unexpected rollout settings")
            if i < len(done):
                if r != done[i]["root"]:
                    raise ValueError("Cannot reuse rollouts from another sample")
                ordered(moves(decision), done[i]["plays"])
                continue
            result = dict(root=r, plays=[], referee="stage11r", trials=trials)
            previous = cached_plays(r, cached[i]) if cached else {}
            for b in moves(decision):
                if b in previous:
                    result["plays"].append(previous[b])
                    continue
                model.set_seed(r["seed"])
                p = model.post_move_analytics(list(b), **ctx)
                result["plays"].append([b, p.cubeful_equity, p.cubeful_se])
            if cached:
                result["values"] = cached[i]["values"]
            elif r["split"] == "test":
                model.set_seed(r["seed"] + 50000)
                cube = model.cube_action(r["board"], **ctx)
                result["values"] = [cube.equity_nd, cube.equity_dt, cube.equity_dp]
            print(json.dumps(result, allow_nan=False), file=dest, flush=True)
            if (i + 1) % 40 == 0:
                print(folder.name, i + 1, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    task = parser.add_subparsers(dest="action", required=True)
    create = task.add_parser("freeze")
    create.add_argument("root", type=Path)
    create.add_argument("old", type=Path)
    create.add_argument("out", type=Path)
    label = task.add_parser("neon")
    label.add_argument("folder", type=Path)
    label.add_argument("--threads", type=int, default=6)
    label.add_argument("--reuse", type=Path)
    task.add_parser("report").add_argument("folder", type=Path)
    repeats = task.add_parser("repeat")
    repeats.add_argument("out", type=Path)
    repeats.add_argument("--summarize", action="store_true")
    args = parser.parse_args()
    if args.action == "freeze":
        freeze(args.root, args.old, args.out)
    elif args.action == "neon":
        neon(args.folder, args.threads, args.reuse)
    elif args.action == "repeat":
        repeat(args.out, args.summarize)
    else:
        report(args.folder)
