# NeonGammon

**NeonGammon** (engine ID `neongammon`) is NeonDojo's Rust port of [NeonGammon](https://github.com/HendrikReh/neongammon) 5.0.0 (tag `v5.0.0`, commit `4433ebe1`), the Open Sage fork. The engine lives in `crates/neongammon-engine` and runs inside the NeonDojo process through [`backend/src/engines/native.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/native.rs). It needs no Python and no installation step. It is the default analysis and playing engine for new installations. For standalone Python and command-line use of NeonGammon itself, see the [NeonGammon manual](https://hendrikreh.github.io/neongammon/).

Until December 5, 2026, NeonDojo also ran NeonGammon as a Python engine (`bgsage`): a locked Python 3.12 environment with the NeonGammon wheel, called through a JSON sidecar. That engine is retired. The retiring release updated the engine selection of existing settings and profiles. [Retirement of the Python engine](#retirement-of-the-python-engine) · [History of the Python engine](#history-of-the-python-engine)

## What it offers

| Use | NeonGammon |
| --- | --- |
| Analysis | 1–4 ply for positions, games, matches, Dice Distribution, hints and Study answers |
| Playing | 1-ply, 2-ply, **2-ply + Top-2 (10 mEq)** and the difficulty presets **Beginner**, **Casual**, **Intermediate** and **Full Strength** |
| Rollouts | Local checker and cube [position rollouts](reference/analysis.md#position-rollouts) |
| Extras | Engine duels at 1–4 ply and the reference benchmarks |

NeonDojo handles rules, dice, scoring and MAT imports locally. GNUbg is optional. Only playing against GNUbg requires its embedded Python module. [Playing against an engine](reference/playing.md#playing-against-an-engine)

## Use in NeonDojo

1. Launch the native NeonDojo desktop app. For a first launch from source, follow the [native macOS quick start](https://github.com/HendrikReh/neondojo/blob/main/README.md#native-macos-desktop-app-gpui) and the [developer setup](#developer-setup).
2. Choose **NeonGammon** under **Settings → Analysis** for new analyses or **Settings → Playing** for future games, then choose **Apply**. These defaults are independent and are already NeonGammon on a new installation.
3. Under **Settings → Engines**, **NeonGammon threads for analysis** and **NeonGammon threads for playing** can each be set from 2 up to the number of logical CPUs. **Default (4)** uses 4 threads for analyses and engine duels, and **Default (2)** uses 2 threads for playing. New sessions, jobs and duel series store the value in effect. A search spreads the rolls of a node, the plays of a checker decision and the rows of a batch over these threads; each sum keeps its order, so the results do not depend on the thread count. GNUbg and NeonGammon reserve their threads from one host CPU budget. [Settings and engines](reference/settings.md#settings-and-engines)
4. Under **Extras → Benchmark**, set the engine and depth independently. The NeonGammon reference protocols always use 4 threads for analysis and 2 for playing decisions, regardless of these settings. [Engine benchmark](reference/extras.md#engine-benchmark)

The footer shows **NeonGammon** once it passes the availability check. **About NeonDojo** lists its status and detected version. If assets are missing or changed or an evaluation fails, NeonDojo reports the error and keeps the selected engine.

## Experimental Stage 12

The default evaluator is **Stage 11R**. To try Stage 12, build this checkout with both sets of assets and double-click `tools/neongammon/Stage12.command` in Finder. The launcher uses the local app bundle and keeps test settings and the library under `target/stage12/preview`. Cleaning the build directory removes that library. Use only disposable test data there.

To run with a fresh library from the repository root, use the following commands.

```sh
tools/build_local_desktop.sh --locked
trial=$(mktemp -d)
NEONDOJO_NEONGAMMON_MODEL=stage12 \
  target/local-desktop/NeonDojo.app/Contents/MacOS/neondojo-desktop \
  --main-library "$trial/stage12.sqlite"
```

Select **NeonGammon** as usual. The switch applies to new profiles for this process. Check **About NeonDojo** for `5.0.0+stage12.1`. Launch normally or set `NEONDOJO_NEONGAMMON_MODEL=stage11r` for the default. Unknown names fail the probe. Each saved job, duel and playing session keeps its model version and SHA-256 fingerprint. The historical dice-luck calculation stays on Stage 11R. PureTD remains separately selectable.

Stage 12 loads the same pinned 5L-Wide Prob5 and money exports as the bundled PureTD engine. NeonGammon generates legal moves, searches to 4-ply, runs rollouts and applies the difficulty policies. The Stage 11R Snake network still handles its specialist positions, including the root pin during search. The other routes use Prob5. For a post-move position the next player rolls, so the evaluator flips the board and maps the five output probabilities back to the mover.

The scalar money network applies to unlimited Jacoby games without beavers outside the Snake route. Matches, capped cubes, beavers and games without Jacoby use NeonGammon's existing cube rules with the selected evaluator's probabilities. With bearoff lookup enabled, the two-sided PureTD table handles covered endings and NeonGammon's one-sided table covers the remaining eligible positions. Missing or modified assets fail initialization. The historical [preset measurements](#opponent-preset-measurements) and [wheel parity](#parity-with-the-500-wheel) refer to Stage 11R.

To test the [centered-cube correction](development/stage12-centered.md#compare-bot-play-with-saved-analysis), use `NEONDOJO_NEONGAMMON_MODEL=stage12-cash` in the same launch command. Check for `5.0.0+stage12.6.cash` and choose **1-ply** for both the bot and analysis. This profile uses the original Stage 12 weights. In ordinary contact during uncapped Jacoby money play without beavers, it can recommend double/pass at a centered one-cube when playing on and cashing both score +1. Either choice has zero measured loss. The correction leaves take/drop decisions, checker play, deeper searches and difficulty presets alone.

### Reproduce the Stage 12 comparison

Use an external NeonGammon checkout containing the local benchmark files. The two asset paths below assume a main checkout with extracted assets. In a separate worktree, point them at the main checkout's `local-data`.

```sh
export NEONDOJO_NEONGAMMON_ASSETS="$PWD/local-data/neongammon-5.0.0/assets"
export NEONDOJO_PURETD_HOME="$PWD/local-data/puretd"
cargo test --locked --release -p neongammon-engine --test stage12 -- --include-ignored --nocapture
NEONDOJO_NEONGAMMON_MODEL=stage12 cargo test --locked --release -p neondojo \
  --test library_facade -- neongammon::native_checker_cube_and_match_analysis --exact --ignored
python3 tools/neongammon/benchmark_stage12.py ../bgsage
python3 tools/neongammon/benchmark_stage12.py ../bgsage --backgames
python3 tools/neongammon/benchmark_stage12.py ../bgsage --cubeful
python3 tools/neongammon/benchmark_stage12.py ../bgsage --presets
```

The December 15, 2026 run used the pinned exports without additional training. Lower PR is better. The first three rows score raw 1-ply checker choices without search, cube or bearoff lookup. The last two include checker and cube decisions with bearoff lookup enabled. Compare columns within a row because the reference methods and samples differ.

| Reference | Decisions | Stage 11R | Prob5 alone | Stage 12 |
| --- | ---: | ---: | ---: | ---: |
| XG 4-ply export | 5,109 | 2.084 | 0.880 | 0.880 |
| Archived rollout equities on the same positions | 5,109 | 4.080 | 2.849 | 2.849 |
| Backgame and containment rollouts | 15,291 | 3.951 | 4.759 | 2.826 |
| Money with Jacoby and beavers | 17,535 | 2.363 | — | 1.093 |
| Five-point matches | 18,292 | 2.214 | — | 1.014 |

The XG export retained some lower-depth alternatives. Eight terminal rows were excluded. The scorer charges an unlisted raw pick the worst stored equity (26 Stage 12 picks). Resampling 2,961 source games 10,000 times gave a 95% interval of **0.772–1.002** for Stage 12. The sample contains no Snake positions. The specialist set uses the broader Snake file once and served to choose the route, so its result needs independent confirmation. The cubeful references mix search and rollouts. They cover the rule-based conversion. A separate [direct money check](development/stage126.md#direct-money-cube) found missed doubles with a centered cube under Jacoby rules without beavers.

In the five-point archive, Stage 12 scored 0.886 on checker decisions and 1.962 on cube decisions. The seeded opponents scored 19.16 (Beginner), 13.85 (Casual) and 6.90 (Intermediate). The corresponding Stage 11R results were 20.01, 14.72 and 7.64. This check uses the same seed per decision for both evaluators. The historical calibration below uses different samples and expected losses. Full Strength uses deeper searches and is outside this 1-ply check.

Keep Stage 12 experimental. The [latest checks](development/stage126.md) reproduced the preset scores and met the raw checker target under GNUbg. The result depends on the referee. The centered cube decisions and long 4-ply searches need further work. Reuse the PureTD training pipeline for future weights. The app verifies the pinned files in `tools/puretd/assets.sha256` and never discovers new checkpoints automatically.

### Stage 12.1 independent checker benchmark

GNU Backgammon plays both sides of 800 new money games without the cube or Jacoby. A separate deterministic dice stream per game skips opening doubles. GNUbg scores **every legal play** at native 2-ply (3-ply in NeonDojo), with deterministic internal pruning and no root move filters. The three evaluators under test have no influence on the trajectories or selection. They choose at raw 1-ply without search, cube or bearoff lookup. Terminal outcomes follow the rules.

Use GNUbg with embedded Python, a checkout of the PureTD revision pinned in `tools/puretd/revision` and the two asset variables [above](#reproduce-the-stage-12-comparison). Run from the NeonDojo root. Replace `../bgsage` with the standalone NeonGammon checkout containing the local benchmarks and training files.

```sh
python3 tools/neongammon/generate_stage12.py target/stage121/standard --workers 6
python3 tools/neongammon/holdout_stage12.py target/stage121/standard ../bgsage target/stage121/results
```

- After an interruption, repeat the generation command with the same binary, settings and generator to complete the remaining games. Keep the game files, generator snapshot, configuration and SHA-256 manifest together. To score another candidate, reuse the sealed archive and choose a new results directory. The scorer builds the release example unless supplied with `--binary`.
- The scorer checks the archived dice, continuity, terminal result and hashes. The Rust example independently checks equality of the complete set of legal resulting boards, including single moves and passes. Missing alternatives invalidate the run. Passes and forced moves do not count toward PR.
- Drop any decision whose board or any legal successor appears in the exclusion sources, ignoring dice and checking both player orientations. Keep the first eligible occurrence of each root. This removes many common openings and endings and changes the position mix. Earlier self-play histories are incomplete, so overlap with all training data cannot be ruled out.
- The default seed is `12120261215`. A full run requires at least 25,000 retained decisions. For a smoke test, generate with `--games 4` in a separate folder and score with `--pilot`. Use a fresh `--seed` for subsequent independent tests. Reserve `protected.jsonl` for exclusion from training and supply it to the scorer of the next independent sample with `--exclude` (repeatable, one JSON object per line with `board` and optional `candidates`).
- `report.md` lists the largest losses and the 24 Stage 11R root categories. In contact pairs the mover comes first. Only the separate race category has broken contact. `decisions.jsonl` records each reference and selected play, dice, Position ID, game and turn (both zero-based). `report.json` includes the source digests, model fingerprint, paired differences and loss shares. Compare the source digests before comparing runs. Keep these files local.

Checker PR is 500 times the mean equity loss. Each type contributes its PR weighted by its share of decisions. The 95% intervals use 10,000 paired bootstrap draws of entire games. A type represented in just one game has no interval. Small groups are exploratory. The intervals measure sampling uncertainty and omit any systematic error of the referee.

To check the most costly mistakes, run the following command against the original archive with the same GNUbg binary. It reproduces the native 2-ply scores for every alternative on each Stage 12 loss of at least 80 mEq (the configured blunder threshold), then evaluates all of them at native 3-ply. The separate `blunders-native3.json` is a diagnostic sample selected by loss. Substituting these scores into the overall PR would bias the comparison.

```sh
python3 tools/neongammon/recheck_stage12.py target/stage121/standard target/stage121/results
```

#### December 15, 2026 results

GNUbg 1.08.003 produced 45,140 rolls. Screening against 2,674,191 distinct boards from 178 local sources left **31,365 decisions** with 644,276 legal alternatives. The SHA-256 of `protected.jsonl` was `7b8dcd17de3bdfeddf63b0995d9e5b00013408a43d14466aad05a75166ad1e19`. Use that digest to check that a repeat run retained the same boards, dice and alternatives.

| Selection | Decisions | Games | Stage 11R PR | Stage 12 PR | Stage 12 95% interval | Contribution to total PR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| All | 31,365 | 800 | 1.581 | 0.670 | 0.629–0.712 | 0.670 |
| Pure race | 5,609 | 769 | 0.399 | 0.125 | 0.090–0.166 | 0.022 |
| All contact | 25,756 | 800 | 1.838 | 0.788 | 0.740–0.838 | 0.647 |
| Racing vs racing | 2,015 | 390 | 2.464 | 1.021 | 0.844–1.206 | 0.066 |
| Attacking vs anchoring | 2,639 | 567 | 1.838 | 0.763 | 0.669–0.862 | 0.064 |
| Anchoring vs racing | 2,058 | 592 | 2.252 | 0.952 | 0.779–1.164 | 0.062 |
| Early containment | 185 | 54 | 3.044 | 2.727 | 1.209–4.576 | 0.016 |
| Massive backgame | 140 | 15 | 3.844 | 3.074 | 1.870–4.537 | 0.014 |

The last five rows are subsets of contact. The three most costly types together accounted for 28.7% of the total loss. Stage 12 lost at least 20 mEq on 600 decisions, including 10 losses of at least 80 mEq. The paired change from Stage 11R was −0.911 PR (95% interval −0.973 to −0.849). No retained position triggered Snake, so Prob5 alone made the same choices as Stage 12. The result falls within the target range against this referee. See the [separate Snake experiments](#snake-specialists-and-selective-double-review) for specialist coverage. An independent stronger reference is still needed before promoting the model. The GNUbg and XG measurements differ in both sample and referee and cannot establish a change in strength over time.

Six of the ten losses of at least 80 mEq remained above that threshold at native 3-ply. In game 456, turn 37 (Position ID `2QIAAMb7BgUAAA`, roll 21), the deeper search preferred Stage 12's 7/6 7/5. In game 442, two early containment losses remained above 120 mEq. Keeping the two decisions together in the bootstrap accounts for their shared game.

### Stage 12.2 contact experiment

This is an offline raw 1-ply experiment. The app already uses version `5.0.0+stage12.2` for the [Snake v2 profile](#snake-specialists-and-selective-double-review). That profile, the pinned exports and the Stage 11R default are unchanged.

#### Independent specialist sample

Freeze 200 decisions in each of 16 groups before obtaining any scores. Four groups reuse the Snake generators with a fresh seed (`1220107`). For each of six other routes, generate both the anchor holder and the opposing player on roll. Verify the root category and all legal plays in Rust. Exclude roots and every possible successor in either orientation against the earlier NeonGammon banks, all Stage 12.1 games, previous Snake experiments and each other. Check the frozen sample against the available PureTD banks before scoring. The December 15 run checked 3,853,715 historical board identities plus 129,275 from 129 PureTD files. These sets can overlap. Complete parent self-play histories are unavailable.

Each evaluator plays raw, without search, cube or bearoff lookup. GNUbg 1.08.003 scores every alternative with the [Stage 12.1 settings](#stage-121-independent-checker-benchmark). The 3,200 synthetic roots have 139,510 legal alternatives. Their mix deliberately overrepresents difficult positions. Keep their PR separate from ordinary game PR.

| Position type | Decisions | Stage 11R PR | Stage 12 PR |
| --- | ---: | ---: | ---: |
| Deep backgame | 400 | 8.150 | 4.084 |
| Middle backgame | 400 | 7.341 | 3.473 |
| Double anchor | 400 | 9.589 | 4.164 |
| Massive backgame | 400 | 9.513 | 7.871 |
| Early containment | 400 | 9.767 | 6.344 |
| Containment | 400 | 11.192 | 7.229 |
| Combined | 2,400 | 9.259 | 5.527 |

Stage 12 uses Prob5 on these six routes. Its paired difference from Stage 11R was **−3.731 PR** (95% interval −4.518 to −2.968). On Snake both use the same specialist. The table compares its choices with Prob5 alone and the four local specialist checkpoints. The last column changes the referee to native 3-ply. Negative differences favor the challenger.

| Snake evaluator | Raw PR | Δ PR vs original | Deeper Δ PR vs original (95% interval) |
| --- | ---: | ---: | ---: |
| Original | 31.984 | 0 | 0 |
| Prob5 alone | 23.882 | −8.102 | −4.566 (−7.797 to −1.202) |
| v2 | 32.980 | +0.996 | +3.027 (+0.849 to +5.323) |
| v3 | 29.198 | −2.787 | −2.305 (−3.763 to −0.831) |
| v4 | 31.919 | −0.065 | −0.333 (−0.940 to +0.245) |
| v5 | 31.618 | −0.366 | −0.534 (−1.194 to +0.089) |

For the deeper check, reproduce the first referee scores for the 1,342 distinct choices on the 559 disagreements, then rescore those choices. All 241 agreements contribute zero. Only paired differences can be recovered this way. The 10,000 bootstrap draws preserve the four equally sized groups. Intervals are pointwise. Prob5's deeper difference from v3 was −2.261 (−5.515 to +1.019). Against the original, Prob5 gained 24.70 PR in the bar group and lost 15.68 in the tight group. These exploratory differences need confirmation on new positions before changing routing. Cube decisions and search have separate benchmarks.

#### Contact training and independent games

Use only Stage 12.1 aggregate counts to choose the five ordinary contact categories with the most losses of at least 20 mEq. The mover comes first. The categories are attacking vs anchoring (56), priming vs attacking (54), anchoring vs attacking (54), anchoring vs racing (51) and racing vs racing (44). The last pair still has contact.

Generate 2,600 new GNUbg games with seed `12220261215`. Reserve games 0–849 for testing, 850–1099 for validation and 1100–2599 for training. Exclude the history and the full specialist benchmark throughout. Protect all turns and every alternative in earlier partitions, including excluded turns. Only development files for the five categories go to the [PureTD trainer](https://github.com/HendrikReh/puretd/blob/main/tools/stage122_contact.py). It chooses one checkpoint using validation PR. The native scorer checks the baseline decisions, replays validation and uses the selected export only on those five root categories. All other choices remain those of Stage 12 by construction.

Report PR as half the mean loss in mEq. Resample whole games with 10,000 shared draws. Require improved validation in both implementations and a paired 95% interval strictly below zero on the targeted test positions for evidence of a gain. The second depth is a sensitivity check with the same referee. Preserve the test data for exclusion from future training.

#### Contact results on December 15, 2026

Of the 1,500 training games, 1,497 contributed 20,492 decisions with 487,758 alternatives. The two training schedules started from the identical 5L-Wide Prob5 weights. Updating the last two hidden layers and output for one epoch gave the best validation result among the 20 checkpoints. Two of 3,302 parent selections differed between PyTorch and Rust. Rust reproduced the selected checkpoint's validation PR of **0.649**, worse than the native parent's **0.627**.

In the 850 independent test games, Stage 11R scored **1.563** (95% interval 1.495–1.634), the Stage 12 parent **0.661** (0.621–0.703) and the contact candidate **0.657** (0.617–0.698). Both Stage 12 results fall within the 0.6–0.8 target against this referee. The paired change was **−0.0047 PR** (−0.0113 to +0.0017). At native 3-ply the difference shrank to −0.0009 (−0.0079 to +0.0062). The deeper comparison covers all 210 changed choices, with zero difference on agreements.

| Contact type | Decisions | Parent PR | Candidate PR | Errors ≥20 mEq, parent → candidate | Deeper Δ PR |
| --- | ---: | ---: | ---: | ---: | ---: |
| Attacking vs anchoring | 2,788 | 0.847 | 0.835 | 67 → 65 | −0.004 |
| Priming vs attacking | 2,249 | 0.690 | 0.620 | 48 → 39 | −0.065 |
| Anchoring vs attacking | 2,569 | 0.692 | 0.677 | 56 → 55 | −0.006 |
| Anchoring vs racing | 2,150 | 0.811 | 0.817 | 24 → 25 | +0.007 |
| Racing vs racing | 2,028 | 0.879 | 0.908 | 32 → 35 | +0.064 |
| Targeted | 11,784 | 0.782 | 0.769 | 227 → 219 | −0.003 |

**Keep the parent.** On the targeted categories the paired change was −0.0133 (−0.0316 to +0.0046). Twenty errors fell below 20 mEq and twelve new ones crossed the threshold. Both models made 19 errors of at least 80 mEq overall. The other 21,434 decisions were unchanged. The gains in priming vs attacking and the regression in racing vs racing are exploratory findings. Any change to the category selection needs fresh test games.

#### Reproduce the experiment

Use the [asset variables](#reproduce-the-stage-12-comparison), the pinned sibling PureTD Rust checkout and GNUbg with embedded Python. Set `OLD` to the Stage 12.1 folder with `standard` and `results`, `NGS` to the external NeonGammon checkout and `HISTORY` to the folder containing `snake`, `snake-v3`, `snake-v4` and `snake-v5` from the experiments below. Set `PRIOR` to the existing PureTD `runs` directory, `PURETD` to the training checkout and `PTPY` to its Python interpreter with NumPy and PyTorch. Use absolute paths and fresh output directories. Run from NeonDojo.

```sh
export DATA="$PWD/local-data/stage122"
cargo build --locked --release -p neongammon-engine --example stage12 --example stage12_lab
export LAB="$PWD/target/release/examples/stage12_lab"
python3 tools/neongammon/stage122_positions.py history "$DATA/history" \
    --binary "$LAB" --old "$OLD" --source "$NGS" --snake "$HISTORY"
python3 tools/neongammon/stage122_positions.py freeze "$DATA/special" \
    --binary "$LAB" --history "$DATA/history" --count 200
"$PTPY" tools/neongammon/stage122_prior.py "$DATA" --runs "$PRIOR" --binary "$LAB"
python3 tools/neongammon/stage122_referee.py "$DATA/special" --workers 3
"$PTPY" tools/neongammon/stage122_benchmark.py "$DATA" --binary "$LAB" --snake "$HISTORY"
"$PTPY" tools/neongammon/stage122_review.py "$DATA/special" --workers 3
python3 tools/neongammon/generate_stage12.py "$DATA/games" --games 2600 --seed 12220261215 --workers 8
"$PTPY" tools/neongammon/stage122_contact.py prepare "$DATA" --binary "$LAB"
(cd "$PURETD" && "$PTPY" tools/stage122_contact.py "$DATA/splits/development" runs/stage122)
"$PTPY" tools/neongammon/stage122_contact.py compare "$DATA" --binary "$LAB" --fit "$PURETD/runs/stage122"
"$PTPY" tools/neongammon/stage122_review.py "$DATA" --contact --workers 3
```

Keep the local archives, manifests and both release examples together. The scorer verifies their hashes across phases. `special/scores/benchmark.json` contains the results by type, `splits/split.json` the exclusions and `evaluation/comparison.json` the native comparison. Both `special` and `evaluation` have per-decision results and `review/differences.json` for the deeper checks. Never install a trial export over the pinned assets.

### Stage 12.3 selective checker experiment

This is a raw 1-ply experiment in the Rust `stage12_lab` example. The existing `5.0.0+stage12.3` app profile still means Snake v3. Stage 11R remains the default. The experiment leaves production asset pins, search, rollouts and cube handling alone.

#### Predeclared selection

Classify the root once using the Stage 11R routing manifest. The same network evaluates every legal successor. No generator group, reference score or successor classification enters the selection.

| Root | Network |
| --- | --- |
| Snake (22) with the mover holding a tight prime | Pinned Snake v3 |
| Every other Snake, including either player on the bar | Original 5L-Wide Prob5 |
| Priming vs attacking (10) | Separately trained Prob5 copy |
| Other positions, including attacking vs priming (7) | Original 5L-Wide Prob5 |

For the tight Snake route, both bars must be empty, 14 opposing checkers must be in their own home board and the last one in the mover's home board. The mover must own at least five consecutive points between 7 and 24. Slot 22 must already apply. These conditions reflect the [previous specialist experiment](#stage-122-contact-experiment). A fresh sample tests whether they generalize.

#### Data separation and comparisons

1. Reuse only the two Stage 12.2 development files for learning. Keep only slot 10. Draw three additional distinct, non-original rolls per turn from ordinary two-dice throws using seed `1236709`. Omit forced turns and reject the whole extra roll if any successor is already reserved. Validation has priority over training. The original turn and all its extra rolls stay together.
2. Exclude all available historical boards, all 2,600 previous games including discarded turns and legal successors, the earlier special cases and all new development alternatives in either orientation. Freeze 400 new Snake decisions per group with seed `1230107` before scoring. Protect their roots and all legal successors from the game sample too.
3. Fit two schedules sequentially in PureTD from the verified parent. Lock one export by validation PR, replay validation natively and record the selected model, comparator hashes and plan before opening test results. The test game seed is `12320261215`. Each of the 1,600 new games has a separate dice stream and GNUbg plays both sides.
4. Use the same deterministic cubeless GNUbg reference as in Stage 12.1. Compare the Snake rule against original Stage 12, always using Prob5 and always using v3. Compare the priming expert against original Stage 12 and the five-category Stage 12.2 candidate. Check the remaining routes for exact agreement with the parent. Use 10,000 paired bootstrap draws within Snake groups or by whole game. Report the two samples separately.
5. On every disagreement, reproduce the initial score for each selected play and evaluate those plays one ply deeper. Keep agreements at zero difference. Negative paired changes favor the new candidate. Treat group comparisons as exploratory and keep the previous model if validation or the independent result fails to confirm an improvement. The deeper comparison uses the same referee. Full historical self-play logs remain unavailable.

#### Stage 12.3 results on December 15, 2026

**Snake.** The selector assigned 503 decisions to v3 and 1,097 to Prob5. The 1,600 fresh synthetic decisions had 94,217 legal alternatives. The four generators have equal weight. The table gives raw checker PR against native 2-ply GNUbg. The final column repeats the comparison against the original Snake network with a native 3-ply referee, retaining agreements at zero difference.

| Sample | Original | Prob5 only | v3 only | Selective | Deeper Δ vs original |
| --- | ---: | ---: | ---: | ---: | ---: |
| Holder | 40.782 | 36.670 | 40.265 | 38.561 | −5.842 |
| Runner | 21.405 | 15.313 | 21.928 | 15.313 | −3.424 |
| Tight | 28.642 | 40.324 | 25.336 | 25.336 | −1.279 |
| Bar | 28.482 | 6.859 | 24.374 | 6.859 | −24.426 |
| All | 29.828 | 24.792 | 27.976 | 21.518 | −8.743 |

The paired difference from the original was **−8.310 PR** (95% interval −10.233 to −6.390), with 275 losses of at least 80 mEq compared with 411. At the deeper setting the difference was −8.743 (−10.634 to −6.812). Against always using Prob5 the corresponding differences were −3.274 (−4.966 to −1.613) and −1.807 (−3.658 to +0.096). Against always using v3 they were −6.458 (−8.217 to −4.756) and −7.201 (−8.907 to −5.488). The deeper comparison against Prob5 remains inconclusive. The advantage depends on the mixture of positions.

**Priming.** Out of 14 training epochs, the first head-only epoch gave the lowest validation PR (0.609 compared with 0.704 for the parent). The same export won selection in a second identical fit. The validation sample was used for selection. The following measurements come from the separate 1,600-game test.

| Independent decisions | Stage 11R | Stage 12 parent | Broad 12.2 | Selective 12.3 |
| --- | ---: | ---: | ---: | ---: |
| Priming vs attacking (3,914) | 1.468 | 0.705 | 0.681 | 0.698 |
| All (60,599) | 1.516 | 0.6315 | 0.6278 | 0.6310 |

The specialist changed 57 priming choices. Errors of at least 20 mEq fell from 83 to 80. The paired change against the parent was −0.0071 PR (−0.0514 to +0.0353), and against the broad 12.2 candidate it was +0.0166 (−0.0145 to +0.0496). The deeper change against the parent was −0.0233 (−0.0593 to +0.0104). The priming gain remains uncertain.

The full sample's 95% interval was 0.6053–0.6579 for Stage 12.3. The paired difference from the parent was −0.00046 (−0.00330 to +0.00224). The other 56,685 choices were unchanged. No retained decision in the game sample triggered Snake. The synthetic and game results therefore answer different questions. Keep the existing app profiles. Further work on the Snake selector should include independent rollout judgments, actual Snake games, cube play and multi-ply root pinning before integration.

#### Reproduce Stage 12.3

Use the [asset variables](#reproduce-the-stage-12-comparison) and the pinned sibling PureTD Rust revision. Set `PREV` to the complete local Stage 12.2 archive, `BROAD` to its PureTD run directory and `V3` to the verified Snake v3 weight file. Set `PT` to the current PureTD training checkout and `PTPY` to its Python with NumPy and PyTorch. Use absolute paths throughout and fresh directories for each experiment. Run from NeonDojo with GNUbg on the path.

```sh
export DATA="$PWD/local-data/stage123"
cargo build --locked --release -p neongammon-engine --example stage12 --example stage12_lab
cargo test --locked --release -p neongammon-engine --example stage12_lab
export ENGINE="$PWD/target/release/examples/stage12_lab"
python3 tools/neongammon/stage123_prepare.py reserve "$DATA" --previous "$PREV" --binary "$ENGINE"
python3 tools/neongammon/stage123_prepare.py prepare "$DATA" --previous "$PREV" --binary "$ENGINE"
(cd "$PT" && "$PTPY" tools/stage122_contact.py "$DATA/development" runs/stage123)
"$PTPY" tools/neongammon/stage123_evaluate.py lock "$DATA" --binary "$ENGINE" \
    --fit "$PT/runs/stage123" --broad "$BROAD" --v3 "$V3"
"$PTPY" tools/neongammon/stage123_evaluate.py reference "$DATA" --binary "$ENGINE"
python3 tools/neongammon/generate_stage12.py "$DATA/games" --games 1600 --seed 12320261215 --workers 9
for sample in snake test
do
    "$PTPY" tools/neongammon/stage123_evaluate.py "$sample" "$DATA" --binary "$ENGINE" \
        --fit "$PT/runs/stage123" --broad "$BROAD" --v3 "$V3"
    "$PTPY" tools/neongammon/stage123_review.py "$sample" "$DATA"
done
```

The two reference generation steps can run alongside development. Keep `selection.json`, both `report.json` files, the deeper `review/differences.json` files and the raw archives. The standalone command `"$ENGINE" stage123 "$V3" "$PT/runs/stage123/selected.bin"` reads one JSON object with `board` and `dice` per line and returns the route and chosen resulting board for non-forced decisions. It uses the engine's 26-entry board orientation with the positive side on roll. If you also supply `candidates`, they must cover the entire legal set.

### Stage 12.4 contact distillation

The [independent reference protocol](development/stage124.md) reserves 2,900 test games before selecting a contact checkpoint on 400 validation games. PureTD trains on 2,000 other games with expert probability and move-ranking targets. The native comparison covers Stage 11R, the original Stage 12 and the three offline candidates. All trial weights stay outside application profiles.

### Stage 12.5 combined checker experiment

The [Stage 12.5 protocol](development/stage125.md) combines the Stage 12.3 Snake selector with Stage 12.4 contact weights. It checks a separate contact correction on validation games and scores the selected routes on new games. The historical XG control and the new batch stay outside training. No application profile or bundled weight changes.

### Stage 12.6 bar experiment

The [Stage 12.6 comparison](development/stage126.md) keeps the original contact network and tests Prob5 on Snake roots with only the opponent on the bar. It reports the completed XG batch, new games, longer specialist rollouts and a separate Jacoby cube control without beavers.

### Stage 12 checker latency

The [4-ply investigation](development/stage12-latency.md) compares the original engine with grouped neural evaluation at the last checker decision. On 32 ordinary games, grouping reduced total checker time by 8.4%. The slow 213-play position still took 33–34 seconds. The optimization preserves search depth and leaves the cube analysis path unchanged.

### Shared contact games

The [shared game protocol](development/suite-contact-games.md) defines the training, validation and sealed test games for the next contact study. It explains how to check both board orientations, every legal alternative and the pre-roll cube histories before labelling any positions.

### Snake specialists and selective double review

The specialists and the double review are opt-in. Set `NEONDOJO_NEONGAMMON_MODEL` before launching the executable directly. The Finder launcher always selects `stage12`. Each experimental profile needs only the matching weight file in addition to the Stage 12 assets. Set the corresponding variable to its local path. These files stay outside the app bundle and Git. A missing or mismatched checkpoint fails the probe.

| Weight file | Variable | SHA-256 |
| --- | --- | --- |
| `snake-v2.weights` | `NEONDOJO_SNAKE_V2_WEIGHTS` | `f3ba0aa9dbcce99023953cdd8f7beacd5dc56024a33f7d8569ec486eeda7d8e8` |
| `snake-v3.weights` | `NEONDOJO_SNAKE_V3_WEIGHTS` | `de125928f341517c1224d1f326cc54d259dfd1425d0ef7a7295bea11e8808b19` |
| `snake-v4.weights` | `NEONDOJO_SNAKE_V4_WEIGHTS` | `d69beb819d6c82f4cd8772b701d2a6d859ff7f75243f3c3d04cbc1752b207dad` |
| `snake-v5.weights` | `NEONDOJO_SNAKE_V5_WEIGHTS` | `e572908bc2f3efd1f8451695c51c12c817b9de3b80c97957a617cd83bf663f9d` |

| Model | Version | Pinned Snake network | Review offers |
| --- | --- | --- | --- |
| `stage12` | `5.0.0+stage12.1` | Stage 11R | No |
| `stage12-check` | `5.0.0+stage12.1.check` | Stage 11R | Yes |
| `stage12-snake-v2` | `5.0.0+stage12.2` | v2 | No |
| `stage12-snake-v2-check` | `5.0.0+stage12.2.check` | v2 | Yes |
| `stage12-snake-v3` | `5.0.0+stage12.3` | v3 | No |
| `stage12-snake-v3-check` | `5.0.0+stage12.3.check` | v3 | Yes |
| `stage12-snake-v4` | `5.0.0+stage12.4` | v4 | No |
| `stage12-snake-v4-check` | `5.0.0+stage12.4.check` | v4 | Yes |
| `stage12-snake-v5` | `5.0.0+stage12.5` | v5 | No |
| `stage12-snake-v5-check` | `5.0.0+stage12.5.check` | v5 | Yes |

During play, the review runs only when a **2-ply cube decision** would double for the side holding the Snake prime in unlimited Jacoby money play. This includes Full Strength's 2-ply cube decisions. The policy runs 72 stratified trials with 1-ply play, truncation after five half-moves and seed 42. A No Double result vetoes the offer. Responses, fixed-depth analysis, match play and explicit rollouts keep their usual paths. The review does not run recursively. The asset fingerprint identifies the weights and tables. The version also identifies the offer policy.

### Snake v2 experiment

The 244–400–5 network starts from the verified Stage 11R Snake weights. The previous `snake broad` reference is now development data. Only rollout-graded alternatives supply training targets. Each validation root and its alternatives are excluded from training in both orientations. From 1,162 decisions, 232 were reserved for validation, 209 conflicting training roots were removed and 721 supplied 4,600 training examples. An additional 8,192 Snake and exit positions retain the parent's predictions. The objective emphasizes win probability and the differences in cubeless equity between moves from the same root. Epoch 320 of 400 minimized the validation error. Within-decision equity RMSE fell from 0.04582 to 0.03274. Two runs produced byte-identical weights.

The independent test uses synthetic positions. The generator excludes the development archive and the local Stage 11 Snake and exit data and rollouts. It checks each root and all legal successors in both orientations against those exclusions and all earlier test cases. The audit found no overlap among the 560 roots and their 39,793 legal successors, or with the 133,030 excluded board identities. The original upstream Stage 11R training bank is unavailable for an exhaustive overlap check.

- **Broad** contains 320 decisions, including 240 with the holder on roll. The far-side prime spans four, five or six points. The cube is centered or owned by the player. Jacoby and beavers are enabled.
- **Tight** contains 160 further holder positions with a centered cube, Jacoby and no beavers. The second sample was added because only two broad positions triggered review for the parent. Its geometry was chosen to exercise offers.
- **Bar** contains 80 further holder positions, 20 each with one to four opposing checkers on the bar. The holder has a far-side prime and two or three home points. This stress test was added to check the risk of missing good doubles. It uses the same cube rules as Tight.

Both the networks and the review policy stayed fixed throughout the tests. The samples are reported separately. An additional control rejects every eligible offer unconditionally. Only the benchmark uses that control.

Each model chooses from all legal plays at 1-ply and 2-ply. Each distinct chosen play receives a rollout on common dice, and each root receives a separate cube rollout. The primary referee uses the external NeonGammon Stage 11R engine with 648 trials, 1-ply play and a 24-half-move horizon. It shares the parent Snake weights. A second referee for Tight and Bar uses the standalone PureTD 5L-Wide money model with 324 stratified full-game trials, without either Snake network. The full-game estimates have higher sampling noise. The two referees use different play policies, so compare variants within each row.

PR is 500 times the mean equity lost. Lower is better. Checker PR compares against the best rollout among the four selected plays, so these absolute values cannot be compared directly with the old archive. Offer PR counts every root. Response PR counts only positions where the reference prefers doubling. The reports resample whole decisions in pairs 10,000 times for 95% intervals. They do not measure variation across training runs or the prevalence of Snake positions in ordinary games.

#### Results on December 15, 2026

Each checker column shows the original Snake network followed by v2. Each offer column shows the same network before and after the review. The last column rejects every eligible offer from the original network.

| Sample | Referee | Roots | Checker 1-ply | Checker 2-ply | Original offers | v2 offers | Reject all eligible |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Broad | Stage 11R | 320 | 11.62 → 11.41 | 10.11 → 10.37 | 0.57 → 0.51 | 0.52 → 0.52 | 0.51 |
| Tight | Stage 11R | 160 | 13.87 → 9.93 | 14.10 → 14.68 | 11.53 → 0.66 | 14.43 → 0.52 | 0.44 |
| Tight | PureTD | 160 | 30.16 → 49.54 | 30.62 → 34.61 | 62.61 → 5.91 | 75.82 → 3.02 | 2.32 |
| Bar | Stage 11R | 80 | 17.03 → 22.02 | 12.15 → 11.36 | 5.61 → 3.45 | 5.61 → 3.45 | 9.93 |
| Bar | PureTD | 80 | 32.47 → 32.46 | 23.42 → 18.30 | 9.89 → 8.68 | 9.89 → 8.68 | 23.91 |

**Keep the original network.** Broad's paired PR differences for v2 were −0.21 at 1-ply (95% interval −3.19 to +2.76) and +0.26 at 2-ply (−1.92 to +2.41). On Bar, Stage 11R found a 1-ply regression of +4.99 (+0.64 to +10.18). PureTD found essentially no change. On Tight, Stage 11R favored v2 at 1-ply by 3.94 PR (difference −8.15 to +0.33), while PureTD found a regression of 19.38 (+4.35 to +36.79). Without review, v2 increased offer PR on Tight by 2.90 (+0.63 to +5.48) against Stage 11R and 13.21 (+5.33 to +22.23) against PureTD.

**Try the review independently with `stage12-check`.** It vetoed both eligible offers on Broad, 75 of 79 on Tight and only 4 of 35 on Bar. The difference on Tight was −10.87 PR (−13.73 to −8.09) against Stage 11R and −56.69 PR (−71.63 to −42.65) against PureTD. Both referees preferred a blanket veto on Tight. On Bar, the review preserved useful doubles that a blanket veto would have lost. Its advantage over the original policy there was uncertain with both referees. In the first four-thread run the median extra time per reviewed offer was 250 ms on Tight and 258 ms on Bar under concurrent load. All 560 positions reproduced the same decisions on a second run.

### Reproduce Snake v2

Start from the checkout root with both asset variables set as in the Stage 12 comparison. Set `NG` to an external NeonGammon checkout at `519eadb` with its compiled extension, NumPy and local Snake data. The December 15 run used its Python 3.14 environment and NumPy 2.5.5. Use a fresh output directory for each experiment. The pinned checkpoint requires the exact file produced on the training Mac. A different numeric environment may produce different bytes.

```sh
export NG="$(cd ../bgsage && pwd)"
export PYTHONPATH="$NG/python:$NG/build:$NG/scripts"
py="$NG/build/venv/bin/python"
run="$PWD/local-data/snake"
mkdir -p "$run/tight" "$run/bar"
export NEONDOJO_SNAKE_V2_WEIGHTS="$run/snake-v2.weights"
tool=tools/neongammon/snake_v2.py
"$py" "$tool" freeze "$NG" "$run"
"$py" "$tool" freeze "$NG" "$run/tight" --count 160 --tight-excluding "$run/roots.jsonl"
"$py" "$tool" freeze "$NG" "$run/bar" --count 80 --bar-excluding "$run/roots.jsonl" "$run/tight/roots.jsonl"
VECLIB_MAXIMUM_THREADS=2 "$py" tools/neongammon/train_snake_v2.py "$NG" "$NEONDOJO_SNAKE_V2_WEIGHTS"
for dir in "$run" "$run/tight" "$run/bar"; do
  cargo run --locked --release -p neongammon-engine --example snake_v2 \
    < "$dir/roots.jsonl" > "$dir/choices.jsonl"
  "$py" "$tool" cube "$NG" "$dir"
  "$py" "$tool" checker "$NG" "$dir"
  "$py" "$tool" report "$NG" "$dir" > "$dir/report.json"
done
for dir in "$run/tight" "$run/bar"; do
  cargo run --locked --release -p neongammon-engine --example snake_referee \
    < "$dir/choices.jsonl" > "$dir/puretd.jsonl"
  "$py" "$tool" report "$NG" "$dir" --puretd > "$dir/puretd-report.json"
done
cargo test --locked --release -p neongammon-engine --test stage12 snake
cargo test --locked --release -p neondojo --lib snake_ -- --include-ignored --test-threads=1
```

### Snake v3 experiment

The v3 specialist starts at the same Stage 11R checkpoint as v2. Each label comes from two independent implementations playing a money game with a centered cube, Jacoby and no beavers. Both play through to the end or a bearoff lookup with no fixed horizon.

- NeonGammon Stage 11R uses cubeful 1-ply play and the original Snake network.
- PureTD uses its 5L-Wide money model. It has no Snake network. Stage 12 also uses this model outside the specialist route.

The generator reserved 320 training roots, 80 validation roots and 200 test roots before generating labels. Every split has 40% tight primes, 30% other holder positions, 20% bar positions and 10% runner positions. The audit checked all 600 roots and their 42,033 legal successors in both orientations. No root or child crossed a split or matched the 173,383 excluded board identities from the local training data, development archive and previous three benchmarks. The original Stage 11R training bank remains unavailable.

For training and validation, each referee scores the original and v2 1-ply choices. On agreement it scores the original network's runner-up as the alternative. The two plays share dice within each referee. Training uses 144 trials per play and referee, validation and testing use 216. The training code reproduces Stage 12's centered Jacoby conversion within 0.000002 equity on all 800 development plays. It fits the signed difference between the two cubeful equities. A Huber loss with threshold 0.15 limits the influence of extreme outcomes and gives each referee equal weight. The fit also penalizes changes to the five parent probabilities on those training plays and 4,096 old Snake and exit positions.

The validation criterion is the mean paired Huber loss over both referees every ten epochs up to epoch 300. On December 15, 2026 the best checkpoint was epoch 50. Validation loss fell from 0.017183 to 0.016795, then rose to 0.017146 at epoch 300. Two runs produced byte-identical weights. The two referees preferred different moves on 143 of 320 training pairs. The finite trial counts contribute sampling noise to these comparisons.

On the frozen test positions, all three networks choose freely at 1-ply and 2-ply. Each referee grades every distinct choice and both cube branches. Offer review stays off. The checker baseline is the best graded choice at either depth across all three networks. The reported mean averages each position's PR losses across referees before paired resampling. The two references can disagree on whether a double is correct, so response scores remain separate. The 95% intervals use 10,000 paired samples of positions. They describe this mix of synthetic positions.

#### Snake v3 results

All 200 test roots have a checker decision and an offer decision. The table shows PR from the first dice stream, with the original Stage 12 network as v1. The last column gives the paired v3 change from v1 with its 95% interval. Negative values favor v3.

| Decision | Referee | v1 | v2 | v3 | Change from v1 |
| --- | --- | ---: | ---: | ---: | ---: |
| 1-ply checker | Stage 11R | 18.61 | 19.07 | 17.32 | −1.29 [−6.32, +3.76] |
| 1-ply checker | PureTD | 54.92 | 65.09 | 40.81 | −14.11 [−30.48, +0.18] |
| 1-ply checker | Mean | 36.77 | 42.08 | 29.07 | −7.70 [−15.98, −0.30] |
| 2-ply checker | Stage 11R | 14.76 | 12.28 | 13.41 | −1.35 [−3.42, +0.33] |
| 2-ply checker | PureTD | 36.14 | 41.26 | 43.67 | +7.53 [−1.17, +19.24] |
| 2-ply checker | Mean | 25.45 | 26.77 | 28.54 | +3.09 [−1.18, +8.52] |
| 2-ply offer | Mean | 20.46 | 21.13 | 20.17 | −0.29 [−0.86, 0.00] |

The networks chose 381 distinct plays. Compared with v1, v3 changed 42 checker decisions at 1-ply, 16 at 2-ply and only one offer. The two references both preferred the changed offer. Take PR was identical for v1 and v3 on each referee's recommended doubles. The mean 1-ply improvement depends heavily on PureTD's assessments.

A second dice stream checked the v3–v1 difference on the same positions. We replayed both choices on the 56 roots where they differed at either depth. Equal choices contribute zero at that depth, including all 144 remaining roots. The second run gave **−7.28 PR** at 1-ply (95% interval −14.64 to −0.67) and **+3.59 PR** at 2-ply (−0.51 to +8.61). This checks sensitivity to dice sampling. It does not add new test positions.

Use `stage12-snake-v3` experimentally for 1-ply Jacoby checker play. Keep the original Snake network for deeper play. The average 2-ply result remains uncertain and the referees favor different networks there. There is too little evidence to switch the offer policy. These tests cover centered money games without beavers. They do not establish strength for match play or other cube rules.

#### Reproduce Snake v3

Start with the same `NG`, `py`, `PYTHONPATH`, engine assets and v2 weights as for Snake v2. Set `run` to the previous run containing the three frozen root files. Use a fresh directory for `v3`. The app checks the pinned weights even for an experimental model.

```sh
v3="$PWD/local-data/snake-v3"
export NEONDOJO_SNAKE_V3_WEIGHTS="$v3/snake-v3.weights"
"$py" -m tools.neongammon.snake_v3 freeze "$NG" "$run" "$v3"
for dir in "$v3/train" "$v3/valid"; do
  cargo run --locked --release -p neongammon-engine --example snake_v2 -- --pairs \
    < "$dir/roots.jsonl" > "$dir/choices.jsonl"
  cargo run --locked --release -p neongammon-engine --example snake_referee \
    < "$dir/choices.jsonl" > "$dir/puretd.jsonl"
  "$py" -m tools.neongammon.snake_v3 neon "$dir"
done
VECLIB_MAXIMUM_THREADS=2 "$py" -m tools.neongammon.train_snake_v3 \
  "$NG" "$v3" "$NEONDOJO_SNAKE_V3_WEIGHTS"
dir="$v3/test"
cargo run --locked --release -p neongammon-engine --example snake_v2 -- --v3 \
  < "$dir/roots.jsonl" > "$dir/choices.jsonl"
cargo run --locked --release -p neongammon-engine --example snake_referee \
  < "$dir/choices.jsonl" > "$dir/puretd.jsonl"
"$py" -m tools.neongammon.snake_v3 neon "$dir"
"$py" -m tools.neongammon.snake_v3 report "$dir" > "$dir/report.json"
"$py" -m tools.neongammon.snake_v3 repeat "$v3"
dir="$v3/repeat"
cargo run --locked --release -p neongammon-engine --example snake_referee \
  < "$dir/choices.jsonl" > "$dir/puretd.jsonl"
"$py" -m tools.neongammon.snake_v3 neon "$dir"
"$py" -m tools.neongammon.snake_v3 repeat "$v3" --summarize > "$dir/report.json"
```

### Snake v4 experiment

Snake v4 learns from the opponent's replies in Stage 12's native 2-ply checker search. It starts from the original Stage 11R Snake weights. The generator froze 320 new training roots, 80 validation roots and 1,200 benchmark roots before training. Each split uses the same four proportions and centered Jacoby rules as v3. It excludes 216,016 known board identities, including the previous experiments' roots and legal first plays, in both orientations. The complete upstream Stage 11R training bank remains unavailable.

The new pairs contain the original network's 2-ply choice and v3's choice. If they agree, the original's runner-up supplies the second play. Another 320 pairs come exclusively from the v3 training split, where 1-ply search selected the alternatives. All pairs get freshly computed reply trees. The audit compares development roots, all legal first plays and every reply to the paired plays with all benchmark roots, legal first plays and their replies, including flipped boards. It dropped five pairs with a race after a first play, 200 more with benchmark overlap and one training pair overlapping validation. This left 228 new and 230 earlier training pairs, plus 56 validation pairs. All 1,200 test roots stayed fixed.

A separate check of all 6,952,083 possible replies to the 92,287 legal first plays in the benchmark found 160 roots with at least one reply among the 216,016 earlier board identities. This broader exclusion also covers previous benchmarks. The additional comparison keeps the 1,040 roots with no such overlap. It uses only board identities to select the subset. The original 1,200-root comparison remains unchanged.

For each of 916 candidate plays, the trainer enumerates 21 rolls and includes forced passes. It reselects the opponent's best reply each epoch from 212,973 candidates overall. The 97 race leaves use fixed Stage 12 probabilities. The search backs up the cube decisions and weights non-doubles twice and doubles once. The trainer checks the new pairs against the native 2-ply equities of both the original and v3 before fitting. The maximum absolute error was below 0.000001 equity.

The target is the signed full-game equity difference between two plays. Each referee contributes a separate Huber loss with threshold 0.15. Gradients flow through the selected replies, and penalties on changes to the parent's five probabilities regularize both first plays and replies. Each referee uses 144 trials per training play and 216 per validation play. The checkpoint minimizes mean validation loss among epochs 5, 10, …, 120. Two runs produced byte-identical weights from epoch 5. The loss decreased from 0.014763 to 0.014715, then rose to 0.015957 by epoch 120.

#### Snake v4 results

Only the Snake weights vary. Each network uses the same 2-ply checker search with offer review off. Each referee plays two separate streams of 216 trials per distinct selected play on positions with a disagreement. Alternatives share dice within each stream. We average the two equity estimates for each play within each referee before computing PR against that referee's best selected play. Identical choices contribute zero relative loss. We then average losses across referees within each position. The paired 95% intervals resample all 1,200 positions 10,000 times. They describe this synthetic mix. The restricted choice set means that absolute PR values are specific to this comparison.

The three networks agreed on 1,050 of the 1,200 positions. The other 150 positions yielded 309 distinct plays. Snake v4 changed 105 decisions from the original and 126 from v3. Both comparisons below use relative checker PR. Negative differences favor v4.

| Sample | Referee | Original | v3 | v4 | v4 minus original (95% interval) | v4 minus v3 (95% interval) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1,200 | Stage 11R | 2.59 | 3.16 | 2.60 | +0.005 [−1.03, +1.04] | −0.56 [−1.61, +0.49] |
| 1,200 | PureTD | 7.36 | 6.93 | 5.01 | −2.35 [−5.74, +0.59] | −1.91 [−5.40, +1.16] |
| 1,200 | Mean | 4.98 | 5.04 | 3.81 | −1.17 [−2.90, +0.38] | −1.24 [−3.03, +0.38] |
| 1,040 | Mean | 5.35 | 5.23 | 3.71 | −1.63 [−3.59, +0.05] | −1.52 [−3.56, +0.32] |

Both dice streams favored v4 on average. Its differences from the original were −1.83 and −0.51 PR. Its differences from v3 were −1.68 and −0.79. The combined intervals include zero. The apparent advantage over the original comes almost entirely from PureTD's assessments.

**Sensitivity to the first cube decision.** Six positions account for the entire advantage over the original. In each, PureTD doubled and the original's move led to a pass in all 432 trials, while v4's move kept the game alive. Omitting these six after seeing the results gives +0.55 PR against the original. The corresponding six positions for v3 differ and omitting them gives +0.14 PR. These diagnostics leave both samples above intact.

A second, post hoc control changed only PureTD's first cube decision after the selected checker play. PureTD used 2-ply for that decision and its usual 1-ply policy thereafter. The original Stage 11R referee, all three networks' checker choices, both dice streams and all root positions stayed fixed. The first cube action changed for 32 of 309 plays. Both streams reproduced the original equity exactly for each of the 277 unchanged actions. Five of the six decisive double/pass calls against the original became four double/takes and one no double.

| Sample | Mean PR original | v3 | v4 | v4 minus original (95% interval) | v4 minus v3 (95% interval) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1,200 | 3.81 | 4.03 | 3.88 | +0.07 [−1.14, +1.16] | −0.15 [−1.54, +1.16] |
| 1,040 | 3.95 | 4.29 | 3.99 | +0.04 [−1.35, +1.26] | −0.30 [−1.91, +1.19] |

**Keep the original Stage 12 Snake network for 2-ply play.** The estimated gain depends on the referee's initial cube policy. The experiment leaves v4 available for further trials. It covers checker choices in synthetic money games with a centered cube, Jacoby and no beavers. It does not evaluate the app's separate offer review, match play or overall playing strength.

#### Reproduce Snake v4

Keep the v2 and v3 directories, including the v3 training pairs and both sets of reference grades. Use the same `NG`, `py`, `PYTHONPATH`, `run`, `v3` and engine asset variables as above. Use a fresh directory for `v4`. The two reference runs for the original and v3 can start before fitting. The trainer only reads development data. The comparison checks the frozen benchmark digest and verifies both baseline models and all of their choices again before reusing a grade.

```sh
v4="$PWD/local-data/snake-v4"
export NEONDOJO_SNAKE_V4_WEIGHTS="$v4/snake-v4.weights"
export VECLIB_MAXIMUM_THREADS=2
experiment=tools.neongammon.snake_v4
"$py" -m "$experiment" freeze "$NG" "$run" "$v3" "$v4"
"$py" -m "$experiment" audit "$NG" "$run" "$v3" "$v4"
for dir in "$v4/train" "$v4/valid"; do
  cargo run --locked --release -p neongammon-engine --example snake_v4 -- --pairs \
    < "$dir/roots.jsonl" > "$dir/choices.jsonl"
  cargo run --locked --release -p neongammon-engine --example snake_referee \
    < "$dir/choices.jsonl" > "$dir/puretd.jsonl"
  "$py" -m tools.neongammon.snake_v3 neon "$dir"
done
cargo run --locked --release -p neongammon-engine --example snake_replies -- "$v4" "$v3"
mkdir -p "$v4/initial"
dir="$v4/benchmark"
cargo run --locked --release -p neongammon-engine --example snake_v4 -- --baseline \
  < "$dir/roots.jsonl" > "$v4/initial/all.jsonl"
"$py" -m "$experiment" initial "$v4"
for sample in initial initial-repeat; do
  "$py" -m tools.neongammon.snake_v3 neon "$v4/$sample" --threads 5
done
"$py" -m tools.neongammon.train_snake_v4 "$NG" "$v3" "$v4" "$NEONDOJO_SNAKE_V4_WEIGHTS"
cargo run --locked --release -p neongammon-engine --example snake_v4 -- --compare \
  < "$dir/roots.jsonl" > "$dir/all.jsonl"
"$py" -m "$experiment" prepare "$v4"
for suffix in "" "-repeat"; do
  cargo run --locked --release -p neongammon-engine --example snake_referee \
    < "$dir$suffix/choices.jsonl" > "$dir$suffix/puretd.jsonl"
  cargo run --locked --release -p neongammon-engine --example snake_referee -- --first-cube \
    < "$dir$suffix/choices.jsonl" > "$dir$suffix/first-cube.jsonl"
  if test -s "$v4/extra$suffix/choices.jsonl"; then
    "$py" -m tools.neongammon.snake_v3 neon "$v4/extra$suffix" --threads 5
  fi
done
"$py" -m "$experiment" report "$v4" > "$dir/report.json"
```

### Snake v5 experiment

The v5 experiment changes how PureTD grades the opponent's first cube decision after a checker play. It keeps the original Stage 11R starting weights, the 458 v4 training pairs, 56 validation pairs, reply trees, Stage 11R labels, loss function, optimizer and checkpoint rule. PureTD first compares 1-ply and 2-ply cube actions. It uses 3-ply if the actions differ, either search recommends double/pass, the 2-ply double/take equity is within 0.05 of the pass equity, or it is within 0.05 of no double. Otherwise it uses the 2-ply action. These thresholds are in units of the original cube.

For a changed action the referee uses the same paired dice, with 144 trials per training play and 216 per validation play. A pass immediately costs the original player one cube. A take gives that player the doubled cube. PureTD rolls from the opponent's perspective and converts back to the original player's perspective and cube units. Subsequent play follows the previous rollout policy. A matching action reuses the previous full-game grade. This procedure only changes the offline labels. The app's optional offer review stays separate.

Of 916 training plays, 275 reached 3-ply and 101 had a different first action from 1-ply, including 36 reversed passes. PureTD's grades changed on 81 pairs and its preferred move switched on 28 pairs. Among 112 validation plays, 24 reached 3-ply and nine changed action. Six validation pairs received different grades.

Two runs produced byte-identical weights. Epoch 5 minimized validation loss among the 24 checkpoints sampled every five epochs through epoch 120. With the new labels, validation loss was 0.015534 for the original, 0.015511 for v4 and 0.015621 for v5. The v5 training loss decreased, but the original had lower validation loss than any trained checkpoint.

#### Snake v5 results

The generator froze a new set of 1,200 synthetic Jacoby decisions with a centered cube and no beavers. There are 480 tight primes, 360 other holder positions, 240 bar positions and 120 runner positions. The exclusion set contains the local development archive and Snake data, the roots and legal first plays from v2 through v4 and all reply candidates in the v4 and v5 training and validation trees. The generator checked the benchmark roots, all 86,769 legal first plays and 6,979,788 possible replies against those 540,169 board identities in both orientations. It rejected 404 candidates at the reply check before training. The complete original Stage 11R training bank remains unavailable.

The three networks choose freely at 2-ply with offer review off. The primary comparison uses Stage 11R and PureTD with the first PureTD cube decision fixed at 2-ply. The additional control applies the selective 3-ply rule to that decision. Both use the same test positions and the two independent dice streams of 216 trials per distinct selected play and referee. The scoring follows the v4 method. Every identical choice contributes zero relative loss. The 95% intervals use 10,000 paired resamples of the 1,200 positions.

The networks agreed on 1,084 positions. The other 116 yielded 233 distinct plays. Snake v5 differed from the original on 103 decisions and from v4 on 29. Each entry is relative checker PR, with lower values better. The last two columns give paired differences with their 95% intervals. Negative values favor v5.

| Referee | Original | v4 | v5 | v5 minus original | v5 minus v4 |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stage 11R | 1.54 | 2.20 | 2.39 | +0.84 [−0.03, +1.76] | +0.18 [−0.21, +0.59] |
| PureTD, first cube at 2-ply | 5.85 | 4.46 | 3.75 | −2.10 [−4.72, +0.36] | −0.71 [−2.30, +0.63] |
| Primary mean | 3.70 | 3.33 | 3.07 | −0.63 [−2.13, +0.82] | −0.26 [−1.11, +0.47] |
| PureTD, selective 3-ply control | 6.04 | 3.45 | 3.21 | −2.83 [−5.31, −0.60] | −0.24 [−1.78, +1.04] |
| Control mean with Stage 11R | 3.79 | 2.83 | 2.80 | −1.00 [−2.38, +0.31] | −0.03 [−0.86, +0.68] |

The two primary dice streams gave v5 advantages of 0.90 and 0.36 PR over the original, and 0.22 and 0.30 PR over v4. The selective control reviewed 57 plays and changed 21 first cube actions. The control mean gave almost identical results for v4 and v5.

**Keep the original Stage 12 network as the default.** The two referees rank the networks in opposite orders, and both primary intervals include zero. The result against v4 is sensitive to one position. Omitting seed `7500854` changes the primary v5 difference from −0.262 to +0.005 PR. PureTD doubles and gets a pass after v4's move and a take after v5's move at both depths. All positions remain in the reported comparisons. This benchmark measures checker choices under the stated money rules. It does not measure overall match strength or the app's separate double review.

#### Reproduce Snake v5

Keep the earlier run directories and use `NG`, `py`, `PYTHONPATH`, `run`, `v3`, `v4` and the asset variables from the preceding experiments. Use a fresh directory for `v5`. The app needs only its pinned Stage 12 assets and the v5 weight file to use the v5 profile.

```sh
v5="$PWD/local-data/snake-v5"
export NEONDOJO_SNAKE_V5_WEIGHTS="$v5/snake-v5.weights"
export VECLIB_MAXIMUM_THREADS=2
experiment=tools.neongammon.snake_v5
"$py" -m "$experiment" freeze "$NG" "$run" "$v3" "$v4" "$v5"
for split in train valid; do
  dir="$v5/$split"
  cargo run --locked --release -p neongammon-engine --example snake_referee -- --critical-cube \
    < "$dir/choices.jsonl" > "$dir/critical.jsonl"
done
"$py" -m "$experiment" train "$NG" "$v3" "$v4" "$v5" "$NEONDOJO_SNAKE_V5_WEIGHTS"
mkdir -p "$v5/initial"
cargo run --locked --release -p neongammon-engine --example snake_v4 -- --v5-baseline \
  < "$v5/benchmark/roots.jsonl" > "$v5/initial/all.jsonl"
"$py" -m "$experiment" initial "$v5"
cargo run --locked --release -p neongammon-engine --example snake_v4 -- --v5 \
  < "$v5/benchmark/roots.jsonl" > "$v5/benchmark/all.jsonl"
"$py" -m "$experiment" prepare "$v5"
for split in initial initial-repeat extra extra-repeat; do
  dir="$v5/$split"
  if test -s "$dir/choices.jsonl"; then
    "$py" -m tools.neongammon.snake_v3 neon "$dir" --threads 5
    cargo run --locked --release -p neongammon-engine --example snake_referee -- --first-cube \
      < "$dir/choices.jsonl" > "$dir/first-cube.jsonl"
    cargo run --locked --release -p neongammon-engine --example snake_referee -- --cube-control \
      < "$dir/choices.jsonl" > "$dir/control.jsonl"
  fi
done
"$py" -m "$experiment" report "$v5" > "$v5/benchmark/report.json"
```

## Bundled assets

NeonGammon uses the networks and the bearoff database of the NeonGammon 5.0.0 wheel (identical SHA-256-verified `stage11r` assets to 4.1.0/4.1.1, without the 3 retired Stage-9-only weights): the 21 `stage11r` weight files in `models/*.weights.best` and `data/bearoff_1sided.db`. The backend looks for them in this order (`assets_dir` in `native.rs`):

1. The directory in `NEONDOJO_NEONGAMMON_ASSETS`, laid out like the wheel's `_assets` folder.
2. `NeonDojo.app/Contents/Resources/neongammon`, next to the app's executable.
3. `local-data/neongammon-5.0.0/assets` in the checkout or a parent directory for debug builds and unit tests only. A packaged app with no override requires the bundled files.

The files are loaded once per process and verified against the SHA-256 digests NeonGammon 5.0.0 pins. Their combined fingerprint identifies the assets in every job, session and duel snapshot. A missing directory reports "NeonGammon assets are missing; rebuild the app or set NEONDOJO_NEONGAMMON_ASSETS". A snapshot saved with another fingerprint fails with "NeonGammon assets changed since submission; reinstall NeonDojo". A failed load is not cached, so adding the assets needs no restart.

## Developer setup

Builds take the assets from the pinned NeonGammon 5.0.0 wheel (tag commit `4433ebe17ac9bf73a24a20a964ca0ec5c3d98d2f`, cp312 wheel SHA-256 `ee6e067a7a1bd5fea54edfd55493cf3fbef99b0e3bb9d9cf86f94730d85d94f7`). Extract them once under `local-data/` of the main checkout. NeonDojo does not need a Python virtual environment, `pip`, or NumPy. Building the workspace requires a sibling `../puretd` checkout at v0.1.6 for the embedded PureTD crates. Run the commands from the repository root.

### Download and extract the verified wheel

On a connected ARM64 Mac, download the release wheel with a GitHub account that has access to the NeonGammon repository. The command uses the authenticated GitHub CLI. If you already have the release wheel, place it in `local-data/neongammon-5.0.0/wheels/` and skip the `gh` command.

```sh
engine_dir=local-data/neongammon-5.0.0
mkdir -p "$engine_dir/wheels"
gh release download v5.0.0 --repo HendrikReh/neongammon \
  --pattern 'neongammon-5.0.0-cp312-cp312-macosx_14_0_arm64.whl' --dir "$engine_dir/wheels" --skip-existing
```

Verify the wheel against the [pinned SHA-256 manifest](https://github.com/HendrikReh/neondojo/blob/main/tools/neongammon/wheel-macos-arm64.sha256) and extract `neongammon/_assets/*` directly into `local-data/neongammon-5.0.0/assets` (works offline once the wheel is downloaded):

```sh
python3 tools/neongammon/extract_assets.py \
  --wheel "$engine_dir/wheels/neongammon-5.0.0-cp312-cp312-macosx_14_0_arm64.whl" \
  --output "$engine_dir/assets"
```

### Check the assets

This test loads the assets, verifies their digests and plays the opening 31 through the in-process engine. Without assets it prints a notice and passes.

```sh
cargo test -p neondojo --lib native_worker_fails_closed -- --nocapture
```

## Packaging

`tools/package_macos_app.sh`, which `tools/build_local_desktop.sh` calls, copies `models/*.weights.best` and `data/bearoff_1sided.db` into `NeonDojo.app/Contents/Resources/neongammon`. It takes the assets from `--neongammon-assets DIR`, then `NEONDOJO_NEONGAMMON_ASSETS`, then the locked install in this checkout or a parent checkout. Without them it prints a note and builds a bundle in which NeonGammon is unavailable. The app verifies the copied files when it first loads them.

## Engine behavior

NeonGammon uses 26 board entries: points 1–24 with positive values for the player's own checkers and negative values for the opponent's; the player moves downward. Index 25 is the player's bar and index 0 the opponent's bar, both non-negative. A blocked roll returns the unchanged board as the only candidate, which NeonDojo treats as an explicit pass and never as a zero loss.

- **Checker play.** 2-ply searches the candidates that survive the move filter at full depth. NeonDojo does not mix depths, so it drops candidates below the requested depth. The played move is always evaluated at full depth, and hints and the evaluation of the player's own move request every legal move. 3- and 4-ply evaluate all candidates at full depth.
- **2-ply + Top-2 (10 mEq).** With `play_top_two` at 2-ply, in contact positions where the two leading checker plays are at most 0.010 equity apart, both are rescored at 3-ply and the better one is played. Races, wider gaps and all cube decisions stay at 2-ply. It cannot be combined with a difficulty preset.
- **Difficulty presets.** Beginner, Casual and Intermediate sample 1-ply checker alternatives and close cube decisions with NeonGammon's seeded `DifficultyPolicy`. Full Strength plays 3-ply checker moves and 2-ply cube decisions; Full Strength matches started with the earlier 2-ply preset keep their depth. [Opponent presets](reference/playing.md#neongammon-difficulty-presets)
- **Cube and resignations.** Responses negate the doubler's take and pass equities. Bot cube actions and the continuation of a resignation use the cube decision without its probability search; analysis, hints and feedback use the full cube action. For an offered resignation, NeonGammon compares the continuation with a finished game of the offered level in the same match and cube context.
- **Probabilities.** Gammons are capped at wins and backgammons at gammons, as the wheel's analyzer does. Finite deviations of up to `1e-7` from 0 or 1 are clamped to the endpoint; larger deviations, non-finite values and inconsistent nested probabilities are errors. Equities are not changed.
- **Rollouts.** Checker rollouts default to 1,296 trials per line (at most 20,736) at 2-ply with the bearoff database; cube rollouts default to 360 trials (at most 1,296), truncated after five half-moves at 1-ply. The limits come from `position_rollouts` in [configuration-options.json](https://github.com/HendrikReh/neondojo/blob/main/shared/configuration-options.json).
- **Match scores.** Match evaluations support scores up to 25-away; games of a longer match outside that range are not analyzed.

When playing, NeonGammon ranks resulting boards. NeonDojo selects the highest-ranked legal board and supplies the move notation. Complete eligible match analyses use NeonDojo PR v1.

NeonDojo keeps one NeonGammon worker for playing, one for evaluations a person waits for (hints, Coach and Tutor evaluations, Study answers) and one for all other work, each behind its own lock. A game analysis holds the general worker for the whole game but reserves CPU threads per request, so a bot move, hint or Study answer can run between its evaluations. NeonGammon analysis jobs start like GNUbg jobs, up to the number of simultaneous analysis jobs, but their games and single evaluations take turns on the general worker. Each engine duel keeps its own worker for each distinct NeonGammon profile. Benchmarks exclude all other engine work. A live NeonGammon play action has a 180-second deadline that includes waiting for engine access. Timeouts, cancellation and invalid results discard the worker. Cancelling native work other than a rollout stops waiting for it, but the computation finishes in the background. When an active NeonGammon game is created, opened or resumed, NeonDojo warms its bot worker in the background.

## Opponent preset measurements

The presets below were measured with the Python engine. NeonGammon makes the same seeded choices as the 5.0.0 wheel's `DifficultyPolicy` (see [Parity with the 5.0.0 wheel](#parity-with-the-500-wheel)).

### Five-point preset PR benchmark

The four presets were scored on the same **6,912 decisions** from 130 archived
five-point matches against the same full-rollout reference. The sample covers
6,610 checker decisions and 302 cube decisions. Full Strength used Stage 11
at 3-ply for checker moves and 2-ply for cube decisions.

| Preset | PR | 95% bootstrap interval |
|--------|---:|-----------------------:|
| Beginner | 20.26 | 19.77–20.75 |
| Casual | 15.85 | 15.48–16.21 |
| Intermediate | 9.26 | 9.04–9.48 |
| Full Strength | 0.99 | 0.91–1.09 |

The benchmark retained the archived Stage 9 rollout equities and added
1,296 full games per missing checker alternative that a preset could select.
Close best-move comparisons received 2,309 additional batches. For the
stochastic presets, each decision contributes the expected equity loss weighted
by the preset's choice probabilities. The intervals use 10,000 bootstrap
resamples of whole matches. The chooser rounds the unrounded PR to one decimal
place. [NeonGammon rollout benchmark](https://github.com/HendrikReh/neongammon/blob/6e285eb/XG_COMPARISON.md#match-play)

### Earlier head-to-head validation

On November 21, 2026, the Apple M4 Pro validation ran 100 simulated five-point
matches per preset against NeonDojo's Full Strength with 3-ply checker play and
2-ply cube decisions. The bots used the bundled policies and the installed
NeonGammon 3.0.0 Stage 11 weights. Each preset used match seeds 720000–720099,
alternated sides and sampled each turn with 22% probability for scoring at
Stage 11 3-ply. Each benchmark worker used one engine thread.

| Preset | PR | 95% interval | Counted decisions | Match wins |
|--------|---:|-------------:|------------------:|-----------:|
| Beginner | 21.99 | 20.31–23.77 | 1,125 | 10/100 |
| Casual | 16.17 | 14.83–17.55 | 1,232 | 22/100 |
| Intermediate | 8.11 | 7.39–8.91 | 1,430 | 34/100 |

The simulation and scoring use NeonGammon's `calibrate_difficulty.py` validation
at `6e285eb`, with the then-bundled Full Strength policy as the opponent. PR
pools equity loss across counted checker and cube decisions. The 95% intervals
come from 4,000 bootstrap resamples of whole matches.

## Parity with the 5.0.0 wheel

The port reproduces the 5.0.0 wheel's arithmetic. The engine crate's tests compare it with golden fixtures written from the 5.0.0 wheel's native module and require bit-identical results for evaluation, 1–4 ply search, cube decisions, rollouts (including optimal/dead beavers and `dt_unbeavered_se`), difficulty presets and move notation. The generators in `tools/neongammon-rs/` write the fixtures; run them with a Python 3.12 environment that has the pinned 5.0.0 wheel installed (for example `local-data/neongammon-5.0.0/venv`, used only as the oracle).

Release 5.0.0 mostly removed legacy models and APIs. The 5.0.0 fixtures for evaluation, search, cube decisions, dice, presets and rollouts equal the 4.1.1 fixtures bit for bit. Two changes reach the port:

- **Move notation.** A board that no legal sequence of the roll reaches is an error ("no legal play for dice … connects the given boards") instead of a notation guessed from the board difference. NeonDojo writes notation only for the engine's own legal plays, so analyses are unaffected.
- **Finished games under a dead cube.** A cubeful post-move rollout of a finished money game no longer applies the Jacoby rule when `max_cube_value` has killed the cube, so gammons and backgammons count.

The wheel's other 5.0.0 rollout fixes do not apply: NeonDojo runs no adaptive `target_se` cube rollouts, and the port fills the second half-move's cache before the trials, where 5.0.0's `cubeful_late_threshold` gate never takes effect. The method and results are in the [Rust port plan](https://github.com/HendrikReh/neondojo/blob/main/docs/superpowers/plans/2026-12-04-neongammon-rust-port.md#parity-method).

Before the Python engine was retired, NeonDojo recorded the 4.1.0 wheel's answers through its sidecar in [`backend/tests/fixtures/neongammon-4.1.0`](https://github.com/HendrikReh/neondojo/tree/main/backend/tests/fixtures/neongammon-4.1.0) ([fixture notes](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/fixtures/README.md#neongammon-410-answers)):

- `worker-requests.json.gz`: every request of the differential comparison with the wheel's response. It covers checker play (plain, all legal, forced board, top two), cube actions and decisions, resignations, opponent presets, checker and cube rollouts and verified batches, at 1–4 ply cubeful and 1–3 ply cubeless.
- `wc2014-analysis.json.gz`: the WC2014 reference match (10 games, 460 checker and 278 cube decisions over changing scores and cubes) analysed at 1–4 ply as a match job analyses it.

Two ignored tests in `backend/src/engines/native_tests.rs` send the same work to NeonGammon. Moves, rankings, notation and cube actions must be identical, and numbers must agree within two units in the last place, the rounding of serde_json's float parser (with the four `beaver=true, max_cube_value=8` rollout entries #337, #338, #514 and #515 checked against the 4.1.1 wheel's exact responses after #171/#172). Run them in release:

```sh
cargo test --release -p neondojo --lib -- engines::process::native_tests::native_matches_the_recorded_wheel --exact --ignored
cargo test --release -p neondojo --lib native_matches_the_recorded_reference_match -- --ignored --nocapture
```

`NEONGAMMON_CORPUS_PLIES` (default `1,2,3,4`) selects the depths of the reference match and `NEONGAMMON_CORPUS_THREADS` (default 8) its threads. The sidecar is gone, so the fixtures cannot be regenerated from a later commit.

## Tests with the assets

Set `NEONDOJO_NEONGAMMON_ASSETS` to override the asset directory discovered in the checkout. The native integration suite exercises checker, cube and match analysis. [Bundled assets](#bundled-assets)

```sh
tools/verify_local.sh --neongammon
cargo test --locked --release -p neondojo --test library_facade neongammon:: -- --ignored --test-threads=1
```

In addition to the default checks, `tools/verify_local.sh --neongammon` verifies the pinned wheel's SHA-256 and extracts its assets under `target/` (reusing `local-data/neongammon-5.0.0/assets` if present), unless `NEONDOJO_NEONGAMMON_ASSETS` is set. It sets `NEONGAMMON_MODELS_DIR` for the port’s 5.0.0 fixture tests at up to 4-ply and passes the same assets to the live facade, library workers, recorded-answer comparison and release packager. [Local verification](development/testing.md#local-verification)

## Retirement of the Python engine

On December 5, 2026, NeonDojo retired the Python engine `bgsage`. NeonGammon gives the same results as the 4.1.0 wheel and is as fast or faster at every depth, so it replaces the wheel for all work. The **Settings → Engines** card for its Python path, the `/api/engines/bgsage` endpoint, the installation probe, the release manifest and the rule that ran one NeonGammon analysis at a time were removed. API requests and configuration profiles that name `bgsage` are rejected.

The retiring release applied migration `0113_retire_python_neongammon.sql`.

- It deleted the work saved on the Python engine, including analysis jobs with their results, benchmark runs, engine duels with their archived matches, play sessions and cached score-practice profiles. The library match of an unfinished bot session and the archived matches of a duel were also deleted unless they held saved positions.
- It kept finished bot matches in the library, learning cards and their review history.
- It changed settings and configuration profiles that chose `bgsage` to `neongammon` and dropped the `engine_installations` table, which held the Python path.

The backup restore code in that release also applied `retire_bgsage()` after loading an older archive.

## History of the Python engine

The following sections record the Python engine `bgsage` from November 12 to December 5, 2026: the NeonGammon releases NeonDojo verified and the adapter that ran them through a JSON sidecar. Paths, commands, numbers and names reflect the state at that time. The sidecar (`backend/src/engines/worker.py`), the probe (`tools/probe_open_sage.py`), the probe reports, the batch fixture check and the release manifest were removed with the engine; links to them point to commit [`d9e8a4d`](https://github.com/HendrikReh/neondojo/tree/d9e8a4dfbd937826556878baa535e373b63fb9d3), the last `main` commit that has them. The [NeonGammon 4.1.0](#neongammon-410--december-2-2026) section describes the release whose assets NeonDojo bundles.

### Probe and source identity

The report for the last verified build, 4.1.0, is [probe-neongammon-4.1.0-macos-arm64.json](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-4.1.0-macos-arm64.json). It contains the platform, package versions, production model `stage11r`, strategy `backgame_pair_phased`, 24 model slots, and the SHA256 of every Python module, the native library and all assets. Files are checked against the SHA256 entries of the installed wheel's RECORD. The installation lock protects the original wheels; a RECORD that was tampered with together with the files cannot be detected by this local integrity check alone. Earlier reports were kept under `tools/open-sage/` (`probe-neongammon-4.0.1-macos-arm64.json`, `probe-neongammon-4.0.0-macos-arm64.json`, `probe-neongammon-3.2.2-macos-arm64.json`, `probe-neongammon-3.2.1-macos-arm64.json`, `probe-neongammon-3.2.0-macos-arm64.json`, `probe-neongammon-3.1.2-macos-arm64.json`, `probe-neongammon-3.1.1-macos-arm64.json`, `probe-neongammon-3.1.0-macos-arm64.json`, `probe-neongammon-3.0.0-macos-arm64.json`, [probe-macos-arm64-2ply.json](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-macos-arm64-2ply.json) and [probe-macos-arm64.json](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-macos-arm64.json)).

For each requested level, the functional check of `tools/probe_open_sage.py` covered:

- Opening 31: legal candidates and best move `8/5 6/5`.
- Both perspectives, asymmetric bars, legal bar entry with a hit, and notation.
- Money game with and without Jacoby, cube owned by the player, by the opponent or centered, beavers explicitly off.
- Asymmetric match score, Crawford from both perspectives, and post-Crawford.
- Forced pass, bear-off and post-move evaluation.
- Terminal single wins and losses in money, match and Crawford play return probability 1/0 and equity +1/-1. Negative match equity rules out a direct interpretation as MWC; further domain conversions require their own references.
- Safely won one-checker position: money with cube 2 returns No Double ≈1, Double/Take ≈2 and Double/Pass ≈1 in units of the cube **before** the offer. The response perspective negates the original DT/DP values (Take −2, Pass −1); the board is not flipped and evaluated again for this. At 1-away/3-away, the match values for cube 1 and cube 2 each saturate at ≈1. The probe does not check an unstable double recommendation when the No Double and Pass values are equal.
- `forced_played_move_2ply`: A played move that the move filter does not promote to full depth is actually evaluated at 2-ply through `force_boards`. Since 2.0.20261119, the check requires the played move at full depth, no longer every candidate.
- Thread budget per level with 2 and 4 requested threads (see [NeonGammon 3.0.0](#neongammon-300--november-20-2026)).
- Finite equities and probabilities, and nested gammon/backgammon bounds, for all checked results.

The regular Python tests of the probe and sidecar needed neither NumPy nor NeonGammon and checked in particular error handling, hash mismatches, process timeouts, the network block and ignored thread limits.

### NeonGammon 4.1.0 – December 2, 2026

The default model is now `stage11r` (S11R2). It keeps Stage 11's standard
networks, so ordinary play is unchanged, and retrains the seven backgame,
containment, snake and massive specialists. Analyses of such positions can
therefore differ from 4.0.x. At 2–4 ply, cube-action probabilities now come
from the cube search itself and depend on the cube and the match score. Saved
jobs and sessions continued with the 4.0.x interpreter and fingerprint they
started with.

The official CPython 3.12 ARM64 wheel was built from tag commit
`913890d1f8f7acc5cc45aafba1acae7997780be9`. Its SHA-256 is
`f0a331fe59fcc7042f4d0072a6d9759c780bf90f90bba4e5fc9594073e52ff9c`.
With the locked NumPy wheel, the sidecar reports runtime fingerprint
`f8d20005d1ef6f2c594bdfa60e6825773b2d85f7d10978e1961bc6e42390b579`.

On December 2, 2026, the offline probe passed all 42 checks across 1–4 ply on
macOS 27.0.1 with Python 3.12.13. At 3 and 4 ply, 44 checker and 43 cube
decisions from the five-point fixture matched between scalar and batch
evaluation, and the cubeless bearoff duel case kept its small win probability.
The ignored native integrations for analysis, settings, play and the reference
checker turns passed with this interpreter.

[GitHub release](https://github.com/HendrikReh/neongammon/releases/tag/v4.1.0) · [Position probe](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-4.1.0-macos-arm64.json) · [NeonGammon changelog](https://github.com/HendrikReh/neongammon/blob/v4.1.0/CHANGELOG.md)

### NeonGammon 4.0.1 – December 1, 2026

The patch corrected the win probability for rare bearoff outcomes in cubeless duels. Existing snapshots kept the 4.0.0 interpreter. A failed series could be compared again with 4.0.1 through **Repeat series** with the original seed.

### NeonGammon 4.0.0 – November 27, 2026

The official CPython 3.12 ARM64 wheel was built from tag commit
`b59fd863675613881183b9923635392060ddd880`. Its SHA-256 is
`fb99ead91507edf67f35f8c4bd3795d64cecfc4fd3658895a80631cf43b2cf92`.
With the locked NumPy wheel, the sidecar reports runtime fingerprint
`ed317baac01ab5920e45fdb7b46e7d504a3219d05a2a7f0214500ff06ab7196a`.
The fingerprint excludes the installer-generated `bin/neongammon` launcher
row from `RECORD`, because its shebang varies by install path. The sidecar
invokes the pinned Python interpreter directly and verifies the package,
native library and model assets. The older wheel fingerprints are retained.

The offline probe passed all 42 checks across 1–4 ply. At 3 and 4 ply,
44 checker and 43 cube decisions from the five-point fixture matched between
scalar and batch evaluation in every field. Native integrations covered
analysis, dice distribution, duels, and play. Browser checks covered
full-match 4-ply analysis, Top-2 and named presets. Existing 3.2.2 jobs and
sessions continue through the earlier interpreter at its saved path.

[GitHub release](https://github.com/HendrikReh/neongammon/releases/tag/v4.0.0) · [Position probe](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-4.0.0-macos-arm64.json) · [Batch parity fixture](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/verify_game_batches.py)

### NeonGammon 3.2.2 – November 27, 2026

The official Apple Silicon wheel includes corrected post-Crawford cube
decisions and take points, capped money-cube evaluation, and one-turn
bearoff gammon probabilities. It rejects matches evaluated outside the
25-away range. The Stage 11 production model and the supported evaluation
depths remain the same. The thread-budget probe observes the relocated
`neongammon.cubeful` implementation for this release.

The CPython 3.12 wheel was built from tag commit
`81aec61a20131185269cdb2d2deedd243596b007`. The original installation reported
runtime fingerprint `d531c887a518ff89fefb05be621e3eb268f4510cb013852f5950b950aebc4682`.
Two fresh offline installations of the hash-locked wheels reported
`428177ea8f2745ef49ed9b739796b09a4a515fbe22b55308353a55d9e97cba41`.
Their Python, native library and model hashes matched the release probe. The runtime
fingerprint also includes the installed wheel RECORD. Sessions and jobs pin the
exact fingerprint of the installation they used.
[GitHub release](https://github.com/HendrikReh/neongammon/releases/tag/v3.2.2)

### NeonGammon 3.2.1 – November 26, 2026

The CPython 3.12 ARM64 wheel was built from `4553ed8727feb5f45a992a6c416da03d26e9ffe9`.
Its SHA-256 is `42686dd524b052640e56074a99d063d332ff0c6da2372e4675bab3d72cb14b7e`.
With NumPy 2.5.4 the sidecar reported runtime fingerprint
`32376db9d2ea5c39264ed153e835080ccbcb3c7201b46b764c3c5511c79f4a74`.
[GitHub release](https://github.com/HendrikReh/neongammon/releases/tag/v3.2.1) · [Position probe](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-3.2.1-macos-arm64.json)

The sidecar uses the cooperative scheduler for deep cubeful checker batches.
On the seed-42 five-point game, separate scalar and batched worker processes returned identical
results for all 44 checker and 43 cube decisions at both 3- and 4-ply, including the double twos
with 133 legal endpoints. Both workers used four engine threads. The
[fixture check](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/verify_game_batches.py) ran under the installed interpreter.

On an M4 Pro, the median cost of an unchanged 3.2.1 installation's begin/end integrity checks was
0.179 ms across 200 warm pairs. This measures the worker's boundary calls and excludes engine
evaluation and JSON transport. Existing sessions continue using their saved interpreter and fingerprint.

### NeonGammon 3.2.0 – November 25, 2026

The official CPython 3.12 ARM64 wheel was built from `9d9486074fdabc6957e3694d20be354c008515d9`.
Its SHA256 is `9362a0084be2fc5e609dcb9455962b0807d19f6de7dd8f3c89f483aec3a8e7d8`. With NumPy 2.5.4, the installed
runtime fingerprint is `e876576f9a9daabefb8a5e98b1f19d4f79272b1e49a66d332f91aa9a705cdd92`. [GitHub release](https://github.com/HendrikReh/neongammon/releases/tag/v3.2.0)

The 1-ply and 2-ply position and integrity checks passed. A whole-match
2-ply analysis of the 2014 World Championship reference match completed all
10 games through the NeonDojo API and persisted 460 checker decisions
and 278 cube decisions with the verified engine snapshot.
[Position probe](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-3.2.0-macos-arm64.json)

A paused 3.1.2 competition match was restored from a PostgreSQL dump with 3.2.0
selected for new games. Its session JSON and exported SGF matched the originals.
After resuming and playing another turn, the bot and analysis snapshots still
identified the original 3.1.2 installation.

### NeonGammon 3.1.2 – November 25, 2026

The [official CPython 3.12 arm64 wheel](https://github.com/HendrikReh/neongammon/releases/tag/v3.1.2)
comes from tag commit `758d701`. Its SHA256 (`c824bbe4…`) is pinned in the
installation lock. The verified wheel with NumPy 2.5.4 has runtime fingerprint
`02d3ad593cf480a0813858fdcb8373645b0b0048e2ce31080180730a90192199`.
All 1-ply and 2-ply checks passed ([report](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-3.1.2-macos-arm64.json);
warm opening 31 at 2-ply: 2.2–2.3 ms with 2 threads and 1.2–1.4 ms with 4
threads; worker total 0.78 s). Two reference values moved against 3.1.1: the
opening 31 equity at 1-ply by 3e-7, and the forced-pass post-move equity at 2-ply
by 4e-5. The model weights are unchanged. The probe and Rust runtime keep
`3.1.1`, `3.1.0` and `3.0.0` in their supported list for existing installations
and snapshots.

### NeonGammon 3.1.1 – November 23, 2026

The [official CPython 3.12 arm64 wheel](https://github.com/HendrikReh/neongammon/releases/tag/v3.1.1)
comes from tag commit `abaedf9`. Its SHA256 (`43ff3ad7…`) is pinned in the
installation lock. The verified wheel with NumPy 2.5.4 has runtime fingerprint
`eaa6f2a81b42320a80dc8ed2114dd84fc18239ce1f9cfcc1ca31b503e66bfebe`.
All 1-ply and 2-ply checks passed ([report](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-3.1.1-macos-arm64.json);
warm opening 31 at 2-ply: 2.2–2.4 ms with 2 threads and 1.2–1.5 ms with 4
threads; worker total 0.68 s), and **Extras → Versions** identifies the source
revision. The probe and Rust runtime keep `3.1.0` and `3.0.0` in their supported
list for existing installations and snapshots.

### NeonGammon 3.1.0 – November 21, 2026

The [official CPython 3.12 arm64 wheel](https://github.com/HendrikReh/neongammon/releases/tag/v3.1.0)
comes from tag commit `04e0bb7`. Its SHA256 is pinned in the installation
lock. The verified wheel with NumPy 2.5.4 has runtime fingerprint
`26e7701c27c6c5e0cd3cc864768e27675f0d72149c2ad545ffb0c5293ff705d5`.
The 1-ply and 2-ply checks passed and Extras → Versions identifies the source
revision. The probe and Rust runtime keep 3.0.0 in their supported list for
older snapshots.

### NeonGammon 3.0.0 – November 20, 2026

On November 20, 2026, NeonDojo switched to release [v3.0.0](https://github.com/HendrikReh/neongammon/releases/tag/v3.0.0) (tag commit `cbfcb01`). The installed wheel is the official cp312 wheel from the release assets, SHA256 `4ed211b7…`, checked against the digest from the release API, with NumPy 2.5.4 under uv CPython 3.12.13 in `local-data/neongammon-3.0.0/venv`. Wheels, lock and provenance are in the same folder (`wheels/`, `requirements.lock`, `provenance.json`, `probe-1ply-2ply.json`). The previous installation `local-data/open-sage-fork-2.0.20261119/` remains in place unchanged, but NeonDojo no longer accepts it.

The supported package versions were listed in `SUPPORTED_VERSIONS` in `tools/probe_open_sage.py` (sidecar and probe). `SUPPORTED_SAGE_PACKAGE_VERSIONS` in `backend/src/engines/mod.rs` had to contain the same list; a unit test compared the two. At that release, both listed only `3.0.0`.

- **Package.** The worker and the probe now import only `neongammon` and check the wheel RECORD under `neongammon/`. Models and the bear-off database are unchanged (production model `stage11`, strategy `backgame_pair_phased`, 24 model slots). Because the package files and the manifest change, the runtime fingerprint is new: `621c3554…`. **Extras → Versions** recognizes the release by this fingerprint and shows **NeonGammon source** `HendrikReh/neongammon` with the tag commit.
- **Thread budget.** 3.0.0 evaluates cubeful checker moves from 2-ply upward in the native routine `bgbot_cpp.checker_play_nply` and passes the budget there as `n_threads`; no Python pool is created anymore. The previous check, which observed only `ThreadPoolExecutor`, therefore rejected 2-ply. The probe and the worker now share `observe_thread_budgets`, which additionally observes this argument. Both observers delegate unchanged to the real implementation. Observed: 2-ply with 2 or 4 threads yields `[2]` or `[4]`, respectively; 1-ply stays serial without a pool. What is measured is the budget passed, not a count of concurrently running native threads.
- **Probe.** All checks passed at 1- and 2-ply ([report](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-neongammon-3.0.0-macos-arm64.json)). Opening 31 at 2-ply: 4.0–4.8 ms warm with 2 or 4 threads; this applies only to this single position, not to game throughput.
- **Candidate scope.** As in 2.0.20261119, 2-ply searches only the survivors of the move filter at full depth; for opening 63 that is 3 of 14 moves, while 4-ply evaluates all 14. Both versions produce the same split here. The native test `native_opening_analysis_retains_all_ranked_checker_candidates` still expected 14 candidates at 2-ply and therefore already failed with 2.0.20261119; it now expects 5 at 2-ply (filter plus played move) and 14 at 4-ply.
- **Values.** Equality of the evaluations with 2.0.20261119 was not checked in general. According to the release notes, single and batch checker play return identical lists; the bear-off cache fix can change individual values when evaluations with and without the bear-off database share the same strategy.

Verified on November 20, 2026 against this installation:

- Ignored library tests in `engines::`, `play::open_sage`, `engine_matches::` and `practice::evaluation`: 15 passed.
- `--test open_sage`: 2 passed; `--test open_sage_settings`: 7 passed; `--test open_sage_play`: 4 passed.
- `e2e/analysis/open-sage-native.spec.ts`: 2 passed, including 4-ply for one game and for the whole match.

### Engine contract and adapter

The following sections describe the Python adapter as it stood when the engine was retired. Where a finding was made on an earlier build, this is stated. For NeonGammon, see [Engine behavior](#engine-behavior).

#### Board and pass contract

NeonGammon uses 26 entries: points 1–24 with positive values for own checkers and negative values for opposing checkers; the own direction of movement is downward. Index 25 is the own bar, index 0 the opponent's bar. **Both bar values are non-negative.** `flip_board` swaps the bars without changing their signs and mirrors and negates the points.

Contrary to the Python docstring of the checked build 2.0.20260907, `possible_moves` returns a list containing the **unchanged board** for a blocked roll, not an empty list. `checker_play` evaluates this pass candidate. The public notation function returns `""` for it. The probe check `forced_pass_post_move` requires this behavior and also passes with 3.0.0. The adapter must recognize the explicit pass and must not present a missing analysis value as a zero loss.

#### Offline check and measurement limits

Before every engine import, a Python audit hook blocks socket connections and DNS; a separate subprocess test confirms the block. The Python hook cannot intercept direct native network system calls. An attempt on November 12, 2026 to forbid `network*` system-wide with macOS `sandbox-exec` already failed when applying the sandbox profile, with `Operation not permitted`. Therefore **no native OS network block is claimed**.

The JSON reports contain the fresh process start including all checks, the import time, the first analyzer initialization, and three warm opening-31 evaluations each after a warm-up with 2/4 requested threads. The OS file caches were not flushed. 2-ply times apply only to this single position with the default move filter; they make no claim about game throughput or UI latency. RSS is the high-water value of the entire worker process across imports, hash checks and all analyzers created in sequence, not a per-request memory value.

The probe does not modify application tables, user games or engine sources.

#### Application adapter and numerical limits

The Rust adapter bundles a local JSON sidecar ([`worker.py`](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/backend/src/engines/worker.py)). One worker for playing, one for evaluations a person waits for (hints, Coach and Tutor evaluations, Study answers), and one for all other requests are reused per active, immutable profile, each behind its own lock. A worker starts when it is first needed. An installation probe runs in its own process and waits for none of them, only for another probe and the CPU budget, so a game analysis does not delay creating a match, listing the engines or submitting another analysis. Workers and installation probes start with `OMP_NUM_THREADS`, `OPENBLAS_NUM_THREADS` and `VECLIB_MAXIMUM_THREADS` (Apple Accelerate) set to `1`, so the profile's thread count is NeonGammon's only parallelism; the diagnostic probe script starts its worker the same way. All workers share CPU admission with GNUbg. The host budget follows the performance-core count on Apple Silicon and available parallelism elsewhere. Background evaluations normally reserve two cores for foreground work. A background profile too large for this allowance runs alone. For match analysis, a game analysis retains the general worker for the whole game, but reserves threads per exchange rather than across the entire block, so when their threads together exceed host capacity, a waiting play move, hint or Study answer can run between analysis evaluations. A profile saved on a larger host clamps its reservation to local capacity and runs alone. Analysis blocks, other requests and restarts stay serial on the general slot. All slots are additionally under the shared engine access guard, through which benchmarks exclude all other engine work. For a play move, hint or Study answer, the deadline of a single request includes waiting for its worker, its thread reservation, and shared engine access (such as an exclusive benchmark). Background work (analysis requests and game blocks, rollouts and restarts) waits for these as long as other work holds them, and its time limit starts only afterwards, as for GNUbg analyses. A live NeonGammon play action also enforces a 180-second deadline across the turn, including waiting for engine access. Package, RECORD and model identity are guarded before and after each single request (see [Performance and integrity boundaries](#performance-and-integrity-boundaries)); complete game analyses use the atomic blocks described below. Profile changes and explicit benchmark restarts terminate and reap the previous process. Timeouts, cancellation, malformed protocol frames and invalid typed results discard the worker.

In the full WC2014 reference game 5, the float32 computation of a bear-off variation returned `1.0000000074505806` as the win probability and `-7.450580596923828e-09` as the probability of losing a gammon/backgammon. The adapter clamps only such finite deviations of up to `1e-7` (smaller than a float32 epsilon) from the endpoints 0/1 to the respective endpoint. Larger deviations, non-finite values and inconsistent nested probabilities remain errors. Equities are not changed by this. The independent diagnostic probe keeps its strict check by default.

When playing, NeonGammon decides based on evaluated resulting boards; the notation actually executed comes from GNUbg's catalog of legal moves. GNUbg runs both players as humans in external mode and manages rules, dice, cube and scores. The bot, analysis and rules engines are recorded separately in the session. Double/take/pass consistently uses the context of the original doubler; responses negate the doubler's take/pass equities. For an offered resignation, NeonGammon compares against a terminal position of the same win level in the unchanged match/cube context; GNUbg then executes the explicit acceptance or rejection. Bot cube actions (also in engine duels) and the pre-roll continuation of a resignation use `BgBotAnalyzer.cube_decision` (request flag `decision_only`), which returns the same equities as `cube_action` without its second, cubeless search for probabilities; analysis, hints and feedback keep `cube_action`. On the Mac mini M4 Pro with 3.1.0, two threads and the 5-away/4-away contact position, a whole cube request took 1.2 ms instead of 2.8 ms at 2-ply and 6.8 ms instead of 15.1 ms at 3-ply (medians of five). NeonGammon does not provide GNUbg PR statistics.

On the last bear-off move, NeonGammon can offer a premature final board even though GNUbg requires using further playable dice. In this special case, NeonDojo uses the best-ranked common final board and stores the executed GNUbg move notation.

#### Performance and integrity boundaries

For NeonGammon, the benchmarks use the protocols `bgsage-match-v5-{N}ply-4threads` (analysis) and `bgsage-checker-turn-v4-{N}ply-2threads-gnubg-rules` (play turn); `{N}` is the selected depth. The protocol explicitly restarts the NeonGammon worker, measures its initialization separately and adds it once to the total time. The worker is then reused within that run. The analysis time covers all ten reference games and 460 checker moves with their cube decisions; the play latency covers eleven fixed checker turns with GNUbg rules processes. Several fully compatible runs yield the median and range; a single measurement is not general evidence of speed. Historical results remain unchanged and are not aggregated with new protocols.

A complete identity check hashes each file only once within that check. The worker records metadata for the checked files and directories. A game analysis holds the worker exclusively and checks this metadata before and after the game. Any change triggers a full verification of the installation, RECORD and weights. Only after the final check may the complete block be returned and stored. Errors, timeouts or cancellation discard the block and terminate the worker. A dice distribution forms the same kind of block for its 21 rolls: one check before the first and one after the last roll, with only the number of evaluated rolls reported as progress in between.

The worker runs a complete check when it starts and at every block boundary. Each complete check first records device, inode, size, modification and status-change time (`st_dev`, `st_ino`, `st_size`, `st_mtime_ns`, `st_ctime_ns`) of every hashed file, of both wheels' `METADATA` and `RECORD` and `.dist-info` directories, and of every package directory. A single request outside a block compares that record before and after the evaluation instead of hashing again. Any difference, including a file replaced by an atomic rename, a write whose modification time was reset, an edited RECORD or a file added to a package directory, runs the complete check immediately; a mismatch fails the request and discards the worker as before. Because the record is taken before hashing, a change during a complete check also triggers the next one. On the Mac mini M4 Pro with NeonGammon 3.1.0 (warm file cache, 60 guarded paths), a complete check took 13.1 ms median and the stat comparison 0.07 ms, so the two checks around a single request dropped from about 26 ms to about 0.15 ms.

For a NeonGammon play action, the isolated GNUbg rules process is kept between inspection and execution and during the bounded chain of bot actions. Each subsequent step checks the exact GNUbg ID. GNUbg still produces rules, dice and SGF; the revision and the final SGF/snapshot are stored atomically. The process is terminated before storing; on errors, the previously stored game state remains. Log lines, artifacts, runtime and the number of actions are bounded.

For direct GNUbg binaries, the rules adapter and every GNUbg run that expects a saved version (analysis jobs, play sessions, engine duels and benchmarks) read the version message from the running process. They check the resolved path and SHA-256 of the binary before startup and after the process exits cleanly, which also detects a replacement that reports the same version. For executable wrappers, the separate version check before and after the action is still required, in addition to the SHA-256 of the wrapper. One implementation ([`engine/installation.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engine/installation.rs)) serves both. On the Mac mini M4 Pro with a release build, the two `gnubg --version` launches that previously fenced every run took 113 ms together, the two digests of the 1.9 MB binary 8 ms (means of five).

#### Warm-up for games

When an active NeonGammon game is created, opened or resumed, NeonDojo can load its stored bot profile in the background. The HTTP response does not wait for the sidecar. At most one warm-up runs at a time. A move still uses its stored snapshot and starts a verified worker itself when needed.

An analysis or installation check does not displace the playing process or the one for hints and Study answers. Changes to the stored playing profile require a new process for that profile. Benchmark runs still start their own worker cold. The checks of artifacts, thread limits, requests, responses and game states apply as before.

#### 3- and 4-ply analysis and duels

In the options of **Analyze game** (Analysis header) or **Analyze entire match**, choose NeonGammon as the **Analysis engine** and 3- or 4-ply as the **Analysis depth**. Each job checks and stores the engine, depth and model fingerprint. 3- and 4-ply are also allowed as a saved analysis default and for engine duels (formerly migration 0047, now part of the schema baseline). The sidecar controls the thread limit, the installation identity and the evaluation depth reported by NeonGammon. The results apply to the requested profile and the stored model fingerprint. The manual live playing depths are 1- and 2-ply, plus **2-ply + Top-2 (10 mEq)** for selective 3-ply checker rescoring in close contact positions. The Full Strength preset pins 3-ply for checker moves and 2-ply for cube decisions in new matches.

On November 13, 2026, the fork installed at the time, `5b146c7d86fa965f2185e3871f3c56df030fd76f`, was checked for both higher levels with a real checker and cube evaluation in a 5-point context. For 3.0.0, the browser test with 4-ply for one game and for the whole match passed on November 20, 2026.

### Earlier Open Sage builds

The following sections are historical records of the `bgsage` 2.0.x builds from November 12 to 19, 2026. Paths, commands, numbers and names (Open Sage, BG Tutor, `local-data/bin/bgtutor`, migration numbers before the schema consolidation) reflect the state at that time. The probe stopped accepting these builds with NeonGammon 3.0.0 and was removed with the Python engine, so the steps described here cannot be repeated.

#### Limitation of the original wheel: 1-ply thread budget

As of November 12, 2026, original PyPI wheel `bgsage` 2.0.20260907. The [complete 1-/2-ply report](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-macos-arm64.json) intentionally **failed**; the [2-ply report](https://github.com/HendrikReh/neondojo/blob/d9e8a4dfbd937826556878baa535e373b63fb9d3/tools/open-sage/probe-macos-arm64-2ply.json) passed. With `BgBotAnalyzer(eval_level='1ply', parallel_threads=2)` or `4`, the cubeful checker path created a pool with limit **10** on the test machine. The public parameter was not passed on when `_OnePlyAnalyzer` was created; `_CubefulAnalyzer.checker_play_analytics` fell back to `max(2, os.cpu_count())`. `BGBOT_MULTIPLY_THREADS` did not limit this particular path either. No alternative public 1-ply limit was found in this build.

For this, the probe observed the real `ThreadPoolExecutor` constructor and delegated to it unchanged. It changed neither the pool size nor the computation. This measures the configured candidate pool limit, not all concurrently running native threads. At 2-ply, the requested limits 2 and 4 were respected. Because of this defect, the 1-ply measurements in the complete report actually have pool limit 10 and are not a 2-/4-thread comparison. 1-ply remained disabled until the [patched fork](#patched-local-fork-and-1-ply--november-12-2026); private engine fields were not modified. 3-/4-ply and rollouts were not enabled or measured at that time.

#### Verification of this implementation

Run on November 12, 2026 on the local Apple Silicon Mac:

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` succeeded. The complete test run needed the explicit local test server because some existing SQLx tests are not marked as `ignored`.
- 492 frontend tests succeeded; the production build and OpenAPI/TypeScript generation succeeded. Vite still reports its existing bundle and import splitting notices.
- 121 explicitly enabled PostgreSQL/GNUbg regression cases for settings, configuration, benchmarks, estimates, result readers and databases succeeded, plus four checkpoint/lease recovery tests.
- Six new native installation/job/benchmark/provider/ETA tests and four native play tests succeeded. The benchmarks check the complete 460 checker moves and eleven executed play moves, respectively. The play tests cover both colors, complete games, a cube drop, accepting and rejecting resignations, resuming, settings after the start, and crossed bot/hint engines.
- 13 affected browser cases for settings, benchmark and real Sage selection succeeded; the additional installation conflict with reload and eight resignation dialog cases were also checked successfully. Desktop screenshots were checked visually at all three reference sizes.
- 39 Python/theme tests run: 34 succeeded, five existing optional tests skipped. Optional and native tests of the whole project that are not enabled across the board remain marked as `ignored`.
- Provider lookup with 10,000 synthetic analysis jobs and one matching Sage result: `EXPLAIN (ANALYZE, BUFFERS)` uses `jobs_engine_position_ready`, six shared-hit blocks, 0.027 ms database execution time. This is a single warm, highly selective test query; it makes no claim about API or UI latency.

This original verification took place in the isolated integration worktree; the user data was not migrated in the process. The subsequent transfer to the main worktree retains the pause/resume features added there. The native Sage test plays both colors to completion and additionally checks pause/resume after a change to the global engine defaults: engine snapshots, board position, history, library identity and SGF checkpoint are preserved.

#### Adoption and local activation on November 12, 2026

The integration was transferred to the main worktree `/Users/hendrik/Developer/bgtutor` at `ca6631f`. The changes for pause/resume and decision dialogs that existed by then are retained. Original files of both worktrees, the previous local plan and check logs are under `backups/open-sage-integration-20261112-064429/`. The integration worktree remains as an additional reference.

Before the restart, the PostgreSQL database was fully backed up as `bgtutor-before-open-sage.dump` (172,823,656 bytes, SHA256 in `database-sha256.txt`). The table of contents was checked with PostgreSQL 17 `pg_restore`; the older local `pg_restore` does not support this archive format. Migration `0041` is applied. A comparison of row counts and content digests of all 31 previous tables before and after activation shows only the expected changes to `_sqlx_migrations`, `app_settings` and `configuration_state`; `engine_installations` is new. For `benchmark_runs`, the two new, empty metadata columns were excluded from the comparison. All 62 games, five play sessions, and existing analyses, profiles and study progress remained unchanged. No test games or test jobs were created in the user data.

At the user's explicit request, the stored defaults for new games and analyses are **Open Sage, 2-ply**. The benchmark selection remains independent. Existing play sessions and jobs keep their previous settings; stored profiles were not overwritten. The verified Python environment is at `local-data/open-sage/venv/bin/python`.

The optimized backend build runs at `http://127.0.0.1:8787` and serves `web/dist`. Its permanent executable is `local-data/bin/bgtutor`, and its log is `local-data/bgtutor.log`. The central `Cargo.toml` explicitly disables stripping for development and release builds to avoid the Rust LINKEDIT problem under macOS 27. The former manual prefix `CARGO_PROFILE_RELEASE_STRIP=none` is therefore no longer needed; release optimization stays active.

Verified successfully again after merging:

- Rust formatting, Clippy with `-D warnings`, complete workspace suite: 187 tests succeeded, 333 optional tests ignored as usual.
- Ten explicitly enabled native Sage tests for play, installation, jobs and complete benchmarks, plus the existing GNUbg pause/resume test. The two complete Sage games additionally check pause/resume with the stored engine identity.
- 492 frontend tests, 43 affected browser tests, OpenAPI/TypeScript generation and the frontend production build. The browser databases were separate from the user data.
- 39 Python/theme tests: 34 succeeded, five optional tests skipped.
- Optimized backend build with the strip step disabled, an actual installation check through the running API, both engines available in the catalog, and the stored Sage defaults read back.

#### Remeasurement of the three optimizations – November 12, 2026

At the time of the remeasurement, the implementation was uncommitted in the main worktree. Existing changes to Engine Matches and other files were preserved by a three-way merge; separate backups are under `backups/sage-optimization-20261112-073609` and `backups/sage-performance-merge-20261112-075315`. The running user instance was not replaced or restarted during the remeasurement. In particular, its database was not used for tests or benchmarks, and this work did not activate the independent migration 0042 there. The optimized release build of the merged main worktree was measured on port 8891 with `neondojo_e2e_sage_perf_20261112`.

Three analysis and three play measurements per engine, run sequentially in alternating order, without parallel builds or tests. Hardware: Apple M2 Pro, 10 logical CPUs, 16 GiB RAM, macOS 27.0.1. GNUbg 1.08.003 20261108 with one thread; Sage 2.0.20260907 with four analysis threads and two play threads, respectively. The depth was numerically 2-ply in each case under the counting used at the time; under today's [ply convention](reference/settings.md#ply-convention), GNUbg's native 2-ply is called 3-ply. This is not evidence of identical search strength. The engine/model snapshots and reference checksums are identical to those of the baseline measurement. The OS file caches were not flushed.

Analysis: ten games, 460 checker moves including forced moves, and cube analysis. Play: eleven fixed checker moves with dice already rolled. The times include the complete NeonDojo pipeline and, for Sage, one cold sidecar start per run; queue wait, installation test, database writes and UI animation are excluded. The play figure is the median of the three per-run means, not percentiles of individual user moves.

| Measurement | Engine | Before: median | After: median | After: min–max | Time reduction |
| --- | --- | ---: | ---: | ---: | ---: |
| Analysis total (s) | gnubg | 20.215 | 18.442 | 18.368–18.636 | 8.8% |
| Analysis total (s) | bgsage | 49.750 | 12.915 | 12.893–12.955 | 74.0% |
| Play move, mean (ms) | gnubg | 229.470 | 224.945 | 224.723–226.190 | 2.0% |
| Play move, mean (ms) | bgsage | 484.310 | 302.656 | 301.610–304.460 | 37.5% |

Sage thus needs 74.0% less analysis time (3.85× throughput) and 37.5% less time per reference move (factor of 1.60). In the current comparison, Sage is 30.0% below GNUbg for analysis and still 34.5% above it for play moves. The GNUbg control also became faster, by 8.8% and 2.0% respectively, so the entire before/after difference cannot be attributed solely to the implementation. Normalized to the respective GNUbg control, the Sage/GNUbg time ratio drops by about 71.5% for analysis and 36.3% for play. Only run times were measured, not differences in playing strength.

The three changes can be traced independently: a native identity check reads 42 instead of 67 files, or 16,854,849 instead of 31,035,709 bytes; hashes are valid only within that check. The 738 individual decisions of the reference match run in ten exclusive game blocks with complete initial and final checks. The eleven Sage reference moves start eleven instead of 22 GNUbg rules processes. A rules process must exit cleanly before the result is returned; a crash, error exit, stderr output, timeout, invalid or overlong responses and cancellation discard the action.

Checks of the main worktree: `cargo fmt --all --check`, Clippy for all targets without warnings, 199 passing workspace tests (338 optional tests ignored), 492 frontend tests, frontend and release build. Full Python run: 49 tests, of which five existing optional tests were skipped. In addition, four native Sage play tests passed after the merge, as did six Sage configuration/job/benchmark tests, the native adapter tests, and the exact comparison of all 460 checker and 278 cube decisions between the single-request path and the game blocks. New error, cancellation, completion and concurrency tests check the process and batch boundaries. No UI contracts or views were changed; no additional browser end-to-end run was performed.

The extended GNUbg play test suite had 34 passing and four failing tests. All four failures were reproduced at the unchanged base commit `d2e0291`: the tests change `play_sessions.gnubg_path`, while new sessions use the immutable engine snapshot; they therefore wrongly expect HTTP 503 instead of the HTTP 200 that actually succeeds. The tests were neither weakened nor rebuilt in this task. Details are in the archived logs.

Measurement data, complete individual values, source and binary hashes and check logs: `local-data/benchmarks/20261112-075923-2ply-optimized/` (`results.json`, `summary.json`, `comparison.json`, `source-manifest.json`). Baseline measurement: `local-data/benchmarks/20261112-065856-2ply-comparison/`. The separate benchmark backend was stopped after the run; the test database and measurement artifacts are kept for review. No changes were committed or pushed during the remeasurement.

##### Activation of the optimizations

The optimizations needed no new database migration. For the local activation, only the verified Open Sage commit was built; independent local changes and their migrations remained in the main worktree. Before `local-data/bin/bgtutor` was replaced, the previous binary and a complete PostgreSQL dump were backed up. Active jobs had to finish before the restart. Afterwards, API health, available engines, unchanged settings and the content digests of all user tables were checked. The existing Open Sage defaults for play and analysis remained in place. Activation records are outside Git under `backups/sage-performance-activation-*/`.

#### Patched local fork and 1-ply – November 12, 2026

The local installation used a separately built, non-editable ARM64 wheel from `HendrikReh/bgsage`, commit `2e71beed9c24b5bbc7564c03374d6d588ff24119` (issue #6). Base: `139427d826dd67798226e7d23c003c90315306ba`. The package name and the upstream version `2.0.20260907` were kept; the commit, wheel hash and complete runtime fingerprint distinguished this build from the original PyPI wheel.

Installation: `local-data/open-sage-fork-2e71bee/venv/bin/python`. The `requirements.lock`, `wheels/`, `provenance.json` and `probe-1ply-2ply.json` stored alongside it document and exactly reproduce this local build. The Sage wheel has SHA256 `d836dad115c39d8fc88e49c76500618a1fe421d3dadfb6420736324cfada2597`; the build was intended for the verified macOS 27 ARM64 with Python 3.12. It was installed offline from those wheels with `--require-hashes` and checked with the probe at 1- and 2-ply.

Enabling 1-ply added an optional `one_ply_verified` record to the immutable installation/job snapshot. Old snapshots without this field stay 2-ply and keep their previous form when serialized. The installation check sets the record only after a real 1-ply evaluation with the thread budget respected and identical artifact identity. Each started worker still checks the requested profile and the actual budget; RECORD, model and native hashes and the checks at request and game-block boundaries are retained. A missing or failed 1-ply check leaves only 2-ply available.

Play, analysis, benchmarks and engine matches store the selected depth separately per job or player. Benchmark protocols distinguish 1-ply from 2-ply; existing 2-ply protocols remain unchanged. Migration `0043` only extended the two Sage depth constraints, without changing user settings or data rows. The defaults remained Open Sage with 2-ply.

The previous environment `local-data/open-sage/venv` was kept unchanged for old games and jobs. At the time, switching back was done through "Local Open Sage installation → Verify and save" with the old Python path; new 1-ply defaults first had to be set back to 2-ply. Check and backup artifacts are under `backups/sage-fork-activation-20261112/`.

#### Reused cube strategy and shorter rules startup

As of November 12, 2026. The local fork `HendrikReh/bgsage` (commit `5b146c7d86fa965f2185e3871f3c56df030fd76f`) keeps the native cube strategy per analyzer. It is loaded from the verified weights on the first cube call and stays separate from the checker strategy. Bear-off processing and temporary search state stay bound to the respective call. Cubeful 1-ply converts the candidates serially. In the real checker path, NeonDojo checks that the build declared as serial starts no candidate pool. For earlier builds and for 2-ply, the observed pool limits continued to apply.

At the same time, the shorter rules startup for direct GNUbg binaries was introduced (see [Performance and integrity boundaries](#performance-and-integrity-boundaries)).

The measured wheel (SHA-256 `20695d1835a7af26fcfb8fe25b3ddb094d391157cb70b0b72b68aae6d7dff2dc`) is installed with the corresponding `requirements.lock` under `local-data/open-sage-fork-optimized-20695d1/venv/bin/python`. The runtime fingerprint distinguishes it from the previous fork even though the package version stays the same. The test environment and the raw comparison data are stored locally under `local-data/benchmarks/*-sage-cube-reuse/`.

#### Post-Crawford cube – November 18, 2026

Up to commit `5b146c7`, Open Sage undervalued "no double" for the trailing player after Crawford. In 15 positions from engine duels (3-away or 4-away against 1-away, cube centered), "no double" at 2-ply was 0.058 to 0.184 below "double/take". GNUbg (`hint` and a rollout with 1,296 games) and Open Sage's own rollout evaluate both actions equally there. The recommendation was still "double", but the analysis recorded an error for "no double". The fork fixes this in PR #9: `cl2cf_match` evaluates a cube that the trailing player can still turn as doubled once.

The build from `340fc5346f1938d505f99f22101e059a30e9cfc6` is under `local-data/open-sage-fork-340fc53/` with `src/`, `wheels/`, `requirements.lock`, `provenance.json`, `probe-1ply-2ply.json` (passed) and `venv/`. The Sage wheel has SHA256 `a9a264d1436f613dfdbecc7ec1bb5c624f8f6589ed26e09eaaaddc306bd1c00d`; the runtime fingerprint in NeonDojo was `7c9a021a…`. Analyses that previously ran with `5b146c7` keep their stored values. They must be reanalyzed to obtain corrected post-Crawford cube values.

On November 18, 2026, 101 local matches were reanalyzed with Open Sage 2-ply. All 101 jobs completed. According to the engine snapshot, they ran with `7c9a021a…`; the run took about two minutes. 6,452 cube decisions from the previous analyses (`5b741451…`, build `5b146c7`) were compared, paired by match, game, decision and player:

| Games | Decisions | Different best action | Cube error old − new | Larger error |
| --- | ---: | ---: | ---: | ---: |
| Post-Crawford | 77 | 27 | 1.507 | 0 |
| Other | 6,375 | 0 | 0.026 | 16 |

Only in post-Crawford games did "no double" shift by more than 0.03, and there it did so in all 77 decisions. In the other games the deviations stayed small: for "no double" the median was 0.0003, and for "double/take" the maximum was 0.03. The best action did not change anywhere there. The cause of these residual deviations has not been investigated. Build `340fc53` differs from `5b146c7` not only by the fix. Overall, the cube error dropped from 4.302 to 2.769. The number of cube errors above 0.02 dropped from 68 to 50. For checker decisions, the total error stayed practically the same (14.419 versus 14.422). The previous analyses are still stored.

#### Fork release 2.0.20261119 – November 19, 2026

From November 19, 2026, NeonDojo used the fork release [`v2.0.20261119`](https://github.com/HendrikReh/bgsage/releases/tag/v2.0.20261119) (commit `0dee4f321c0437dc142da2ae68d26f7da3038db1`, model still `stage11`). It was the first fork package with its own version number. Earlier fork builds still reported `2.0.20260907`. The installation is under `local-data/open-sage-fork-2.0.20261119/`. It contains `wheels/`, `requirements.lock`, `provenance.json`, `probe-1ply-2ply.json` (passed) and `venv/`. The official cp312 wheel from the GitHub release with SHA256 `c476a0b6edbc32021a0c7c4a7397ffcd2d869502c04bbf060a2a12b37baec4d9` was used. The digest was checked against the release API. The runtime fingerprint in NeonDojo was `9b3ffc5c…`.

At that time, `SUPPORTED_VERSIONS` and `SUPPORTED_SAGE_PACKAGE_VERSIONS` contained `2.0.20261119` and still `2.0.20260907`, so that stored job and duel snapshots and the `open-sage-fork-340fc53` installation kept working. The upgrade to NeonGammon 3.0.0 reduced both lists to `3.0.0`.

According to the release notes, the results change: at 1- and 2-ply, the cube lifetime in money contact play depends on depth and pip count. In addition, the cubeful 2-ply checker path now searches only the candidates that survive the move filter at full depth. Open Sage returns the remaining candidates with 1-ply values in the same list. NeonDojo does not mix depths. The sidecar therefore discards candidates below the requested depth, as it already did for the cubeless path. The played move is always evaluated at full depth through `force_boards`; if the engine returns it at a shallower depth, the request fails. Play hints and the evaluation of the player's own move need every legal move. For them, NeonDojo requests all legal moves (`all_legal`). For opening 31 at 2-ply, this took about 35 ms instead of 12 ms. New 2-ply analyses therefore show fewer candidates, 5 instead of 16 in the test case. 3- and 4-ply still evaluate all candidates at full depth. This behavior applies unchanged to NeonGammon 3.0.0.

Analyses and duels that ran with `7c9a021a…` keep their stored values. They only receive new values through a new analysis.
