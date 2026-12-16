# Centered Jacoby offers in Stage 12

**Continue testing with an opt-in profile.** The offer correction matched pinned PureTD on the Stage 12.6 sample and improved the average result under a second referee. The [suite register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md) tracks the next validation. Stage 11R remains the default. The original Stage 12 profile and weights are unchanged.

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

On December 16, 2026, `centered-cube-126-01` compared both choices on all 74 changes. The `stage12_cube_referee` example used TachiAI with the local BGBlitz `v6_192_nf` weights, 1-ply checker and cube decisions, and 1,296 pairs of full games per root. Each pair shares its dice after the root choice. Every ordered pair of first and second rolls occurs once. After a take, the opponent owns the two-cube. Later redoubles are allowed. A pass pays the current cube. An unturned Jacoby game pays a single even on a gammon or backgammon.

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

Use the [Stage 12 developer setup](../neongammon-native.md#developer-setup) and the [pinned PureTD revision](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision). Set `NEONDOJO_NEONGAMMON_ASSETS` and `NEONDOJO_PURETD_HOME` to the verified assets. The referee uses `BGBLITZ_HOME` or `/Applications/BGBlitz`. Use Python with NumPy. Set `ARCHIVE` to the local Stage 12.6 archive and `OUT` to a new ignored experiment directory.

From the NeonDojo checkout, run the focused tests and build both examples.

```sh
export CARGO_TARGET_DIR="$PWD/target"
cargo test --locked --release -p neongammon-engine --example stage12_cash \
  -p neondojo-tachiai --example stage12_cube_referee
cargo build --locked --release -p neongammon-engine --example stage12_cash \
  -p neondojo-tachiai --example stage12_cube_referee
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

The driver checks `cube-test/results.json`, `money-holdout/cases.json`, `money-holdout/decisions.jsonl` and the referee weights. It checks row identity and original picks, then sends only the board and seed to TachiAI. Seed each root with `127000001 + 10000 × game`. Fail the comparison on any missing trial or game exceeding 512 half-moves. Keep `actions.jsonl`, `rollouts.json` and `results.json` local. Finish the reservation with the report.

## Next check

Use independent games with the cube active from the opening. Replay actual cube ownership, scores, rules, eligibility and pre-roll context. Separate responses and owned redoubles. Recheck the three adverse estimates and compare against Stage 11R and original Stage 12. Verify deeper search, bot actions, saved analysis, match play, caps, beavers, non-Jacoby games, races, Snake and bearoffs before considering adoption.
