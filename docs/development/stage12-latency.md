# Stage 12 at 4 ply

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

**Keep the grouped checker evaluation for review.** In 32 distinct ordinary games, 31 searches finished faster. Total checker time fell from 182.200 to 166.896 seconds, an 8.40% reduction. Every one of the 1,115 ranked plays across all 40 positions matched the reference at 4 ply, including the exact probability and equity bits. All cube outputs matched too. Stage 11R stays the default.

| Sample | Positions | Legal plays | Median checker time, original → grouped | Reduction in total checker time (95% interval) |
| --- | ---: | ---: | ---: | ---: |
| Ordinary games | 32 | 784 | 3.152 → 2.863 s | 8.40% [6.67%, 9.82%] |
| Same games excluding the slow 3–3 | 31 | 571 | 2.776 → 2.503 s | 7.72% [6.39%, 9.28%] |
| Snake controls | 8 | 331 | 0.610 → 0.604 s | −0.17% [−0.64%, 0.36%] |

The [original Stage 12.6 sample](stage126.md#isolated-latency) contributed 16 ordinary positions and eight specialist controls. The 16 additional games alone saved 7.95% in total. The only ordinary slowdown was 7.56 to 7.98 ms. Peak process memory across all measured pairs went from 92.19 to 98.70 MiB, including the loaded models. Median ordinary cube time went from 242 to 238 ms, with a total reduction of 0.50% [−0.41%, 1.49%]. Neither the cube nor Snake controls show a clear speed change.

The slow position with 213 legal plays still takes over half a minute. Three paired searches took 37.701, 38.434 and 37.313 seconds originally and 33.400, 34.229 and 34.371 seconds with grouping. The [earlier 75.579-second observation](stage126.md#isolated-latency) did not recur. Keep this position as a regression case. Before wider adoption, check sustained analysis across more high-branching rolls, including memory when several searches run concurrently.

Intervals use 10,000 paired bootstrap resamples within each row, resampling whole positions with seed 126402. Each ordinary position comes from a distinct game. Reduction is one minus the ratio of summed times. The sensitivity row overlaps the ordinary sample. The intervals reflect the mix of positions in this sample, with only one measured pair per position in each aggregate.

## Where the time went

At 4 ply the checker tree searches every legal play. On `cN8OAFBsm6kAIg` with 3–3 that means 213 initial plays. Even after tree and scalar cache hits, one instrumented reference checker search submitted 11,578,359 rows to the scalar money network. It accounted for about 71% of time inside the three neural evaluation paths, summed across workers. The other paths evaluated the five outcome probabilities (Prob5) and the three cube ownership contexts at the leaves. Worker times overlap. These counters diagnose the workload and are excluded from the wall-clock comparison.

- A shared cache saved about 5% of scalar rows on double threes but raised process peak memory by 24 MiB. Its instrumented time changed little. Discard that variant.
- Scoring all rolls in a single batch repeated work when rolls reached the same board. In a separate 23-play position the scalar row count rose from 2.83 million to 3.05 million.
- The selected implementation groups the 21 rolls at the last checker decision. Each distinct afterstate needing a score enters the batch once. Every roll keeps its original move order, tie resolution and weight out of 36. Forced plays bypass ranking. Once each winner is known, the engine groups the remaining Prob5 evaluations. On that same 23-play position the number of Prob5 calls fell from 120,729 to 13,686 in the diagnostic build.

The [4-ply checker entry point](https://github.com/HendrikReh/neondojo/blob/fbbb474b6c868d7d3ec06f2af4b0894e49c3b562/crates/neongammon-engine/src/nply.rs) enables this only on Stage 12 roots eligible for the scalar money network. The [tree](https://github.com/HendrikReh/neondojo/blob/fbbb474b6c868d7d3ec06f2af4b0894e49c3b562/crates/neongammon-engine/src/tree.rs) checks eligibility again at each affected node. Snake keeps its original arithmetic, including a move that enters Snake during search. The pinned PureTD network supports bit-identical rows across batch sizes. Exact bearoffs, terminal results, blocked rolls, the cube tree's arithmetic and the order of summation retain their original handling. No move pruning, new weights or change to the default profile.

## Method and limitations

Run `stage12-latency-02` compared release builds on the M4 Pro with four search threads. Each position and version started a fresh process. Times exclude asset loading, input parsing and comparison. Checker play preceded cube analysis, both at 4 ply, with a centered unit cube under uncapped Jacoby rules without beavers. Reference and candidate alternated first. The first and last pairs repeated double threes and are excluded from game aggregates. Repetitions describe variability on this machine. The positions are too few to estimate the tail of the full game distribution.

The original 24 positions also had to reproduce their archived move, double and take choices. Every candidate must be scored at 4 ply. Compare probabilities and equities for the mover, and cube results from the player on roll. Money equity is in units of the current cube. The comparison uses the original engine as an implementation reference. These games provide no new evidence of playing strength and remain outside training and policy selection.

NeonDojo archived the plan, frozen inputs, per-run logs and report in `local-data/stage12-latency-02/`. The initial `stage12-latency-01` stopped after repeated competing jobs. A restart interrupted the next wait for idle. All 42 uninstrumented pairs ran after the restart. Process checks at the boundaries and about every five seconds excluded seven attempts in the final series and 16 in diagnostics. Brief activity between samples can go undetected. The last two diagnostic builds did not obtain clean double-threes times. Only the uninstrumented final pair series contributes to the table.

## Reproduce the comparison

Use the [Stage 12 setup](https://github.com/HendrikReh/neondojo/blob/v2.12.0/docs/neongammon-native.md#developer-setup), the [pinned PureTD revision](https://github.com/HendrikReh/neondojo/blob/v2.12.0/tools/puretd/revision) and verified assets in both builds. Set `DATA` to the [Stage 12.6 archive](stage126.md#reproduction). Keep all inputs, binaries and individual results in ignored storage. The [suite register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md#reserve-the-mac) requires an idle reservation. Build and verify before collecting timings.

Build the [same probe](https://github.com/HendrikReh/neondojo/blob/fbbb474b6c868d7d3ec06f2af4b0894e49c3b562/crates/neongammon-engine/examples/stage126_latency.rs) with each engine, including the extended output checks in the reference checkout at `b656891a`. Save the executables separately as `REF` and `OPT`. Use a separate target directory per checkout.

```sh
cargo build --locked --release -p neongammon-engine --example stage126_latency
```

The example accepts the original newline-delimited positions. It checks every legal play, including depth and finite scores. After both clocks stop, it hashes each ranked board, depth, probability and checker equity, including the difference from best. A separate digest covers every cube field. Both digests use little-endian numeric bytes and preserve signed zeros. Check the original decisions too. An older probe recorded only the best play and cube choices.

The original 16 ordinary games and eight Snake controls occupy indices 0 through 23. Shuffle the full original game sample with seed 126401 and append the first turn from each of 16 other games. Preserve the archive order before shuffling. The following code runs one fresh process per version and position. Monitor competing work separately, discard affected windows and retry once idle.

```sh
python3 - "$DATA" "$REF" "$OPT" <<'PY'
import json, random, subprocess, sys
from pathlib import Path

archive = Path(sys.argv[1])
engines = sys.argv[2:]
def read(name):
    with (archive / name).open() as stream:
        return [json.loads(line) for line in stream]

roots = read("timing-roots.jsonl")
original = read("timings.jsonl")
games = read("games-test/roots.jsonl")
seen = {r["game"] for r in roots[:16]}
random.Random(126401).shuffle(games)
for row in games:
    if row["game"] not in seen:
        roots.append(row)
        seen.add(row["game"])
        if len(roots) == 40:
            break

assert len(seen) == 32 and len(roots) == 40
assert roots[7]["position"] == "cN8OAFBsm6kAIg" and roots[7]["dice"] == [3, 3]
reference = {}
for pair, i in enumerate([7, *range(40), 7]):
    for version in (pair % 2, 1 - pair % 2):
        data = (json.dumps(roots[i]) + "\n").encode()
        row = json.loads(subprocess.check_output([engines[version]], input=data))
        digests = row["checker_sha256"], row["cube_sha256"]
        assert reference.setdefault(i, digests) == digests
        if i < 24:
            assert all(row[k] == original[i][k] for k in ("best", "double", "take"))
        print(pair, i, version, row["plays"], row["checker_ms"], row["cube_ms"], flush=True)
PY
```
