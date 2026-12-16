"""Development-only analysis of a one-turn delay in a centered Jacoby cash."""

import argparse
import hashlib
import json
import math
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import stage12_strength as paired
from generate_stage12 import digest
from stage12_opponents import lock
from stage122_positions import checked, native, read

START = 1260800000
ARMS = {"development": ("stage12", 2, 1, START, 1024)}
PER_HALF = 32
TRIAL_SEED = 1260810000
REF_SEED = 1700000001
BOOTSTRAP = 12608


def load(path):
    return json.loads(path.read_text())


def archive(root, number):
    return root / f"centered-cube-126-{number:02d}"


def manifest(data, archives, binary):
    lab, _, referee = paired.tools(archives)
    return {
        "plan": digest(data / "plan.md"),
        "driver": digest(Path(__file__)),
        "paired": digest(Path(paired.__file__)),
        "binary": digest(binary),
        "lab": digest(lab),
        "referee": referee,
        "arms": {k: list(v) for k, v in ARMS.items()},
        "per_half": PER_HALF,
        "seeds": [TRIAL_SEED, REF_SEED, BOOTSTRAP],
        "excluded": {
            str(i): digest(archive(archives, i) / file)
            for i, file in [
                (2, "frozen/manifest.json"),
                (5, "frozen.json"),
                (6, "frozen.json"),
                (7, "shards.json"),
            ]
        },
    }


def stored_boards(archives):
    """Use only the recorded board identities from the earlier game studies."""
    boards = set()
    for i in [5, 6, 7]:
        folder = archive(archives, i)
        files = load(folder / ("shards.json" if i == 7 else "frozen.json"))
        if i == 5:
            for row in read(checked(folder / "roots.jsonl", files["roots"])):
                boards.add(tuple(row["board"]))
            files = files["sources"]
        for path, sha in files.items():
            for row in read(checked(folder / path, sha)):
                for game in (row["old"], row["new"]):
                    for field in ("sample", "correction"):
                        if game[field]:
                            boards.add(tuple(game[field][1]))
    for row in paired.history(archive(archives, 2)):
        boards.add(tuple(row["board"]))
        if "played" in row:
            boards.add(tuple(row["played"]))
    return sorted(boards)


def candidates(rows):
    # A pass is a deterministic response to the offer at this board. Never
    # select on the score, later play or dice after the offer.
    cases = []
    for row in rows:
        marker = row["new"]["correction"]
        if marker and not marker[2]:
            turn, board, _ = marker
            cases.append(
                {"seed": row["seed"], "seat": row["seat"], "turn": turn, "board": board}
            )
    return sorted(
        cases,
        key=lambda r: hashlib.sha256(f"{r['seed']}/{r['seat']}".encode()).digest(),
    )


def select(data, archives, binary):
    rows = list(paired.records(data, "development", arms=ARMS))
    cases = candidates(rows)
    previous = stored_boards(archives)
    boards = [case["board"] for case in cases]
    [overlap] = paired.invoke(
        binary, {"mode": "overlap", "roots": boards, "previous": previous}
    )
    lab, _, _ = paired.tools(archives)
    earlier, prior, live = paired.prior_paths(archives)
    protected = paired.exclusions(earlier, prior)
    if len(protected) != load(live / "frozen/manifest.json")["protected"]:
        raise ValueError("Historical exclusion count changed")
    counts = [0, 0]
    selected, used = [], set()
    for case, blocked, scope in zip(
        cases, overlap["blocked"], paired.successors(lab, boards), strict=True
    ):
        half = (case["seed"] - START) // (ARMS["development"][-1] // 2)
        if (
            counts[half] == PER_HALF
            or blocked
            or case["seed"] in used
            or not scope.isdisjoint(protected)
        ):
            continue
        selected.append({**case, "half": half})
        counts[half] += 1
        used.add(case["seed"])
        protected.update(scope)
    if min(counts) < 16:
        raise ValueError("Fewer than 16 independent roots in a development half")
    return {
        "pairs": len(rows),
        "corrections": sum(bool(r["new"]["correction"]) for r in rows),
        "passes": len(cases),
        "archived_boards": len(previous),
        "blocked_by_archive": sum(overlap["blocked"]),
        "roots_per_half": counts,
        "roots": selected,
    }


def verify_game(game):
    cube, turns = game["cube"], game["turns"]
    if not (0 < turns <= 512 and cube > 0 and not cube & (cube - 1)):
        raise ValueError("Invalid terminal game")
    allowed = (1,) if cube == 1 or game["dropped"] else (1, 2, 3)
    if abs(game["points"]) not in [cube * m for m in allowed]:
        raise ValueError("Bad continuation payout")
    first = game["first_take"]
    if (cube == 1) != (first is None) or (first is not None and not 0 < first < turns):
        raise ValueError("Bad cube history")
    if len(bytes.fromhex(game["trace"])) != 32:
        raise ValueError("Missing game trace")


def verify(case, index, result):
    sim, ref = result["play"], result["referee"]
    seed = TRIAL_SEED + 100 * index
    if (sim["board"], sim["seed"], sim["cash"]) != (case["board"], seed, 1):
        raise ValueError("Wrong root or cash value")
    nd, dt, dp = sim["raw"]
    take, drop = sim["response"]
    if not (
        isinstance(sim["deep_double"], bool)
        and len(sim["deep"]) == 3
        and nd >= dp == drop == 1
        and dt > dp
        and take > drop
        and all(map(math.isfinite, [nd, dt, dp, take, drop, *sim["deep"]]))
    ):
        raise ValueError("Not a new cash against a passing opponent")
    if (ref["trials"], ref["seed"], ref["marks"][2]) != (
        1296,
        REF_SEED + index * 10000,
        1,
    ) or not all(map(math.isfinite, ref["marks"])):
        raise ValueError("Reference gap")
    for j, row in zip(range(72), sim["trials"], strict=True):
        expected = sorted([1 + j // 6 % 6, 1 + j % 6], reverse=True)
        if row["dice"] != expected or row["seed"] != seed + j:
            raise ValueError("Roll coverage or continuation seed changed")
        wait, old = row["wait"], row["original"]
        verify_game(wait)
        verify_game(old)
        later = wait["later_cash"]
        if old["later_cash"] or (not later and wait != old):
            raise ValueError("Unexplained continuation drift")
        if later:
            turn, taken = later
            if (
                turn <= 0
                or turn % 2
                or old["turns"] <= turn
                or (taken and wait["first_take"] != turn)
                or (
                    not taken
                    and not (
                        wait["dropped"]
                        and wait["points"] == 1
                        and wait["turns"] == turn
                        and wait["cube"] == 1
                    )
                )
            ):
                raise ValueError("Bad later correction")


def estimate(values):
    if not len(values):
        return None
    data = np.asarray(values, dtype=float)
    draws = paired.intervals(data, np.random.default_rng(BOOTSTRAP))
    return {"points": float(data.mean()), "ci": paired.endpoints(draws)}


def summarize(results):
    sims = [r["play"] for r in results]
    trials = [r["trials"] for r in sims]
    wait, original = [
        np.array([[t[name]["points"] - 1 for t in group] for group in trials])
        for name in ("wait", "original")
    ]
    root = wait.mean(axis=1)
    first, second = wait[:, :36].mean(axis=1), wait[:, 36:].mean(axis=1)
    defer = np.array([not sim["deep_double"] for sim in sims], dtype=bool)
    referee = np.array(
        [
            nd - min(dt, dp)
            for nd, dt, dp in (result["referee"]["marks"] for result in results)
        ]
    )
    games = [row["wait"] for group in trials for row in group]
    return {
        "roots": len(root),
        "replays_per_policy": len(games),
        "wait_once": estimate(root),
        "original": estimate(original.mean(axis=1)),
        "original_minus_wait_once": estimate(original.mean(axis=1) - root),
        "referee_wait_minus_offer": estimate(referee),
        "better": int((wait > 0).sum()),
        "worse": int((wait < 0).sum()),
        "upside": int(wait[wait > 0].sum()),
        "downside": int(-wait[wait < 0].sum()),
        "later_corrections": sum(bool(g["later_cash"]) for g in games),
        "later_takes_by_roller": sum(
            g["first_take"] is not None and g["first_take"] % 2 == 1 for g in games
        ),
        "later_takes_by_opponent": sum(
            g["first_take"] is not None and g["first_take"] % 2 == 0 for g in games
        ),
        "blocks": [estimate(first), estimate(second)],
        "roots_wait_ahead": int((root > 0).sum()),
        "both_blocks_ahead": int(((first > 0) & (second > 0)).sum()),
        "also_referee": int(((first > 0) & (second > 0) & (referee > 0)).sum()),
        "deep_waits": int(defer.sum()),
        "where_deep_waits": estimate(root[defer]),
        "where_deep_doubles": estimate(root[~defer]),
        "defer_if_deep_waits": estimate(np.where(defer, root, 0)),
    }


def run(data, archives, binary, generate):
    stamp = manifest(data, archives, binary)
    inputs = data / "inputs.json"
    if generate and not inputs.exists() and (data / "development").exists():
        raise ValueError("Unregistered games")
    lock(inputs, stamp, create=generate)
    frozen = data / "selection.json"
    if generate and not frozen.exists():
        paired.games(data, binary, "development", 3, arms=ARMS)
    files = sorted((data / "development").glob("*.jsonl"))
    lock(data / "shards.json", {p.name: digest(p) for p in files}, create=generate)
    if not frozen.exists() or not generate:
        lock(frozen, select(data, archives, binary), create=generate)
    roots = load(frozen)["roots"]
    lock(data / "roots.json", {"sha256": digest(frozen)}, create=generate)
    _, referee, _ = paired.tools(archives)

    def simulate(i):
        path = data / f"timing-{i:03d}.json"
        if generate and not path.exists():
            board = roots[i]["board"]
            job = {"mode": "timing", "board": board, "seed": TRIAL_SEED + 100 * i}
            [play] = paired.invoke(binary, job)
            [ref] = native(referee, [], [[board, REF_SEED + i * 10000]])
            record = {"play": play, "referee": ref}
            verify(roots[i], i, record)
            paired.save(path, record)
        result = load(path)
        verify(roots[i], i, result)
        return result

    with ThreadPoolExecutor(3) as pool:
        results = []
        for result in pool.map(simulate, range(len(roots))):
            results.append(result)
            if len(results) % 4 == 0:
                print("Verified", len(results), "of", len(roots), flush=True)
    lock(inputs, manifest(data, archives, binary), create=False)
    files = sorted(data.glob("timing-*.json"))
    if len(files) != len(roots):
        raise ValueError("Wrong number of continuations")
    lock(data / "rollouts.json", {p.name: digest(p) for p in files}, create=generate)
    stats = summarize(results)
    lock(data / "results.json", stats, create=generate)
    print(json.dumps(stats, indent=2, allow_nan=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("step", choices=("games", "audit"))
    for name in ("data", "archives", "binary"):
        parser.add_argument(name, type=Path)
    args = parser.parse_args()
    run(args.data, args.archives, args.binary, args.step == "games")


if __name__ == "__main__":
    main()
