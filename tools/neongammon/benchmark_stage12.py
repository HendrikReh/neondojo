#!/usr/bin/env python3
"""Compare 1-ply evaluators on the NeonGammon checkout's local references."""

import argparse
import collections
import gzip
import json
import math
import os
from pathlib import Path
import random
import statistics
import subprocess

MODELS = ("stage11r", "prob5", "stage12")


def records(path):
    with path.open(encoding="utf-8") as lines:
        for line in lines:
            yield json.loads(line)


def reference(boards, equities):
    if (len(boards) < 2 or len(boards) != len(equities)
            or not all(map(math.isfinite, equities))):
        raise ValueError("Invalid reference alternatives")
    result = dict(zip(map(tuple, boards), equities))
    if len(result) != len(boards):
        raise ValueError("Duplicate reference alternative")
    return result


def general(root):
    # game_index is the XG export batch. Resample the actual source games.
    original = root / "data/benchmark_pr/decisions.json"
    decisions = json.loads(original.read_text())["decisions"]
    seen = set()
    for part in ("contact_xg4ply", "race_xg4ply"):
        path = root / "data/benchmark_pr_xg" / part / "xg_reference.jsonl"
        for row in records(path):
            key = row["key"]
            d = decisions[key]
            if (key in seen or key < 0 or key % 20 or row["analyze_m"] != "4ply"
                    or d.get("game") is None
                    or any(d[k] != row[k] for k in ("board", "dice", "candidates"))):
                raise ValueError(f"Misaligned or duplicate reference {key}")
            seen.add(key)
            moves = row["xg_moves"]
            yield row, d["game"], {
                "xg": reference([m["board"] for m in moves], [m["equity"] for m in moves]),
                "rollout": reference(d["candidates"], row["rollout_equities"]),
            }
    if len(seen) != 5117:
        raise ValueError(f"Expected 5117 XG rows before terminal exclusions, got {len(seen)}")


def special(root):
    # The broader Snake set includes the narrow set. Never pool both.
    folder = root / "backgame_ref_positions/benchmark"
    names = [f"{high}{low} backgame" for high in range(2, 6) for low in range(1, high)]
    seen = set()
    for name in names + ["containment", "massive backgame", "snake broad"]:
        for row in records(folder / f"{name} rollout.jsonl"):
            if row["kind"] != "checker" or len(row["moves"]) < 2:
                continue
            if row["key"] in seen:
                raise ValueError(f"Duplicate specialist reference in {name}")
            seen.add(row["key"])
            moves = row["moves"]
            yield row, None, {"backgame": reference(
                [m["board"] for m in moves], [m["cubeless_equity"] for m in moves])}


def score(table, picks):
    high, low = max(table.values()), min(table.values())
    # Benchmark PR charges the worst recorded alternative for unlisted plays.
    return [(500 * (high - table.get(tuple(pick), low)), tuple(pick) not in table)
            for pick in picks]


def summarize(rows, bootstrap=False):
    result = {"decisions": len(rows)}
    for index, name in enumerate(MODELS):
        result[name] = {
            "pr": statistics.fmean(values[index][0] for _, values in rows),
            "outside": sum(values[index][1] for _, values in rows),
        }
    if bootstrap:
        # Keep all decisions from each drawn game together for paired differences.
        games = collections.defaultdict(list)
        for game, values in rows:
            games[game].append([v[0] for v in values])
        totals = [(len(group), sum(row[2] for row in group),
                   sum(row[2] - row[0] for row in group)) for group in games.values()]
        rng = random.Random(42)
        samples, delta = [], []
        for _ in range(10000):
            n, loss, diff = 0, 0.0, 0.0
            for count, value, change in rng.choices(totals, k=len(totals)):
                n += count
                loss += value
                diff += change
            samples.append(loss / n)
            delta.append(diff / n)
        result["games"] = len(games)
        def interval(values):
            low, high = statistics.quantiles(values, n=40, method="inclusive")[::38]
            return [low, high]

        result["stage12"]["ci95"] = interval(samples)
        result["stage12_minus_stage11r_ci95"] = interval(delta)
    return result


def compare(binary, data):
    cases, inputs = [], []
    for row, game, refs in data:
        boards = set().union(*refs.values())
        inputs.append(json.dumps(dict(board=row["board"], dice=row["dice"], candidates=list(boards))))
        cases.append((game, refs))
    run = subprocess.run([binary], input="\n".join(inputs) + "\n", text=True,
                         check=True, stdout=subprocess.PIPE)
    groups = collections.defaultdict(list)
    excluded = collections.Counter()
    for (game, refs), line in zip(cases, run.stdout.splitlines(), strict=True):
        result = json.loads(line)
        if "excluded" in result:
            excluded[result["excluded"]] += 1
            continue
        for name, table in refs.items():
            entry = (game, score(table, result["picks"]))
            groups[name].append(entry)
            if name == "backgame":
                groups[f"slot_{result['slot']}"].append(entry)
            elif name == "xg":
                groups["race" if result["race"] else "contact"].append(entry)
    if not groups:
        raise ValueError("No scorable decisions")
    return {"excluded": excluded, **{
        name: summarize(rows, name in ("xg", "rollout")) for name, rows in groups.items()
    }}


def cube_errors(row, picks):
    nd, dt, dp = (row["equity_" + k] for k in ("nd", "dt", "dp"))
    if not all(map(math.isfinite, (nd, dt, dp))):
        raise ValueError("Non-finite cube reference")
    offer = min(dt, dp)
    if row["has_double"]:
        yield [max(nd, offer) - (offer if double else nd) for double, _ in picks]
    if row["has_take"]:
        yield [(dt if take else dp) - offer for _, take in picks]


def cubeful(binary, path, preset=None):
    with gzip.open(path, "rt") as source:
        data = json.load(source)
    rows = data["decisions"]
    keys = ("board", "dice", "cube_value", "cube_owner", "away1", "away2", "is_crawford")
    inputs = [json.dumps({k: row[k] for k in keys if k in row}) for row in rows]
    command = [binary, "--cubeful"]
    if preset:
        command.append(preset)
    run = subprocess.run(command, input="\n".join(inputs) + "\n", text=True,
                         check=True, stdout=subprocess.PIPE)
    groups = {"checker": [], "cube": []}
    skipped = 0
    for row, line in zip(rows, run.stdout.splitlines(), strict=True):
        picks = json.loads(line)
        if row["kind"] == "cube" and row["dice"] is None:
            groups["cube"].extend(cube_errors(row, picks))
        elif row["kind"] == "checker" and row["dice"]:
            moves = row["moves"]
            by_board = {tuple(m["board"]): m["equity"] for m in moves}
            if not all(tuple(pick) in by_board for pick in picks):
                skipped += 1
                continue
            best = moves[0]["equity"]
            groups["checker"].append([max(0, best - by_board[tuple(p)]) for p in picks])
        else:
            raise ValueError("Malformed cubeful decision")
    groups["overall"] = groups["checker"] + groups["cube"]
    if len(groups["overall"]) + skipped != data["meta"]["n_decisions"]:
        raise ValueError("Incomplete cubeful sample")
    report = {"excluded_unlisted": skipped}
    for group, values in groups.items():
        report[group] = {"decisions": len(values),
                         "stage11r": 500 * statistics.fmean(v[0] for v in values),
                         "stage12": 500 * statistics.fmean(v[1] for v in values)}
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--backgames", action="store_true")
    mode.add_argument("--cubeful", action="store_true")
    mode.add_argument("--presets", action="store_true",
                      help="Compare the three seeded 1-ply opponents on five-point matches")
    args = parser.parse_args()
    subprocess.run(["cargo", "build", "--release", "--locked", "-p", "neongammon-engine",
                    "--example", "stage12"], check=True)
    binary = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release/examples/stage12"
    if args.presets:
        archive = args.checkout / "data/match_benchmark/5pt/benchmark.json.gz"
        report = {name: cubeful(binary, archive, name)
                  for name in ("beginner", "casual", "intermediate")}
    elif args.cubeful:
        report = {folder: cubeful(binary, args.checkout / "data" / folder / "benchmark.json.gz")
                  for folder in ("money_benchmark", "match_benchmark/5pt")}
    else:
        source = special if args.backgames else general
        report = compare(binary, source(args.checkout))
    print(json.dumps(report, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()
