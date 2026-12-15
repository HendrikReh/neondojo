#!/usr/bin/env python3
"""Score the independent GNUbg archive with the three raw NeonGammon evaluators."""

import argparse
import json
import os
import subprocess
import tempfile
from collections import Counter, defaultdict
from pathlib import Path

from benchmark_stage12 import MODELS, reference, summarize
from generate_stage12 import digest, write_json
from stage12_archive import archive, exclusion, known_positions

MIN_DECISIONS = 25_000
# RoutingManifest::stage11_phased and game_plan_pair_index, always on the root.
PLANS = ("racing", "attacking", "priming", "anchoring")
SLOTS = (
    "race",
    *(f"{p} vs {o}" for p in PLANS for o in PLANS),
    "deep backgame",
    "middle backgame",
    "double anchor",
    "early containment",
    "containment",
    "snake",
    "massive backgame",
)


def engine_input(row):
    # Rust encodes a pass as the sole unchanged board.
    return {
        "board": row["board"],
        "dice": row["dice"],
        "complete": True,
        "candidates": [move[1] for move in row["moves"]] or [row["board"]],
    }


def evaluate(folder, binary):
    # Keep only one game and the compact replies in memory. Rust verifies the
    # complete legal set even for turns that will be excluded from the metric.
    with tempfile.TemporaryFile(mode="w+", encoding="utf-8") as stream:
        for _, row in archive(folder):
            stream.write(json.dumps(engine_input(row), separators=(",", ":")) + "\n")
        stream.seek(0)
        run = subprocess.run(
            [binary], stdin=stream, capture_output=True, check=False, text=True, timeout=1800
        )
    if run.returncode:
        raise RuntimeError(run.stderr[-2000:])
    fingerprints = [
        s.removeprefix("Stage 12 ") for s in run.stderr.splitlines() if s.startswith("Stage 12 ")
    ]
    if len(fingerprints) != 1 or len(bytes.fromhex(fingerprints[0])) != 32:
        raise ValueError("Missing or invalid Stage 12 fingerprint")
    return fingerprints[0], map(json.loads, run.stdout.splitlines())


def decision(game, row, reply):
    moves = row["moves"]
    if len(moves) < 2:
        if reply.get("excluded") != "forced":
            raise ValueError("Forced turn disagrees with engine")
        return None
    if reply.get("legal_count") != len(moves) or len(reply["picks"]) != len(MODELS):
        raise ValueError(f"Incomplete evaluation at {game}/{row['turn']}")
    slot = reply["slot"]
    if not 0 <= slot < len(SLOTS) or reply["race"] != (slot == 0):
        raise ValueError("Invalid Stage 11R routing slot")
    table = reference([m[1] for m in moves], [m[2] for m in moves])
    notation = {tuple(b): name for name, b, _ in moves}
    best = max(table.values())
    result = {
        "game": game,
        "turn": row["turn"],
        "position": row["position"],
        "dice": row["dice"],
        "slot": slot,
        "type": SLOTS[slot],
        "reference": moves[0][0],
        "best_equity": best,
        "alternatives": len(moves),
    }
    for model, pick in zip(MODELS, reply["picks"], strict=True):
        board = tuple(pick)
        if board not in table:
            raise ValueError(f"Unscored {model} move at {game}/{row['turn']}")
        result[model] = {"move": notation[board], "loss_meq": 1000 * (best - table[board])}
    return result


def group_stats(rows, total, thresholds):
    # PR = 500 * mean lost equity. Reuse the paired game bootstrap.
    sample = [(row["game"], [(row[m]["loss_meq"] / 2, False) for m in MODELS]) for row in rows]
    games = len({r[0] for r in sample})
    report = summarize(sample, bootstrap=games >= 2)
    report["games"] = games
    losses = [r["stage12"]["loss_meq"] for r in rows]
    report["contribution_pr"] = sum(losses) / (2 * total)
    report["mean_loss_meq"] = sum(losses) / len(losses)
    report["max_loss_meq"] = max(losses)
    report["at_or_above"] = {
        name: sum(loss >= 1000 * threshold for loss in losses)
        for name, threshold in thresholds.items()
    }
    for model in ("stage11r", "prob5"):
        delta = [r["stage12"]["loss_meq"] - r[model]["loss_meq"] for r in rows]
        report["vs_" + model] = {
            "delta_pr": sum(delta) / (2 * len(rows)),
            "better": sum(d < 0 for d in delta),
            "worse": sum(d > 0 for d in delta),
        }
    return report


def analyze(rows, thresholds):
    if not rows:
        raise ValueError("No eligible decisions")
    groups = defaultdict(list)
    for row in rows:
        groups[row["type"]].append(row)
    report = {"all": group_stats(rows, len(rows), thresholds)}
    contact = [row for row in rows if row["slot"] != 0]
    if contact:
        report["contact"] = group_stats(contact, len(rows), thresholds)
    report["by_type"] = {
        label: group_stats(groups[label], len(rows), thresholds)
        if label in groups
        else {"decisions": 0, "games": 0}
        for label in SLOTS
    }
    overall = report["all"]["stage12"]["pr"]
    if overall:
        for group in [*report["by_type"].values(), report.get("contact")]:
            if group and group["decisions"]:
                group["loss_share_pct"] = 100 * group["contribution_pr"] / overall
    return report


def interval(values):
    return "–" if values is None else f"[{values[0]:.3f}, {values[1]:.3f}]"


def markdown(report, rows):
    cfg = report["referee"]
    title = "Pilot" if report["pilot"] else "Independent checker benchmark"
    limits = report["thresholds"]
    lines = [
        f"# Stage 12.1 · {title}",
        "",
        (
            f"{cfg['gnubg']}, native 2-ply cubeless reference. All three models use raw "
            "1-ply checker evaluation without search, cube or bearoff lookup."
        ),
        "",
        (
            f"Seed {cfg['seed']} · {cfg['games']} games · {report['turns']} rolls · "
            f"{len(rows)} scored decisions. Lower PR is better. "
            "The 95% intervals resample whole source games 10,000 times. "
            "This protocol has a different referee and sample from the XG benchmark."
        ),
        "",
        "Excluded turns by reason",
        "",
        *(f"- {k.replace('_', ' ')} ({n:,})" for k, n in sorted(report["excluded"].items())),
        "",
        (
            f"Checked {report['known_positions']:,} positions from "
            f"{len(report['exclusions_sha256'])} sources in both orientations. "
            "Earlier self-play histories are incomplete. Keep these positions out of training."
        ),
        "",
        "## Loss by position type",
        "",
        (
            "After the totals, each row covers one Stage 11R position type. "
            "The first plan describes the mover. Racing vs another plan still has contact. "
            "Contributions add up to the overall PR. "
            "Delta is Stage 12 minus Stage 11R. Sparse types have limited evidence."
        ),
        "",
        (
            "| Type | Decisions | Games | 11R | Prob5 | 12 | 12 CI 95% | Delta CI 95% | "
            f"Contribution | ≥{limits['error'] * 1000:g} mEq | ≥{limits['blunder'] * 1000:g} mEq |"
        ),
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    types = sorted(report["by_type"].items(), key=lambda p: -p[1].get("contribution_pr", 0))
    for label, stats in [(k, report[k]) for k in ("all", "contact") if k in report] + types:
        if stats["decisions"] == 0:
            lines.append(f"| {label} | 0 | 0 | – | – | – | – | – | – | – | – |")
            continue
        lines.append(
            f"| {label} | {stats['decisions']} | {stats['games']} | {stats['stage11r']['pr']:.3f} "
            f"| {stats['prob5']['pr']:.3f} | {stats['stage12']['pr']:.3f} "
            f"| {interval(stats['stage12'].get('ci95'))} "
            f"| {interval(stats.get('stage12_minus_stage11r_ci95'))} "
            f"| {stats['contribution_pr']:.3f} | {stats['at_or_above']['error']} "
            f"| {stats['at_or_above']['blunder']} |"
        )
    lines.extend(
        [
            "",
            "## Largest Stage 12 losses",
            "",
            "| Game / turn | Position ID | Dice | Type | GNUbg | Stage 12 | Loss (mEq) |",
            "|---|---|---|---|---|---|---:|",
        ]
    )
    errors = [row for row in rows if row["stage12"]["loss_meq"] > 0]
    for row in sorted(errors, key=lambda x: -x["stage12"]["loss_meq"])[:20]:
        lines.append(
            f"| {row['game']} / {row['turn']} | `{row['position']}` | "
            f"{row['dice'][0]}{row['dice'][1]} | {row['type']} | {row['reference']} | "
            f"{row['stage12']['move']} | {row['stage12']['loss_meq']:.2f} |"
        )
    return "\n".join(lines) + "\n"


def run(folder, checkout, binary, output, pilot, additional):
    if output.exists():
        raise FileExistsError(f"Choose a new results directory: {output}")
    blocked, sources = known_positions(checkout, additional)
    print(f"{len(blocked)} protected positions from {len(sources)} sources", flush=True)
    spec = json.loads((folder / "config.json").read_bytes())
    manifest_hash = digest(folder / "manifest.json")
    fingerprint, replies = evaluate(folder, binary)
    seen, excluded, results = set(), Counter(), []
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as tmp:
        dest = Path(tmp) / "results"
        dest.mkdir()
        with (
            (dest / "protected.jsonl").open("w") as protected,
            (dest / "decisions.jsonl").open("w") as decisions,
        ):
            for (game, row), reply in zip(archive(folder), replies, strict=True):
                reason = exclusion(row, blocked, seen)
                scored = decision(game, row, reply)
                if reason:
                    excluded[reason] += 1
                    continue
                results.append(scored)
                print(json.dumps(scored, allow_nan=False), file=decisions)
                print(json.dumps(engine_input(row), separators=(",", ":")), file=protected)
        if not pilot and len(results) < MIN_DECISIONS:
            raise ValueError(f"Only {len(results)} eligible decisions, need {MIN_DECISIONS}")
        if manifest_hash != digest(folder / "manifest.json"):
            raise ValueError("Reference changed during evaluation")
        thresholds = json.loads(Path("shared/configuration-options.json").read_bytes())[
            "analysis_error_thresholds"
        ]
        report = analyze(results, thresholds)
        report["legal_alternatives"] = sum(row["alternatives"] for row in results)
        report.update(
            pilot=pilot,
            referee=spec,
            manifest_sha256=manifest_hash,
            stage12_fingerprint=fingerprint,
            binary_sha256=digest(binary),
            excluded=dict(excluded),
            turns=len(results) + sum(excluded.values()),
            thresholds=thresholds,
            known_positions=len(blocked),
            exclusions_sha256=sources,
            protected_sha256=digest(dest / "protected.jsonl"),
            decisions_sha256=digest(dest / "decisions.jsonl"),
        )
        write_json(dest / "report.json", report)
        (dest / "report.md").write_text(markdown(report, results), encoding="utf-8")
        dest.rename(output)
    print(f"{len(results)} eligible decisions. See {output / 'report.md'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("checkout", type=Path, help="Standalone NeonGammon with local benchmarks")
    parser.add_argument("output", type=Path, help="New directory for scores and exclusion file")
    parser.add_argument(
        "--exclude",
        type=Path,
        action="append",
        default=[],
        help="Additional protected positions as JSONL (repeatable)",
    )
    parser.add_argument("--pilot", action="store_true", help="Mark a smaller run as exploratory")
    parser.add_argument("--binary", type=Path, help="Prebuilt stage12 example from this checkout")
    args = parser.parse_args()
    for name in ("NEONDOJO_NEONGAMMON_ASSETS", "NEONDOJO_PURETD_HOME"):
        if not os.environ.get(name):
            parser.error(f"Set {name} to the verified assets directory")
    binary = args.binary
    if binary is None:
        subprocess.run(
            [
                "cargo",
                "build",
                "--release",
                "--locked",
                "-p",
                "neongammon-engine",
                "--example",
                "stage12",
            ],
            check=True,
        )
        binary = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release/examples/stage12"
    run(args.archive, args.checkout, binary, args.output, args.pilot, args.exclude)


if __name__ == "__main__":
    main()
