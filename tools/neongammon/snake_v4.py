"""Snake v4 development samples and fixed 2-ply benchmark."""
import argparse
import hashlib
import json
from pathlib import Path

from . import snake_v2 as prior
from . import snake_v3 as multi

BENCHMARK_SHA256 = "69ce51b684c8facbddece21230381c7fdc4203277fec0bae8cb48839c8848d56"
COUNTS = {"train": 320, "valid": 80, "benchmark": 1200}
ROLLS = [(i, i, 1) for i in range(1, 7)] + [
    (i, j, 2) for i in range(1, 7) for j in range(i + 1, 7)]


def needs_rollout(row):
    if len(row["arms"]) != 3 or any(len(a["plays"]) != 1 for a in row["arms"]):
        raise ValueError("Expected one 2-ply choice per network")
    return len(multi.moves(row)) > 1


def regret(row, table):
    """Pairwise loss against the best distinct 2-ply choice in this position."""
    if not needs_rollout(row):
        return [0.] * 3
    if set(multi.moves(row)) != set(table):
        raise ValueError("Incomplete or unexpected test grades")
    best = max(table.values())
    return [best - table[tuple(arm["plays"][0])] for arm in row["arms"]]


def freeze(root, v2, v3, out):
    multi.freeze(root, v2, out, counts=COUNTS, seed=6357021, stream=5300000,
                 extra=[v3 / name for name in multi.COUNTS])


def reply_overlap(plays, known, generate):
    """Check all legal replies even when the network never selects that play."""
    count = 0
    overlap = False
    for play in plays:
        opponent = prior.flip(play)
        for a, b, _ in ROLLS:
            replies = generate(opponent, a, b) or [opponent]
            count += len(replies)
            if not overlap:
                overlap = any(prior.identity(r) in known for r in replies)
    return count, overlap


def audit(root, v2, v3, out):
    """Define the stricter historical exclusion without reading scores or choices."""
    from neongammon import possible_moves

    known = multi.previously_seen(root, v2, [v3 / name for name in multi.COUNTS])
    path = out / "benchmark" / "roots.jsonl"
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest != BENCHMARK_SHA256:
        raise ValueError("Unexpected benchmark")
    omit = []
    total = 0
    for row in prior.read(path):
        board = row["board"]
        plays = possible_moves(board, *row["dice"])
        if not known.isdisjoint(prior.states(board, plays)):
            raise ValueError("Previously seen root or first play")
        count, conflict = reply_overlap(plays, known, possible_moves)
        total += count
        if conflict:
            omit.append(row["seed"])
    result = dict(roots_sha256=digest, previous=len(known), replies=total, exclude=omit)
    (out / "benchmark" / "overlap.json").write_text(json.dumps(result) + "\n")
    print(len(known), "historical boards,", total, "replies,", len(omit), "roots with overlap")


def uncached(root, old, new):
    """Reuse a Stage 11R score only for the same root, seed and move."""
    if (root["split"] != "benchmark" or root != old["root"] or root != new["root"]
            or len(set(new["models"])) != 3 or len(new["models"]) != 3
            or new["models"][:2] != old["models"] or new["arms"][:2] != old["arms"]):
        raise ValueError("Changed baseline or benchmark")
    if not needs_rollout(new):
        return []
    previous = multi.moves(old)
    if len(previous) == 1:
        return multi.moves(new)
    return sorted(set(multi.moves(new)) - set(previous))


def write_rows(folder, rows):
    folder.mkdir(exist_ok=True)
    with (folder / "choices.jsonl").open("w") as out:
        for row in rows:
            print(json.dumps(row), file=out)
    print(folder.name, len(rows), "positions")


def reroll(rows):
    return [dict(row, root=dict(row["root"], seed=row["root"]["seed"] + multi.REPEAT_OFFSET))
            for row in rows]


def referee_scores(out, initial, extra, choices, suffix):
    grades = {"stage11r": {}, "puretd": {}}
    for path, ref, expected in (("initial", "stage11r", initial),
                                ("extra", "stage11r", extra),
                                ("benchmark", "puretd", choices)):
        file = "neon.jsonl" if ref == "stage11r" else "puretd.jsonl"
        results = prior.read(out / (path + suffix) / file) if expected else []
        stream = reroll(expected) if suffix else expected
        for row, seeded, result in zip(expected, stream, results, strict=True):
            moves = multi.moves(row)
            values = multi.grades(seeded["root"], moves, result, ref)
            game = grades[ref].setdefault(row["root"]["seed"], {})
            if set(game).intersection(moves):
                raise ValueError("Duplicate reference score")
            game.update(zip(moves, values, strict=True))
    return grades


def pooled(left, right):
    if left.keys() != right.keys():
        raise ValueError("Unpaired dice streams")
    return {move: (value + right[move])/2 for move, value in left.items()}


def average(losses):
    return [[(a+b)/2 for a, b in zip(x, y, strict=True)]
            for x, y in zip(*losses.values(), strict=True)]


def score(rows, first, second):
    losses = {}
    for ref, table in first.items():
        losses[ref] = []
        for row in rows:
            key = row["root"]["seed"]
            scores = pooled(table.get(key, {}), second[ref].get(key, {}))
            losses[ref].append(regret(row, scores))
    return losses


def check_cube_control(old, deep, actions):
    """Unchanged first-cube decisions must reproduce the original rollout exactly."""
    if len(actions) != len(old) or set(old) != {tuple(b) for b, _, _ in actions}:
        raise ValueError("Incomplete cube audit")
    changed = 0
    for b, before, after in actions:
        if before == after and old[tuple(b)] != deep[tuple(b)]:
            raise ValueError("Unexpected change to dice, perspective or cube scale")
        changed += before != after
    return changed


def first_cube_control(out, choices, first, second):
    streams = []
    previous = None
    for suffix, baseline in (("", first), ("-repeat", second)):
        records = prior.read(out / ("benchmark" + suffix) / "first-cube.jsonl")
        seeded = reroll(choices) if suffix else choices
        table = {}
        changed = 0
        for row, decision, ref in zip(choices, seeded, records, strict=True):
            seed = row["root"]["seed"]
            moves = multi.moves(row)
            values = multi.grades(decision["root"], moves, ref, "puretd-first-cube")
            table[seed] = dict(zip(moves, values, strict=True))
            changed += check_cube_control(baseline["puretd"][seed], table[seed], ref["actions"])
        actions = [r["actions"] for r in records]
        if previous is not None and previous != actions:
            raise ValueError("Different cube decisions on identical boards")
        previous = actions
        streams.append(dict(baseline, puretd=table))
    return changed, streams


def constant_losses(out):
    """PureTD scored the play at exactly -1 in every trial of both streams."""
    streams = []
    for suffix, offset in (("", 0), ("-repeat", multi.REPEAT_OFFSET)):
        results = prior.read(out / ("benchmark" + suffix) / "puretd.jsonl")
        streams.append({(r["root"]["seed"] - offset, tuple(b)) for r in results
                        for b, value, se in r["plays"] if value == -1 and se == 0})
    return streams[0] & streams[1]


def sensitivity(rows, scores, flags, base):
    """Post hoc diagnostic. Retain the full sample for the primary result."""
    seeds, other = [], []
    for row, losses in zip(rows, scores, strict=True):
        seed = row["root"]["seed"]
        old, new = [(seed, tuple(row["arms"][i]["plays"][0])) in flags for i in (base, 2)]
        if old != new:
            seeds.append(seed)
        else:
            other.append(500 * (losses[2] - losses[base]))
    return {"seeds": seeds, "delta_without": sum(other)/len(other) if other else None}


def benchmark(out, action):
    folder = out / "benchmark"
    digest = hashlib.sha256((folder / "roots.jsonl").read_bytes()).hexdigest()
    if digest != BENCHMARK_SHA256:
        raise ValueError("Benchmark differs from the frozen sample")
    roots = prior.read(folder / "roots.jsonl")
    old = prior.read(out / "initial" / "all.jsonl")
    if (len(roots) != COUNTS["benchmark"] or len(set(r["seed"] for r in roots)) != len(roots)
            or len({prior.identity(r["board"]) for r in roots}) != len(roots)):
        raise ValueError("Incomplete or duplicated test roots")
    for root, row in zip(roots, old, strict=True):
        if (root != row["root"] or root["split"] != "benchmark" or row["models"] != old[0]["models"]
                or len(row["arms"]) != 2 or any(len(a["plays"]) != 1 for a in row["arms"])):
            raise ValueError("Invalid baseline")
    initial = [r for r in old if len(multi.moves(r)) > 1]
    if action == "initial":
        write_rows(out / "initial", initial)
        write_rows(out / "initial-repeat", reroll(initial))
        return
    rows = prior.read(folder / "all.jsonl")
    extra = []
    for root, base, row in zip(roots, old, rows, strict=True):
        if row["models"] != rows[0]["models"]:
            raise ValueError("Checkpoint changed during test")
        missing = uncached(root, base, row)
        if missing:
            extra.append(dict(root=root, arms=[dict(plays=missing)]))
    choices = [r for r in rows if needs_rollout(r)]
    if action == "prepare":
        write_rows(folder, choices)
        write_rows(out / "extra", extra)
        write_rows(out / "benchmark-repeat", reroll(choices))
        write_rows(out / "extra-repeat", reroll(extra))
        return

    first, second = [referee_scores(out, initial, extra, choices, suffix)
                     for suffix in ("", "-repeat")]
    losses = score(rows, first, second)
    avg = average(losses)
    flags = constant_losses(out)
    changed, control = first_cube_control(out, choices, first, second)
    corrected = score(rows, *control)
    names = ["v1", "v3", "v4"]
    overlap = json.loads((folder / "overlap.json").read_text())
    omit = set(overlap["exclude"])
    if (overlap["roots_sha256"] != digest or not omit.issubset({r["seed"] for r in roots})
            or len(omit) != len(overlap["exclude"])):
        raise ValueError("Invalid overlap audit")
    keep = [i for i, root in enumerate(roots) if root["seed"] not in omit]

    def clean(scores):
        return prior.summarize([scores[i] for i in keep], names)

    result = {
        "models": dict(zip(names, rows[0]["models"], strict=True)),
        "roots_sha256": digest,
        "trials_per_stream": roots[0]["trials"],
        "repeat_offset": multi.REPEAT_OFFSET,
        "disagreements": len(choices),
        "strict": {
            "previous_boards": overlap["previous"],
            "replies_checked": overlap["replies"],
            "excluded": len(omit),
            "disagreements": sum(needs_rollout(rows[i]) for i in keep),
            "mean": clean(avg),
            "referees": {name: clean(scores) for name, scores in losses.items()},
            "individual_streams": [clean(average(score(rows, s, s))) for s in (first, second)],
        },
        "graded_moves_per_referee": sum(len(multi.moves(r)) for r in choices),
        "changed": {f"{names[j]} vs {names[i]}":
                    sum(r["arms"][i] != r["arms"][j] for r in rows)
                    for i, j in ((0, 1), (0, 2), (1, 2))},
        "mean": prior.summarize(avg, names),
        "post_hoc_first_cube_2ply": {
            "changed_actions": changed,
            "puretd": prior.summarize(corrected["puretd"], names),
            "mean": prior.summarize(average(corrected), names),
            "strict_puretd": clean(corrected["puretd"]),
            "strict_mean": clean(average(corrected)),
        },
        "post_hoc_constant_minus_one": {
            f"v4 minus {names[i]}": sensitivity(rows, avg, flags, i) for i in (0, 1)
        },
        "individual_streams": [prior.summarize(average(score(rows, s, s)), names)
                               for s in (first, second)],
        "referees": {name: prior.summarize(scores, names) for name, scores in losses.items()},
        "groups": {g: prior.summarize([scores for scores, root in zip(avg, roots, strict=True)
                                        if root["group"] == g], names)
                   for g in sorted({r["group"] for r in roots})},
    }
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    tasks = parser.add_subparsers(dest="action", required=True)
    for action in ("freeze", "audit"):
        create = tasks.add_parser(action)
        for path in ("root", "v2", "v3", "out"):
            create.add_argument(path, type=Path)
    for action in ("initial", "prepare", "report"):
        tasks.add_parser(action).add_argument("out", type=Path)
    args = parser.parse_args()
    if args.action in ("freeze", "audit"):
        task = freeze if args.action == "freeze" else audit
        task(args.root, args.v2, args.v3, args.out)
    else:
        benchmark(args.out, args.action)
