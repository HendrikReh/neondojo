# Centered Jacoby offers in Stage 12

> **Retired in NeonDojo 3.0.0.** Stage 12 and its `tools/neongammon` scripts were removed. Run the commands on this page from a checkout of [`v2.12.0`](https://github.com/HendrikReh/neondojo/tree/v2.12.0).

**Keep the correction opt-in at 1 ply.** A [whole-game confirmation](#independent-confirmation) gained 4.21 points per 1,000 games against an equal mix of Stage 11R and original Stage 12. The estimate against original Stage 12 alone remains uncertain. [Deeper checks](#independent-rollouts-and-deeper-cube-decisions) found identical actions and equities from 2 through 4 ply. Stage 11R remains the default. The [suite register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md) tracks the evidence.

## Which decision changes?

The [Stage 12.6 experiment](stage126.md#independent-check-of-the-centered-offer-rule) froze a rule before generating 512 further games. On an ordinary contact root with a centered cube worth one, at full-strength 1-ply in uncapped Jacoby money play without beavers, double if the receiver is expected to pass. Change only a no-double. Retain the original take or pass and all raw equity estimates. At equal take and pass equities the receiver takes.

The `stage12_cash` replay loads the same pinned 5L-Wide export through Stage 12 and PureTD's Rust search at native 0-ply. Each game contributes one pre-roll position with two **hypothetical** cube states, centered at one and owned by the player at two. Play is from the doubler's view in units of the current cube. The source games did not use the cube. The tool verifies all baseline actions against the archive before scheduling any rollouts.

| Comparison | Centered offers | Owned controls |
| --- | ---: | ---: |
| Positions | 512 | 512 |
| Original Stage 12 offers differing from native PureTD | 74 | 0 |
| Candidate offers differing from native PureTD | 0 | 0 |
| Take or pass disagreements | 0 | 0 |

The [Stage 12 money evaluator](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs) passes the scalar outputs to the [general cube decision](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/cube.rs). It offers only if the smaller of double/take and double/pass exceeds no-double. The [PureTD adapter](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs) enables bounded leaf values. All 74 missed offers had no-double above +1 and a predicted pass. Another 28 values were below −1. Clamping centered no-double to [−1, +1] for comparison brought the largest difference below 0.00000036. Double/take differed by less than 0.000001 and double/pass was always one.

At no-double = 1 and double/take > 1, clamping alone still leaves Stage 12 playing on. [Native PureTD](https://github.com/HendrikReh/puretd/blob/1ee867cde9af5d30f75632e0949490af08ed47b3/rust/puretd-search/src/expectimax/types.rs) doubles on a predicted pass. Keep the distinction between action and equity explicit. The [analysis comparison](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs) prefers no-double on equality. A play correction must also address that tie in recommendations without inventing extra equity or changing the receiver's choice.

## Independent rollout results

On December 16, 2026, `centered-cube-126-01` compared both choices on all 74 changes. The `stage12_cube_referee` example used an independent evaluator with locally licensed weights, 1-ply checker and cube decisions, and 1,296 pairs of full games per root. Each pair shares its dice after the root choice. Every ordered pair of first and second rolls occurs once. After a take, the opponent owns the two-cube. Later redoubles are allowed. A pass pays the current cube. An unturned Jacoby game pays a single even on a gammon or backgammon.

The receiver minimizes the two **mean** double equities. Thus the change in PR at a changed offer is `500 × (mean no-double − min(mean double/take, 1))`. The 438 agreements each contribute zero. This estimates a difference between policies. Absolute PR requires grading additional choices.

| Sample | Cash minus original Stage 12 offer PR | Paired 95% interval |
| --- | ---: | ---: |
| All 512 offers | −2.7496 | [−3.9711, −1.6856] |
| Only the 74 changes | −19.0242 | [−25.9846, −12.5748] |

All 74 mean double/take equities exceeded one. Cash improved 43 estimates, tied 28 and worsened three. The largest estimated cost was 6.17 mEq. The intervals use 10,000 paired game bootstrap draws with seed 122, conditional on the referee and observed branch means. The independent referee reuses the Stage 12.6 positions. It gives no estimate of the rule's frequency with live cube ownership or of superiority over Stage 11R.

## Replay recorded Jacoby sessions

Use the recorded-session test in `backend/src/engines/replay/recorded_cube.rs` to check the same rule through NeonDojo's SGF importer and engine adapter. The test removes the dice from each eligible checker event to recover the decision before rolling. It counts an explicit double once, including a double followed by a drop. After a take the original doubler rolls with an opponent-owned cube. The test separates responses, resignations, races and specialist routes. It probes centered cubes worth one and owned cubes worth two. It counts higher owned cubes separately.

The local `recorded-centered-cube-126` audit kept two sources separate.

- The archived play sessions reproduced their saved event IDs. No eligible recorded decision triggered the correction. Use these sessions for replay checks only. Keep unfinished games out of completed-game statistics.
- Replaying all 512 GNUbg histories from `centered-cube-126-02` through the same importer reproduced 6,689 centered decisions and 4,467 owned controls at two. All 40 changes occurred at played doubles. The correction matched pinned PureTD at every centered decision, with no change to any owned offer or response. This includes the overlapping roots removed for the separate paired PR analysis.

Build `stage12_cash` as shown below. Provide one JSON object per line on standard input with `sgf` containing the session text, `beavers` set to false and `uncapped` set to true. Verify these rules from the original session settings before supplying them. Neither a zero match length nor a missing beaver flag establishes them. The test rejects non-Jacoby games, setup nodes and custom cube caps. The optional `catalog_sha256` checks the saved event stream. Hash one line per event with game number, move number, kind, player, Position ID and Match ID, separated by single spaces and terminated by LF.

```sh
export NEONDOJO_STAGE12_CASH="$CARGO_TARGET_DIR/release/examples/stage12_cash"
cargo test --locked --release -p neondojo --lib \
  engines::replay::recorded_cube::recorded_stage12_offers \
  -- --exact --ignored --nocapture < "$VERIFIED_SESSIONS_JSONL"
```

The test prints aggregate counts. Keep session data, catalogs and local audit scripts in ignored `local-data/`. Never use private records for training or pool these checks with independent strength measurements.

## Compare bot play with saved analysis

Select [`stage12-cash`](../neongammon-native.md#experimental-stage-12) for new profiles. The native adapter applies the rule only to a direct 1-ply offer. When the rule changes an action, it records the raw no-double and double/take values in `jacoby_cash` and bounds no-double at the +1 pass value. This lets play, review and practice recommend double/pass while charging zero loss for either choice. Older evaluations without the marker keep their usual preference for waiting on a tie. A pending double still uses the original take and pass equities.

Use the pinned assets from the developer setup below. The first test compares the original and corrected profiles on an affected offer from generated game 444 at 1 through 4 ply. The second runs the bot on each pre-roll decision and response, serializes and reloads the game analysis, and compares the recommendations. Supply the verified sessions described above. For a single game, the optional `expected_cash_turns` array checks the exact zero-based checker turns where the offer changes.

```sh
cargo test --locked --release -p neondojo --lib \
  engines::neongammon::tests::cash_agrees_across_play_and_analysis_at_each_depth \
  -- --exact --ignored
NEONDOJO_NEONGAMMON_MODEL=stage12-cash \
  cargo test --locked --release -p neondojo --lib \
  play::neongammon::cash_replay::cash_matches_saved_analysis \
  -- --exact --ignored --nocapture < "$VERIFIED_SESSIONS_JSONL"
```

Run `centered-cube-126-04` found no disagreements in 13,919 offer decisions and 674 replies across the same 512 games. All 40 changes occurred at the expected turns. Ten separate test prefixes replaced the affected double/take with a roll and stopped after the checker move. Each recommended double/pass and scored waiting at zero loss. The archived sessions also agreed. On game 444, both paths matched original Stage 12 at depths 2 through 4. This verifies one deeper position. Keep the replays separate from strength measurements.

## Reproduce the comparison

Use the [Stage 12 developer setup](https://github.com/HendrikReh/neondojo/blob/v2.12.0/docs/neongammon-native.md#developer-setup) and the [pinned PureTD revision](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision). Set `NEONDOJO_NEONGAMMON_ASSETS` and `NEONDOJO_PURETD_HOME` to the verified assets. Use the same licensed referee assets as the archived run. Use Python with NumPy. Set `ARCHIVE` to the local Stage 12.6 archive and `OUT` to a new ignored experiment directory.

From the NeonDojo checkout, run the focused tests and build both examples.

```sh
export CARGO_TARGET_DIR="$PWD/target"
cargo test --locked --release --example stage12_cash --example stage12_cube_referee
cargo build --locked --release --example stage12_cash --example stage12_cube_referee
python3 -m unittest tools/test_stage12_centered.py
```

To verify the saved run with Python and NumPy alone, point `OUT` at the archived `centered-cube-126-01/study` directory. This reads the original actions and paired rollout means, checks the hashes and recalculates both estimates and intervals.

```sh
python3 tools/neongammon/stage12_centered.py "$ARCHIVE" "$OUT" --audit
```

Check the [shared Mac reservation](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md#reserve-the-mac) and reuse the completed run when inputs match. After reserving a new run, invoke the `stage12_centered.py` driver with a new output directory.

```sh
python3 tools/neongammon/stage12_centered.py "$ARCHIVE" \
  "$CARGO_TARGET_DIR/release/examples" "$OUT" --workers 4
```

The driver checks `cube-test/results.json`, `money-holdout/cases.json`, `money-holdout/decisions.jsonl` and the referee weights. It checks row identity and original picks, then sends only the board and seed to the referee. Seed each root with `127000001 + 10000 × game`. Fail the comparison on any missing trial or game exceeding 512 half-moves. Keep `actions.jsonl`, `rollouts.json` and `results.json` local. Finish the reservation with the report.

## Games with live doubling

On December 16, 2026, `centered-cube-126-02` tested the frozen offer rule in 512 new GNUbg self-play games with the cube active from the opening. The players used native cubeful 1-ply for both checker and cube decisions. Money play used Jacoby without beavers, no cap and no automatic doubles. Neither Stage 12 nor the rollout referee selected the game moves.

The replay checked the starting board, dice, legal moves, side on roll, cube value and owner on each of 21,162 turns. Opening rolls and the 6,731 turns on which the opponent owned the cube were ineligible. A take transferred ownership and doubled the value before the checker play. A pass ended the game before a roll. The games contained 364 first takes and 148 first passes, then 74 takes and 88 passes on redoubles. The histories are engine self-play. They give no evidence about the distribution of offers in human games.

### What counted

There were 6,689 centered offer opportunities in ordinary contact (Stage 11R slots 1–16). Before evaluating policies the study excluded 2,400 whose root or any legal successor overlapped an earlier board in either orientation. Since a cube decision precedes the roll, we checked all 21 possible rolls, including for passes. The exclusion set contained 14,473,134 board identities from the [prior studies](stage126.md#independent-checks). The complete history of parent training is unavailable.

The primary sample retained **4,289 opportunities from 474 games**, including 3,865 holds, 301 takes and 123 passes. The denominator counts occurrences, including repeats, forced checker plays and agreements. It contains 4,106 distinct board identities after orientation normalization. The other 38 games had no retained decision. Keep the entire 512-game stream, including its successors, outside training and model selection.

### Standalone and pinned PureTD

We used the standalone `puretd_rs.RustEngine` with its default leaf handling at native 0-ply and the same cubeful money export. On all 4,289 cases its three raw equities agreed with Stage 12 at NeonGammon 1-ply. The offer rule made the difference. Stage 12 played on with no-double above +1 and a predicted pass on 40 turns in 40 games. GNUbg doubled on every one of them, receiving 30 passes and ten takes. Stage 11R also doubled on all 40.

- The correction matched the standalone and pinned PureTD actions on all 4,289 decisions, and on all 6,689 before overlap filtering. The separate standalone replay also matched the pilot's 512 centered and 512 owned actions after correction.
- The rule preserved all 6,908 owned offers and all 674 actual responses. On the 4,933 owned ordinary contact controls, the unmodified Stage 12 actions also agreed with standalone PureTD. The pinned probe checks the 4,467 owned two-cubes in this group.
- The 2,297 decisions outside ordinary contact retained the original actions by construction. The sample contained no Snake slot. This does not certify the other contexts for deployment.

### Independent cubeful rollouts

The independent referee played 1,296 pairs of full games on each of the 134 disagreements across the four offer policies, with the [pilot settings](#independent-rollout-results). We compared the two branch means before selecting the receiver's best response. The remaining 4,155 agreements contribute zero. The primary result uses **173,664 pairs** and all 4,289 decisions.

| Comparison | Signed difference in offer PR | 95% interval |
| --- | ---: | ---: |
| Corrected minus original Stage 12 | −0.429 | [−0.607, −0.265] |
| Corrected minus Stage 11R | −0.292 | [−0.468, −0.124] |
| Corrected minus standalone PureTD | 0 | All choices identical |

Negative favors the correction. The intervals resample games with replacement 10,000 times using seed 122, conditional on the rollout means. The headline comparison averages over this history distribution. It does not estimate overall player PR, game win rate or how the history distribution would change if the new policy played both sides.

Of the 40 changes, 36 improved, one tied and three scored worse. The two rollout means that favored a take still favored doubling over playing on. The correction never changes the response. The three adverse estimates were +16.20, +20.83 and +23.92 mEq of current-cube equity loss.

### Regression checks

The three earlier adverse pilot positions received ten additional blocks of 1,296 pairs each. In the original order by game index the new costs were −10.11, +0.93 and −1.85 mEq. The blocks stayed separate from the primary comparison.

The follow-up `centered-cube-126-03` used 20 fresh blocks per adverse live case, or 25,920 paired games each. The 95% intervals below resample blocks 20,000 times with seed 12603. These cases were selected because the first estimates were unfavorable. The new results describe these roots only. They never replace scores in the primary estimate.

| Initial cost in mEq | Repeat cost in mEq | Exploratory 95% interval |
| ---: | ---: | ---: |
| +16.20 | −14.31 | [−22.80, −5.32] |
| +20.83 | −3.97 | [−12.73, +3.90] |
| +23.92 | +14.70 | [−7.25, +36.34] |

Retain the last position as an unresolved regression. Its mean no-double value was 1.0147, double/take 1.0366 and double/pass 1.0. A rollout includes later cube decisions. The static network's bound on the unturned leaf does not constrain the mean payoff of the whole game.

### Why the rule stays experimental

On the 40 changed positions the unmodified Stage 12 bot offered on zero at 1-ply, 38 at 2-ply and 37 at 3-ply. Standalone PureTD offered on all 40 at native 0-, 1- and 2-ply. These deeper checks describe a sample selected at 1-ply. They cannot establish a benefit from changing deeper searches.

The Stage 12 bot and the recommendation inferred from the three equities agreed before the correction. A bot-only change would leave **40 inconsistent recommendations** at 1-ply. Bounding no-double to +1 still produces 40 ties under the [original analysis comparison](https://github.com/HendrikReh/neondojo/blob/cb8ff39d2c6f5d8c36d6bb2f219c7461477f8cee/backend/src/match_analysis.rs#L336-L358). The opt-in profile resolves these ties for both play and analysis. The whole-game results below cover uncapped Jacoby money games without beavers. Keep other rules, Snake, races and bearoffs as separate controls before considering adoption.

### Reproduce the live study

Use Python 3.12 or later with NumPy and standalone `puretd_rs`, the pinned assets above and GNUbg with embedded Python. Set `ARCHIVES` to NeonDojo's ignored `local-data` directory, which holds the 12.5 and 12.6 archives and `centered-cube-126-01`. The two live-study archives are `centered-cube-126-02` and `centered-cube-126-03`. Keep them outside version control.

To audit the primary result without running any engines, check the stored games, decision identities, hashes, seeds, trial counts and intervals.

```sh
python3 tools/neongammon/stage12_live_cube.py audit "$ARCHIVES/centered-cube-126-02" "$ARCHIVES"
```

For a new reproduction first reserve the Mac. Use a fresh ignored directory as `DATA`. Copy the frozen `examples` directory from the live study into it. This supplies the original 12.5 legal generator, 12.6 bot and both pilot binaries. The run used GNUbg 1.08.003 with seed 12620161216, 512 consecutive game indices from zero and the standard non-double opening. The generator logs no dice on a pass. The original source snapshots precede formatting and are retained with the game manifest.

```sh
for step in generate freeze policies review summarize audit; do
  python3 tools/neongammon/stage12_live_cube.py "$step" "$DATA" "$ARCHIVES" || exit 1
done
```

The live referee seed starts at 260000001 and advances by 10,000 per disagreement in game and turn order. The earlier pilot repeats start at 900000001 with the same stride per block. The separate sensitivity run starts at 1200000001. The archived `depth_check.py` and `depth-probe/` in 02 contain the supplemental diagnostic. The separate repeat script, block means and checksums are in 03. Finish the reservation with the decision and the local report.

## Whole-game strength and deeper search

Run `centered-cube-126-05` compared new games played from the opening under `stage12-cash` and `stage12`. Both sides used the versioned app adapter with full-strength checker and cube decisions. The cube was live under uncapped Jacoby rules without beavers. Each comparison kept the same opponent, seat and sequence of dice. Both profiles took each seat. Every checker move had to be legal. A game with no correction had to reproduce the complete action and board history.

The measure is **additional points per 1,000 money games**. Positive favors the correction. The primary comparison gives equal weight to the two 1-ply opponents. The 95% intervals resample paired dice streams 10,000 times within each opponent group, keeping the seats together. A 2-ply opponent and a control with both sides at 2 ply are separate checks. These are fresh dice streams. Openings can recur, and the complete parent training corpus is unavailable.

| Opponent | Pairs | Offers changed | Points gained | Gain per 1,000 games | 95% interval |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stage 11R at 1 ply | 8,192 | 437 | 49 | +5.98 | −2.81 to +14.77 |
| Stage 12 at 1 ply | 8,192 | 332 | 30 | +3.66 | −1.59 to +9.40 |
| Both 1-ply opponents | 16,384 | 769 | 79 | +4.82 | −0.31 to +10.01 |
| Stage 12 at 2 ply | 512 | 18 | 7 | +13.67 | −11.72 to +41.02 |

The first result is inconclusive. The 2-ply control produced identical trajectories in all 32 pairs. The correction only runs at 1 ply.

### Independent confirmation

After the first interval crossed zero, we fixed a single larger test, `centered-cube-126-06`. It used the same executable, opponents, rules and paired analysis with new streams of dice. The results below stand alone.

| Opponent | Pairs | Offers changed | Points gained | Gain per 1,000 games | 95% interval |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stage 11R at 1 ply | 32,768 | 1,605 | 218 | +6.65 | +2.38 to +10.96 |
| Stage 12 at 1 ply | 32,768 | 1,288 | 58 | +1.77 | −1.59 to +5.16 |
| Equally weighted | 65,536 | 2,893 | 276 | **+4.21** | **+1.56 to +6.99** |

The correction improved average points against this mix. The gain against original Stage 12 alone remains uncertain. Stage 11R took 286 of the newly offered doubles. Original Stage 12 passed every one. Scores improved in 406 pairs and worsened in 525. The other 64,605 tied. The size of the wins outweighed the more frequent losses.

### Independent rollouts and deeper cube decisions

The first half of each primary seed range supplied 64 ordinary centered offers sampled without regard to the 1-ply recommendation. The other half supplied 64 offers where the action changed. Each group includes 32 positions per opponent with at most one position per dice stream. We rejected overlaps with 19,872,424 prior position identities and earlier selections, including legal successors on all 21 rolls and both orientations.

The independent referee played 1,296 pairs of full games per position at 1 ply. The estimated value of offering is the smaller of mean double/take and one. On the 64 **changed** positions, doubling gained **82.22 mEq** per offer over waiting, with 95% interval +63.51 to +101.55. It improved 54 estimates, tied two and lost eight. The interval resamples roots within opponent groups and conditions on the rollout means. In the separate unselected group, just one of 64 offers changed, giving an estimated gain of 1.13 mEq per offer across that group. The selected estimate does not describe the average game.

| Search | Doubles on unselected offers | Doubles on affected offers | Differences between profiles on new offers |
| --- | ---: | ---: | ---: |
| 1 ply | 10/64 | 64/64 | 65/128 |
| 2 ply | 10/64 | 58/64 | 0/128 |
| 3 ply | 11/64 | 58/64 | 0/128 |
| 4 ply | 4/12 | 12/12 | 0/24 |

The table shows `stage12-cash`. At 4 ply we used the first 12 interleaved positions in each frozen group. The three earlier regression positions were additional controls. The corrected profile offered on all three at every depth. Its bot and analysis recommendations agreed throughout. From 2 through 4 ply, both profiles returned identical actions and equities. The evidence supports keeping the correction confined to 1 ply. There is no measured gain from switching profiles at greater depth.

### Cross-family and deeper opponents

Run `centered-cube-126-07` used 39,040 fresh dice streams for **78,080 pairs** (156,160 games). The two profiles stayed at 1 ply on checker and cube decisions. Each opponent used the listed depth for both. The independent opponent was the same evaluator used for the earlier rollouts. Here it played full money games, making its own doubles, takes and passes. The score comes from the game payout.

| Opponent | Pairs | New doubles | Takes | Points gained | Gain per 1,000 games | 95% interval |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Independent opponent at 1 ply | 65,536 | 3,762 | 616 | +553 | **+8.44** | **+5.51 to +11.38** |
| Independent opponent at 2 ply | 8,192 | 422 | 61 | +88 | +10.74 | +2.20 to +19.65 |
| Stage 12 at 2 ply | 4,096 | 209 | 1 | −19 | −4.64 | −16.11 to +6.84 |
| Independent opponent at 3 ply | 256 | 12 | 0 | +6 | +23.44 | −11.72 to +78.12 |

**The 1-ply correction gained points against the independent 1-ply opponent**, the primary comparison. Its passes contributed 361 points and its takes 192. Intervals use 10,000 paired resamples of whole dice streams within each opponent group, with seed 12607. The secondary comparison weighted the two 2-ply opponents equally and gave **+3.05 points per 1,000 games (−4.15 to +10.25)**. At 3 ply, the final score changed in just four pairs. These deeper results remain inconclusive.

Against 2-ply Stage 12 the corrected profile won 19 more games and earned 19 fewer points. Stage 12 passed 208 of the 209 extra doubles. Cashing recovered 72 points across 19 avoided losses and cost 91 points across 57 games where waiting earned more than one point. Another 132 passes earned the same point either way. The single take also tied. This sample is eight times larger than the earlier 512 pairs and uses separate dice. Keep the results separate.

The runner reused an opponent decision only for identical inputs within one pair. Replaying 610 candidate games with a fresh cache reproduced every history. All 73,675 pairs without a correction matched. The updated runner also reproduced eight archived control pairs from 05, excluded from these totals. A second scoring script verified the seat signs, payouts and totals.

Keep `stage12-cash` opt-in. The gain against the independent opponent supports the existing rule in the tested money games. Preserve the 1-ply eligibility conditions, the deeper search policy and the Stage 11R default.

### Does the correction cash too early?

**Cashing was better on average in this development sample.** The earlier comparison measured points over whole games. A larger win after waiting in one game could reflect the dice. In `centered-cube-126-08` we returned to the moment of the offer and replayed the same decision on new dice.

We played 2,048 new pairs against original Stage 12 at 2 ply. Of 90 additional doubles, the opponent passed 88. We selected 64 of these positions without consulting the game payouts, 32 per half of the seed range. Each came from a different stream. We screened each board and every legal successor across 21 rolls in both orientations against the earlier exclusion sets, 162,898 recorded boards and their successors, and the other selected positions. Twelve candidates overlapped the recorded boards or their successors. Some earlier game histories survive only as digests and samples. We cannot exclude every recurrence.

The immediate double secured **one point** in every selected position. We forced a wait on this turn only, then resumed `stage12-cash` at 1 ply. A second continuation followed original Stage 12 at 1 ply on the same dice. Both faced the same 2-ply checker and cube opponent. Each position supplied two blocks of 36 equally likely first rolls including doubles, with independent dice afterward. The 95% intervals resample all 64 positions 10,000 times, preserving all rolls within each position.

| Continuation | Points per offer relative to cashing | 95% interval |
| --- | ---: | ---: |
| Wait once, then resume the correction | −0.0688 | −0.1155 to −0.0241 |
| Continue with original Stage 12 | −0.1172 | −0.1695 to −0.0640 |

In the 4,608 single-turn delays, the roller gained 1,148 points in 724 plays, lost 1,465 in 399 and tied in 3,485. **Waiting improved more scores than it reduced, but cost 317 points overall.** Results by the first accepted double show where the losses came from. The players could not know these events at the decision.

| After waiting | Plays | Extra points won | Points given up | Net |
| --- | ---: | ---: | ---: | ---: |
| No one accepted a double | 3,555 | 0 | 140 | −140 |
| The opponent accepted the roller’s later double | 980 | 1,101 | 1,141 | −40 |
| The roller accepted the opponent’s double | 73 | 47 | 184 | −137 |

The two blocks lost 108 and 209 points. The correction acted again later in 2,122 plays. Resuming it after the forced wait gained 0.0484 points per offer (0.0200 to 0.0775) over continuing with original Stage 12. A proposed 2-ply check would have deferred only twice in 64 positions. Both averaged exactly one point after waiting. This is too little evidence to recommend the extra search.

The independent 1-ply referee played 1,296 pairs per position. Its offer value was the smaller of one and mean double/take. The referee preferred taking in five positions. Waiting averaged −0.0804 points relative to offering (−0.0983 to −0.0633). The interval reflects variation across positions conditional on the rollout means.

Waiting led in 19 positions overall and in both blocks at ten. Just two of those ten also favored waiting in the independent rollouts. Each of the two tied the immediate cash in 70 of 72 plays. We kept both for fresh repeats and excluded the development sample from training and qualification.

### Rechecking the two apparent exceptions

Run `centered-cube-126-09` kept the boards and policies fixed and used fresh dice. The two positions were chosen after seeing the first results. We excluded all earlier trials. Each position supplied 36 independent batches of 72 plays per policy. The 97.5% intervals resample complete batches 10,000 times with seed 12609, allowing for two comparisons at a combined 95% level.

| Position in selection order | Higher / tied / lower payout after waiting | Wait once minus cash per offer | 97.5% interval |
| --- | ---: | ---: | ---: |
| 32 | 62 / 2,504 / 26 | −0.0131 | −0.0316 to +0.0046 |
| 57 | 131 / 2,368 / 93 | −0.0359 | −0.0660 to −0.0062 |

Neither apparent gain repeated. Position 32 remains uncertain. Position 57 favored cashing. The independent referee also favored cashing at both positions, by 0.0075 and 0.0370 points respectively in 46,656 fresh paired rollouts per position. Keep the 1-ply correction unchanged. These selected cases cannot establish its playing strength over complete games.

### Reproduce the paired games

Use the pinned assets from the developer setup and Python 3.13 or later with NumPy. Set `ARCHIVES` as for the live study. Preserve the earlier split manifests, legal-move probe and referee binary under `centered-cube-126-02`. Run from the checkout root with the verified NeonGammon and PureTD assets in the environment. Use a fresh ignored directory, write the plan and [reserve the Mac](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md#reserve-the-mac) first.

```sh
cargo test --locked --release -p neondojo --lib cash_strength --no-run
```

Set `RUNNER` to the test executable printed by Cargo. The ignored test accepts one job on standard input. The Python driver runs it in batches and verifies the executable digest before reusing completed games.

```sh
for step in games freeze review audit; do
  python3 tools/neongammon/stage12_strength.py "$step" "$DATA" "$ARCHIVES" "$RUNNER" || exit 1
done
```

To audit the separate confirmation, use an absolute `ARCHIVES` path. Run the launcher from its own directory so it imports the frozen 05 driver first. It checks the original driver and executable hashes, then audits the frozen shards. The two confirmation groups use 16,384 streams each, starting at 1260600000 and 1260620000. The game generator uses the locked Rust `StdRng` and rerolls tied opening dice.

```sh
SRC="$PWD/tools/neongammon"
OLD="$ARCHIVES/centered-cube-126-05/sources"
(
  cd "$ARCHIVES/centered-cube-126-06" || exit 1
  PYTHONPATH="$OLD:$SRC" python3 confirm.py "$OLD/runner"
)
```

The driver stores game scores, action and checker history digests, pre-roll samples and the first changed offer for each pair. The audit checks seed and seat coverage, terminal payouts, action changes, source digests, rollout seeds and depth coverage. Keep the data and all legal successors out of training. Finish the reservation with the decision and the local report.

### Reproduce the opponent comparison

For `centered-cube-126-07`, build the test executable as above. Use a separate `DATA` directory with a reserved plan. The runner needs the same licensed weights and bearoff data as the referee in `$ARCHIVES/centered-cube-126-02/review.json`. The runner and the referee must use the same installation.

```sh
python3 tools/neongammon/stage12_opponents.py games "$DATA" "$ARCHIVES" "$RUNNER"
python3 tools/neongammon/stage12_opponents.py audit "$DATA" "$ARCHIVES" "$RUNNER"
```

The four stream ranges start at 1260700000, 1260740000, 1260750000 and 1260760000 in the order shown in the [opponent table](#cross-family-and-deeper-opponents). The independent opponent plays at 1 ply and 2 ply, followed by Stage 12 at 2 ply and the independent opponent at 3 ply. The driver locks the plan, study scripts, executable, opponent files, ranges and bootstrap seed in `inputs.json` before play. It hashes the completed game files in `shards.json` before scoring. For an existing archive, run only `audit` with its original runner and scripts. This rechecks the inputs, recomputes all scores and intervals from disk and compares them with `results.json`.

### Reproduce the timing study

Use the test executable built above with the verified NeonGammon and PureTD assets. Keep the 12.5 and 12.6 exclusion manifests, the live histories and tools from 02, and the 05–07 game archives under `ARCHIVES`. The timing driver uses these archives to check for repeated positions. It also checks the independent referee against the installation recorded in 02.

For a new run, reserve the Mac with a separate plan in an ignored `DATA` directory. Run from the checkout root with NumPy and Python 3.13 or later.

```sh
python3 tools/neongammon/stage12_timing.py games "$DATA" "$ARCHIVES" "$RUNNER"
python3 tools/neongammon/stage12_timing.py audit "$DATA" "$ARCHIVES" "$RUNNER"
```

The driver locks the input digests before play. The 1,024 development streams start at 1260800000. Within each half of the seed range, it selects up to 32 eligible offers in order of the SHA-256 digest of `seed/seat`. It allows one position per stream. It stops if either half supplies fewer than 16 positions. `selection.json` records the positions and `roots.json` locks the file before the new rolls.

For position index `i` starting at zero, the 72 continuations use seeds starting at `1260810000 + 100 × i`. The referee seed is `1700000001 + 10000 × i`. The driver locks the game and continuation file digests before scoring. To check a completed run, use only `audit` with its frozen driver and runner. It reconstructs the selection, checks every continuation and recalculates the intervals. Keep the development games, both board orientations and legal successors out of training and future qualification.

For the separate case repeats, keep the 08 and 09 archives together. The 09 launcher uses the frozen 08 runner and drivers. It interleaves positions 32 and 57 in selection order with fresh continuation seeds starting at 1260900000 and referee seeds starting at 1750000001. From the checkout root, with an absolute `ARCHIVES` path, verify the recorded batches and results.

```sh
PYTHONPATH="$PWD/tools/neongammon" python3 -B "$ARCHIVES/centered-cube-126-09/repeat.py" audit "$ARCHIVES"
```
