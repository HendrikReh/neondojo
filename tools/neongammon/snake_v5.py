"""Train Stage 12 Snake v5 with deeper cube labels and evaluate frozen 2-ply decisions."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path

from . import snake_v2 as prior
from . import snake_v3 as multi
from . import snake_v4 as previous

COUNT = 1200


def write(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("x") as out:
        for row in rows:
            print(json.dumps(row, allow_nan=False), file=out)


class Holdout:
    def __init__(self, known, generate):
        self.known = known
        self.generate = generate
        self.rejected = self.replies = self.plays = 0

    def __call__(self, plays):
        count, conflict = previous.reply_overlap(plays, self.known, self.generate)
        if conflict:
            self.rejected += 1
            return False
        self.replies += count
        self.plays += len(plays)
        return True


def development(v3, v4, split):
    """Use exactly the development pairs retained for v4, in search-tree order."""
    if split not in ("train", "valid"):
        raise ValueError("Held-out positions cannot enter fitting")
    folders = [v4 / split]
    if split == "train":
        folders.append(v3 / split)
    available = {}
    for folder in folders:
        files = [prior.read(folder / (k + ".jsonl"))
                 for k in ("roots", "choices", "neon", "puretd")]
        for root, choice, ng, pt in zip(*files, strict=True):
            seed = root["seed"]
            if seed in available or root["split"] != split or root != choice["root"]:
                raise ValueError("Unexpected development row")
            available[seed] = choice, ng, pt
    result = []
    for tree in prior.read(v4 / split / "replies.jsonl"):
        choice, ng, pt = available.pop(tree["seed"])
        boards = tree["plays"]
        if choice["arms"][0]["plays"] != boards or len(set(map(tuple, boards))) != 2:
            raise ValueError("Wrong paired endpoints")
        for ref, name in ((ng, "stage11r"), (pt, "puretd")):
            multi.grades(choice["root"], boards, ref, name)
        result.append((choice, ng, pt))
    if len(result) != {"train": 458, "valid": 56}[split]:
        raise ValueError("Incomplete v4 development split")
    return result


def freeze(root, v2, v3, v4, out):
    from neongammon import possible_moves

    history = [v3 / name for name in multi.COUNTS] + [v4 / name for name in previous.COUNTS]
    known = multi.previously_seen(root, v2, history)
    print("Historical identities", len(known), flush=True)
    for split in ("train", "valid"):
        for tree in prior.read(v4 / split / "replies.jsonl"):
            for roll in tree["turns"]:
                known.update(prior.identity(b) for b in roll["replies"])
        pairs = development(v3, v4, split)
        write(out / split / "choices.jsonl", (choice for choice, _, _ in pairs))
    holdout = Holdout(frozenset(known), possible_moves)
    multi.freeze(root, v2, out, counts={"benchmark": COUNT}, seed=87134021,
                 stream=7500000, known=known, admit=holdout)
    path = out / "benchmark" / "roots.jsonl"
    info = dict(known=len(holdout.known), rejected=holdout.rejected,
                legal=holdout.plays, replies=holdout.replies,
                sha256=hashlib.sha256(path.read_bytes()).hexdigest())
    (out / "audit.json").write_text(json.dumps(info, indent=2) + "\n")
    print(info)


def revise(root, boards, pt, review):
    """Match by board, preserving old paired trials only if the action is identical."""
    control = root["split"] == "benchmark"
    old = multi.grades(root, boards, pt, "puretd-first-cube" if control else "puretd")
    scores = dict(zip(map(tuple, boards), old, strict=True))
    actions = review["actions"]
    if len(actions) != len(scores) or {tuple(a[0]) for a in actions} != scores.keys():
        raise ValueError("Missing or repeated cube decisions")
    if control and pt["actions"] != [a[:3] for a in actions]:
        raise ValueError("Inconsistent cube decisions in control")
    replace = []
    for board, first, second, checked, final in actions:
        if (not {first, second, final} <= {"nd", "dt", "dp"}
                or not isinstance(checked, bool)
                or (not checked and (first != second or second == "dp" or final != second))):
            raise ValueError("Invalid depth or cube action")
        if (second if control else first) != final:
            replace.append(board)
    values = multi.grades(root, replace, review, "puretd-control" if control else "puretd-critical")
    scores.update(zip(map(tuple, replace), values, strict=True))
    if any(final == "dp" and scores[tuple(b)] != -1 for b, _, _, _, final in actions):
        raise ValueError("A pass must lose one original cube")
    return [scores[tuple(b)] for b in boards]


def labels(tree, v4, v3, split, out):
    import numpy as np

    pairs = development(v3, v4, split)
    reviews = prior.read(out / split / "critical.jsonl")
    gaps = []
    stats = Counter()
    for (choice, ng, pt), review in zip(pairs, reviews, strict=True):
        r = choice["root"]
        boards = choice["arms"][0]["plays"]
        if tree.pairs.get(r["seed"]) != boards:
            raise ValueError("Training labels do not match the reply tree")
        a, b = multi.grades(r, boards, ng, "stage11r")
        c, d = revise(r, boards, pt, review)
        x, y = multi.grades(r, boards, pt, "puretd")
        gaps.append([a-b, c-d])
        stats["changed_pairs"] += (x, y) != (c, d)
        stats["flipped_preferences"] += (x-y)*(c-d) < 0
        for board, first, second, checked, final in review["actions"]:
            stats["plays"] += 1
            stats["reviewed"] += checked
            stats["changed_vs_1ply"] += first != final
            stats["changed_vs_2ply"] += second != final
            stats["pass_reversed"] += first == "dp" and final != "dp"
            stats["new_pass"] += first != "dp" and final == "dp"
    if list(tree.pairs) != [r["root"]["seed"] for r in reviews]:
        raise ValueError("Invalid pair order")
    print(split, dict(stats), flush=True)
    return np.array(gaps, np.float32)


def train(root, v3, v4, out, target):
    from functools import partial
    from . import train_snake_v4

    train_snake_v4.train(root, v3, v4, target, make_labels=partial(labels, out=out))


BENCHMARK_SHA256 = "fd412b481fa74929b20b80c7483eb311c116fe2776e2a10cc373009bddb40893"


def sample(out):
    path = out / "benchmark" / "roots.jsonl"
    if hashlib.sha256(path.read_bytes()).hexdigest() != BENCHMARK_SHA256:
        raise ValueError("Unexpected benchmark")
    roots = prior.read(path)
    old = prior.read(out / "initial" / "all.jsonl")
    if len(roots) != COUNT or len({r["seed"] for r in roots}) != COUNT:
        raise ValueError("Missing or repeated roots")
    for root, row in zip(roots, old, strict=True):
        if (root != row["root"] or root["split"] != "benchmark"
                or row["models"] != old[0]["models"] or len(set(row["models"])) != 2
                or len(row["arms"]) != 2 or any(len(a["plays"]) != 1 for a in row["arms"])):
            raise ValueError("Invalid baseline")
    return roots, old, [r for r in old if len(multi.moves(r)) > 1]


def prepare(out, initial):
    roots, old, baseline = sample(out)
    if initial:
        batches = {"initial": baseline}
    else:
        rows, extra = comparison(out, roots, old)
        batches = {"extra": extra, "benchmark": [r for r in rows if previous.needs_rollout(r)]}
    for path, batch in batches.items():
        previous.write_rows(out / path, batch)
        previous.write_rows(out / (path + "-repeat"), previous.reroll(batch))


def comparison(out, roots, old):
    rows = prior.read(out / "benchmark" / "all.jsonl")
    extra = []
    for root, base, row in zip(roots, old, rows, strict=True):
        if row["models"] != rows[0]["models"]:
            raise ValueError("Changed model in benchmark")
        missing = previous.uncached(root, base, row)
        if missing:
            extra.append(dict(root=root, arms=[dict(plays=missing)]))
    return rows, extra


NAMES = ["original", "v4", "v5"]


def graded(row, ng, pt, review):
    """Align the two primary referees and the cube control by board."""
    root, boards = row["root"], multi.moves(row)
    neon = multi.grades(root, boards, ng, "stage11r")
    pure = multi.grades(root, boards, pt, "puretd-first-cube")
    control = revise(root, boards, pt, review)
    return dict(zip(boards, zip(neon, pure, control, strict=True), strict=True))


def streams(out, initial, extra):
    runs = []
    controls = []
    for suffix in ("", "-repeat"):
        neon, pure, control, actions = {}, {}, {}, {}
        for folder, batch in (("initial", initial), ("extra", extra)):
            if not batch:
                continue
            here = out / (folder + suffix)
            files = [prior.read(here / (name + ".jsonl"))
                     for name in ("neon", "first-cube", "control")]
            seeded = previous.reroll(batch) if suffix else batch
            for row, decision, ng, pt, review in zip(batch, seeded, *files, strict=True):
                key = row["root"]["seed"]
                scores = graded(decision, ng, pt, review)
                for b, (n, p, c) in scores.items():
                    if b in neon.setdefault(key, {}):
                        raise ValueError("Duplicate score for a play")
                    neon[key][b] = n
                    pure.setdefault(key, {})[b] = p
                    control.setdefault(key, {})[b] = c
                for b, _, start, checked, final in review["actions"]:
                    actions[key, tuple(b)] = (start, checked, final)
        runs.append((dict(stage11r=neon, puretd=pure), dict(stage11r=neon, puretd=control)))
        controls.append(actions)
    if controls[0] != controls[1]:
        raise ValueError("First cube decisions differ across seeds")
    return runs, controls[0]


def leave_one_out(rows, scores, base):
    """Range of the paired difference when dropping each root in turn."""
    differences = [500 * (s[2] - s[base]) for s in scores]
    total = sum(differences)
    n = len(rows)
    omitted = [(total - d) / (n-1) for d in differences]
    index = max(range(n), key=lambda i: abs(omitted[i] - total/n))
    return dict(min=min(omitted), max=max(omitted), most_influential_seed=rows[index]["root"]["seed"])


def aggregate(rows, first, second):
    paired = previous.score(rows, first, second)
    avg = previous.average(paired)
    return dict(mean=prior.summarize(avg, NAMES),
                leave_one_out={f"v5 minus {NAMES[i]}": leave_one_out(rows, avg, i) for i in (0, 1)},
                referees={k: prior.summarize(v, NAMES) for k, v in paired.items()},
                individual_streams=[prior.summarize(
                    previous.average(previous.score(rows, s, s)), NAMES) for s in (first, second)])


def report(out):
    roots, old, baseline = sample(out)
    rows, extra = comparison(out, roots, old)
    runs, actions = streams(out, baseline, extra)
    first, second = runs
    primary = previous.average(previous.score(rows, first[0], second[0]))
    audit = json.loads((out / "audit.json").read_text())
    if audit["sha256"] != BENCHMARK_SHA256:
        raise ValueError("Wrong overlap audit")
    result = {
        "models": dict(zip(NAMES, rows[0]["models"], strict=True)),
        "audit": audit, "trials_per_stream": roots[0]["trials"],
        "repeat_offset": multi.REPEAT_OFFSET, "graded_moves": len(actions),
        "disagreements": sum(previous.needs_rollout(r) for r in rows),
        "changed": {f"{NAMES[j]} vs {NAMES[i]}":
                    sum(r["arms"][i] != r["arms"][j] for r in rows)
                    for i, j in ((0, 1), (0, 2), (1, 2))},
        "primary": aggregate(rows, first[0], second[0]),
        "control": dict(aggregate(rows, first[1], second[1]),
                        reviewed=sum(flag for _, flag, _ in actions.values()),
                        different=sum(a != b for a, _, b in actions.values())),
        "groups": {g: prior.summarize([scores for scores, root in zip(primary, roots, strict=True)
                                        if root["group"] == g], NAMES)
                   for g in sorted({r["group"] for r in roots})},
    }
    print(json.dumps(result, indent=2, allow_nan=False))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    tasks = parser.add_subparsers(dest="action", required=True)
    create = tasks.add_parser("freeze")
    for path in ("root", "v2", "v3", "v4", "out"):
        create.add_argument(path, type=Path)
    fit = tasks.add_parser("train")
    for path in ("root", "v3", "v4", "out", "target"):
        fit.add_argument(path, type=Path)
    for name in ("initial", "prepare", "report"):
        tasks.add_parser(name).add_argument("out", type=Path)
    args = parser.parse_args()
    if args.action == "freeze":
        freeze(args.root, args.v2, args.v3, args.v4, args.out)
    elif args.action == "train":
        train(args.root, args.v3, args.v4, args.out, args.target)
    elif args.action == "report":
        report(args.out)
    else:
        prepare(args.out, args.action == "initial")
