"""Separate sensitivity checks with fixed weights. All 21 rolls share the root's game."""

import argparse
import shutil
import tempfile
from concurrent.futures import ThreadPoolExecutor
from itertools import repeat
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import engine_input
from stage12_archive import archive
from stage122_positions import blocked, checked, freeze, identities, native, read, write
from stage122_review import cases_for, evaluate, reviewed
from stage124_evaluate import stats
from stage124_reference import fingerprint, judge
from stage124_review import delta, rollout_scores
from stage125_evaluate import grade, inputs, predict
from stage125_prepare import labelled, load

SNAKE_SEED = 1259127
PER_GROUP = 250


def rolls(roots):
    for r in roots:
        if r["slot"] == 11:
            for high in range(1, 7):
                for low in range(1, high + 1):
                    yield {
                        "seed": r["game"],
                        "id": r["position"],
                        "turn": r["turn"],
                        "board": r["board"],
                        "dice": [high, low],
                    }


def extra(data, lab, spec):
    roots = read(checked(data / "test/primary.jsonl", spec["primary"]))
    prior = blocked(data / "reserved")
    proposals = list(rolls(roots))
    priming = []
    for r, reply in zip(proposals, native(lab, ["legal"], proposals), strict=True):
        if reply["slot"] != 11:
            raise ValueError("Changed priming route")
        row = {**r, **reply}
        if len(row["candidates"]) >= 2 and prior.isdisjoint(identities(row)):
            priming.append(row)
    for _, r in archive(data / "games"):
        prior.update(identities(engine_input(r)))
    for r in priming:
        prior.update(identities(r))
    snake = list(freeze(lab, prior, PER_GROUP, seed=SNAKE_SEED, special=()))
    print("Eligible rolls", len(priming), "of", len(proposals), flush=True)
    return snake, priming


def weighted(name, rows):
    for r in rows:
        yield r
        if name == "priming" and r["dice"][0] != r["dice"][1]:
            yield r


def record_set(rows, decisions, name, seed):
    pairs = []
    for i, (r, d) in enumerate(zip(rows, decisions, strict=True)):
        if (d["cluster"], d["turn"], d["position"], d["dice"]) != (
            r["game"],
            r["turn"],
            r["position"],
            r["dice"],
        ):
            raise ValueError("Review alignment mismatch")
        keep = ["stage124", "candidate"]
        if name == "primary":
            keep += ["parent", "stage122"]
        picks = {k: d["picks"][k] for k in keep}
        names = sorted(set(picks.values()))
        moves = [
            (m, r["candidates"][r["names"].index(m)], r["eq"][r["names"].index(m)])
            for m in names
        ]
        job = (
            [r["board"], r["dice"], [m[1] for m in moves], seed + i * 500]
            if len(names) > 1
            else None
        )
        pairs.append(
            (
                {
                    "picks": picks,
                    "names": names,
                    "game": r["game"],
                    "cluster": r["game"],
                    "dice": r["dice"],
                    "stratum": r.get("stratum"),
                    "query": job,
                },
                {"moves": moves},
            )
        )
    return pairs


def check(name, rows, decisions, generator, tachi, workers, dest, seed):
    pairs = record_set(rows, decisions, name, seed)
    jobs = [r["query"] for r, _ in pairs if r["query"]]
    result = {"decisions": len(rows), "changed": len(jobs)}
    if name != "primary":
        result["gnubg"] = stats(list(weighted(name, decisions)))
        result["vs_124"] = delta(list(weighted(name, decisions)), "stage124")
    print(name, len(rows), "disagreements", len(jobs), flush=True)
    cases = list(cases_for(pairs))
    values = []
    with ThreadPoolExecutor(workers) as pool:
        batches = [cases[i : i + 16] for i in range(0, len(cases), 16)]
        for chunk in pool.map(evaluate, repeat(generator), batches):
            values.extend(chunk)
    deep = list(reviewed(pairs, values))
    samples = list(rollout_scores((r for r, _ in pairs), judge(tachi, jobs, workers)))
    for kind, scored in [("deep", deep), ("rollout", samples)]:
        path = dest / f"{name}-{kind}.jsonl"
        write(path, scored)
        w = list(weighted(name, scored))
        result[kind] = {"sha256": digest(path), "vs_124": delta(w, "stage124")}
        if name == "primary":
            result[kind]["vs_parent"] = delta(w, "parent")
            result[kind]["vs_122"] = delta(w, "stage122")
    return result


def run(args):
    data = args.data
    lab, models, cfg = inputs(data, args.old, args.fit, args.prior, args.v3)
    report = load(data / "evaluation/results.json")
    lock = load(checked(data / "selection.json", report["lock"]))
    if lock["inputs"] != cfg:
        raise ValueError("Changed selection")
    path = data / "test/manifest.json"
    spec = load(checked(path, report["test"]))
    checked(data / "games/manifest.json", spec["games"])
    tachi = args.old / "examples/stage124_referee"
    if fingerprint(tachi) != spec["referee"]:
        raise ValueError("Different rollout referee")
    gnubg = checked(
        Path(shutil.which("gnubg")).resolve(),
        load(data / "reserved/history.json")["referee"],
    )
    out = data / "review"
    if out.exists():
        raise FileExistsError(out)
    snake, priming = extra(data, lab, spec)
    result = {
        "source": digest(data / "evaluation/results.json"),
        "snake_seed": SNAKE_SEED,
        "per_group": PER_GROUP,
    }
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        dest = Path(tmp) / "review"
        dest.mkdir()
        for name, roots, seed in [
            ("primary", None, 125000000),
            ("priming", priming, 225000000),
            ("snake", snake, 325000000),
        ]:
            if roots is None:
                rows = list(read(checked(data / "test/primary.jsonl", spec["primary"])))
                decisions = list(
                    read(
                        checked(
                            data / "evaluation/primary.jsonl",
                            report["primary"]["sha256"],
                        )
                    )
                )
            else:
                rows = list(labelled(roots, lab, gnubg, args.workers, name == "snake"))
                decisions = grade(
                    rows,
                    predict(rows, lab, models, lock["slots"]),
                    (r["eq"] for r in rows),
                )
                for label, records in [("roots", rows), ("decisions", decisions)]:
                    path = dest / f"{name}-{label}.jsonl"
                    write(path, records)
                    result[path.name] = digest(path)
            result[name] = check(
                name, rows, decisions, gnubg, tachi, args.workers, dest, seed
            )
        if fingerprint(tachi) != spec["referee"]:
            raise ValueError("Changed rollout referee")
        checked(gnubg, load(data / "reserved/history.json")["referee"])
        write_json(dest / "results.json", result)
        dest.rename(out)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("data", "old", "fit", "prior", "v3"):
        p.add_argument(name, type=Path)
    p.add_argument("--workers", type=int, default=6)
    run(p.parse_args())
