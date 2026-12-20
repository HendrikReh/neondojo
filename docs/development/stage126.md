# Stage 12.6 checker and cube controls

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

**Keep Stage 11R as the default.** XG favored the original Stage 12 over the newer contact weights. The narrower Snake rule never fired in the game samples. A [follow-up with live cube histories](stage12-centered.md#games-with-live-doubling) supports an experimental correction for missed doubles. The [4-ply timings](#isolated-latency) also show a slow double-threes search.

## What changed

The offline policy uses the original Prob5 network only when **all three** conditions hold at the root.

- Stage 11R assigns the position to Snake (slot 22).
- The opponent has at least one checker on the bar (`board[0] > 0`).
- The player on roll has none (`board[25] == 0`).

Every other decision keeps the original Stage 12 pick. No group labels, dice, afterstates or reference scores enter the routing rule. The experiment reuses the native Rust choices over the complete legal set. It changes no app profile, asset, search tree or cube policy. Stage 11R remains the default.

## Why keep the original contact network?

The new [Stage 12.5 XG batch](stage125.md#xg-comparison) covered 1,280 decisions and 1,829 distinct played alternatives in 15 files. The audit checked the original export, saved games, sidecars and requested plays. It found no missing pairs. Signed changes below use the left policy's loss minus the right policy's loss. Negative values favor the left policy.

| Comparison | Decisions including agreements | Roller++ pairs | 4-ply pairs | Difference in PR units (95% interval) |
| --- | ---: | ---: | ---: | ---: |
| 12.5 vs original Stage 12 | 19,125 | 241 | 0 | +0.0201 [+0.0064, +0.0351] |
| 12.5 vs 12.2 | 19,125 | 178 | 0 | +0.0111 [+0.0006, +0.0223] |
| GNUbg vs second referee | 1,024 | 180 | 1 | −0.7601 [−1.0101, −0.5263] |
| 12.5 vs GNUbg | 1,024 | 144 | 4 | +0.3233 [+0.1255, +0.5444] |
| 12.5 vs second referee | 1,024 | 200 | 5 | −0.4368 [−0.7108, −0.1524] |

The full game comparison includes 18,884 identical choices against the parent. Agreements contribute exactly zero even when they were never exported. The referee comparison uses only the random control. The historical XG archive stays separate. Filtered alternatives support signed differences only. Stage 12.4 and 12.5 agreed throughout. In the exploratory breakdown, racing against racing **with contact** contributed +0.0102 of the +0.0201 loss, followed by anchoring against racing at +0.0053. These categories were inspected after scoring.

## Independent checks

The game sample consists of 1,024 new GNUbg money games with Jacoby and cube play disabled. The generator and legal-play checks follow the [independent checker protocol](../neongammon-native.md#stage-121-independent-checker-benchmark). The prior archive includes Stage 12.5's protected positions, all its game turns and its additional Snake and priming reviews. Each run reserves the same new synthetic roots and alternatives before scoring. The game sample excludes known roots or successors in either orientation, repeated roots, passes and forced choices. This underrepresents common openings and endings. The parent's full historical self-play is unavailable.

The reference grades every legal play at native GNUbg 2-ply. Each model picks at NeonDojo 1-ply (PureTD 0-ply) with no search, cube or bearoff lookup. The [second referee](stage124.md#frozen-protocol) scores every alternative on a separate uniform sample of 2,048 of the same decisions. Absolute checker PR is half the mean loss in mEq. The 95% intervals use 10,000 paired bootstrap draws over games or independent specialist roots within each group. They describe sampling uncertainty with fixed models and referees.

The specialist sample has 200 positions in each of four Snake groups and twelve backgame or containment groups. The previous selector replays only the Snake part of 12.3. The second review grades disagreements among the original Stage 12, the new rule and that selector on the bar and prime-holder groups. For natural games the third comparator is 12.4. Deeper GNUbg scores use native 3-ply. Independent rollouts use common dice, variance reduction, 1-ply checker play and no cube. They use 432 trials over 14 half-moves for the two Snake groups and 144 trials over six half-moves for games. Only the policies' selected moves are compared. Agreements remain in the denominator.

## December 16, 2026 results

All 1,024 games contributed decisions. The new rule matched the original Stage 12 on all 38,343 retained turns. No natural Snake decisions survived the filters. This comparison checks the rest of the board distribution but cannot establish a gain from the new rule. The game manifest had SHA-256 `3c91f8d1b0671d69fba636b69cb0350d39f52b272082b95593249bb091b03ab1`.

| Raw checker policy | GNUbg, 38,343 decisions | GNUbg, matched 2,048 | Second referee, matched 2,048 |
| --- | ---: | ---: | ---: |
| Stage 11R | 1.6200 | 1.6308 | 1.8606 |
| Prob5 alone | 0.6621 | 0.7142 | 1.3051 |
| Original Stage 12 | 0.6621 | 0.7142 | 1.3051 |
| Stage 12.4 | 0.6535 | 0.7106 | 1.3090 |
| Stage 12.6 | 0.6621 | 0.7142 | 1.3051 |

The trial met the checker target under GNUbg with a 95% interval of [0.6313, 0.6933]. The second referee’s interval was [1.1294, 1.4981]. There were 1,153 natural backgame decisions in 142 games, including double anchors and massive backgames. Stage 12.6 scored 1.3574 [1.1262, 1.5886] against Stage 11R's 2.6264. On another 888 containment decisions in 160 games the scores were 0.9844 and 2.2333 respectively.

Stage 12.4 changed 526 moves. Its difference against the original Stage 12 was −0.00862 [−0.01927, +0.00194] at native GNUbg 2-ply, −0.00381 [−0.01288, +0.00499] at 3-ply and −0.00813 [−0.01736, +0.00049] by paired rollout. All three intervals include zero.

The supplementary Stage 11R screen covered 28,080,015 turns in 500,000 games. Six non-forced Snake decisions occurred in three games. Both bars were empty in all six. This small count cannot support a conclusion about the effect in human games.

### Synthetic Snake positions

Of the 3,200 independent specialist positions, 214 met the new rule and 177 changed moves. The new rule preserved every choice on the other 2,800 positions outside the two groups below. Both rules chose the same plays on the 200 positions generated specifically to stress play against a checker on the bar. Each difference below is relative to the original Stage 12 and includes all 200 positions in that group. Negative numbers favor the rule.

| Group and policy | Changed moves | GNUbg 2-ply difference | GNUbg 3-ply difference | Independent rollout difference |
| --- | ---: | ---: | ---: | ---: |
| Bar, either rule | 167 | −21.14 [−24.50, −17.91] | −23.60 [−27.40, −19.85] | −21.56 [−25.32, −17.88] |
| Prime holder, 12.6 | 10 | −0.86 [−3.04, +1.11] | −1.43 [−4.10, +0.96] | +0.65 [−0.75, +2.30] |
| Prime holder, 12.3 selector | 111 | +3.30 [−6.42, +13.75] | +5.02 [−4.98, +16.20] | +6.19 [+1.77, +10.51] |

On the bar sample, GNUbg 2-ply PR fell from 27.82 to 6.68. All three evaluations support the gain on this deliberately difficult sample. On prime holders, the longer rollouts found a loss for the older selector. The new rule kept all 186 prime-holder moves with empty bars. The ten changes came from the other 14 prime holders, where the opponent had a checker on the bar. The exploratory rollout difference on those 14 was +9.33 [−10.35, +31.42]. Their small sample leaves the risk unresolved.

## Application checks

The original Stage 12 reproduced the archived backgame PR of 2.826 on 15,291 decisions. With beavers enabled, its money score was 1.093 overall and 1.362 on cube decisions. Five-point match play scored 1.014 overall and 1.962 on cube decisions. The three seeded 1-ply opponents scored 19.16 (Beginner), 13.85 (Casual) and 6.90 (Intermediate). These checks exercise the existing engine independently of the offline trial.

### Direct money cube

The separate Jacoby control disabled beavers, enabling Stage 12's scalar money path. All 1,024 games supplied an eligible contact root. The same 1-ply actions and positions were checked at both reference depths. Differences are Stage 12 minus Stage 11R.

| Cube and decision | GNUbg depth | Decisions | Stage 11R | Stage 12 | Difference (95% interval) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Centered offer | 2 | 1,024 | 0.380 | 2.943 | +2.563 [+1.781, +3.418] |
| Centered offer | 3 | 1,024 | 0.485 | 3.002 | +2.517 [+1.724, +3.404] |
| Centered response | 2 | 292 | 0.594 | 0.539 | −0.055 [−0.656, +0.523] |
| Owned redouble | 2 | 1,024 | 0.469 | 0.407 | −0.061 [−0.382, +0.245] |
| Owned response | 2 | 150 | 1.164 | 1.058 | −0.106 [−1.236, +1.027] |

At native 2-ply, Stage 12 missed 102 recommended doubles. In 96 of those cases GNUbg and Stage 12 both predicted a pass if doubled, yet Stage 12 played on. These 96 decisions accounted for 2.621 of its 2.943 offer PR. At native 3-ply there were again 96 such cases, including 94 of the same roots.

The money decision code doubles if the lesser of the take and pass equities exceeds the no-double estimate. A predicted pass fixes the offer at one point. Playing on in that case implies a no-double estimate of at least one. As an exploratory check, replaying the centered offers with a double whenever Stage 12 predicted a pass changed 151 choices. PR fell to 0.232 against GNUbg 2-ply and 0.268 against 3-ply. The rule was chosen after seeing these games. It does not apply to owned cubes, other money rules or matches.

### Independent check of the centered offer rule

The follow-up froze that single rule before generating 512 further games. After filtering, none of the 19,436 retained decisions shared a root or a legal afterstate with the original 1,024 games. The comparison uses one random ordinary contact root per game and only changes a Stage 12 no-double with a predicted pass. It never consults the referee when selecting an action.

| GNUbg depth | Stage 11R | Stage 12 | Offline rule | Difference vs Stage 12 (95% interval) |
| --- | ---: | ---: | ---: | ---: |
| 2 | 0.4069 | 2.9266 | 0.1458 | −2.7807 [−3.8875, −1.7900] |
| 3 | 0.4634 | 2.9552 | 0.1405 | −2.8147 [−3.9734, −1.7929] |

Both depths found the same 46 improvements, 28 ties and zero losses among the 74 changed offers. At 3-ply the paired difference from Stage 11R was −0.3230 [−0.8234, +0.0316]. These data support improving Stage 12's centered offers. They do not establish superiority over Stage 11R. Both checks use the same positions and referee family. Independent cubeful rollouts and tests on real cube histories should precede an application change. The follow-up manifest had SHA-256 `0e5c1b77a05512413fe5dbe0f41d7c20ea539b29569b71ba0069d5c9d10becda`.

The [centered-cube follow-up](stage12-centered.md) matched the frozen choices against native PureTD and used the independent referee to play out all 74 changes. The paired improvement persisted on these hypothetical roots. A separate [live cube study](stage12-centered.md#games-with-live-doubling) confirmed the average gain on 4,289 centered offers in ordinary contact.

### Isolated latency

The [4-ply follow-up](stage12-latency.md) repeats the slow 3–3 position and compares all ranked plays and cube equities on 40 positions. The original measurements below remain the historical baseline.

These are elapsed times on the M4 Pro with four search threads. The 4-ply checker and cube probes use the original Stage 12 engine. The offline rule only operates on raw 1-ply choices. Each sampled position was timed once, with model loading excluded.

| Sample | Positions | Median checker | Slowest checker | Median cube | Slowest cube |
| --- | ---: | ---: | ---: | ---: | ---: |
| New games | 16 | 4.180 s | 75.579 s | 282 ms | 593 ms |
| Prime holder | 4 | 1.008 s | 2.478 s | 58 ms | 69 ms |
| Opponent on bar | 4 | 0.571 s | 0.785 s | 34 ms | 50 ms |

The slowest case, `cN8OAFBsm6kAIg` with 3-3, had 213 legal plays. A separate fresh process returned the same move and cube decision in 37.424 s for the checker search and 187 ms for the cube. Both checker times are long enough to investigate. The spread and small sample preclude a stable tail estimate. The four-thread 4-ply opening 3-1 took 7.989 s and returned the expected play.

The separate [12.4 raw speed check](stage124.md#train-and-validate) gave a median candidate-to-parent forward time ratio of 0.9999 across 1,024 validation decisions. Similar network throughput does not predict the cost of 4-ply search.

## Reproduction

Use the [Stage 12.5 environment](stage125.md#reproduction). Set `OLD` to the completed Stage 12.5 archive including its saved Rust examples. Set `ANALYZED` to the analyzed copy of the XG batch. Set `DATA` to a new ignored experiment directory, `PT` to the PureTD training checkout, and `V3` to the verified Snake v3 file. Use the pinned sibling PureTD revision for the Rust build. Keep all XG files, per-position records and binaries local.

```sh
export VECLIB_MAXIMUM_THREADS=1 OMP_NUM_THREADS=1
mkdir -p "$DATA"
# Import only once. The importer refuses to overwrite a completed result.
if [ ! -e "$OLD/xg/results.json" ]; then
  PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage125_xg.py score-batch "$OLD" --analyzed "$ANALYZED"
fi
PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage126_xg.py "$OLD" "$ANALYZED" "$DATA/xg.json"
cargo build --locked --release \
  --example stage124_referee --example stage12 --example stage126_latency --example stage126_screen
EXAMPLES="${CARGO_TARGET_DIR:-target}/release/examples"
mkdir -p "$DATA/examples"
cp "$EXAMPLES/stage124_referee" "$DATA/examples/"
REFEREE="$DATA/examples/stage124_referee"
python3 tools/neongammon/generate_stage12.py "$DATA/games" --seed 12620261216 --games 1024 --workers 7
for step in special games-test; do
  "$PTPY" tools/neongammon/stage126.py "$step" "$DATA" "$OLD" "$PT/runs" "$V3" \
    "$REFEREE" --workers 5
done
for depth in 2 3; do
  "$PTPY" tools/neongammon/stage126_money.py "$DATA" "$EXAMPLES/stage12" --plies "$depth"
done
RAYON_NUM_THREADS=3 "$EXAMPLES/stage126_screen" 500000 > "$DATA/screen-500k.jsonl"
"$PTPY" tools/neongammon/stage126.py screen "$DATA" "$OLD" "$PT/runs" "$V3" \
  "$REFEREE" --workers 3
python3 tools/neongammon/generate_stage12.py "$DATA/cube-games" --seed 12620261219 --games 512 --workers 3
"$PTPY" tools/neongammon/stage126.py cube-test "$DATA" "$OLD" "$PT/runs" "$V3" "$REFEREE"
for depth in 2 3; do
  "$PTPY" tools/neongammon/stage126_money.py "$DATA" "$EXAMPLES/stage12" --holdout --plies "$depth"
done
```

The scorer takes a private copy of the referee for each run. The long review saves groups of four comparisons under `long-rollouts/`. Repeating an interrupted step reuses only complete scores that match the binary, reference files, positions, move lists and seeds. The first run failed its end-of-run checksum check after Cargo replaced the executable. Its rollout scores were discarded.

The repeat used the same referee binary as the fresh game comparison, SHA-256 `53ca2925839c9ca04a6f5ada041184f230b44afda34102874760244ca761e899`. The specialist roots, choices and GNUbg 3-ply records matched the saved originals byte for byte. All 278 long comparisons passed the integrity checks. The audit found no shared root or legal successor between the specialist sample and the 38,343 retained game decisions.

The direct money check selects one random ordinary contact root after the opening per eligible game. It uses each root for two hypothetical cube states, centered at one and owned by the player at two. Both use uncapped Jacoby money play with beavers disabled. GNUbg grades the no-double, double/take and double/pass branches at native cubeful 2-ply and 3-ply. The offer compares no-double with the lesser of the two doubled values. Response loss uses the receiver's perspective and only reference offers. These are conditional diagnostics. The game stream did not generate actual cube histories.

The supplementary screen plays Stage 11R against itself from the opening at raw 1-ply. Each game has a separate dice stream using seed 12620261217 plus the game index. It records non-forced Snake decisions before making each move. Only those roots go to the independent scorers, after the same overlap checks including all new GNUbg games. The screen grew from 50,000 to 500,000 games after the initial sample found no eligible decisions. The first 50,000 are included once. This exploratory sample describes one self-play policy.

Run [the application checks](../neongammon-native.md#reproduce-the-stage-12-comparison) separately. Keep the 4-ply timings isolated from compilation, rollouts and other jobs. The timing probe uses four search threads, the original Stage 12 search, a centered cube and Jacoby rules without beavers. It excludes model loading and records the checker search before the cube search.

```sh
PYTHONPATH=tools/neongammon "$PTPY" - "$DATA" <<'PY'
import random, sys
from pathlib import Path
from stage122_positions import read, write

root = Path(sys.argv[1])
rng = random.Random(1261137)
positions = rng.sample(list(read(root / "games-test/roots.jsonl")), 16)
for group in ("holder", "bar"):
    choices = [r for r in read(root / "special/roots.jsonl") if r["stratum"] == group]
    positions.extend(rng.sample(choices, 4))
write(root / "timing-roots.jsonl", positions)
PY
"$EXAMPLES/stage126_latency" < "$DATA/timing-roots.jsonl" > "$DATA/timings.jsonl"
```
