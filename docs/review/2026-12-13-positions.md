# Positions workspace review

Reviewed on 13 December 2026 against the native GPUI implementation. See the [Positions guide](../reference/library.md#saved-positions-and-searches) for the current controls. This review records the original findings, the changes they prompted and their verification.

## What to fix first

1. **Find the intended occurrence.** Pasting an ID searched the saved collection, ignored the Match ID and used its first result. On the public WC2014 fixture, the opening board had no result before bookmarking. After saving 100 occurrences, five instances of that board had different rolls. Offer library-wide lookup, a choice of occurrence, matching by both IDs and a read-only target for positions outside the library. Keep running competitions excluded.
2. **Preserve visible order.** Similar positions sorted a copy for display. Keyboard navigation and practice used the original order. Use the same ordered occurrences for the view, paging, activation and the practice queue. Return to the originating tab and keep the selected occurrence through refresh.
3. **Make selection predictable.** Preserve checks across pages, show how many are off the page and clear them on a changed search. Explain the 200-row selection and 20-question decision practice limits. Keep an unknown bookmark state distinct from an unsaved position.
4. **Protect self-testing.** Hide played moves, solutions, severity, answer-based ranking, coaching, tags and notes together. Reveal one decision at a time. Preserve explicit study criteria and score context.

## Layout and visualization

Keep the dense table and shared splitter. The original board box was 270 px high in Saved and 264 px in Decisions and Similar, even in a 960 px pane. Fit the board to the pane and available height. Keep primary actions near the board and let long details scroll independently. Limit expanded filters so the table remains usable.

Add sortable dice and proportional loss indicators alongside exact numbers. Show the initial board, played move and best move along with the differences in hitting rolls, blots, blocks, anchors and builders. Keep board facts separate from engine equity. Distinguish imported analysis, local results and missing coverage. Include the actual engine and depth when available.

## Release measurements

One disposable library with the public WC2014.xg fixture, 460 checker decisions and 100 bookmarks. The first 100-decision search took 96.22 ms. The warm facade samples below exclude rendering, import and setup. Similar search included the current match. The explanation measurement covers the computation alone on 81 contrasting checker decisions.

| Operation | Samples | Median | 95th percentile |
| --- | ---: | ---: | ---: |
| 100 checker decisions | 30 | 1.53 ms | 3.21 ms |
| 100 saved positions | 30 | 6.50 ms | 11.71 ms |
| 50 similar positions | 30 | 5.17 ms | 5.94 ms |
| Bookmark status | 30 | 0.014 ms | 0.032 ms |
| Move explanation | 4,050 | 0.040 ms | 0.382 ms |

Cache explanations for the selected decision, separate presentation changes from bookmark reads, retain results during refresh and reuse metadata between pages. Measure first use, repeated browsing and restrictive searches separately at 50,000, 250,000 and one million positions. These small-fixture timings provide no estimate of frame time at that scale.

## Study workflows

- Pin a reference and compare boards side by side, including changed points and differences in dice, cube and score. Explain checker distance separately from match context.
- Use live saved filters as smart collections. Surface recurring mistakes with counts and total equity loss across matches.
- Practice the highlighted decision directly. Connect the position to its review history and shared FSRS schedule. Explore score variants without changing the source.
- Analyze selected checker positions through the existing job system with explicit engine, depth, progress and cancellation.
- Support keyboard browsing, comparison, bookmarking, practice, similar search, pinning and return navigation. Protect text input and modal shortcuts.

## Verification targets

Use disposable libraries and test both UI languages, small windows and 1710 × 1112 and 2560 × 1440 layouts. Exercise duplicate IDs, cube actions, pagination, a slow refresh, empty and missing analysis, and changes of selected player. The initial review ran 30 desktop and seven backend tests. Its interactive proposal used eight public sample decisions. It did not measure native frame times or capture a running native window.

## Implementation

- **Saved positions and decisions.** Keep the table and preview side by side. Give expanded filters at most half the window height. Limit the board height to 46% of the viewport and restore the chosen splitter width when the window grows. Keep the table order stable through paging and selection.
- **Decisions.** Cache the two projected plays, explanation and coaching for the highlighted row. Use the same board geometry for the Changed points overlay and the two-board comparison. Report the longest block, made points, blots, anchors, home builders and opponent hitting rolls out of 36. A home builder here is a spare checker that could reach an unmade home point with one die. This is a geometric count.
- **Similar positions.** Resolve the pasted ID to a page of 20 occurrences. Preserve game and move identity even when both GNUbg IDs repeat. A pasted board without match context disables filters that need that context. Keep the target outside the library until the user explicitly saves a position.
- **Study.** Hide answers across tabs, reveal the highlighted decision and hide it again on navigation. Pin a reference across tabs. Show recent ratings for the shared card, offer cube score variants on eligible cards and let the user edit a separate copy of a stored checker position.
- **Collections and patterns.** Reuse the two saved-search types for live collections. The recurring mistake view uses a single player's database, minimum loss and assistance criteria over all dates. Selecting a pattern opens its underlying decision search.
- **Analysis.** Run checked checker positions with a roll in sequence using the chosen engine and depth. Stop at the first failure. The insert transaction reports whether the batch created a job so cancellation leaves pre-existing work running.

## Scale measurements

The opt-in release benchmark repeats the public WC2014.xg checker positions in one disposable match at three sizes. A standard opening is the target. Other occurrences in the same match are eligible. The restricted search also requires the same unordered roll, score and cube. This deliberately measures the cost of large groups of tied boards. It does not predict performance on a mixed library with rare positions.

The first version used the existing pip bands. The next version first tried the Position ID index. When 50 eligible occurrences all have distance zero in UUID order, the result is complete. Otherwise the pip-band search still ranks candidates. The final version also keeps the 50 ranked IDs on the outside of the match lookup and reuses the prepared statement. On SQLite 3.51.3 this removed a full scan of the match index on positions.

Each cell gives the first call and median of five subsequent calls in milliseconds. Database construction and rendering are excluded. The first call can reuse cached data and concurrent builds affected these timings. Compare the size trend across the runs.

| Positions | Operation | Pip bands | Exact lookup added | Final |
| ---: | --- | ---: | ---: | ---: |
| 50,000 | Occurrence picker | 0.420 / 0.429 | 0.462 / 0.098 | 0.149 / 0.030 |
| 50,000 | Similar | 17.26 / 292.63 | 12.64 / 11.74 | 2.96 / 0.486 |
| 50,000 | Similar with filters | 126.47 / 234.90 | 70.23 / 16.06 | 1.45 / 0.963 |
| 250,000 | Occurrence picker | 1.32 / 0.151 | 0.339 / 0.050 | 0.396 / 0.066 |
| 250,000 | Similar | 1,056.88 / 474.58 | 27.46 / 26.89 | 0.846 / 0.468 |
| 250,000 | Similar with filters | 865.40 / 701.43 | 55.88 / 73.33 | 2.46 / 1.20 |
| 1,000,000 | Occurrence picker | 0.526 / 0.078 | 0.397 / 0.176 | 0.367 / 0.051 |
| 1,000,000 | Similar | 1,542.81 / 1,566.78 | 103.41 / 185.79 | 0.798 / 0.466 |
| 1,000,000 | Similar with filters | 1,519.91 / 2,151.77 | 382.71 / 235.66 | 2.75 / 1.03 |

To reproduce from the checkout root, run the following command.

```sh
cargo test --locked --release -p neondojo --lib positions_scale_benchmark -- --ignored --nocapture
```

## Verification results

- The in-place workspace check passed formatting and release Clippy. It ran 1,343 Rust tests successfully and ignored 77. The documentation test step passed. Of 58 Python tests, 49 passed and nine were skipped. The scale benchmark above ran separately.
- All 36 Positions tests passed. Headless GPUI covered 1100 × 760 and 2560 × 1440 windows in German and 1710 × 1112 in English. The editor test now waits for the saved preview before opening a variant. It passed ten consecutive release runs.
- The strict handbook build and site checks passed for 26 pages and 36 screenshot references. The macOS package passed its engine file check and started with an isolated, disposable library.
- Screen capture and Accessibility access were unavailable. Live window inspection, native frame timings and measurements on a varied million-position library remain open.
