"""Audit Stage 12's offline cash rule on legal pre-roll decisions from live money games."""

import argparse
import json
import math
import os
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import batched
from pathlib import Path
from statistics import mean

from generate_stage12 import digest, write_json
from stage12_centered import TRIALS, cases_and_picks, validate
from stage12_cube_history import audit_histories, freeze, generate
from stage122_positions import checked, native, read, write
from stage124_reference import fingerprint
from stage124_review import delta
from stage125_prepare import load

MODELS = ("stage12", "cash", "stage11r", "standalone")
MONEY = "cubeful_money_768_768_512_256_256.bin"


def puretd_board(board):
    points = board[1:25]
    bars = [board[25], board[0]]
    off = [
        15 - bars[i] - sum(max(0, sign * p) for p in points)
        for i, sign in enumerate((1, -1))
    ]
    if min(off) < 0:
        raise ValueError("Invalid checker totals")
    return points, bars, off, 0


def puretd(engine, case, depth=0):
    state = (int(case["cube_owner"] == "player"), case["cube_value"], True)
    r = engine.analyze_cube(puretd_board(case["board"]), state, plies=depth)
    marks = [r[k] for k in ("v_no_double", "v_double_take", "v_double_pass")]
    if r["plies"] != depth or marks[2] != 1.0 or not all(map(math.isfinite, marks)):
        raise ValueError("Invalid PureTD depth or units")
    return [r["should_double"], r["should_take"]], marks


def ordinary(row):
    return 1 <= row["slot"] <= 16


def centered(row):
    return ordinary(row) and row["cube_owner"] == "centered"


def case(row):
    return {
        k: row[k] for k in ("game", "turn", "board", "cube_owner", "cube_value")
    } | {"dice": None, "beaver": False}


def policies(data, pilot):
    import puretd_rs

    manifest = load(data / "frozen/manifest.json")
    checked(data / "histories/manifest.json", manifest["history"])
    rows = list(read(checked(data / "frozen/offers.jsonl", manifest["offers"])))
    audit_histories(data, rows)
    examples = data / "examples"
    bot = examples / "stage12"
    probe = checked(
        examples / "stage12_cash",
        load(pilot / "study/results.json")["inputs"]["engine"],
    )
    model = Path(os.environ["NEONDOJO_PURETD_HOME"]) / MONEY
    engine = puretd_rs.RustEngine(str(model), threads=1)
    sources = {
        "binding": Path(puretd_rs._puretd_rs.__file__),
        "model": model,
        "bot": bot,
        "probe": probe,
    }
    hashes = {k: digest(v) for k, v in sources.items()}
    picks = native(bot, ["--cubeful"], map(case, rows))
    comparable = [case(r) for r in rows if ordinary(r) and r["cube_value"] <= 2]
    analysis = iter(native(probe, [], comparable))
    for r, pair in zip(rows, picks, strict=True):
        base, stage = pair
        r.update(stage11r=base, stage12=stage, cash=stage)
        if not ordinary(r):
            continue
        r["standalone"], r["values"] = puretd(engine, r)
        if r["cube_value"] <= 2:
            a = next(analysis)
            validate(a, ([r["game"], r["turn"], r["cube_owner"]], pair))
            r.update(
                cash=a["candidate"],
                pinned=a["native"],
                raw=a["stage12"],
                bounded=a["puretd"],
            )
            nd, dt, dp = r["raw"]
            r["analysis"] = [nd < min(dt, dp), dt <= dp]
            if r["cash"] != stage and (not centered(r) or dt <= dp):
                raise ValueError("Change outside the centered pass rule")
        if r["cash"][1] != stage[1] or (not centered(r) and r["cash"] != stage):
            raise ValueError("Changed a response or owned offer")
    if next(analysis, None) is not None:
        raise ValueError("Unexpected extra analysis")
    for k, path in sources.items():
        checked(path, hashes[k])
    write(data / "actions.jsonl", rows)
    write_json(
        data / "actions.json",
        {
            "inputs": hashes,
            "frozen": digest(data / "frozen/manifest.json"),
            "actions": digest(data / "actions.jsonl"),
        },
    )
    print("Replayed", len(rows), "decisions", flush=True)


def actions(data):
    meta = load(data / "actions.json")
    checked(data / "frozen/manifest.json", meta["frozen"])
    return list(read(checked(data / "actions.jsonl", meta["actions"])))


def changed(row):
    return len({row[k][0] for k in MODELS}) > 1


def queries(rows, previous, pilot):
    index = 0
    for r in rows:
        if centered(r) and not r["prior"] and changed(r):
            yield ("live", r["game"], r["turn"]), r["board"], 260000001 + 10000 * index
            index += 1
    # Fresh dice for the three adverse pilot estimates. Never pool them with live games.
    original = load(pilot / "study/results.json")
    saved = load(
        checked(pilot / "study/rollouts.json", original["files"]["rollouts.json"])
    )
    cases, _ = cases_and_picks(previous)
    bad = sorted(
        int(i) for i, v in saved.items() if v["marks"][0] > min(v["marks"][1:])
    )
    if len(bad) != 3:
        raise ValueError("Unexpected pilot regressions")
    for idx, game in enumerate(bad):
        (root,) = [
            r for r in cases if r["game"] == game and r["cube_owner"] == "centered"
        ]
        for block in range(10):
            yield (
                ("pilot", game, block),
                root["board"],
                900000001 + 10000 * (idx * 10 + block),
            )


def checked_scores(jobs, values):
    for (key, _, seed), result in zip(jobs, values, strict=True):
        nd, dt, dp = result["marks"]
        if (result["seed"], result["trials"], dp) != (seed, TRIALS, 1.0) or not all(
            map(math.isfinite, (nd, dt))
        ):
            raise ValueError("Wrong rollout seed, coverage or units")
        yield {"id": list(key), **result}


def review(data, previous, pilot, workers):
    referee = data / "examples/stage12_cube_referee"
    stamp = fingerprint(referee)
    if stamp != load(pilot / "study/results.json")["inputs"]["referee"]:
        raise ValueError("Referee differs from the frozen pilot")
    jobs = list(queries(actions(data), previous, pilot))
    print("Paired comparisons", len(jobs) - 30, "plus 30 pilot blocks", flush=True)
    write_json(
        data / "review.json",
        {"referee": stamp, "actions": digest(data / "actions.json"), "jobs": len(jobs)},
    )

    def batch(chunk):
        replies = native(referee, [], [[board, seed] for _, board, seed in chunk])
        return list(checked_scores(chunk, replies))

    with (
        ThreadPoolExecutor(workers) as pool,
        (data / "rollouts.jsonl").open("x") as stream,
    ):
        n = 0
        for group in pool.map(batch, batched(jobs, 3)):
            for row in group:
                print(json.dumps(row, allow_nan=False), file=stream, flush=True)
            n += len(group)
            if n % 15 == 0 or n == len(jobs):
                print("Completed", n, "of", len(jobs), flush=True)
    if fingerprint(referee) != stamp:
        raise ValueError("Changed referee during comparison")
    write_json(
        data / "scores.json",
        {
            "review": digest(data / "review.json"),
            "rollouts": digest(data / "rollouts.jsonl"),
        },
    )


def signed(rows, results):
    """Offer differences in current-cube units. Never infer a receiver from a trial."""
    records, gaps, controls = [], [], []
    for r in rows:
        key = ("live", r["game"], r["turn"])
        if changed(r) != (key in results):
            raise ValueError("Missing or unexpected disagreement")
        loss = dict.fromkeys(MODELS, 0.0)
        if changed(r):
            nd, dt, dp = results[key]
            offer = min(dt, dp)
            best = max(nd, offer)
            loss = {m: 1000 * (best - (offer if r[m][0] else nd)) for m in MODELS}
            if r["cash"] != r["stage12"]:
                gaps.append((nd - offer, dt, r["action"]))
                controls.append({"cluster": r["game"], "loss_meq": loss})
        records.append({"cluster": r["game"], "loss_meq": loss})
    return {
        "paired": delta(records, "stage12"),
        "vs_stage11r": delta(records, "stage11r"),
        "changed_only": delta(controls, "stage12") if controls else None,
        "changed": len(gaps),
        "better": sum(g < 0 for g, _, _ in gaps),
        "tied": sum(g == 0 for g, _, _ in gaps),
        "worse": sum(g > 0 for g, _, _ in gaps),
        "referee_takes": sum(dt <= 1 for _, dt, _ in gaps),
        "observed": Counter(action for _, _, action in gaps),
    }


def coverage(rows):
    return {
        "offers": len(rows),
        "games": len({r["game"] for r in rows}),
        "played": Counter(r["action"] for r in rows),
        "changes": sum(r["stage12"] != r["cash"] for r in rows),
        "response_changes": sum(r["stage12"][1] != r["cash"][1] for r in rows),
        "original_vs_pure": sum(r["standalone"][0] != r["stage12"][0] for r in rows),
        "cash_vs_pure": sum(r["standalone"][0] != r["cash"][0] for r in rows),
        "response_vs_pure": sum(r["standalone"][1] != r["cash"][1] for r in rows),
        "vs_pinned": sum(r["pinned"] != r["cash"] for r in rows if "pinned" in r),
        "pinned_count": sum("pinned" in r for r in rows),
    }


def summarize(data, previous, pilot):
    rows = actions(data)
    scores = load(data / "scores.json")
    spec = load(checked(data / "review.json", scores["review"]))
    checked(data / "actions.json", spec["actions"])
    frozen = load(data / "frozen/manifest.json")
    checked(data / "histories/manifest.json", frozen["history"])
    source = list(read(checked(data / "frozen/offers.jsonl", frozen["offers"])))
    audit_histories(data, source)
    for r, original in zip(rows, source, strict=True):
        if any(r[k] != v for k, v in original.items()):
            raise ValueError("Mismatched frozen case")
        if r["cash"] != r["stage12"] and not (
            centered(r)
            and r["cube_value"] == 1
            and r["stage12"] == [False, False]
            and r["cash"] == [True, False]
            and r["raw"][1] > r["raw"][2]
        ):
            raise ValueError("Rule changed a control")
    jobs = list(queries(rows, previous, pilot))
    raw = list(read(checked(data / "rollouts.jsonl", scores["rollouts"])))
    results = {}
    for expected, record in zip(checked_scores(jobs, raw), raw, strict=True):
        if expected["id"] != record["id"] or tuple(record["id"]) in results:
            raise ValueError("Duplicate or misaligned response")
        results[tuple(record["id"])] = record["marks"]
    if spec["jobs"] != len(results):
        raise ValueError("Incomplete independent comparison")
    all_centered = [r for r in rows if centered(r)]
    live = [r for r in all_centered if not r["prior"]]
    owned = [r for r in rows if r["cube_owner"] == "player"]
    report = {
        "frozen": frozen,
        "primary": coverage(live),
        "all_centered_contact": coverage(all_centered),
        "owned_contact": coverage([r for r in owned if ordinary(r)]),
        "all_owned": len(owned),
        "all_response_changes": sum(r["cash"][1] != r["stage12"][1] for r in rows),
        "other_slots": sum(not ordinary(r) for r in rows),
        "by_cube": Counter(r["cube_value"] for r in rows),
        "graded": len(results) - 30,
        "live": signed(live, results),
        "above_one": sum(r["raw"][0] > 1 for r in live),
        "below_minus_one": sum(r["raw"][0] < -1 for r in live),
        "raw_vs_bot": sum(r["analysis"] != r["stage12"] for r in live),
        "raw_vs_cash": sum(r["analysis"] != r["cash"] for r in live),
        "max_puretd_gap": [
            max(abs(r["raw"][i] - r["values"][i]) for r in live) for i in range(3)
        ],
        "regressions": [],
    }
    for game in sorted({k[1] for k in results if k[0] == "pilot"}):
        blocks = [results[("pilot", game, i)] for i in range(10)]
        nd, dt, dp = map(mean, zip(*blocks, strict=True))
        report["regressions"].append(
            {
                "game": game,
                "marks": [nd, dt, dp],
                "gap_meq": 1000 * (nd - min(dt, dp)),
                "blocks_worse": sum(n > min(t, p) for n, t, p in blocks),
            }
        )
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "step",
        choices=("generate", "freeze", "policies", "review", "summarize", "audit"),
    )
    parser.add_argument("data", type=Path)
    parser.add_argument("archives", type=Path)
    args = parser.parse_args()
    data = args.data
    previous = args.archives / "stage12.6-2026-12-16"
    pilot = args.archives / "centered-cube-126-01"
    if args.step == "generate":
        generate(data, 4)
    elif args.step == "freeze":
        freeze(data, args.archives / "stage12.5-2026-12-16", previous)
    elif args.step == "policies":
        policies(data, pilot)
    elif args.step == "review":
        review(data, previous, pilot, 6)
    else:
        report = summarize(data, previous, pilot)
        if args.step == "audit":
            if load(data / "results.json") != json.loads(json.dumps(report)):
                raise ValueError("Results did not reproduce")
        else:
            if (data / "results.json").exists():
                raise FileExistsError(data / "results.json")
            write_json(data / "results.json", report)
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
