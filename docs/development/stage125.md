# Stage 12.5 checker comparison

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

Stage 12.5 combines the [Stage 12.4 contact network](stage124.md) with the [Stage 12.3 Snake selector](../neongammon-native.md#stage-123-selective-checker-experiment). The selector chooses Snake v3 or the original Prob5 network on Snake roots. Only that part of Stage 12.3 is used. A separate [PureTD training run](https://github.com/HendrikReh/puretd/blob/main/experiments/grandmaster/STAGE125.md) targets two ordinary contact categories. Stage 11R remains the application default.

## Data and model selection

The experiment excludes both orientations of roots and legal afterstates from the earlier archives and all 5,300 Stage 12.4 games. The archived XG sample and 800 additional synthetic specialist decisions are also excluded from the new game sample. The original parent's complete self-play is unavailable. Repeated openings, endings, forced moves and passes are underrepresented or filtered.

The training code only reads the Stage 12.4 development partitions and checkpoint. It replays the contact model on every legal alternative before preparing training lists. It revisits 320 errors with 648 paired Stage 11R trials per alternative, variance reduction and ten half-moves. Each training list contains up to four afterstates. The validation set keeps every legal play.

Choose the lowest pooled validation PR among 18 checkpoints. Break ties by the smallest probability shift. For each of the two target categories, enable the new model only on a strict native validation improvement against 12.4. Lock the selected categories, weights and data digests before scoring. The test replays the selection. It reports the following variants separately.

- `combined` joins 12.4 with the Snake selector.
- `all_targets` also applies the new contact weights to both target categories.
- `candidate` applies only the categories chosen on validation.

Each model chooses on raw 1-ply without search, cube or bearoff lookup. The primary referee is GNUbg at native 2-ply. The [second referee](stage124.md#frozen-protocol) grades all legal alternatives on 4,096 randomly selected decisions. The paired 95% intervals use 10,000 shared bootstrap samples of games or synthetic roots within each group. They describe the sampled positions at fixed weights and reference settings.

## Reproduction

Use the environment and local repositories in the [12.4 protocol](stage124.md#reproduce-the-benchmark). Set `OLD` to the complete 12.4 run including its `fit.json` and the archived `examples/stage12`, `examples/stage12_lab` and `examples/stage124_referee` binaries. Set `DATA` to a new ignored experiment directory. The PureTD checkout under `PT` must hold the original `runs/stage124` export. The standalone NeonGammon checkout under `NGS` must include the archived `logs/puretd_xg` sample. Keep the two XG data sources local and outside training.

```sh
export VECLIB_MAXIMUM_THREADS=1 OMP_NUM_THREADS=1
export FIT="$PT/runs/stage125"
export NGPY="$NGS/build/venv/bin/python"
export NGPATH="$NGS/build:$NGS/python:$NGS/scripts"
python3 tools/neongammon/generate_stage12.py "$DATA/games" --seed 12520261216 --games 512 --workers 6
python3 tools/neongammon/stage125_prepare.py reserve "$DATA" --old "$OLD" --source "$NGS" --workers 3
PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage125_xg.py archive "$DATA" --source "$NGS"
python3 tools/neongammon/stage125_prepare.py test "$DATA" --old "$OLD" --workers 5
PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage125_expert.py "$OLD" "$PT/runs/stage124" "$DATA" --workers 4
(cd "$PT" && "$PTPY" tools/stage125_contact.py "$DATA/development" runs/stage124 runs/stage125)
for step in lock test; do
    "$PTPY" tools/neongammon/stage125_evaluate.py "$step" "$DATA" "$OLD" "$FIT" "$PRIOR" "$V3" --workers 6
done
for step in score-archive export; do
    PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage125_xg.py "$step" "$DATA"
done
"$PTPY" tools/neongammon/stage125_review.py "$DATA" "$OLD" "$FIT" "$PRIOR" "$V3" --workers 7
```

The separate review checks disagreements with native GNUbg 3-ply and independent rollouts using shared dice, 144 trials, six half-moves and 1-ply play without the cube. Agreement contributes zero to paired differences. Review scores cover only the selected plays. Keep the two follow-up samples separate from the primary benchmark. The priming review reuses the same test boards across 21 possible rolls, counting non-doubles twice and grouping them by source game. The second Snake sample uses 250 new positions in each of four strata.

## XG comparison

The archival control uses local money games with Jacoby and varying cube states. The native parser checks the header, board, roll, cube and played board against each sidecar. It reconstructs cubeless equity from the six outcome probabilities. XG generated those probabilities under its own game settings. Compare picks at their deepest shared level among Roller++, 4-ply and 3-ply, averaging duplicate scores within that level. Report agreements, missing pairs and signed differences separately. A filtered set of XG alternatives cannot establish absolute PR.

The fresh batch contains the first 1,024 random control decisions and every additional disagreement between the compared checker policies. Each distinct requested play is stored as the played move in its own one-turn game. The export uses money games with a centered cube and Jacoby disabled. The batch files are verified by reading each generated game and replaying its moves. Keep the original files unchanged.

1. Copy `$DATA/xg/batch` to a working folder. XG rewrites its input files.
2. Use **Analyze → Batch Analyze** in eXtreme Gammon. Select the copied files and an analysis preset with **XG Roller++** as the main checker level. Enable **Save Games after analyze**. Leave profile updates off.
3. Set `ANALYZED` to the folder containing the saved files and run the importer below. It rejects missing shards, unanalysed records and mismatched positions.

```sh
PYTHONPATH="$NGPATH" "$NGPY" tools/neongammon/stage125_xg.py score-batch "$DATA" --analyzed "$ANALYZED"
```

Report the archive in `archived/results.json` and the fresh results in `xg/results.json` separately. The second file exists only after a successful import.

## December 16, 2026 run

The training set held 6,560 decisions and 25,512 alternatives, including 1,271 rechecked alternatives. On 1,376 validation decisions the best new checkpoint scored 1.1609 against 1.1341 for 12.4. Racing against racing with contact worsened from 1.1770 to 1.2289. Priming against priming improved from 0.9499 to 0.8688 on a single changed move in 260 decisions. The locked selection therefore activated only priming against priming.

| Raw checker policy | GNUbg, 19,125 decisions | GNUbg, paired 4,096 | Second referee, paired 4,096 |
| --- | ---: | ---: | ---: |
| Stage 11R | 1.5892 | 1.5892 | 2.0896 |
| Stage 12 parent | 0.6477 | 0.6326 | 1.4229 |
| Stage 12.2 | 0.6514 | 0.6419 | 1.4142 |
| Stage 12.3 | 0.6427 | 0.6284 | 1.4096 |
| Stage 12.4 | 0.6502 | 0.6398 | 1.4382 |
| Stage 12.5 combined | 0.6502 | 0.6398 | 1.4382 |
| Stage 12.5 both target groups | 0.6514 | 0.6461 | 1.4373 |
| Stage 12.5 selected | 0.6502 | 0.6398 | 1.4382 |

The selected policy and Stage 12.4 picked the same moves throughout the 512 new games. No natural Snake decisions survived filtering. The selected policy scored 0.6502 [0.6020, 0.7009] with GNUbg and 1.4382 [1.2832, 1.5952] with the second referee. Both paired intervals against the original Stage 12 and against 12.2 included zero. On 200 synthetic Snake roots PR fell from 25.4573 to 22.1576. The other 600 specialist decisions retained the original moves.

The archival XG check retained 880 of 1,000 decisions from 210 games. GNUbg and the second referee chose different plays 143 times. Among 127 pairs with a shared depth XG favored GNUbg 86 times and the second referee 35 times, with six ties. Across 864 comparable decisions including agreements, GNUbg’s loss minus the second referee’s loss was −0.5940 [−0.8135, −0.3888]. This result depends on the archived settings and coverage. Against the original Stage 12, 12.5 had 866 agreements, 13 comparable differences and one missing pair. Its signed change was +0.0514 [0.0072, 0.1054] over 879 decisions. All 880 picks agreed with Stage 12.4.

The [fresh XG analysis](stage126.md#why-keep-the-original-contact-network) covered 1,280 decisions and 1,829 played moves across 15 files. XG Roller++ scored all 241 differences against the parent. The signed difference over all 19,125 decisions was +0.0201 PR [+0.0064, +0.0351], favoring the parent.

## Follow-up sensitivity checks

Across the 19,125 independent decisions there were 273 disagreements among the original Stage 12, 12.2, 12.4 and 12.5. Both 12.4 and 12.5 had the same signed rollout difference of +0.0143 [0.0005, 0.0290] relative to the parent and +0.0117 [0.0009, 0.0229] relative to 12.2. The corresponding deeper GNUbg intervals included zero. On 246 priming boards from 94 games, 4,711 usable rolls gave 13 changed moves. The 12.5 minus 12.4 difference was +0.0064 [−0.0144, 0.0275] after weighting the dice. Both deeper reviews included zero.

A separate follow-up used 1,000 fresh synthetic Snake positions. GNUbg PR fell from 28.8203 to 22.1558. Negative differences favor 12.5. The final two columns compare selected plays only. They are signed differences in PR units.

| Snake group | Changes | GNUbg native 2-ply | GNUbg native 3-ply | Independent rollouts |
| --- | ---: | ---: | ---: | ---: |
| Prime holder | 133 of 250 | +0.25 | −3.43 | +11.91 |
| Runner | 78 of 250 | −3.62 | −0.23 | −0.59 |
| Tight prime | 51 of 250 | −3.79 | −2.95 | −2.23 |
| Bar | 203 of 250 | −19.51 | −21.75 | −21.54 |
| Overall | 465 of 1,000 | −6.66 | −7.09 | −3.11 |

The paired 95% intervals were [−9.21, −4.17], [−9.35, −4.76] and [−4.97, −1.27] overall. The rollout interval for the prime holder was [+7.33, +16.79], showing a risk hidden by the group average. Investigate this group with an independent, longer rollout before deployment. Synthetic proportions do not estimate the frequency of these positions in ordinary games.

The separate raw-network check against Stage 12.4 returned −0.118 mEq per game [−0.598, +0.363] after luck adjustment over 5,000 pairs. The new checkpoint did not qualify for a larger run. The experiment leaves all production weights and profiles unchanged.
