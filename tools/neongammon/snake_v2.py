"""Freeze a disjoint Stage 12 challenge and score it with NeonGammon rollouts."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import random


def flip(board):
    return [board[25], *(-v for v in board[24:0:-1]), board[0]]


def identity(board):
    return min(tuple(board), tuple(flip(board)))


def states(board, successors):
    return {identity(board), *(identity(b) for b in successors)}


def offer_loss(values, double):
    nd, dt, dp = values
    offer = min(dt, dp)
    return max(offer, nd) - (offer if double else nd)


def take_loss(values, take):
    _, dt, dp = values
    return (dt if take else dp) - min(dt, dp)


def archive(root):
    path = root / "backgame_ref_positions/benchmark/snake broad rollout.jsonl"
    return [json.loads(line) for line in path.read_text().splitlines()]


def disjoint(train, valid):
    def group(r):
        return states(r["board"], (m["board"] for m in r["moves"]))
    protected = set().union(*(group(r) for r in valid))
    return [r for r in train if protected.isdisjoint(group(r))]


def forbidden(root):
    banned = set()
    for r in archive(root):
        banned.update(states(r["board"], (m["board"] for m in r.get("moves", []))))
    for suffix in ("data", "rollout", "exit1-data", "exit1-rollout"):
        with (root / "data" / ("s11-bg-snake-" + suffix)).open() as source:
            for line in source:
                banned.add(identity(list(map(int, line.split()[:26]))))
    return banned


def generate(rng, length, holder):
    # The prime lies on the far half. Keep at least two home points available.
    start = rng.randint(13, 23 - length)
    prime = list(range(start, start + length))
    b = [0] * 26
    for p in prime:
        b[p] = 2
    runner = rng.randrange(start)
    b[runner] = -1 if runner else 1
    home = [p for p in range(24, 18, -1) if not b[p]]
    targets = home[:rng.randint(2, len(home))]
    for _ in range(14):
        b[rng.choice(targets)] -= 1
    free = [p for p in range(1, start) if p != runner and p != start - 1]
    near = [p for p in range(max(1, start - 6), start - 1) if p != runner]
    for _ in range(15 - 2 * length):
        pool = rng.choices([prime, near, free], [5, 3, 2])[0]
        b[rng.choice(pool)] += 1
    return b if holder else flip(b)


def tight(rng):
    # Prime crosses the mid-board or starts just beyond it. One runner
    # remains far behind, with all fourteen other men in the last four points.
    width = rng.choice([5, 6, 6])
    start = rng.randint(17 - width, 19 - width)
    end = start + width
    b = [0] * 26
    b[rng.randint(1, 6)] = -1
    b[start:end] = [2] * width
    for _ in range(15 - 2 * width):
        b[rng.randrange(start - 3, end + 2)] += 1
    home = rng.choice([2, 3, 4])
    for _ in range(14):
        b[rng.randrange(25 - home, 25)] -= 1
    return b


def bar_stress(rng, count):
    # Expose the cost of vetoing a timely double when the opponent must enter.
    b = [0] * 26
    b[0] = count
    start = rng.randint(13, 15)
    width = rng.randint(4, min(5, 19 - start))
    b[start:start + width] = [2] * width
    home = rng.sample(range(1, 7), (15 - 2 * width) // 2)
    for p in home:
        b[p] = 2
    b[rng.randint(1, start + width - 1)] += 1
    for _ in range(15 - count):
        b[rng.randint(19, 24)] -= 1
    return b


def freeze(root, out, count, tight_excluding=None, bar_excluding=None):
    from neongammon import possible_moves
    from snake_rule import holder_is_p1

    rng = random.Random(32997531 if bar_excluding else 21997531 if tight_excluding else 12995731)
    banned = forbidden(root)
    previous = bar_excluding or ([tight_excluding] if tight_excluding else [])
    for path in previous:
        for r in read(path):
            banned.update(states(r["board"], possible_moves(r["board"], *r["dice"])))
    rows = []
    for i in range(count):
        length = (4, 4, 5, 6)[i % 4]
        holder = bool(previous) or i // 4 % 4 != 3
        for _ in range(1000):
            if bar_excluding:
                board = bar_stress(rng, 1 + i % 4)
            elif tight_excluding:
                board = tight(rng)
            else:
                board = generate(rng, length, holder)
            dice = [rng.randint(1, 6), rng.randint(1, 6)]
            plays = possible_moves(board, *dice)
            current = states(board, plays)
            if (len(plays) >= 2 and not banned.intersection(current)
                    and holder_is_p1(board) == holder):
                break
        else:
            raise RuntimeError("Insufficient independent roots")
        banned.update(current)
        if previous:
            rows.append(dict(board=board, dice=dice, holder=True, beaver=False,
                             cube_value=1, cube_owner="centered"))
            continue
        owned = rng.randrange(4) == 0
        rows.append(dict(board=board, dice=dice, length=length, holder=holder,
                         cube_value=2 if owned else 1, cube_owner="player" if owned else "centered"))
    path = out / "roots.jsonl"
    with path.open("x") as dest:
        for row in rows:
            print(json.dumps(row), file=dest)
    print(len(rows), hashlib.sha256(path.read_bytes()).hexdigest())


def read(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def referee(out, kind, threads):
    from neongammon import BgBotAnalyzer
    from neongammon.weights import WeightConfig

    roots = read(out / "roots.jsonl")
    choices = read(out / "choices.jsonl") if kind == "checker" else None
    model = BgBotAnalyzer(weights=WeightConfig.from_model("stage11r"), eval_level="rollout",
                          n_trials=648, truncation_depth=24, decision_ply=1,
                          ultra_late_threshold=2, parallel_threads=threads)
    path = out / (kind + ".jsonl")
    done = read(path) if path.exists() else []
    with path.open("a") as dest:
        for i, row in enumerate(roots):
            if i < len(done):
                assert done[i]["root"] == row
                continue
            ctx = dict(cube_value=row["cube_value"], cube_owner=row["cube_owner"],
                       jacoby=True, beaver=row.get("beaver", True))
            result = dict(root=row)
            if choices is None:
                model.set_seed((710000 if ctx["beaver"] else 720000) + i)
                r = model.cube_action(row["board"], **ctx)
                result["values"] = [r.equity_nd, r.equity_dt, r.equity_dp]
                result["se"] = [r.equity_nd_se, r.equity_dt_se]
            else:
                assert choices[i]["root"] == row
                boards = sorted({tuple(b) for arm in choices[i]["arms"] for b in arm["plays"]})
                result["plays"] = []
                for b in boards:
                    model.set_seed((810000 if ctx['beaver'] else 820000) + i)
                    r = model.post_move_analytics(list(b), **ctx)
                    result["plays"].append([b, r.cubeful_equity, r.cubeful_se])
            print(json.dumps(result, allow_nan=False), file=dest, flush=True)
            if i % 16 == 0:
                print(kind, i + 1, flush=True)


def score(row, values, checker):
    """Offer columns are v1, v1+review, v2, v2+review. Takes stay fixed."""
    if len(values) != 3 or not all(map(math.isfinite, values)):
        raise ValueError("Invalid cube grades")
    arms = row["arms"]
    offers = []
    scores = {"offer": offers}
    for i, arm in enumerate(arms, 1):
        proposed = arm["double"]
        played = proposed if arm["review"] is None else arm["review"]
        offers.extend([offer_loss(values, proposed), offer_loss(values, played)])
        blanket = proposed if arm["review"] is None else False
        scores[f"blanket_v{i}"] = [offer_loss(values, blanket), offers[-1]]
    if min(values[1:]) > values[0]:
        scores["take"] = [take_loss(values, arm["take"]) for arm in arms]
    if checker is not None:
        table = {tuple(b): equity for b, equity, _ in checker["plays"]}
        expected = {tuple(b) for arm in arms for b in arm["plays"]}
        if not all(map(math.isfinite, table.values())):
            raise ValueError("Invalid rollout equity")
        if set(table) != expected or len(table) != len(checker["plays"]):
            raise ValueError("Incomplete or duplicate rollout grades")
        best = max(table.values())
        for depth in (1, 2):
            scores[f"checker{depth}"] = [
                best - table[tuple(arm["plays"][depth - 1])] for arm in arms]
    return scores


def summarize(rows, names):
    import numpy as np

    pr = 500 * np.asarray(rows, dtype=float)
    if not np.isfinite(pr).all():
        raise ValueError("Non-finite score")
    rng = np.random.default_rng(9987)
    sample = rng.integers(len(pr), size=(10000, len(pr)))
    results = {"n": len(pr), "pr": dict(zip(names, pr.mean(axis=0), strict=True))}
    pairs = {2: [(0, 1)], 3: [(0, 1), (0, 2), (1, 2)],
             4: [(0, 1), (0, 2), (0, 3), (2, 3)]}[len(names)]
    for left, right in pairs:
        delta = pr[:, right] - pr[:, left]
        results[f"{names[right]} minus {names[left]}"] = {
            "delta": delta.mean(), "better": int((delta < 0).sum()),
            "worse": int((delta > 0).sum()),
            "ci95": np.quantile(delta[sample].mean(axis=1), [.025, .975]).tolist(),
        }
    return results


def report(out, puretd):
    from collections import defaultdict
    import statistics

    roots = read(out / "roots.jsonl")
    choices = read(out / "choices.jsonl")
    cube = read(out / ("puretd.jsonl" if puretd else "cube.jsonl"))
    checker = cube if puretd else read(out / "checker.jsonl")
    if len({identity(r["board"]) for r in roots}) != len(roots) or not roots:
        raise ValueError("Missing or repeated root")
    groups = defaultdict(list)
    for r, decision, ref, plays in zip(roots, choices, cube, checker, strict=True):
        if (r != decision["root"] or r != ref["root"]
                or r != plays["root"] or decision["models"] != choices[0]["models"]):
            raise ValueError("Misaligned inputs")
        if len(decision["arms"]) != 2:
            raise ValueError("Expected two models")
        for arm in decision["arms"]:
            if (arm["review"] is not None) != (arm["double"] and r["holder"]):
                raise ValueError("Wrong offer policy")
        for k, v in score(decision, ref["values"], plays).items():
            groups[k].append(v)
            if k.startswith("checker") and r.get("length") == 4 and r["holder"]:
                groups[k + "_four"].append(v)

    names = ["v1", "v2"]
    report = {"models": dict(zip(names, choices[0]["models"], strict=True))}
    for group, rows in groups.items():
        labels = ["v1", "v1_check", "v2", "v2_check"] if group == "offer" else names
        if group.startswith("blanket_"):
            labels = ["veto_all_eligible", "selective"]
        report[group] = summarize(rows, labels)
    for i, name in enumerate(names):
        checked = [r["arms"][i] for r in choices if r["arms"][i]["review"] is not None]
        report[name + "_reviews"] = dict(
            n=len(checked), vetoes=sum(not a["review"] for a in checked),
            median_ms=statistics.median(a["review_us"] / 1000 for a in checked) if checked else None)
    report["referee"] = "PureTD money" if puretd else "Stage 11R"
    report["graded_plays"] = sum(len(r["plays"]) for r in checker)
    report["median_checker_se"] = statistics.median(
        se for r in checker for _, _, se in r["plays"])
    report["median_cube_se"] = [statistics.median(r["se"][i] for r in cube) for i in [0, 1]]
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("task", choices=["freeze", "cube", "checker", "report"])
    parser.add_argument("root", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--count", type=int, default=320)
    parser.add_argument("--threads", type=int, default=9)
    sample = parser.add_mutually_exclusive_group()
    sample.add_argument("--tight-excluding", type=Path)
    sample.add_argument("--bar-excluding", type=Path, nargs=2)
    parser.add_argument("--puretd", action="store_true")
    args = parser.parse_args()
    if args.task == "freeze":
        freeze(args.root, args.out, args.count, args.tight_excluding, args.bar_excluding)
    elif args.task == "report":
        report(args.out, args.puretd)
    else:
        referee(args.out, args.task, args.threads)
