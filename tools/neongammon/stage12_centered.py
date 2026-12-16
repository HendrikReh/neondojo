"""Compare the frozen Stage 12.6 cash rule to native PureTD and independent full games."""

import argparse
import json
import math
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from generate_stage12 import digest, write_json
from stage122_positions import checked, native, read, write
from stage124_reference import fingerprint
from stage124_review import delta

CASES = "1f76a62e5d572fcbe951f2be1b30077fac965f3cea3c20d759074f3690305475"
DECISIONS = "3525c06304905119f0d19b57e64c221decbef25e43e2ad9ef816a18fac4f6b39"
SOURCE = "493b4d47514d952ca330cf1a82e788beff185328aee448437a602624a4ef867d"
TRIALS = 1296


def cases_and_picks(archive):
    folder = archive / "money-holdout"
    cases = json.loads(checked(folder / "cases.json", CASES).read_bytes())
    # The archived decisions also contain GNUbg labels. Only the original actions enter replay.
    picks = [
        ([r["cluster"], r["turn"], r["owner"]], r["picks"])
        for r in read(checked(folder / "decisions.jsonl", DECISIONS))
        if r["action"] == "offer"
    ]
    if len(cases) != 1024 or len(picks) != len(cases):
        raise ValueError("Incomplete 512-game holdout")
    return cases, picks


def validate(row, expected):
    if (row["key"], row["picks"]) != expected:
        raise ValueError("Changed baseline or misaligned game, turn or owner")
    for model in ("stage12", "puretd"):
        nd, dt, dp = row[model]
        if not all(map(math.isfinite, (nd, dt, dp))) or dp != 1.0:
            raise ValueError("Invalid money equity or cube units")
    double, take = row["picks"][1]
    cash = row["key"][2] == "centered" and not take and not double
    if row["candidate"] != [double or cash, take]:
        raise ValueError("Unexpected change to offer or response")
    return cash


def parity(rows):
    result = {
        "cases": len(rows),
        "max_abs_equity_gap": [
            max(abs(r["stage12"][i] - r["puretd"][i]) for r in rows) for i in range(3)
        ],
        "offer_disagreements": sum(r["native"][0] != r["picks"][1][0] for r in rows),
        "response_disagreements": sum(r["native"][1] != r["picks"][1][1] for r in rows),
        "corrected_disagreements": sum(r["native"] != r["candidate"] for r in rows),
    }
    if rows[0]["key"][2] == "centered":
        result.update(
            above_one=sum(r["stage12"][0] > 1 for r in rows),
            below_minus_one=sum(r["stage12"][0] < -1 for r in rows),
            max_bounded_gap=max(
                abs(max(-1, min(1, r["stage12"][0])) - r["puretd"][0]) for r in rows
            ),
        )
    return result


def seed(game):
    # TachiAI advances the trial seed by three each game. Reserve disjoint ranges.
    return 127000001 + game * 10000


def compare(games, results):
    """Signed offer loss only. Agreements contribute zero without a referee query."""
    rows = []
    for game in games:
        loss = 0.0
        if game in results:
            r = results[game]
            nd, dt, dp = r["marks"]
            if (
                r["trials"] != TRIALS
                or r["seed"] != seed(game)
                or dp != 1.0
                or not all(map(math.isfinite, (nd, dt)))
            ):
                raise ValueError("Incomplete or misaligned rollout")
            # Cash replaces no-double. The opponent chooses the smaller mean equity.
            loss = 1000 * (nd - min(dt, dp))
        rows.append(
            {
                "cluster": game,
                "loss_meq": {"stage12": max(0, -loss), "cash": max(0, loss)},
            }
        )
    return delta(rows, "stage12")


def replay(cases, expected, rows):
    changed = {}
    groups = {"centered": [], "player": []}
    for case, row, original in zip(cases, rows, expected, strict=True):
        if validate(row, original):
            changed[case["game"]] = case["board"]
        groups[case["cube_owner"]].append(row)
    if len(changed) != 74 or any(len(group) != 512 for group in groups.values()):
        raise ValueError("Unexpected coverage or changed set")
    return changed, {k: parity(group) for k, group in groups.items()}


def summarize(changed, results):
    if results.keys() != changed.keys():
        raise ValueError("Rollout coverage differs from the changed offers")
    paired = compare(range(512), results)
    gaps = [nd - min(dt, dp) for nd, dt, dp in (r["marks"] for r in results.values())]
    return {
        "paired": paired,
        "changed_only": compare(sorted(changed), results),
        "better": sum(gap < 0 for gap in gaps),
        "tied": sum(gap == 0 for gap in gaps),
        "worse": sum(gap > 0 for gap in gaps),
    }


def run(archive, examples, out, workers, audit=False):
    source = json.loads(
        checked(archive / "cube-test/results.json", SOURCE).read_bytes()
    )
    cases, expected = cases_and_picks(archive)
    if audit:
        # Recompute the signed comparison from a completed run without starting either engine.
        report = json.loads((out / "results.json").read_bytes())
        for key, value in (
            ("source", SOURCE),
            ("cases", CASES),
            ("decisions", DECISIONS),
        ):
            if report["inputs"][key] != value:
                raise ValueError("Unexpected source archive")
        files = report["files"]
        rows = read(checked(out / "actions.jsonl", files["actions.jsonl"]))
        changed, summary = replay(cases, expected, rows)
        path = checked(out / "rollouts.json", files["rollouts.json"])
        results = {int(k): v for k, v in json.loads(path.read_bytes()).items()}
        observed = summarize(changed, results)
        for name in ("paired", "changed_only"):
            if observed[name] != report[name]:
                raise ValueError("Saved comparison does not reproduce")
        print(json.dumps({"parity": summary, **observed}, indent=2))
        return
    engine = examples / "stage12_cash"
    referee = examples / "stage12_cube_referee"
    inputs = {
        "engine": digest(engine),
        "referee": fingerprint(referee),
        "cases": CASES,
        "decisions": DECISIONS,
        "source": SOURCE,
    }
    if inputs["referee"]["files"] != source["inputs"]["referee"]["files"]:
        raise ValueError("Unexpected referee weights")
    rows = native(engine, [], cases)
    changed, summary = replay(cases, expected, rows)
    out.mkdir(parents=True, exist_ok=False)
    write(out / "actions.jsonl", rows)
    print(json.dumps(summary), flush=True)

    def batch(games):
        requests = [(changed[g], seed(g)) for g in games]
        return list(zip(games, native(referee, [], requests), strict=True))

    games = sorted(changed)
    results = {}
    with ThreadPoolExecutor(workers) as pool:
        for batch_result in pool.map(
            batch, [games[i : i + 2] for i in range(0, len(games), 2)]
        ):
            results.update(batch_result)
            print(f"{len(results)}/{len(games)} pairs of branches", flush=True)
    checked(engine, inputs["engine"])
    if fingerprint(referee) != inputs["referee"]:
        raise ValueError("Changed referee")
    report = {
        "inputs": inputs,
        "parity": summary,
        "changed": len(changed),
        "trials": TRIALS,
        **summarize(changed, results),
    }
    write_json(out / "rollouts.json", results)
    report["files"] = {
        p.name: digest(p) for p in (out / "actions.jsonl", out / "rollouts.json")
    }
    write_json(out / "results.json", report)
    print(report["paired"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("examples", type=Path, nargs="?")
    parser.add_argument("out", type=Path)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument(
        "--audit",
        action="store_true",
        help="check saved output without running engines",
    )
    args = parser.parse_args()
    if not args.audit and args.examples is None:
        parser.error("supply the examples directory to run the engines")
    run(args.archive, args.examples, args.out, args.workers, args.audit)
