# Stage 12.4 independent references and contact distillation

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

This offline experiment changes only the raw checker evaluator for ordinary contact (Stage 11R root slots 1–16). On every other root, including races, Snake, containment and backgames, the candidate keeps the original Stage 12 choice. Historical profiles, exported assets and Stage 11R as the application default stay unchanged. The [Stage 12 overview](../neongammon-native.md#experimental-stage-12) covers app behavior.

## Frozen protocol

GNUbg plays both sides of 5,300 cubeless money games without Jacoby. For each roll it grades **every** legal play at native 2-ply with internal pruning and no root filters. The Rust benchmark independently verifies the legal set. The five models choose directly from the whole legal set with no search, cube or bearoff database. A terminal play gets its exact outcome.

| Games, zero-based | Use | Coverage |
| --- | --- | --- |
| 0–2,899 | Final test | At least 100,000 retained checker decisions, all types |
| 2,900–3,299 | Validation and checkpoint selection | Ordinary contact with all legal alternatives |
| 3,300–5,299 | Training | At least 50,000 ordinary contact decisions |

Protect the prior archive, all previous Stage 12.3 games and 1,600 new synthetic specialist decisions first. Protect each split's entire set of roots and legal afterstates, including filtered turns, before accepting any decisions in the next split. Check both player orientations without dice. Passes, forced moves, repeated roots and known roots or successors do not contribute to the measured PR. This removes many common openings and endings. The full historical self-play of the parent is unavailable.

The second referee checks **all** legal afterstates of a fixed uniform sample of 8,192 retained test decisions at 2-ply in the referee’s native numbering. A second move generator checks the set again. The referee uses local weights and a bearoff database. Its scores never enter training. The separate 1,600-decision specialist set has 100 decisions in each of four Snake groups and twelve backgame or containment groups. The historical XG audit compares the original Stage 12 move and the best recorded XG play on missing rows using independent rollouts. These scores stay separate from the XG benchmark.

## Reproduce the benchmark

Start from the NeonDojo checkout. Use the [asset variables](../neongammon-native.md#reproduce-the-stage-12-comparison), the pinned sibling PureTD Rust revision, GNUbg with embedded Python and the licensed reference assets. Use absolute paths for the following inputs.

- `OLD` holds the [complete Stage 12.3 archive](../neongammon-native.md#stage-123-selective-checker-experiment), including the exact Rust release examples that produced it.
- `PRIOR` contains PureTD's earlier `stage122` and `stage123` run directories. `V3` points to the original Snake v3 weight file.
- `PT` is the current PureTD training checkout. `PTPY` is a Python interpreter with NumPy, PyTorch and MLX.
- Set `REFEREE_OPTION` to the required option for the second executable in `python3 tools/neongammon/stage124_reference.py --help` (the option after `--binary`). The evaluation and review scripts use the same flag.
- `NGS` is the standalone NeonGammon checkout with its original XG exports, verified Stage 11R weights, local C++ module and Python environment.
- `DATA` is a new ignored experiment directory. Retain the data files, hashes, binaries and reference assets locally.

```sh
export VECLIB_MAXIMUM_THREADS=1 OMP_NUM_THREADS=1
export LAB="$OLD/examples/stage12_lab"
export REFEREE="$PWD/target/release/examples/stage124_referee"
cargo build --locked --release --example stage124_referee
cargo build --locked --release -p neongammon-engine --example stage124_latency
python3 tools/neongammon/stage124_prepare.py reserve "$DATA" --binary "$LAB" --previous "$OLD"
python3 tools/neongammon/generate_stage12.py "$DATA/games" --games 5300 --seed 12420261215 --workers 9
python3 tools/neongammon/stage124_prepare.py split "$DATA" --binary "$LAB"
for step in special secondary xg; do
  python3 tools/neongammon/stage124_reference.py "$step" "$DATA" --binary "$LAB" \
    "$REFEREE_OPTION" "$REFEREE" --source "$NGS" --workers 8
done
```

The generator can resume the same stream. With `split --wait` the split process can follow it after `games/config.json` appears. It checks each file against the sealed manifest before releasing the split. Completed splits can be reused after a digest check. The secondary sample can start as soon as `splits/test.json` exists.

## Train and validate

The [PureTD trainer](https://github.com/HendrikReh/puretd/blob/main/experiments/grandmaster/STAGE124.md) receives only the development directory. Keep all old and new test data out of subsequent training. Use the selected export once for the locked comparison.

```sh
PYTHONPATH="$NGS/build:$NGS/python" "$NGS/build/venv/bin/python" \
  tools/neongammon/stage124_expert.py "$DATA" --binary "$LAB" --workers 9
(cd "$PT" && "$PTPY" tools/stage124_distill.py "$DATA/development" runs/stage124)
for step in lock test; do
  "$PTPY" tools/neongammon/stage124_evaluate.py "$step" "$DATA" --binary "$LAB" \
    --fit "$PT/runs/stage124" "$REFEREE_OPTION" "$REFEREE" --v3 "$V3" \
    --broad "$PRIOR/stage122/selected.bin" --priming "$PRIOR/stage123/selected.bin"
done
for step in deep rollout; do
  "$PTPY" tools/neongammon/stage124_review.py "$step" "$DATA" "$REFEREE_OPTION" "$REFEREE" --workers 9
done
"$PTPY" tools/neongammon/stage124_audit.py "$DATA" > "$DATA/audit.json"
target/release/examples/stage124_latency \
  "$NEONDOJO_PURETD_HOME/cubeless_prob5_768_768_512_256_256.bin" \
  "$PT/runs/stage124/selected.bin" < "$DATA/development/valid.jsonl" > "$DATA/latency.json"
```

`audit.json` replays every test turn and its legal alternatives from the source games. It checks losses against the original grades and verifies that no retained development board or legal successor occurs in the test. It also compares Stage 12.2 on the same decisions and aligns the samples from both referees.

Run the latency step alone on an idle Mac. It alternates both warmed networks across ten passes over 1,024 identical validation batches, timing the native forward calls only. A median time ratio above 1.05 fails the speed target. Run the separate PureTD paired-game screen in the training guide.

## Interpret the results

`evaluation/results.json` gives absolute PR, paired differences, errors, loss contributions by severity and breakdowns by type, game stage and doubles. PR equals half the mean cubeless loss in mEq. The 95% intervals use 10,000 shared bootstrap draws of entire games or, for synthetic roots, resampling within each stratum. They measure sampling variation conditional on the referee and the locked checkpoint.

- The primary target is a PR at or below 0.8 with the upper 95% bound at or below 0.8. Report the second referee’s results separately. Compare the candidate and original Stage 12 on identical decisions. A supported gain requires improved validation and a paired 95% interval below zero. Inspect the independent control for regressions.
- `evaluation/deep` repeats GNUbg at native 3-ply on **all** disagreements. Agreed plays have zero paired difference.
- `evaluation/rollout` uses 144 shared trials, 1-ply play, variance reduction, six half-moves and no cube. Compare against the fixed GNUbg move on the first 1,024 uniform sample entries. Separately review a random sample of up to 192 disagreements with the parent. Both checks estimate signed differences. An absolute rollout PR would require a reliable grade for every legal move.
- A candidate that fails the paired-game screen stays experimental. Cube, match play, difficulty presets, rollouts and 4-ply latency have their own production checks. No step installs candidate weights.

## Independent results on December 15, 2026

The replay verified all 2,265,121 alternatives against the original test games with zero overlaps between the retained test and development positions. All three MLX seeds improved contact validation. The lowest validation PR occurred at epoch 3 of seed 1246729. The Rust scorer reproduced the change from 0.77682 to 0.74388 on 11,642 validation decisions. The locked export has SHA-256 `3dec1d445c2b9a327c185e42c5b809fc8b94f046b0e685ff01428efb621facd7`. The new GNUbg game manifest has SHA-256 `82d44dc93e0a06a557a3e625e938fbb90f06c982abde86c3c3906bcc6261d257`.

| Raw 1-ply model | GNUbg, 110,735 decisions | Second referee, 8,192 decisions | GNUbg errors ≥20 mEq | Of these ≥80 mEq |
| --- | ---: | ---: | ---: | ---: |
| Stage 11R | 1.5992 | 2.1099 | 5,724 | 397 |
| Stage 12 parent | 0.6645 | 1.3099 | 2,018 | 45 |
| Stage 12.2 | 0.6586 | 1.2872 | 1,979 | 45 |
| Stage 12.3 | 0.6646 | 1.3089 | 2,009 | 47 |
| Stage 12.4 | 0.6553 | 1.2747 | 1,981 | 42 |

The candidate's GNUbg PR was 0.6553 [0.6318, 0.6806]. Its paired difference from the parent was −0.00920 [−0.01469, −0.00364]. The corresponding difference from Stage 12.2 was −0.00329 [−0.00794, +0.00151]. GNUbg at native 3-ply confirmed a smaller gain over the parent across 1,415 disagreements, with agreements counted as zero across the full sample, −0.00535 [−0.01043, −0.00017].

On the **same 8,192 test positions**, GNUbg gave the candidate 0.6187 and the second referee gave it 1.2747 [1.1784, 1.3761]. The second referee’s paired change from the parent was −0.03528 [−0.06649, −0.00531]. The absolute target depends on the referee. The paired independent rollouts gave −0.02072 [−0.05702, +0.01178] on 1,024 random decisions, and +0.446 [−0.779, +1.753] on 192 sampled disagreements. Neither rollout interval excludes zero.

Ordinary contact accounted for 84,373 decisions (0.7210 → 0.7089 PR). Exploratory regressions include priming against priming (0.7483 → 0.7826) and racing against racing with contact (0.8830 → 0.9012). All 26,362 other decisions retained the parent's choices. The 16 natural Snake decisions came from one game. On the separate 1,600 synthetic roots the parent and 12.4 scored 11.5001 by construction. The 12.3 selector scored 9.7023. Keep the two experiments separate.

On the 26 missing historical XG choices the legacy scoring rule charged an average 32.617 mEq. The independent rollouts found a mean signed gap of −0.230 mEq against the recorded XG favorite. This diagnostic cannot establish a revised XG PR.

The direct PureTD test used the two raw networks throughout each game. With 5,000 independent pairs (10,000 cubeless games, seed 12487903), the candidate earned +7.30 mEq per game before correction and **+0.13 mEq per game** after luck correction (95% interval −0.71 to +0.98). The whole adjusted interval falls below +1.5 mEq per game. The run stopped after Tier 1. Stage 11R remains the NeonDojo default. The [subsequent isolated latency check](stage126.md#isolated-latency) passed the raw network speed target with a median time ratio of 0.9999.
