# NeonDojo · Player database review

13 December 2026 · Native macOS GPUI · Stats and Insights

This review records the baseline at `965a6e4d`. See [the handbook](../reference/library.md#stats-and-insights) for current behavior.

**Recommended first release** — Keep one match selection throughout each workflow, use consistent thresholds and make comparisons explicit. In parallel, remove unnecessary report requests. These changes improve the existing dashboard before any redesign.

**Keep** the shared filters, keyboard tab shortcuts, analysis-profile selector, real and virtual profiles, interactive PR history, sticky decision board and direct links into Analysis and Study. The most useful feature is already there. A player can go from a pattern to a specific decision and practice it.

## 1. Fix the numbers and the actions first

The following findings come from tracing the current code. Effort estimates describe the likely scope of work. Small changes stay within a view or label. Medium changes cross a view and backend contract. Large changes span several workflows.

### High priority · Use one set of matches throughout Stats and Insights · Medium

The backend [filters and then limits](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L41) by profile, eligibility, date, database, format and recent window. [Stats history](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/stats.rs#L332) only checks the date on rating points loaded with the profile. [Recent form](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/stats.rs#L534) uses those points too. A player selecting the last 25 money games can see match-play PRs from other databases. The baseline called career PR also changes when the period changes.

- Return the selected match IDs or scoped rating points from the same backend selection. Intersect that selection with complete, PR-eligible results for the active analysis profile. A window of 25 matches may legitimately contain only 14 rated matches. Show both counts and never backfill older rated matches.
- Keep the existing career comparison explicitly all-time for that analysis profile. Offer **Last 10 vs previous 10 rated** for progress within the selection. With fewer than 20 rated matches, show the available rating and how many more are needed for that comparison. Label a raw PR separately from a signed change.
- Provide opponent and score with the trend series. [Tooltip context](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/mod.rs#L813) currently comes from the paginated profile list, so it can disappear when the user changes pages.

**Check** with two databases, mixed formats, assisted bot games, a virtual profile and more than 50 matches. Every plotted match must belong to the selected set. Changing analysis profiles must update Recent form immediately.

### High priority · Preserve the selection when leaving the report · Medium to large

[Explore in Positions](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L614) transfers a display name, database, eligibility, period and focused category. Its [preset](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/events.rs#L24) has no format or last-N field. The [inspector](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L1212) looks for positive loss, while [Positions](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/positions/decision_search.rs#L339) defaults to the configured minimum error when no minimum is supplied. Results can expand in one direction and shrink in another.

[Analyze unrated](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L880) estimates a local count from matches minus analyzed matches. [The batch dialog](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/mod.rs#L1227) requests eligible IDs across the whole profile. That list can differ in size and membership. This opens a dialog before work starts.

- Pass stable profile identity, filters and a stated loss cutoff. Select the last N matches before applying decision filters. Show the difference between **20 largest** and **all matching decisions**. Keep the specific match, game and decision reference for navigation.
- Derive the button count and batch from the same eligible IDs. Offer **Analyze this selection** and an explicitly separate **Whole profile** action. Distinguish analyzed, rated, waiting and ineligible matches.

**Check** that a match outside the selected 25 cannot enter either action and that a duplicate display name on another platform cannot broaden the result.

### High priority · Use the same error definition everywhere · Small to medium

[Checker themes](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1570) and [Coach’s notes](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1701) substitute every positive loss when the thresholded count is zero. Opponents always use all positive losses. In the single-match XG test, Back checkers had two positive losses and **zero** above threshold. The current fallback would display two. A group can even appear to have fewer errors after a loss crosses the threshold.

- Keep zero. Compute the configured threshold count for both sides in the [backend grouping](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L906). Show errors per 100 checker plays, with the numerator and denominator available. Retain all positive losses separately when calculating total cost.
- The [inspector](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L2612) uses fixed severity boundaries. Reuse the configured classifier used by [Positions](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/positions/decision_grid.rs#L513) and the [report](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L849).
- [Score situations](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1804) labels the raw blunder count as a rate. Rename it **Blunders** or show **Blunders / 100** and the count. For 3 blunders in 60 decisions the rate should be 5.0 per 100.

**Check** zero, a loss exactly at the threshold, custom settings and the same decision in Insights, Positions and Analysis. Preserve missing evaluations as unavailable.

### High priority · Keep comparisons interpretable · Small to medium

[By loss rate](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1392) actually sorts by total category loss. [By impact](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1424) puts missing values and ties under Strengths. [The radar](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insight_charts.rs#L434) connects missing values to the center, visually resembling perfect play. A chosen profile replaces the comparison column, while [Impact](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L1015) still uses pooled opponents and the [top deltas](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L722) still compare with opponents.

- Offer **Contribution**, **Loss rate** and **Impact vs [reference]** as separate sort choices. Contribution answers where the most total loss accumulates. Rate answers which decisions cost most per opportunity. Impact weights the difference from a reference by the player's own decision mix.
- Use one named reference throughout or explicitly label metrics that remain opponent-based. Show both sample sizes and flag mixed sources or depths for either side. Keep missing, tied and small samples distinct. Only zero observed loss with actual decisions merits a zero rate.
- Replace **PR cost** with **Contribution to loss rate**. PR uses eligible unforced checker plays and close cube decisions. The loss rate here includes all analyzed decisions. A reduction in one cannot be advertised as an equivalent PR gain.

**Check** a category with no opponent sample and one where the selected comparison player reverses the relative advantage.

### High priority · Prevent actions on stale decisions · Medium

[Changing focus](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L475) updates the heading and starts a request. Previous hits remain available until success. [Practice and Add to deck](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L2277) use those hits even if the request is pending or fails.

Associate results with player, filters, focus and analysis revision. While updating, preserve layout, mark the old view clearly and disable affected actions. On failure, show a retry in the inspector. Preserve selection by decision reference when it still exists. Do the same for comparison results.

**Check** rapidly switching from Doubling to Taking and forcing a read failure. No action may use a decision from the previous heading.

## 2. Performance priorities

| Order | Change | Why it matters | Check |
|---|---|---|---|
| 1 · Medium | [Load only the visible report](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/mod.rs#L1020). Mark the other tab stale and combine rapid filter changes. | Once both tabs have been opened, a single change can trigger Stats, Insights, comparison and a top-20 read. | Count facade requests. A Stats filter change should request no hidden Insights or comparison report. |
| 2 · Medium | Return updated luck by match ID and update all dependent summaries. | [Every ten matches](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/stats.rs#L461) the UI requests [full Stats](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/sqlite.rs#L622) and copies back only luck and Skill vs. luck. Rival averages and previously opened Insights can remain stale. | Complete 50 pending matches. Avoid five full reports, update rival and Insights coverage, retain Stop and Continue. |
| 3 · Medium | [Search for comparisons on demand](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L349) with database search, recent and virtual choices, platform labels and cursor pagination. | Opening Insights can request 20 pages of 100 names. A player past the first 2,000 can be missing. [Deduplication](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L330) scans the growing list again at render time. | No directory crawl on open. Find player 2,001 by alias and distinguish identical names. |
| 4 · Small to medium | Reuse immutable [PR chart arrays](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/rating_trend.rs#L654), compute form on data or profile changes, format luck tooltips on demand. | Hover changes trigger chart renders. [Stats](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/stats.rs#L1750) clones its report and [formats all luck points](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/stats.rs#L1174) during rendering. | Profile a long history first. Compare allocations and frame times during hover, scrolling and resizing. |
| 5 · Larger, after profiling | Reuse per-match totals for unchanged analysis revisions. Consider storing compact roll counts or preaggregating expensive category groups. | The fixture shows more work in grouped decisions, rates and dice than in finding the selected matches. | Preserve source, scope, threshold and revision changes. Compare read latency, import overhead and library size before adding a persistent index. |

### Measurements

On the target Mac, I used an isolated SQLite library with 50 imports of the repository’s WC2014.xg fixture, each in a separate database. It contained 23,000 positions, 36,900 indexed decisions across both sides and no calculated luck. Times are warm medians of seven sequential facade calls per operation after one warm-up, in a development build. Each row selects the last N matches.

| Matches | Indexed decisions | Stats | Insights | Largest 20 errors |
|---:|---:|---:|---:|---:|
| 1 | 738 | 6.0 ms | 7.1 ms | 3.6 ms |
| 25 | 18,450 | 63.3 ms | 76.7 ms | 19.3 ms |
| 50 | 36,900 | 123.5 ms | 153.3 ms | 31.3 ms |

In a separate [query-plan test](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/measurements.rs#L94) the 50-match all-time selection used indexed per-match decision lookups. The largest individual query was decision grouping, with a temporary grouping tree. The luck query took 0.24 ms on a library with no computed luck. Skill vs. luck and rival updates also require per-match data. The separate [empty-match benchmark](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/backend/src/player_insights/measurements.rs#L380) selected 20 of 200 matches and measured 110.4 ms with the index empty and 7.2 ms with the index current.

These figures isolate backend work. Repeating a fixture limits variation in opponents, categories and dates. The tests omit native rendering, concurrent requests, real-world library diversity and engine calculation. Measure release-build time from a filter click to a usable report and inspector separately before setting latency targets.

## 3. Layout, visualization and workflow

**Shared header.** Keep the player name, tabs and a one-line filter summary visible on both screens. [Stats scrolls the controls away](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/mod.rs#L3034). Keep time period and recent window readily accessible. Collapse the other controls into a Filters popover with removable selections, **Reset** and saved views. Reserve room for loading status to avoid moving the controls. Show selected, analyzed, PR-rated and luck coverage separately.

**Stats should answer “Am I improving?”** Lead with recent weighted PR, change from the preceding comparable sample, win record and coverage. Keep the total trend prominent. Make checker and cube independently selectable with clear weighting. Let a click pin a match and Enter or double-click open it, with an explicit open button. Keep the existing direct-open behavior available if preferred. Place opening rolls with Dice and group luck, skipped rolls and outcomes below performance. Label length rates as medians and rival rates as pooled. Offer **All rivals** after the top 25.

**Insights should answer “What should I practice?”** Lead with a single sortable table of all eight categories. Pair player and reference marks on the same axis. Preserve the radar as an optional pattern view with missing spokes broken. Display decision count, contribution and direction of change. Group checker themes, overlapping coach notes, score situations and cube stages below the ranking. Make the score and cube stage rows selectable. Keep the live board, played/best toggle, practice and deck actions beside the selected group.

**Size the inspector from available width.** The [split](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L2694) starts at 1,120 px of window width. At that width, a [380 px sidebar and 8 px divider](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/mod.rs#L102), 32 px padding, 390 px inspector and 14 px gap leave at most 296 px for analytics. A [theme card](https://github.com/HendrikReh/neondojo/blob/965a6e4dd8c75d3bead04d095281978dbdb958fc/crates/neondojo-desktop/src/workspaces/players/insights.rs#L1544) alone requests 460 px. Use the actual pane width. When space runs out, make the inspector a resizable drawer opened from the selected row, with focus restored on close. Test English and German at 1,120, 1,280, 1,440 and 1,800 px with both sidebar extremes and long comparison names.

**Keyboard workflow.** Extend the PR chart’s arrow-key navigation to the ranked rows and inspector. Up and Down step through groups or errors in the focused list. Space toggles played and best on checker decisions. Enter opens the exact decision. Escape clears focus or closes the drawer. Keep text fields and dialogs exempt.

### Features worth adding next

1. **Previous period and head-to-head.** Let players compare with their previous 25 comparable matches or only the matches actually played against a named rival. Keep full-profile comparison as a distinct choice.
2. **Practice recurring errors.** Prioritize high total cost across several matches, show the decision and match counts, and separate one-off outliers. Offer a varied practice set across games alongside the current largest errors. Reuse Study’s scheduling and avoid counting overlapping coach notes twice.
3. **Saved training views.** Save a filter, comparison and focused group together. Reopen the same selection after practice and compare fresh decisions with the earlier sample. Keep source and depth visible when interpreting progress.

## Implementation follow-up

The [reference guide](../reference/library.md#stats-and-insights) describes the updated controls. The following choices narrow or adapt the proposals above.

- **Comparison search** uses the existing paginated directory in the sidebar. Recent profiles, virtual profiles and the preceding window remain in the comparison menu. The main table labels the reference and the two sample sizes. The radar and quadrant retain their opponent series.
- **Filters** expand in the pinned bar. Head-to-head and follow-up selections can be cleared independently. The analysis action inside a report uses its eligible match IDs. The profile action keeps its library-wide scope.
- **Practice** can take one playable decision per game from the 20 largest positive losses. The inspector reports how many matches appear in that shortlist. This is a bounded sample. A large outlier can still displace lower-cost errors that recur across more matches.
- **Training views** keep one baseline per profile on this Mac. The follow-up measures contribution on matches added since the save. Changes in opponents, decision mix, engine or depth can affect it. It cannot establish how much improvement practice caused.
- **Further measurement** is needed before adding persistent per-match aggregates. The timing table above describes the original implementation. Repeat the workload with diverse opponents and profile the native render before drawing conclusions about end-to-end speed.

## Verification and limits of the original review

Reviewed the native GPUI implementation, backend queries, current handbook and older screenshots. The reviewed player code was unchanged between e711bc73 and 965a6e4d. All 22 player desktop tests and 19 backend checks passed, including the separately enabled query-plan test. The desktop linker warned about the size of the debug unwind section. The packaged app was not exercised. Layout risks come from the current sizing rules. The interactive proposal uses illustrative values and its controls were checked separately. These checks describe the original review. See the [current workflow](../user-guide/library.md#stats-and-insights) for the subsequent changes.
