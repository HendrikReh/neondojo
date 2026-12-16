"""Audit native XG files and prepare a fresh batch for same-depth paired comparisons."""

import argparse
import math
import tempfile
from collections import Counter, defaultdict
from pathlib import Path
from statistics import fmean

from generate_stage12 import digest, write_json
from stage122_positions import checked, read, write
from stage124_review import delta
from stage125_prepare import PLAN, load

LEVELS = {1002: "Roller++", 3: "4-ply", 2: "3-ply"}
MODELS = ("parent", "stage122", "stage124", "combined", "candidate")


def equity(values):
    bl, gl, loss, win, gw, bw, _ = values
    if not (
        all(math.isfinite(x) for x in values)
        and abs(win + loss - 1) < 1e-5
        and -1e-6 <= bl <= gl + 1e-6 <= loss + 2e-6 <= 1.000003
        and -1e-6 <= bw <= gw + 1e-6 <= win + 2e-6 <= 1.000003
    ):
        raise ValueError("Invalid XG probabilities")
    return 2 * win - 1 + gw + bw - gl - bl


def harvest(path, sidecar, archived):
    from export_folder_benchmark_xg import iter_games
    from neongammon import xg_file as xf

    tx = xf.XgArchive.load(path).get("temp.xg")
    header = xf.parse_header(tx)
    if (header["match_length"], header["jacoby"], header["beaver"]) != (
        99999,
        archived,
        not archived,
    ):
        raise ValueError("Mismatched money game rules")
    for game, s in zip(iter_games(tx), sidecar, strict=True):
        if len(game["move"]) != 1:
            raise ValueError("Expected one checker decision")
        m = xf.parse_move_record(tx, game["move"][0])
        if (
            m["actif"] != 1
            or list(m["mover_board"]) != s["board"]
            or sorted(m["dice"]) != sorted(s["dice"])
            or m["cube_a"] != s["cube_code"]
            or m["position_end"] != s["post"]
        ):
            raise ValueError("XG decision does not match the batch")
        if not m["moves"]:
            raise ValueError(f"Unanalyzed XG record in {path.name}")
        yield s, m["moves"]


def archive(data, source):
    from export_folder_benchmark_xg import cube_code

    root = source / "logs/puretd_xg"
    plan = load(data / "reserved/history.json")
    meta = load(checked(root / "manifest.json", plan["xg_source"]))
    frozen = {
        r["id"]: r
        for r in read(
            checked(root / "frozen_positions.jsonl", meta["frozen_positions_sha256"])
        )
    }
    by_id = defaultdict(list)
    hashes = {}
    for file in sorted((root / "rollerpp").glob("money_*.xg")):
        side = file.with_suffix(".xg.sidecar.jsonl")
        hashes.update({f.name: digest(f) for f in (file, side)})
        for s, moves in harvest(file, read(side), True):
            r = frozen[s["id"]]
            if (
                r["board"] != s["board"]
                or sorted(r["dice"]) != sorted(s["dice"])
                or cube_code(r["cube_value"], r["cube_owner"]) != s["cube_code"]
            ):
                raise ValueError("Unexpected archived decision")
            by_id[s["id"]].append((s["post"], moves))
    for k, r in frozen.items():
        if sorted(p for p, _ in by_id[k]) != sorted(
            [list(b) for b in {tuple(r["stage11"]), tuple(r["puretd"])}]
        ):
            raise ValueError("Missing or repeated archived decision")
    roots = list(read(checked(data / "reserved/xg.jsonl", plan["xg"])))
    labels = []
    for row in roots:
        k = row["id"]
        r = frozen[k]
        if (r["seed"], r["turn"], r["board"], r["dice"]) != (
            row["game"],
            row["turn"],
            row["board"],
            row["dice"],
        ):
            raise ValueError("XG source game mismatch")
        moves = [m for _, group in by_id[k] for m in group if m["level"] in LEVELS]
        if any(m["board"] not in row["candidates"] for m in moves):
            raise ValueError("Illegal archived move")
        for m in moves:
            equity(m["eval"])
        labels.append({"id": k, "moves": moves})
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        out = Path(tmp) / "archived"
        out.mkdir()
        write(out / "labels.jsonl", labels)
        write_json(
            out / "manifest.json",
            {
                "sources": hashes,
                "roots": plan["xg"],
                "labels": digest(out / "labels.jsonl"),
            },
        )
        out.rename(data / "archived")
    print("Verified", len(by_id), "decisions including", len(roots), "eligible roots")


def request_rows(data, archived):
    folder = data / "evaluation"
    report = load(folder / "results.json")
    checked(data / "selection.json", report["lock"])

    def records(name):
        return list(read(checked(folder / f"{name}.jsonl", report[name]["sha256"])))

    if archived:
        spec = load(data / "reserved/history.json")
        roots = list(read(checked(data / "reserved/xg.jsonl", spec["xg"])))
        rows = records("xg")
        control = dict(enumerate(records("xg_tachi")))
    else:
        spec = load(checked(data / "test/manifest.json", report["test"]))
        roots = list(read(checked(data / "test/primary.jsonl", spec["primary"])))
        rows = records("primary")
        selected = read(checked(data / "test/secondary.jsonl", spec["secondary"]))
        control = {
            s["index"]: r for s, r in zip(selected, records("secondary"), strict=True)
        }
        control = dict(list(control.items())[: PLAN["batch"]])
    for i, (r, d) in enumerate(zip(roots, rows, strict=True)):
        if (r["game"], r["turn"], r["position"], r["dice"]) != (
            d["cluster"],
            d["turn"],
            d["position"],
            d["dice"],
        ):
            raise ValueError("Incorrect game alignment")
        picks = {k: d["picks"][k] for k in MODELS}
        if i in control:
            other = control[i]
            if any(
                other[k] != d[k]
                for k in ("cluster", "turn", "position", "dice", "picks")
            ):
                raise ValueError("Unpaired control")
            picks.update(gnubg=d["reference"], tachi=other["reference"])
        yield {
            "id": r.get("id", str(i)),
            "cluster": r["game"],
            "board": r["board"],
            "dice": r["dice"],
            "picks": {
                k: r["candidates"][r["names"].index(v)] for k, v in picks.items()
            },
        }


def export(data):
    import export_benchmark_pr_xg as helper

    requests = list(request_rows(data, False))
    games = []
    for r in requests:
        distinct = list(dict.fromkeys(map(tuple, r["picks"].values())))
        if "gnubg" not in r["picks"] and len(distinct) == 1:
            continue
        for board in distinct:
            post = list(board)
            half = helper.derive_half_moves(r["board"], post, *r["dice"])
            games.append(
                {
                    "board": r["board"],
                    "dice": r["dice"],
                    "post": post,
                    "id": r["id"],
                    "cube_code": 0,
                    "double": helper.fx.NO_CUBE_DECISION,
                    "half_moves": half,
                }
            )
    template = helper.DEFAULT_TEMPLATE
    tpl = helper._templates(template)
    with tempfile.TemporaryDirectory(dir=data) as tmp:
        folder = Path(tmp) / "xg"
        files = folder / "batch"
        files.mkdir(parents=True)
        hashes = {}
        for i in range(0, len(games), 128):
            group = games[i : i + 128]
            path = files / f"stage125_{i // 128:03d}.xg"
            helper.write_xg(template, helper.build_stream(tpl, group), path)
            helper.verify(path, group)
            side = folder / (path.name + ".jsonl")
            write(side, group)
            hashes[path.name] = {"original": digest(path), "sidecar": digest(side)}
        write_json(
            folder / "manifest.json",
            {
                "evaluation": digest(data / "evaluation/results.json"),
                "template": digest(template),
                "files": hashes,
                "random": PLAN["batch"],
                "positions": len({r["id"] for r in games}),
                "records": len(games),
            },
        )
        folder.rename(data / "xg")
    print(len(games), "played moves in", len(hashes), "verified XG archives")


def fresh(data, directory):
    spec = load(data / "xg/manifest.json")
    checked(data / "evaluation/results.json", spec["evaluation"])
    labels = defaultdict(list)
    if {p.name for p in directory.glob("*.xg")} != set(spec["files"]):
        raise ValueError("Incomplete or unexpected XG batch")
    for name, info in spec["files"].items():
        side = checked(data / "xg" / (name + ".jsonl"), info["sidecar"])
        for s, moves in harvest(directory / name, read(side), False):
            labels[s["id"]].extend(moves)
    return labels


def compare(requests, labels, left, right):
    # No absolute PR can be recovered from filtered XG alternatives. The best
    # move cancels in a signed difference. Equal picks contribute exactly zero.
    levels = Counter()
    pairs = []
    for r in requests:
        p = r["picks"]
        if not {left, right} <= p.keys():
            continue
        if p[left] == p[right]:
            levels["agreement"] += 1
            gap = 0.0
        else:
            moves = labels[r["id"]]
            for level, name in LEVELS.items():
                samples = [
                    [
                        equity(m["eval"])
                        for m in moves
                        if m["level"] == level and m["board"] == p[k]
                    ]
                    for k in (left, right)
                ]
                if all(samples):
                    levels[name] += 1
                    gap = 1000 * (fmean(samples[1]) - fmean(samples[0]))
                    break
            else:
                levels["missing"] += 1
                continue
        pairs.append(
            {
                "cluster": r["cluster"],
                "loss_meq": {left: max(0.0, gap), right: max(0.0, -gap)},
            }
        )
    return {"coverage": dict(levels), "paired": delta(pairs, right) if pairs else None}


def score(data, directory):
    archived = directory is None
    if archived:
        meta = load(data / "archived/manifest.json")
        checked(data / "reserved/xg.jsonl", meta["roots"])
        labels = {
            r["id"]: r["moves"]
            for r in read(checked(data / "archived/labels.jsonl", meta["labels"]))
        }
    else:
        labels = fresh(data, directory)
    requests = list(request_rows(data, archived))
    result = {
        f"{a}_vs_{b}": compare(requests, labels, a, b)
        for a, b in [
            ("candidate", "parent"),
            ("candidate", "stage122"),
            ("candidate", "stage124"),
            ("candidate", "combined"),
            ("gnubg", "tachi"),
            ("candidate", "gnubg"),
            ("candidate", "tachi"),
        ]
    }
    result["evaluation"] = digest(data / "evaluation/results.json")
    result["source"] = (
        digest(data / "archived/manifest.json")
        if archived
        else {p.name: digest(p) for p in directory.glob("*.xg")}
    )
    path = data / ("archived/results.json" if archived else "xg/results.json")
    if path.exists():
        raise FileExistsError(path)
    write_json(path, result)
    print(path)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "step", choices=("archive", "score-archive", "export", "score-batch")
    )
    p.add_argument("data", type=Path)
    p.add_argument("--source", type=Path)
    p.add_argument("--analyzed", type=Path)
    a = p.parse_args()
    if a.step == "archive" and a.source:
        archive(a.data, a.source)
    elif a.step == "export":
        export(a.data)
    elif a.step == "score-archive":
        score(a.data, None)
    elif a.step == "score-batch" and a.analyzed:
        score(a.data, a.analyzed)
    else:
        p.error("Supply --source for archive or --analyzed for score-batch")
