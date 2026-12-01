"""Join note, import and checkpoint intervals from a benchmark directory or evidence ZIP."""
import argparse
import csv
import io
import json
import math
import statistics
import zipfile
from collections import defaultdict
from pathlib import Path

PHASES = ("queue", "begin", "statement", "commit")
THRESHOLD_NS = 250_000_000


def overlap(a, b, lo, hi):
    return max(0, min(b, hi) - max(a, lo))


def phase_intervals(row):
    end = int(row["end_ns"])
    # Match start is its admission time. Historical save samples include a small
    # outer timer envelope. Anchoring the queue to their start bounds the error
    # by the measured envelope; traced saves have exact submission/commit times.
    at = int(row["start_ns"])
    phases = {}
    for key in PHASES if row["op"] == "save" else PHASES[1:]:
        stop = at + int(row[key + "_ns"])
        phases[key] = (at, stop)
        at = stop
    if at > end:
        raise ValueError("transaction phases exceed response")
    return phases


def breakdown(row, revision, matches, hooks, passes):
    a, b = int(row["start_ns"]), int(row["end_ns"])
    phases = phase_intervals(row)
    q = phases["queue"]
    commit = phases["commit"]
    durations = {k: hi - lo for k, (lo, hi) in phases.items()}
    result = dict(note_revision=revision, start_ns=a, end_ns=b, total_ns=b - a,
                  dominant=max(durations, key=durations.get),
                  outer_timer_ns=b - a - sum(durations.values()))
    result.update({k + "_ns": v for k, v in durations.items()})
    blocking = []
    overlap_by_phase = dict.fromkeys(PHASES[1:], 0)
    native_wait = inline_wait = 0
    blocking_frames = []
    queue_io = defaultdict(int)
    for ordinal, match in enumerate(matches, start=1):
        lo, hi = int(match["start_ns"]), int(match["end_ns"])
        if not overlap(*q, lo, hi):
            continue
        blocking.append(str(ordinal))
        for key, bounds in phase_intervals(match).items():
            overlap_by_phase[key] += overlap(*q, *bounds)
        if hooks is not None:
            hook = hooks[hi]
            blocking_frames.append(str(hook["frames"]))
            native = hook["wal_hook_ns"] - hook["before_commit_ns"]
            observed = overlap(*q, hook["before_commit_ns"], hook["wal_hook_ns"])
            native_wait += observed
            for key, metric in (hook.get("io") or {}).items():
                # Counters cover the whole commit. Bound how much could have
                # occurred before submission or after this note left the queue.
                queue_io[f"queue_{key}_lower_ns"] += max(0, metric["ns"] - (native - observed))
                queue_io[f"queue_{key}_upper_ns"] += min(observed, metric["ns"])
            if hook["inline_checkpoint_rc"] is not None:
                inline_wait += overlap(*q, hook["wal_hook_ns"], hook["hook_exit_ns"])
    result["blocking_import_ordinals"] = "|".join(blocking)
    result.update({"queue_match_"+k + "_ns": v for k, v in overlap_by_phase.items()})
    result["queue_other_ns"] = durations["queue"] - sum(overlap_by_phase.values())
    if hooks is not None:
        hook = hooks[int(row.get("durable_ns") or b)]
        if hook.get("io"):
            result.update({f"note_{key}_ns": m["ns"] for key, m in hook["io"].items()})
            result.update(queue_io)
        result.update(
            blocking_wal_frames="|".join(blocking_frames),
            note_wal_frames=hook["frames"],
            queue_native_commit_ns=native_wait,
            queue_inline_checkpoint_ns=inline_wait,
            note_native_commit_ns=hook["wal_hook_ns"] - hook["before_commit_ns"],
            note_inline_checkpoint_ns=(hook["hook_exit_ns"] - hook["wal_hook_ns"]
                                       if hook["inline_checkpoint_rc"] is not None else 0),
            queue_background_checkpoint_ns=sum(overlap(*q, p["start_ns"], p["end_ns"]) for p in passes),
            note_begin_background_checkpoint_ns=sum(overlap(*phases["begin"], p["start_ns"], p["end_ns"]) for p in passes),
            background_kinds="|".join(p["kind"] for p in passes if overlap(a, b, p["start_ns"], p["end_ns"])),
            note_commit_background_checkpoint_ns=sum(overlap(*commit, p["start_ns"], p["end_ns"]) for p in passes),
            response_background_checkpoint_ns=sum(overlap(a, b, p["start_ns"], p["end_ns"]) for p in passes),
        )
    return result


def percentile(values, fraction):
    return sorted(values)[math.ceil(len(values) * fraction) - 1]


def physical_writes(writes):
    groups = defaultdict(list)
    for r in writes:
        groups[int(r.get("durable_ns") or r["end_ns"])].append(r)
    return sorted(groups.items())


def commit_io_rows(info, physical, hooks, passes):
    ordinals = defaultdict(int)
    for end, members in physical:
        ops = sorted(r["op"] for r in members)
        for op in ops:
            ordinals[op] += 1
        txn = members[0]
        h = hooks[end]
        if not h.get("io"):
            continue
        start = end - int(txn["commit_ns"])
        background = sum(overlap(start, end, p["start_ns"], p["end_ns"]) for p in passes)
        native = h["wal_hook_ns"] - h["before_commit_ns"]
        yield dict(**info, op="+".join(ops), ordinal="+".join(str(ordinals[op]) for op in ops), end_ns=end,
                   commit_ns=end-start, native_ns=native, background_overlap_ns=background,
                   inline=h["inline_checkpoint_rc"] is not None,
                   other_native_ns=native-sum(m["ns"] for m in h["io"].values()),
                   **{f"{name}_{field}": value for name, m in h["io"].items() for field, value in m.items()})


def submission_phase(windows, start):
    """Exclusive phase at submission; a slow response may cross a later boundary."""
    activity = next(name for name in ("import", "backup", "idle") if name in windows)
    lo, hi = windows[activity]
    if start < lo:
        return "warmup"
    if start >= hi:
        return "after_" + activity
    if activity == "import" and "backup" in windows:
        lo, hi = windows["backup"]
        if start < lo:
            return "before_backup"
        return "during_backup" if start < hi else "after_backup"
    return activity


def analyze(series, samples, trials, read_wal, outliers, rates, pooled, io_rows, exposure):
    groups = defaultdict(list)
    for r in samples:
        groups[int(r["block"]), r["engine"], r["mode"]].append(r)
    for t in trials:
        key = t["block"], t["engine"], t["mode"]
        rows = groups.pop(key)
        info = dict(series=series, block=key[0], engine=key[1], mode=key[2])
        matches = [r for r in rows if r["op"] == "match"]
        matches.sort(key=lambda r: int(r["start_ns"]))
        match_ordinals = {int(r["end_ns"]): i for i, r in enumerate(matches, start=1)}
        writes = sorted((r for r in rows if r["op"] in ("save", "match")), key=lambda r: int(r["end_ns"]))
        wal = read_wal(t["wal_trace"]) if "wal_trace" in t else None
        hooks = None
        passes = []
        if wal:
            physical = physical_writes(writes)
            hooks = {end: h for (end, _), h in zip(physical, wal["commits"], strict=True)}
            passes = wal["checkpoints"]
            io_rows.extend(commit_io_rows(info, physical, hooks, passes))
        windows = t["windows_ns"]
        values = []
        queue = []
        commit_times = []
        by_phase = defaultdict(lambda: [0, 0])
        all_saves = 0
        all_stalls = 0
        for r in writes:
            if r["op"] != "save":
                continue
            all_saves += 1
            start = int(r["start_ns"])
            active = sorted(w for w, (lo, hi) in windows.items() if lo <= start < hi)
            duration = int(r["end_ns"]) - start
            phase = submission_phase(windows, start)
            for scope in ("all", phase):
                by_phase[scope][0] += 1
                by_phase[scope][1] += duration > THRESHOLD_NS
            if len(active) == len(windows):
                values.append(duration)
                queue.append(int(r["queue_ns"]))
                commit_times.append(int(r["commit_ns"]))
            if duration > THRESHOLD_NS:
                all_stalls += 1
                event = breakdown(r, all_saves, matches if key[1] != "postgres" else [], hooks, passes)
                if hooks:
                    end = int(r.get("durable_ns") or r["end_ns"])
                    hook = hooks[end]
                    event["joined_match_ordinal"] = match_ordinals.get(end, "")
                    if hook.get("io"):
                        io = hook["io"]
                        event.update(fullfsync_calls=io["fullfsync"]["calls"],
                                     commit_write_bytes=io["pwrite"]["bytes"] + io["write"]["bytes"],
                                     native_remainder_ns=event["note_native_commit_ns"] - sum(m["ns"] for m in io.values()))
                if "backup" in windows:
                    lo, hi = windows["backup"]
                    end = int(r["end_ns"])
                    if end <= lo:
                        relation, gap = "before", lo - end
                    elif start >= hi:
                        relation, gap = "after", start - hi
                    else:
                        relation, gap = "overlap", 0
                    event.update(backup_relation=relation, backup_gap_ns=gap)
                event["submission_phase"] = phase
                event["concurrent_match_ordinals"] = "|".join(
                    str(i) for i, m in enumerate(matches, start=1)
                    if overlap(start, int(r["end_ns"]), int(m["start_ns"]), int(m["end_ns"]))
                )
                outliers.append({**info, "active": "+".join(active) or "outside", **event})
        if len(values) != t["foreground_count"]["save"] or all_saves != t["final_matches_revision"][1]:
            raise ValueError("unreconciled note samples")
        for scope, (saves, stalls) in by_phase.items():
            for mode in (key[2], "all"):
                counts = exposure[series, key[1], mode, scope]
                counts["saves"] += saves
                counts["stalls"] += stalls
                counts["trials_with_saves"] += 1
                counts["trials_with_stalls"] += int(stalls > 0)
        group = pooled[key[1], key[2]]
        group["duration"].extend(values)
        group["queue"].extend(queue)
        group["commit"].extend(commit_times)
        if "matches_per_second" in t:
            group["rate"].append(t["matches_per_second"])
        checkpoint_stats = {}
        if wal:
            inline = [c["hook_exit_ns"] - c["wal_hook_ns"] for c in wal["commits"]
                      if c["inline_checkpoint_rc"] is not None]
            background = [p["end_ns"] - p["start_ns"] for p in passes]
            checkpoint_stats = dict(inline_calls=len(inline), inline_max_ms=max(inline, default=0) / 1e6,
                                    background_calls=len(passes), background_max_ms=max(background, default=0) / 1e6)
        rates.append({
            **info, **checkpoint_stats, "saves": len(values),
            "over_250_ms": sum(v > THRESHOLD_NS for v in values),
            "p95_ms": percentile(values, .95) / 1e6, "p99_ms": percentile(values, .99) / 1e6,
            "max_ms": max(values) / 1e6, "queue_p95_ms": percentile(queue, .95) / 1e6,
            "note_commit_p95_ms": percentile(commit_times, .95) / 1e6,
            "matches_per_second": t.get("matches_per_second", ""),
            "all_trial_saves": all_saves, "all_trial_over_250_ms": all_stalls,
        })
    if groups:
        raise ValueError("unreconciled trials")


def run(paths, destination):
    outliers, rates, io_rows = [], [], []
    pooled = defaultdict(lambda: defaultdict(list))
    exposure = defaultdict(lambda: defaultdict(int))
    for path in paths:
        if path.is_dir():
            with (path / "samples.csv").open() as f:
                analyze(path.name, csv.DictReader(f), json.loads((path / "trials.json").read_text()),
                        lambda n: json.loads((path / n).read_text()), outliers, rates, pooled, io_rows, exposure)
        else:
            with zipfile.ZipFile(path) as archive:
                for name in sorted(n for n in archive.namelist() if n.endswith("/samples.csv")):
                    prefix = name.rsplit("/", 1)[0]
                    def read_json(n):
                        return json.loads(archive.read(prefix + "/" + n))
                    with archive.open(name) as f:
                        analyze(prefix, csv.DictReader(io.TextIOWrapper(f)), read_json("trials.json"),
                                read_json, outliers, rates, pooled, io_rows, exposure)
    destination.mkdir(parents=True, exist_ok=False)
    summaries = []
    for (engine, mode), group in sorted(pooled.items()):
        durations = group["duration"]
        stalls = sum(v > THRESHOLD_NS for v in durations)
        summaries.append(dict(engine=engine, mode=mode, saves=len(durations), over_250_ms=stalls,
                              per_1000=1000 * stalls / len(durations), p95_ms=percentile(durations, .95) / 1e6,
                              p99_ms=percentile(durations, .99) / 1e6, max_ms=max(durations) / 1e6,
                              queue_p95_ms=percentile(group["queue"], .95) / 1e6,
                              commit_p95_ms=percentile(group["commit"], .95) / 1e6,
                              median_matches_s=statistics.median(group["rate"]) if group["rate"] else ""))
    tables = [("rates.csv", rates), ("outliers.csv", outliers), ("pooled.csv", summaries)]
    tables.append(("exposure.csv", [
        dict(series=series, engine=engine, mode=mode, submission_phase=phase, **counts,
             stalls_per_1000=1000 * counts["stalls"] / counts["saves"])
        for (series, engine, mode, phase), counts in sorted(exposure.items())
    ]))
    if io_rows:
        tables.append(("commits.csv", io_rows))
    for name, rows in tables:
        fields = list(dict.fromkeys(k for row in rows for k in row))
        if not fields and name == "outliers.csv":
            fields = ["series", "block", "engine", "mode", "active", "note_revision", "total_ns"]
        with (destination / name).open("x") as f:
            writer = csv.DictWriter(f, fieldnames=fields)
            writer.writeheader()
            writer.writerows(rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("inputs", nargs="+", type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    run(args.inputs,args.out)
