# Match database review

Reviewed on 13 December 2026 at 965a6e4d. This is the original assessment and implementation roadmap. See the [library reference](../reference/library.md) for current behavior.

## What to preserve

Keep the native GPUI table, keyboard navigation, smart collections, sortable columns, cross-page checkboxes, position occurrences, background jobs and resizable inspector. Match identity governs actions. Occurrence identity governs navigation. The December 12 handbook images predate several of these controls.

## Safety and interaction

1. **P0.** “Select unanalyzed copies” can select analyzed or annotated copies. Name the operation “Keep best copy”, identify the keeper and show selected copies before deletion. Retain confirmation.
2. **P0.** The header subtracts analyzed matches from total matches. Queued and running jobs, paused sessions and unfinished competitions make that count unreliable. Share one eligibility rule across the count and submission, and explicitly scope filtered analysis.
3. **P0.** Focusing a row and filtering to zero matches evaluates a subtraction from zero in checked builds. Restore by match and occurrence identity and clear missing focus and shift anchors.
4. **P1.** Changing page size should preserve drafts. Make hidden selections inspectable, explain disabled actions and keep the table stable as jobs update.
5. **P2.** Base filter and table layouts on actual center pane width. Add a row context menu for common actions.

## Performance findings

Exploratory in-memory SQLite runs used reconstructed query shapes, ASCII data, 10,000 synthetic matches, 2,000 match annotations and 1,000 queued jobs. The figures below are median query and fetch times in milliseconds, excluding the facade, GPUI, SGF parsing and disk access. They are directional measurements and should be rechecked in the packaged app.

| Operation | Baseline | Experiment |
|---|---:|---:|
| First 50 matches, newest first | 0.63 | — |
| Exact tag count, 100 matches | 2,031 | 0.46 |
| Comment count, 2,000 matches | 4,934 | 1.26 |
| Analysis status sort with total | 276 | 129 |
| Read 100 match summaries | 3.44 | 1.09 |
| Text search with total, 130 matches | 20.5 | — |

The annotation plan ran a correlated scan for each candidate match. Select matching note owners once per predicate, including game, move and position owners. A second fixture added 50 game notes, 33 move notes and 14 position notes. Both queries agreed on the ordered 143 tag matches, 2,046 comment matches and 131 combined matches. Different notes on the same match may satisfy different filters.

Resolve analysis for totals only when a filter needs it. Keep the stable sort key and missing values last. Batch metadata reads and allow cancellation during bulk work. Debounce inspector requests by about 120 ms, cache by revision and expose failures. Consider maintaining a separate summary only if profiling still warrants it.

## Layout and visualization

The default columns occupy 1,346 logical pixels. Sidebar, inspector, padding and splitters bring the total to 1,926. A 1,440-pixel window leaves 860 pixels for the table. Use a compact header, combined import control, drag feedback, wider search, collapsible collections with coverage bars, pinned identity columns and saved Review and Organize layouts. Keep details available through the inspector.

Keep exact PR values, mark overrides, emphasize winners, distinguish warnings from partial coverage and show running progress. Offer signed luck and configurable PR emphasis. Pair game score progression with Crawford markers, coverage, analysis provenance, checker and cube loss, and navigation to the largest mistakes. Never infer unavailable evaluations or report a whole-match statistic for partial coverage.

## Delivery sequence

1. Correctness and speed. Address the P0 findings, SQL plans, batch loading and draft isolation.
2. Layout and interaction. Add saved layouts, adaptive columns, compact commands and selection visibility.
3. Inspector. Show game results, analysis source and mistake navigation with lazy loading.
4. Study. Add profile-relative matches, PR and results, a review queue, filtered analysis, richer smart collections and deck creation.
5. Insights. Compare selected matches and show on-demand coverage, opponent distribution and trends. Preserve comparable cohorts and separate imported results from calculated ratings.

## Implementation and measurements

The implemented workflow is documented in the [library reference](../reference/library.md#review-workflow). The GPUI grid retains its virtualized rows and the user's existing layout. New review state is durable in schema v18. Presentation settings remain local to the Mac. **Keep best copy** replaces the selection with the other copies on the current duplicate page. Review the selection before deleting.

The release-mode regression test exercises the production count builder for an analysis-status sort. Its disposable library contains 10,000 synthetic matches and 2,000 match annotations. The race tag occurs in 100 annotations and the comment fragment occurs in all 2,000. These are single query executions on the development Mac, excluding statement preparation, match-page fetch and rendering.

| Filter | Matching rows | Full scan steps | Elapsed |
|---|---:|---:|---:|
| Race tag | 100 | 1,999 | 0.59 ms |
| Comment | 2,000 | 1,999 | 1.77 ms |
| Both | 100 | 3,998 | 0.74 ms |

The plans show a list subquery for each note predicate, with an annotation scan and indexed owner lookups. The count omits analysis selection when only the sort needs analysis. The test checks the result set size and a bound on scan steps. Cache warming and other workloads can affect timings. Reproduce the larger fixture from the checkout root with the following command.

```sh
NEONDOJO_SQLITE_BENCH=1 cargo test --release --locked -p neondojo --lib annotation_counts_scan_notes_once -- --nocapture
```

## Verification

Exercise empty results, duplicate groups with valuable copies, hidden selections, source revisions, incomplete analysis, warnings, engine restrictions, active jobs and both sides of real and virtual players. Check narrow and wide Mac windows in German and English. Use disposable libraries and inspect plans and work counts in addition to timings.
