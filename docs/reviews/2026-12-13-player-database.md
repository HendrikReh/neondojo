# NeonDojo Player database review

This review describes the December 13 baseline. See the [Player database reference](../reference/library.md#player-database) for current behavior.

Reviewed on 13 December 2026 starting at `e711bc73` on `main`. The branch advanced to `965a6e4d` during the review. The changes were confined to Study and testing documentation. I checked that the reviewed Players paths stayed unchanged. The baseline measurements used disposable libraries.

**Keep the directory, sticky title, Profile / Stats / Insights tabs, shared report filters, and board inspector.** The most valuable improvement would let a player choose a set of matches, understand what cost them equity, and practise the corresponding decisions without having to reconstruct the selection.

Source references use paths relative to the repository. Desktop filenames without a directory live in `crates/neondojo-desktop/src/workspaces/players/`. Effort estimates describe the likely engineering scope. Small means a localized change, medium spans a view and data flow, and large crosses workspace or backend contracts.

## Implementation status

The findings below describe the original behavior. The two worktrees cover complementary parts of the workflow.

| Area | Changes |
|---|---|
| Directory and navigation | The directory work adds favorites, twelve recent profiles, compact rows, virtual profile search, keyboard entry from search and history with tab, filters, database, page, scroll position and selected group. Rapid search and arrow input are coalesced. |
| Profile and merge | Per-analysis coverage, checker and cube PR and optional opponent, event and source columns make differences easier to interpret. The merge preview includes retained fields and distinct match counts. Confirmation rechecks the preview in the transaction. |
| Performance and export | Checker losses now use one ordered SQL statement. The Profile match list loads on demand. CSV includes all pages in the chosen order, or the active report with its filters and comparison. |
| Shared report controls | A complete displayed analysis can be selected before applying the recent-match limit. The chart allows 5, 10, 25 or 50 points per rolling window. |
| Companion analytics work | The separate analytics change covers match selection through Positions, comparisons, thresholds, report actions, ranking, the inspector and saved training views. Combining the changes requires retaining the rolling window on shared chart series and restoring the analysis filter when recalling a training view. |

Pixel bucketing remains conditional on measuring frame times on a long history. A signed contribution chart and three automatic practice suggestions remain design ideas. The comparison picker uses the searchable directory alongside recent and virtual choices.

## 1. Make filters and actions agree

### High priority · Carry the match selection through Stats and Positions · Large

The report query includes period, independent play, database, format and last N. The PR chart and Recent form start with complete rating history and filter only by date. A report for the last 25 money games in one database can show PR points from match play or another database. The value called career PR is calculated from the period-filtered points. Opponent and score in chart tooltips also depend on which page of Profile matches was last loaded.

**Change.** Use the backend's ordered match selection for both reports and chart data. Apply PR eligibility and analysis profile to that set, and show how many selected matches are rated. Resolve opponent and score by match ID. If the baseline says career, use the full career for that analysis profile. Keep total PR decision-weighted and separate from the loss rate over all analyzed decisions.

**Explore in Positions** carries a display name, database, period, independence and group. It drops the format and recent window. Name resolution can also conflate identical aliases across platforms. Pass the real or virtual profile ID and the original selection criteria. Apply the match limit before filtering for the focused mistake. An explicit scope summary should disclose any broader search.

**Acceptance check.** Use two databases, two formats, two analysis profiles, a shared handle, an assisted match and an unrated match. Compare match IDs across the report, eligible chart points and Positions. Moving to page 2 in Profile must leave the chart unchanged.

Sources · `insight_common.rs:274–297`, `stats.rs:332–344,501–535`, `mod.rs:813–834`, `insights.rs:614–646`, `crates/neondojo-desktop/src/events.rs:24–39`, `backend/src/player_insights/sqlite.rs:41–87`, `backend/src/player_scope/sqlite.rs:41–94`.

### High priority · Make Analyze show its actual targets · Medium

Insights subtracts analyzed matches from the filtered record. Stats subtracts rated history from the record when the chart is empty. The shared action retrieves eligible matches across the entire profile, with additional job exclusions. The user can see “Analyze 3” and get a dialog containing a different number. A dialog still precedes submission.

**Change.** Derive the count and preview from one eligibility query. Offer **In this selection** by default on Stats and Insights, and **Entire profile** as a deliberate alternative. Label coverage separately from work remaining. Explain exclusions such as assisted, already queued, or completed without PR. Discard a pending preview if the selected player or filters change.

Sources · `insights.rs:879–915`, `stats.rs:618–674`, `mod.rs:1227–1275,2596–2598`, `backend/src/databases/browse/sqlite.rs:296–325`.

### High priority · Keep old errors out of a new selection · Medium

Changing the group updates the inspector title before replacing its decisions. The previous list, board and actions can remain usable during loading and after an error. For example, clicking Taking after Opening can briefly offer the previous checker decisions for practice or deck creation.

**Change.** Key results by player, filters and focus. Clear or visibly disable old actions immediately, reject stale replies, and offer Retry on failure. Preserve the board's height while loading. Test a delayed response, an out-of-order response and a failed request.

Sources · `insights.rs:407–434,475–548,2205–2319,2601–2608`.

## 2. Make Insights easier to interpret

| Priority | Observed behavior | Recommendation |
|---|---|---|
| High | Impact moves missing values into Strengths. A named comparison replaces the opponent column while impact still uses actual opponents. | Keep one signed list. Show the benchmark in the heading, place missing values under **Insufficient data**, show zero as neutral and flag small samples visibly. If a separate player is overlaid, keep opponent impact explicitly labeled. |
| High | The score table labels a raw count **Blunder rate**. The inspector uses fixed severity cutoffs, while the report uses configured thresholds. | Rename the column **Blunders**, or show **Blunders / 100** with a denominator. Share the configured classification. Test 3 blunders in 150 decisions and a custom 0.100 blunder threshold with a 0.090 loss. |
| Medium | **By loss rate** sorts by total loss contribution. A rare, very expensive decision and a frequent, moderate mistake answer different questions. | Label the current ordering **By contribution**. Offer **Rate per decision** as a separate sort. Show opportunities, loss rate and contribution on the same row. Keep the existing radar as an optional pattern view. |
| Medium | The inspector docks at a window width of 1,120 px. With a 380 px sidebar, 8 px divider, 32 px inner padding, 390 px inspector and 14 px gap, only about 296 px remain before the analytics pane's own padding. The ranking requires at least 340 px. | Dock based on measured content width. First stack the radar and ranking, then use a collapsible inspector. On narrow windows, show the selected decision beside the triggering row or bring it into view. Test English and German at both sidebar extremes. |

Sources · `insights.rs:1284–1367,1391–1440,1796–1823,2612–2623,2693–2779`, `mod.rs:102–105,3045–3053`, `backend/src/player_insights.rs:420–435`, `backend/src/player_insights/sqlite.rs:849,1015,1127–1128`.

## 3. Performance evidence and next steps

### First change · Search the directory on demand · Medium

Insights fetches up to 20 alphabetical pages of 100 real profiles on creation and reload. It sorts that subset by popularity and merges it with recent and virtual choices. An unvisited player beyond the cap can be missing. The picker also discards alias and platform information. Merging scans the growing choices list for each entry, and rendering repeats that work.

Keep recent and virtual profiles immediately available. Query the existing directory with typed text after a short debounce, return the first 25 results and fetch more by cursor. Key choices by profile ID. Show alias and platform, retain the active selection, and expose lookup failures. The sidebar can reuse the same request handling. Acceptance criteria include zero comparison-page fetches before interaction and finding a player at the end of the alphabet by alias.

| Warm directory operation | Median | Result |
|---|---:|---|
| Default sidebar, count and first page | 25.99 ms | 5,000 profiles, 50 displayed |
| Sidebar, unique full name, count and page | 17.37 ms | 1 matching profile |
| Comparison preload, 20 cursor pages | 186.15 ms | 2,000 choices, player 5,000 absent |
| One cursor page queried by full name | 9.00 ms | Player 5,000 found |

These are different workloads. The last row tests feasibility of a targeted lookup. It does not measure a shipped picker or a speedup in the app.

**Method.** Used the directory SQL templates from `backend/src/player_directory/sqlite.rs:79–150` with the relevant schema tables and indexes plus profile migration v14. In-memory SQLite 3.55.0, Python Unicode lowercase function, one warm-up and five timed repetitions including row fetching. The synthetic dataset contained 5,000 distinct profiles with one alias each, 10,000 two-sided matches and 50,000 games. The unique name selected 1 of 5,000 profiles. Comparison excluded the active real profile. The query plan included profile scans and temporary sorting. No GPUI, Tokio, disk I/O or Rust object construction was timed here.

Sources · `insights.rs:83–84,197–199,330–405,659–678`, `mod.rs:286–291`.

### Next changes to measure

- **Player switching.** Each selection loads details and the Profile match page. The detail pane waits for details, which read full rating history and execute a checker-loss query per qualifying job and side. Render the name and shell immediately. Defer hidden content, coalesce rapid navigation, and batch checker losses while preserving accumulation order. Measure first useful paint and SQL statement counts for a heavily rated profile. Sources · `mod.rs:727–743,2006–2020`, `backend/src/player_directory/sqlite.rs:208,235–281`.
- **Background work.** Both previously opened reports reload when filters change. Each ten-match luck batch fetches the complete Stats report, then copies only luck and Skill vs. luck. A rival's luck can therefore remain stale. Mark hidden reports dirty and refresh the visible report's affected fields, including rival luck. Sources · `mod.rs:1020–1030`, `stats.rs:435–484`, `backend/src/player_insights/sqlite.rs:622–646`.
- **Long charts.** Each trend render clones the points and three rolling series. Share immutable series and repaint the hover marker independently if profiling confirms a frame-time problem. Pixel-bucket the display for dense histories while keeping exact match selection. Sources · `rating_trend.rs:653–669,859–866`.

## 4. Desktop workflow and features

1. **Profile and directory.** Pin My profile and recent players above the results. Move extra virtual profiles into a searchable overflow menu. Use one compact row per engine and depth showing coverage, total, checker and cube PR. Distinguish manual Profile PR. Add optional opponent PR, event and analysis source to the match table. Keep the existing keyboard shortcuts.
2. **Navigation.** Back and Forward remember only player identity. Store the tab, match database, page, scroll anchor and focused group in each history entry. Re-selecting the same row should preserve context. Give the search field Down to enter results and Enter to open. Verify the default selection with both possible response orders when there are no virtual profiles. Sources · `mod.rs:537–604,639–702,712–743`, `summary.rs:20–26`.
3. **Merge safety.** The directory distinguishes names by platform, but merge candidates show name and match count. Show aliases, platform, virtual memberships, distinct combined match count and a preview of retained versus discarded fields. Offer virtual grouping when the intent is combined reporting. Sources · `dialogs.rs:1047–1100,1118–1204`, `backend/src/player_directory/sqlite.rs:312–383`.
4. **Rivals.** Add **Head to head** beside the existing Compare action. Restrict results to matches where the selected players occupied opposing sides. Keep the existing **Compare** for independent player histories. Exclude overlapping virtual memberships from opponent comparisons.
5. **Study.** Let players save a focused view such as “Last 25 match-play games · Taking”. Add previous-25 comparison with analysis coverage for both windows. Connect score situations and cube stages to the existing inspector and practice flow. Show how many errors are practicable out of those found.

## Additional design recommendations

- Offer rolling windows of 5, 10, 25 and 50 matches, independent series controls and explicit small-sample warnings. Provide a way to isolate a consistent engine and depth. Keep the profile-wide PR distinct from a filtered loss rate.
- Lead with signed contribution bars around zero. Allow the inspector to collapse or resize. Make it possible to open one of the three most costly recurring weaknesses directly for practice.
- Export the filtered match list, report or comparison to CSV. Include scope, source and underlying counts. For the match list, preserve the current sort across every page and identify the player side. Show a PR difference only for comparable ratings.

## Implementation measurements

The checker-loss experiment used a disposable in-memory SQLite database with 1,000 job and side pairs and 100 decisions per pair, including ten cube decisions. One warm-up preceded ten timed runs. Median process CPU times for the loss reads were 9.46 ms with the original prepared statement per side, 28.33 ms with a JSON batch and sorting, and 8.84 ms with an ordered SQLite aggregate. All three produced the same total. This isolates the loss reads from job JSON decoding, disk access and GPUI rendering. Concurrent builds made elapsed times too variable to infer an end-to-end speedup.

The ordered aggregate reduces 1,001 statement executions for this example to one. The query still makes an indexed lookup per job and side. Summing by move ID preserves floating-point order and keeps absent checker data distinct from a saved zero.

## Implementation verification

The directory worktree based on `ea9b1832` passed `tools/verify_local.sh --in-place --docs` with 1,342 Rust tests, including 24 Players UI tests. A disposable source copy combining the directory and analytics changes passed release Clippy, 1,344 Rust tests including 25 Players UI tests, documentation tests and the strict handbook checks. Both runs ignored 76 opt-in Rust tests and passed 49 Python tests with nine skipped.

The combined copy retained the shared startup logic and rolling chart controls, restored the analysis filter in saved views and removed a label still used by each standalone worktree. Checks covered both directory reply orders, rating selection before the recent-match limit, exports across pages in both directions and rejection of a stale merge preview.

The packaged desktop app started with an isolated home and a disposable `--main-library`. The Players interaction checks ran in the GPUI harness. Native clipping and frame times remain unmeasured. The test bundle lacked the optional NeonGammon and PureTD assets.

## Baseline verification

- 22 Players GPUI tests passed. The desktop test binary emitted a linker warning about compact unwind metadata.
- 23 relevant backend tests passed and two opt-in library-file measurements were ignored. The separate scoped benchmark reran two of the passing tests.
- On the existing synthetic Stats fixture, fetching the latest 20 of 200 matches took median 137.43 ms with an empty decision index and 13.47 ms with a current index. This measures the debug backend facade on a fixture without moves or analyses. Only the 20 selected matches were indexed.
- No personal library was opened. The handbook screenshots predate the current layout. Native packaged-app interaction, frame times and actual clipping remain unverified. The layout findings are based on GPUI constraints.
- For the proposed Insights layout only, I checked selection, the two match windows and the ranking switch in Playwright. I checked horizontal overflow at 12 viewport widths from 320 to 1,024 px. The example uses fictional data and illustrative decisions. No engine evaluated its sample boards.

### Repeat the existing checks

```sh
cargo test --locked -p neondojo-desktop --lib workspaces::players:: -- --test-threads=1
cargo test --locked -p neondojo --lib -- player_insights:: players_tests:: browse_tests::unrated_ --test-threads=1
NEONDOJO_SQLITE_BENCH=1 cargo test --locked -p neondojo --lib player_insights::sqlite::measurements::phase3_ -- --nocapture --test-threads=1
```
