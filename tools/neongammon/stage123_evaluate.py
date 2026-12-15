"""Lock one Stage 12.3 candidate and evaluate each fresh test set once."""

import argparse
import json
import shutil
import tempfile
from collections import Counter
from pathlib import Path

from generate_stage12 import digest, write_json
from holdout_stage12 import MIN_DECISIONS, decision, evaluate
from stage12_archive import archive, exclusion
from stage122_benchmark import input_row, paired
from stage122_contact import TARGETS, sample
from stage122_positions import SNAKE, blocked, checked, identities, native, read, write
from stage122_referee import validate
from stage123_prepare import (
    PER_GROUP,
    PRIMING,
    PROTOCOL,
    annotate,
    load_plan,
)


def snake_reference(data, cfg, binary, workers):
    roots = list(read(checked(data / "reserved/snake.jsonl", cfg["snake"])))
    if Counter(r["group"] for r in roots) != Counter({g: PER_GROUP for g in SNAKE}):
        raise ValueError("Wrong Snake composition")
    seen = set()
    for r in roots:
        keys = identities(r)
        if r["slot"] != 22 or not seen.isdisjoint(keys):
            raise ValueError("Wrong or repeated Snake decision")
        seen.update(keys)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "reference"
        folder.mkdir()
        scores = folder / "labels.jsonl"
        write(scores, annotate(roots, binary, workers))
        checked(binary, cfg["referee"])
        write_json(
            folder / "manifest.json",
            {
                "roots": cfg["snake"],
                "referee": cfg["referee"],
                "labels": digest(scores),
                "decisions": len(roots),
            },
        )
        folder.rename(data / "reference")


def eligible_games(data, cfg, binary):
    folder = data / "games"
    manifest = folder / "manifest.json"
    config = json.loads(manifest.read_bytes())["config"]
    if (config["games"], config["seed"], config["binary_sha256"]) != (
        cfg["games"],
        cfg["game_seed"],
        cfg["referee"],
    ):
        raise ValueError("Incorrect independent game stream")
    protected = blocked(data / "reserved")
    seen, counts, rows = set(), Counter(), []
    fingerprint, replies = evaluate(folder, binary.with_name("stage12"))
    for (game, row), reply in zip(archive(folder), replies, strict=True):
        decision(game, row, reply)
        reason = exclusion(row, protected, seen)
        if reason:
            counts[reason] += 1
            continue
        rows.append(sample(game, row, reply))
    if len(rows) < MIN_DECISIONS or len({r["game"] for r in rows}) != cfg["games"]:
        raise ValueError("Incomplete independent game coverage")
    return rows, {"fingerprint": fingerprint, "excluded": counts, "manifest": digest(manifest)}


def snake_rows(data, cfg, binary):
    folder = data / "reference"
    manifest = folder / "manifest.json"
    ref = json.loads(manifest.read_bytes())
    if (ref["roots"], ref["referee"], ref["decisions"]) != (
        cfg["snake"],
        cfg["referee"],
        4 * PER_GROUP,
    ):
        raise ValueError("Changed Snake reference")
    roots = list(read(checked(data / "reserved/snake.jsonl", cfg["snake"])))
    labels = read(checked(folder / "labels.jsonl", ref["labels"]))
    replies = native(binary.with_name("stage12"), [], map(input_row, roots))
    rows = []
    for i, (r, label, reply) in enumerate(zip(roots, labels, replies, strict=True)):
        validate(r, label["moves"])
        if reply["slot"] != 22 or reply["picks"][0] != reply["picks"][2]:
            raise ValueError("Missing original Snake route")
        raw = {**r, **label, "turn": 0}
        decision(i, raw, reply)
        rows.append({**sample(i, raw, reply), "stratum": r["group"]})
    return rows, {"manifest": digest(manifest)}


def route_scores(r, reply, broad=None):
    slot = r["slot"]
    pick = reply["selected"]
    route = reply["route"]
    if (
        slot != reply["slot"]
        or not 0 <= pick < len(r["eq"])
        or reply["board"] != r["candidates"][pick]
    ):
        raise ValueError("Wrong native candidate or slot")
    picks = {"parent": r["parent"], "candidate": pick}
    if slot == 22:
        v3 = reply["v3"]
        if v3 is None or not 0 <= v3 < len(r["eq"]):
            raise ValueError("Missing Snake v3 comparison")
        choices = {"prob5": r["prob5"], "snake_v3": v3}
        if choices.get(route) != pick:
            raise ValueError("Invalid Snake selection")
        if "stratum" in r:
            picks.update(choices)
    elif slot == PRIMING:
        if route != "priming" or r["prob5"] != r["parent"]:
            raise ValueError("Wrong priming direction")
    elif route != "prob5" or pick != r["parent"] or pick != r["prob5"]:
        raise ValueError("Changed a protected route")
    if "stratum" not in r:
        if slot in TARGETS:
            if broad is None or not 0 <= broad < len(r["eq"]):
                raise ValueError("Missing Stage 12.2 comparison")
            picks["broad"] = broad
        else:
            picks["broad"] = r["parent"]
        picks["stage11r"] = r["stage11r"]
    best = max(r["eq"])
    return {
        "cluster": r["game"],
        "turn": r["turn"],
        "position": r["position"],
        "dice": r["dice"],
        "slot": slot,
        "stratum": r.get("stratum"),
        "route": route,
        "reference": r["names"][r["eq"].index(best)],
        "picks": {m: r["names"][p] for m, p in picks.items()},
        "loss_meq": {m: 1000 * (best - r["eq"][p]) for m, p in picks.items()},
    }


def score(rows, binary, v3, trial, broad):
    replies = native(binary, ["stage123", v3, trial], map(input_row, rows))
    control = iter(
        native(binary, ["prob5", broad], (input_row(r) for r in rows if r["slot"] in TARGETS))
    )
    for r, reply in zip(rows, replies, strict=True):
        old = None
        if r["slot"] in TARGETS:
            result = next(control)
            if result["slot"] != r["slot"] or len(result["picks"]) != 1:
                raise ValueError("Wrong Stage 12.2 slot")
            old = result["picks"][0]
        yield route_scores(r, reply, old)
    if next(control, None) is not None:
        raise ValueError("Unexpected Stage 12.2 scores")


def groups(rows, snake):
    yield "all", rows
    if snake:
        for group in SNAKE:
            yield group, [r for r in rows if r["stratum"] == group]
    else:
        yield "priming", [r for r in rows if r["slot"] == PRIMING]
        yield "other", [r for r in rows if r["slot"] not in (PRIMING, 22)]
        natural = [r for r in rows if r["slot"] == 22]
        if natural:
            yield "snake", natural


def summarize(rows, snake):
    results = {}
    for group, subset in groups(rows, snake):
        stats = paired(subset, "parent")
        stats["routes"] = Counter(r["route"] for r in subset)
        for model, details in stats["models"].items():
            losses = [r["loss_meq"][model] for r in subset]
            details.update(
                errors=sum(v >= 20 for v in losses), blunders=sum(v >= 80 for v in losses)
            )
        stats["vs_alternatives"] = {}
        if snake or group == "priming":
            for anchor in ("prob5", "snake_v3") if snake else ("broad",):
                details = paired(subset, anchor)["models"]["candidate"]
                stats["vs_alternatives"][anchor] = {
                    k: v for k, v in details.items() if k.startswith("delta")
                }
        results[group] = stats
        print(
            group,
            stats["decisions"],
            {k: round(s["pr"], 5) for k, s in stats["models"].items()},
            stats["routes"],
            flush=True,
        )
    return results


def fit_files(data, cfg, fit, old):
    spec = data / "development/training.json"
    bank = json.loads(spec.read_bytes())
    checked(data / "reserved/history.json", bank["plan"])
    checked(spec.parent / "train.jsonl", bank["train"])
    checked(spec.parent / "valid.jsonl", bank["valid"])
    chosen = json.loads((fit / "fit.json").read_bytes())
    prior = json.loads((old / "fit.json").read_bytes())
    if (
        chosen["development"] != digest(spec)
        or chosen["protocol"] != PROTOCOL
        or chosen["targets"] != [PRIMING]
        or chosen["slots"] != {str(PRIMING): chosen["train_parent"]["decisions"]}
        or chosen["parent"] != cfg["parent"]
        or bank["parent"] != cfg["parent"]
        or chosen["selected"]
        != min(chosen["curve"], key=lambda s: (s["pr"], s["probability_rmse"]))
        or prior["development"] != cfg["previous"]
        or prior["protocol"] != "stage12.2"
        or prior["parent"] != cfg["parent"]
        or tuple(prior["targets"]) != TARGETS
    ):
        raise ValueError("Wrong parent, training split or selected epoch")
    checked(fit / "selected.pt", chosen["checkpoint"])
    return checked(fit / "selected.bin", chosen["export"]), checked(
        old / "selected.bin", prior["export"]
    )


def run(data, cfg, step, binary, v3, fit, old):
    trial, broad = fit_files(data, cfg, fit, old)
    inputs = {
        "protocol": PROTOCOL,
        "plan": digest(data / "reserved/history.json"),
        "fit": digest(fit / "fit.json"),
        "export": digest(trial),
        "v3": digest(v3),
        "broad": digest(broad),
    }
    lock = data / "selection.json"
    if step == "lock":
        valid = list(read(data / "development/valid.jsonl"))
        if any(r["slot"] != PRIMING for r in valid):
            raise ValueError("Unexpected validation route")
        result = paired(list(score(valid, binary, v3, trial, broad)), "parent")
        print(result)
        write_json(lock, {"inputs": inputs, "validation": result})
        return
    if json.loads(lock.read_bytes())["inputs"] != inputs:
        raise ValueError("Selection changed after validation")
    snake = step == "snake"
    original, meta = (snake_rows if snake else eligible_games)(data, cfg, binary)
    rows = list(score(original, binary, v3, trial, broad))
    results = summarize(rows, snake)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        dest = Path(tmp) / step
        dest.mkdir()
        write(dest / "decisions.jsonl", rows)
        # Preserve only the reference alternatives required by the deeper
        # comparison. Agreements still count in every paired denominator.
        write(dest / "selected.jsonl", review_plays(original, rows, snake))
        write_json(
            dest / "report.json",
            {
                **meta,
                "results": results,
                "selection": digest(lock),
                "decisions": digest(dest / "decisions.jsonl"),
                "selected": digest(dest / "selected.jsonl"),
                "referee": cfg["referee"],
            },
        )
        dest.rename(data / step)


def review_plays(original, rows, snake):
    for root, r in zip(original, rows, strict=True):
        models = ("parent", "candidate", "snake_v3", "prob5") if snake else ("parent", "candidate")
        if r["slot"] == PRIMING:
            models = (*models, "broad")
        picks = {k: r["picks"][k] for k in models}
        names = set(picks.values())
        moves = [
            m
            for m in zip(root["names"], root["candidates"], root["eq"], strict=True)
            if m[0] in names
        ]
        if len(moves) != len(names):
            raise ValueError("Ambiguous move notation")
        yield {"picks": picks, "moves": moves}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("reference", "lock", "snake", "test"))
    parser.add_argument("data", type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    for name in ("v3", "fit", "broad"):
        parser.add_argument("--" + name, type=Path)
    parser.add_argument("--workers", type=int, default=3)
    parser.add_argument("--gnubg", default="gnubg")
    args = parser.parse_args()
    data = args.data
    output = data / ("selection.json" if args.step == "lock" else args.step)
    if output.exists():
        raise FileExistsError(output)
    cfg = load_plan(data, args.binary)
    if args.step == "reference":
        path = shutil.which(args.gnubg)
        if not path:
            parser.error("Provide GNUbg with embedded Python")
        snake_reference(data, cfg, checked(Path(path).resolve(), cfg["referee"]), args.workers)
    elif all((args.v3, args.fit, args.broad)):
        run(data, cfg, args.step, args.binary, args.v3, args.fit, args.broad)
    else:
        parser.error("Provide --fit, --broad and --v3")


if __name__ == "__main__":
    main()
