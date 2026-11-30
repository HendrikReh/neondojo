# Track A measurement report — 20d155ec

Measured on 29 November 2026 against **20d155ec87f87984a2dd525b43ce39526a6d5cb8**, the same source baseline for React and GPUI. This is an executed, qualified Track A run, not evidence for changing the [current client decision](gpui-client-retirement.md). [Evaluation checklist](desktop-client-evaluation.md).

Later runs verified [A2 history navigation](#a2-follow-up-on-29-november-2026), [A3 scrolling through 318 checker rows](#a3-long-game-move-history), [A4 Library column resizing](#a4-library-column-resizing), [A5 practice history](#a5-practice-history-hover-comparison) and the [A6 Analysis board splitter](#a6-analysis-board-splitter). The [wide A6 timing](#a6-wide-window-splitter-timing) repeated the full 320–1200 px drag after the splitter fix. The original measurements below describe the baseline.

## Result and limits

Both clients' measured scrolling, chart resizing and archived-board splitter interactions generally stayed near the 60 Hz refresh interval. No accepted active sample recorded a callback gap of 25 ms or more. The run found functional differences that prevent a complete performance comparison: native next-decision navigation opens Move notes at the first unrated cube event, native Library columns support click-to-widen rather than drag, and the native practice chart has fewer plotted points and no hover details.

The cold-open medians were **416.5 ms GPUI** and **938.7 ms React**. These are observations under different machine load and presentation defaults, not a measured intrinsic speedup. Browser trials ran amid substantial unrelated compilation/engine activity. One-minute load averages reached approximately 179 during A2 on a 14-core machine; later native chart trials were near 3. Do not infer relative CPU efficiency or a performance winner from this run.

## Reproduction and controls

- Machine: Mac mini, Apple M4 Pro, 14 CPU / 20 GPU cores, 64 GiB RAM; macOS 27.0.1 (26A434). Display 3840 × 2160, 60 Hz; content viewport **1440 × 900 logical pixels**, scale 1. Chart trials resize to 1760 × 900 and back. Native GPUI screenshots capture content; the macOS Anki compositor capture confirms an outer frame of **1440 × 932** (32 px title bar). Browser measurements use a 1440 × 900 viewport; browser outer-frame dimensions were not retained.
- Database: **`neondojo_e2e_eval_20d155ec_tracka`**, isolated on local PostgreSQL port 54329. No primary library writes or resets. PostgreSQL memory is excluded from both process groups. Engines and analysis jobs remain idle during measurement.
- Fixture: `backend/tests/fixtures/WC2014.xg`, 10 games and 460 checker positions; 100 additional copies of `analysis-game1.sgf` with varied names/dates. Total **101 matches, 1,260 checker positions, 23 player profiles, 21 rated players, 30 completed similar-practice summaries**. Rating snapshots and practice summaries are explicitly synthetic valid backend records, not engine benchmark results. Atlas Track A has 100 rating-history points; each Evaluation Player has five matches.
- Anki: imported `diagram.apkg`, deck **Parity external**, one HTML/media card. Question text “Parity diagram question”; packaged one-pixel PNG. React verified image decode at natural width 1. This is a minimal media workload, not a large/rich deck.
- Profile: saved **Standard**, ID `20e7108c-7ec9-4847-8eb8-3d73d3e3122f`, English; active analysis engine GNUbg, no new analysis requested. WC2014 candidates are the imported XG result, not synthetic native ratings. BGBlitz archives present for both builds. GNUbg executable `/Users/hendrik/.local/bin/gnubg`, version **1.08.003 20261117**. Native footer confirms GNUbg connected and NeonGammon unavailable; no NeonGammon work is involved.
- Builds: `./tools/build_local_desktop.sh` produced the release bundle; production Vite and release server built at the baseline. Browser version endpoint confirmed the full SHA; Chrome **158.0.8127.37**, headed private profile, isolated URL **http://127.0.0.1:18886**. The regular port-8787 service was left running and untouched.
- One benchmark client runtime at a time. Browser uses its dedicated backend; native uses its existing in-process runtime/facade. Browser and native runtimes are restarted for each A1 sample. Filesystem/PostgreSQL caches are warm, so “cold” means fresh runtime, not cold disk/database.
- Presentation defaults differ despite the shared saved profile: native Graphite Dark / Initial board, browser Light / Arrows. A1 uses Forest; A6 explicitly uses archived themes. These differences are retained in screenshots and limit controlled rendering comparisons.

Match **`8ebc12e8-6947-4e55-9926-f97335970d6b`** is selected by Library query `WC2014`, all databases, no player/date restriction. A1 opens game 1's first 6–2 checker decision at score 0–0. Other analysis trials use **game 8, score 5–5**, starting checker UUID **`411d0c93-f6e4-419d-86ca-0f0ab6692411`**, GNU board ID `4HPwATDgc/ABMA`, Douglas to move 5–2. Imported best candidate `24/22 13/8`, equity +0.005. Full game/ply/UUID mappings are retained in `positions.json`. Browser A2 records all 50 row labels: checker plies 2–47 plus Double/Take/Double/Take in chronological order. Native A2 starts at the same first checker and stops before reaching that full sequence. Game 8 has **83 checker positions and 87 interleaved native history rows**, including four cube events.

A4 starts with empty query and all 101 matches, page size 50 in both clients; sorts White and filters `Evaluation Player 01` to five results. A5 selects the real profile **Atlas Track A**, no search restriction, GNUbg 1-ply synthetic rating series; Study uses all seeded practice history, no selected-player restriction.

## Measurements

Each warm scenario has one excluded warm-up and three retained runs. Values below are **medians of the three per-run statistics**, not percentiles of pooled data. CPU percentages use one core as 100%.

| Scenario | GPUI | React | Interpretation |
| --- | --- | --- | --- |
| A1 fresh-runtime Library → painted Analysis | **416.5 ms**; runs 583.8 / 416.5 / 222.2 | **938.7 ms**; runs 930.5 / 939.9 / 938.7 | First candidate ready plus rendered frame; host load/defaults differ |
| A2 fifty next decisions | **Blocked**, not a valid fifty-decision measurement | p50 **16.7 ms**, p95 **17.5 ms**, main-thread CPU **39.3%** | Native stops at first cube event after checker ply 23; browser uses interleaved row controls |
| A3 game-8 history scrolling | p50 **16.67 ms**, p95 **16.70 ms**, main CPU **24.6%** | p50 **16.7 ms**, p95 **16.8 ms**, renderer main CPU **2.0%** | Native 6 s boundary-reversing scroll; React 4 s frame-driven full-range traversal; not identical gesture cadence |
| A4 Library column resize | **Continuous drag unavailable** | p95 **17.5 ms**, main CPU **13.4%** | Native handle increases width on click |
| A4 White sort → ready/paint | **35.9 ms** | **160.0 ms** | Same dataset/page size, host and readiness methods differ |
| A4 filter → ready/paint | **34.4 ms** from Search click | **389.3 ms** from text fill, including debounce | Text entry is outside native timer; do not compare as backend-query latency |
| A5 player trend resize + pointer sweep | p95 **16.80 ms**, main CPU **31.4%** | p95 **17.6 ms**, main CPU **4.2%** | Same 100-point series; native frame-driven resize/sweep ~4 s, browser sequential resize/sweep ~8 s |
| A5 practice chart resize + pointer sweep | p95 **16.84 ms**, main CPU **22.2%** | p95 **17.4 ms**, main CPU **2.7%** | Native 20 points/no hover details; browser 25 points/hover; not feature-equivalent |
| A6 BG Earth board splitter drag | p95 **16.70 ms**, main CPU **26.0%** | p95 **17.2 ms**, main CPU **10.8%** | Requested 320 → 1200 → 320 width, ~4 s; viewport clamps apply, so this is not a verified 1200 px board case |

For A3, `1000 / p95(frame interval)` is about **59.9 GPUI / 59.5 React FPS**. Worst recorded interval across the three accepted runs gives a callback FPS floor about **59.4 / 56.5**. These are callback-derived rates, not measured compositor presentation FPS. Browser scroll offsets prove 0 → 3506 → 0. Native offset changes and boundary reversal prove scrolling, but the timed sample ends 384 px below the top after repeated traversals. A separate endpoint check verifies **0 → −4130 → 0** and captures the bottom of the native list. Native A3 retains checker ply 23 after dismissing the A2 interruption; React begins at the starting checker. Selection does not change during either scroll. This baseline used a 460-position match spanning ten games. The [long-game follow-up](#a3-long-game-move-history) used one game with 318 rows.

A6 geometry was checked separately at 1440 and **2560 × 900**. React's reported board width clamps to **750 px** at 1440 and reaches **1200 px** at 2560. Native board-canvas widths were **300 → 1143 px** and **300 → 1180 px**, respectively; the native pane adds 20 px of padding, so the wide case reaches the requested **320 → 1200** pane widths. At 1440, native enlargement pushes the inspector/candidates outside the visible window, confirmed in the screenshot, whereas React reserves inspector space.

Supplemental React wide-window timing with **BG Quantum** active is excluded: the first post-warm-up trial recorded 485 callbacks in about 4.04 seconds, including 243 zero-length intervals, indicating duplicate collection. The remaining two trials do not meet the three-valid-run requirement. The equivalent repeated native timing probe stalled in its observation/control harness before producing frame samples; it was stopped and excluded. The successful geometry checks are not substitutes for three valid paired wide timing runs. Default A6 results above remain qualified by the width clamps.

### Archived themes

Timing is tile selection → rendered Settings preview. React waits for image decode plus two animation frames; native uses the existing GPUI click helper's frame renders. Apply/save and dialog navigation are outside the timing. All archives were already discovered and previews warmed; this is **not first ZIP extraction/decode** latency. Native RSS is its app process; browser RSS sums its owned private browser processes. Deltas are net sampled changes, not allocation peaks or proof of zero retained GPU resources.

| Theme | GPUI preview ms | React preview ms | GPUI net RSS Δ MiB | React net RSS Δ MiB |
| --- | --- | --- | --- | --- |
| BG Earth | 17.4 | 79.9 | 0.0 | +1.56 |
| BG Moon | 17.3 | 69.7 | 0.0 | +4.00 |
| BG Poseidon | 17.2 | 66.2 | 0.0 | +0.27 |
| BG Quantum | 16.9 | 74.5 | 0.0 | +0.64 |

### Idle resources

Three independent 60-second observations per state, 61 samples at 1 Hz. The idle harness suspends command polling; browser animation sampling is disabled. Analysis runs visit Library, Analysis, Players and Study before settling on Analysis; Anki runs use a fresh runtime visiting Home/Study only. Therefore Anki and Analysis footprints also reflect different loaded workspace histories.

| Client/state | Avg CPU % | Mean physical footprint MiB | Device GPU % | Mean host load (1 min) |
| --- | --- | --- | --- | --- |
| GPUI analysis | 0.30 | 234.3 | 0.39 | 3.1 |
| React analysis | 0.46 | 465.7 | 0.33 | 131.4 |
| GPUI anki | 0.38 | 122.5 | 0.30 | 3.0 |
| React anki | 0.33 | 319.5 | 1.70 | 77.9 |

These entries are medians of the three 60-second means; individual samples:

- **React analysis** — 0.46% CPU / 465.7 MiB / 0.33% device GPU; 0.24% CPU / 458.5 MiB / 0.00% device GPU; 4.36% CPU / 514.9 MiB / 0.93% device GPU.
- **React anki** — 0.61% CPU / 349.6 MiB / 1.70% device GPU; 0.33% CPU / 319.5 MiB / 2.05% device GPU; 0.26% CPU / 318.9 MiB / 1.31% device GPU.
- **GPUI analysis** — 0.38% CPU / 236.7 MiB / 0.00% device GPU; 0.30% CPU / 234.3 MiB / 0.49% device GPU; 0.26% CPU / 234.3 MiB / 0.39% device GPU.
- **GPUI anki** — 0.38% CPU / 143.9 MiB / 0.30% device GPU; 0.31% CPU / 122.5 MiB / 0.36% device GPU; 0.38% CPU / 122.5 MiB / 0.00% device GPU.

Native Anki footprint settles during the first observation: app-only footprint falls from about 233 MiB initially to about 95 MiB after one minute; all three WebKit helpers stay included. Treat the first sample as containing cache/resource settling rather than proof of a stable allocation plateau.

GPU samples are the **whole device's IORegistry utilization**, including unrelated applications. Per-process GPU utilization, Metal/Compositor presentation drops and Allocations peak/live-object analysis were **not obtained**. Physical footprint is Darwin `ri_phys_footprint`, not RSS or JS heap. Browser includes its private browser, tab renderers, GPU/network/storage helpers and the isolated backend. Native Anki includes the app and the three newly spawned launchd-parented WebKit GPU, WebContent and Networking helpers, identified by before/after process snapshots. Existing WebKit processes belonging to other apps are excluded. A7 is partial for per-app GPU attribution.

## Bottlenecks and owning paths

1. **Native navigation has a functional stop before a rendering limit.** At game 8's first cube offer (event 24, Double), `AnalysisWorkspace::step_move` in `crates/neondojo-desktop/src/workspaces/analysis/mod.rs` falls back to `open_move_notes_for` when the interleaved cube action has no review ID. The resulting Move notes modal captures subsequent Down keys. Last checker UUID is `d29d186a-e4f2-4bad-a1e2-bbb4d72be1ae`, board `ZpsBMiRwZ8YBRA`. Fifty dispatched keys are **not** fifty visited decisions; all native A2 frame samples are excluded. React's cube-action row handler can expose an unrated cube event in Analysis without that modal. This report does not change the behavior.
2. **Native Library resize has a smaller interaction contract.** `crates/neondojo-desktop/src/workspaces/library/table.rs` attaches `on_click`/`adjust_width` to `library-resize-*`, with no pointer-drag handler. An automated pointer drag is therefore not a meaningful parity timing. Sorting/filtering use the existing facade and return the expected 101/5 result counts.
3. **React cold open fans out to several endpoints.** In the first retained sample, request elapsed times included engines about 449 ms, configuration availability 281 ms, review decisions 314 ms, move assessments 263 ms and selected-position analysis result 211 ms. Requests overlap; do not sum them. These are HTTP elapsed durations under contention, not SQL execution times or evidence that a query needs an index. No `EXPLAIN` or database optimization was performed.
4. **React stepping does more main-thread work than scrolling.** Median A2 metrics include roughly 387 ms script, 75 ms style and 25 ms layout over a 2.44 s trial; CDP dispatch itself contributes substantial task time. In contrast, the validated full-range scroll has zero measured layout/style duration. The separate Chrome trace identifies `ProxyMain::BeginMainFrame` about 86.5 ms across 240 frames, hit testing 16.9 ms and pre-paint 12.0 ms. These are nested inclusive durations and must not be summed as exclusive CPU. No >25 ms callback gap was observed.
5. **Native practice history offers less interaction.** `render_loss_trend_chart` in `crates/neondojo-desktop/src/workspaces/study/history.rs` takes the latest 20 summaries and paints a static canvas. The browser's default chart shows 25 with hover detail. Preserve this workload distinction when interpreting A5 CPU and frame figures. The native Players trend does expose a selected/hovered-point detail.

**Native Time Profiler:** a separate 12-second capture around a 10-second scroll retained 3,094 running-thread samples, 2,556 on the main thread, at nominal 1 ms sampling. Of the main samples, 1,370 (53.6%) include Taffy/layout work and 565 (22.1%) include text shaping/layout; these inclusive categories overlap. Leading leaf sites are GPUI `BoundsTree::insert` (219 samples) and Taffy flexbox layout (202). The observer/frame harness appears in 120 inclusive samples, so this is an instrumented workload. This points to layout, text and hit-bound maintenance as candidates for a targeted profile before attempting native scroll optimization. It does not establish GPU saturation or an exclusive 53.6% layout CPU cost. `native-profile-samples.xml` and `native-bottlenecks.json` retain the symbolicated evidence.

## Evidence and verification

Local, gitignored evidence is in **`local-data/reviews/desktop-eval-20d155ec/`**. `summary.json` retains every accepted run statistic, `manifest.json` identifies accepted/excluded inputs, and `harness/` contains the fixture seed scripts, process sampler, browser runner, native example and the small observer patch. Raw CPU timestamps from early browser Analysis idle samples require the Apple Silicon Mach timebase conversion **125/3 ns per tick**; the summary applies it. Later records explicitly declare normalized nanoseconds.

The native probe is an **optimized release, live macOS GPUI AppShell**, with test-support observation enabled. It runs the actual board renderer and existing in-process backend; it is not a test that only finds a `BoardView`. Temporary observers expose loading/selection/row counts and use frame callbacks; pointer/key events go through the existing window event handling. The observer build differs from the production bundle by this instrumentation, so its overhead is part of the measurement. The production bundle was built successfully before adding observers. No permanent application behavior change is part of this report.

Paired browser/native screenshots cover Analysis, player trend, practice history, archived-board views and the Anki card. The native Anki evidence includes a macOS compositor capture because GPUI render-to-image omits the separate WKWebView surface; that capture confirms the actual question is visible. Native A2's Move notes interruption is separately captured. Some native test-helper attempts failed because an element ID was not observed, and an early theme attempt clicked a partially clipped tile. Those are harness failures, not production crashes or valid timings. Both supplemental wide-window timing groups are excluded: React has a duplicate-callback trial, and the native probe stalled. Accepted theme trials scroll targets fully into view. Initial browser wheel trials that moved only 36 px, the initial Forest splitter trial, all warm-ups and all native A2 timings are excluded.

Build verification: native release bundle, optimized release probe, release backend and production Vite build succeeded. The temporary source instrumentation is archived locally and removed from the final source diff. Documentation paths and `git diff --check` are checked after recording results. Full Rust/React regression suites were not rerun for this documentation-only final change.

## Follow-up backlog from this run

1. **P1 (resolved in the [A2 follow-up](#a2-follow-up-on-29-november-2026)):** Keep next-decision navigation inside Analysis for imported/unrated cube events; regression must traverse the recorded game-8 checker/cube sequence without opening a notes modal.
2. **P2 (resolved in the [A4 follow-up](#a4-library-column-resizing)):** Implement continuous Library column dragging using the existing column-width state, and retain keyboard/click access.
3. **P2 (resolved in the [A6 splitter follow-up](#a6-analysis-board-splitter)):** Preserve inspector and candidate access when enlarging the native Analysis board at the default window size.
4. **P2 (resolved in the [A5 hover comparison](#a5-practice-history-hover-comparison)):** Align the loaded practice rounds and their hover values with React.
5. **Measurement follow-up:** rerun clients interleaved on a quiet host with matching appearance/preview mode and identical input cadence; measure actual presented frames/per-app GPU and allocation peaks. The [paired wide-window timing](#a6-wide-window-splitter-timing) is complete. The [318-row history run](#a3-long-game-move-history) completed the single-game stress case. Do not use this run alone to reopen the client choice.


## A2 follow-up on 29 November 2026

Both clients completed all 50 history actions at `f249e6fa66b437b64ff6e58eb280d90c9af6c0bb`. The failure reproduced on the preceding main revision `c604c24a`. Pressing Down after checker ply 23 opened Move notes for event 24 and left the history cursor on ply 23.

**Cause and fix.** All four played cube events have imported 4-ply eXtreme Gammon reviews with zero equity loss. The original report called the first Double unrated because GPUI’s default errors-only page omitted it. React’s `openCubeAction` looks up the recorded move ID through the review-decisions endpoint. GPUI now keeps the recorded move ID selected while `BackendFacade::list_review_decisions` looks for the same move in the selected analysis and game, across both players and all severities. Both interfaces reach `review_decisions::load_review`. The recorded identity comes from `move_catalog::StoredMove`. The saved `ReviewDecision.review_position` drives the existing board. An unavailable review leaves the history row navigable, and a late response cannot move the cursor back to an earlier action.

**Replay.** The isolated Track A database, WC2014 match UUID, Standard profile, English locale and 1440 × 900 logical viewport are as recorded above. Library search was `WC2014`, with no player or date restriction. Game 8 started at 5–5, checker ply 1, UUID `411d0c93-f6e4-419d-86ca-0f0ab6692411`. Both clients used all history rows and the automatic imported analysis. Source events 2–51 comprise checker plies 2–47 and these four interleaved cube actions.

| Source event | Player | Action | Recorded move UUID |
| --- | --- | --- | --- |
| 24 | Akiko Yazawa | Double | `09a6a640-a440-496d-8404-e756f2076db1` |
| 25 | Douglas Mayfield | Take | `8ff5e178-1e01-421d-9fd4-5f01e55a7b0b` |
| 47 | Douglas Mayfield | Double | `7740be36-6030-4732-acf8-88e157d830d3` |
| 48 | Akiko Yazawa | Take | `a067f0f7-10f4-4709-bc3c-8fa8ca2e34f7` |

On the final revision the native Next move button visited all 50 expected occurrence IDs in source order. The four cube actions each opened their matching saved review. Clicking the first Double after returning to checker ply 23 reopened the same review with the list filters intact. In Chrome the paced replay checked the current-row attribute after every click. Both ended on Douglas Mayfield’s checker ply 47, `13/12* 12/9`, UUID `bba125ab-22a9-4970-a183-994a06148b50`. The first Double and the settled ply-47 board and candidates were captured in both clients. A headless desktop regression also covers moving forward and backward when a review is absent from workspace state, without opening a dialog.

The table pairs the foreground GPUI rerun with the previously recorded Chrome runs on the same revision, `f249e6fa`, and isolated database. Both clients used a 1440 × 900 logical viewport at 60 Hz. Each row excludes one warm-up and reports the median of three per-run statistics.

| Client | Frame p50 | Frame p95 | Main-thread CPU | Callback gaps ≥25 ms across three runs | Elapsed per run |
| --- | ---: | ---: | ---: | ---: | --- |
| GPUI | 16.67 ms | 16.69 ms | 16.3% | 0 | 1013 / 1010 / 1000 ms |
| React | 16.70 ms | 17.60 ms | 58.5% | 0 | 1710 / 1705 / 1688 ms |

macOS confirmed the GPUI probe was frontmost before each accepted run. GPUI reported an active window at all 61 callbacks per run. Each run visited the 50 expected checker and cube occurrence IDs in order and ended at checker ply 47 with candidates loaded. The longest of the 180 measured callback intervals was 21.31 ms. An earlier replay had an inactive window throughout and was excluded.

Chrome used row clicks with a 16 ms pause and waited for final candidates inside its timer. GPUI dispatched one Down per callback for 50 callbacks, observed 10 more intervals, then verified final candidates outside its timer. One-minute host load ranged from 38.8 to 41.8 for Chrome and 4.0 to 4.7 for GPUI. These differences limit direct comparison of elapsed time and CPU. The gap counts describe display callbacks. Compositor drops were unmeasured.

Both clients kept the Cube list scoped to inaccuracies across all games and both players while showing each selected zero-loss review. GPUI now shows “Not evaluated” only after a history lookup confirms a missing review. The desktop library suite passed all 150 tests. Desktop Clippy, workspace formatting, the production web build and the macOS app bundle build passed. The final checker board used GPUI’s Initial view and React’s Arrows view, as in the original baseline. The final evidence is in `local-data/reviews/desktop-a2-f249e6fa/`. It includes `foreground-gpui.json`, `fixed-a2-react.json`, `timing-summary.json`, source-move mappings, screenshots and the observer patch.

### A2 merge verification

The native replay was repeated after integrating main at `6e56b721`. The release probe used a disposable copy of the Track A database and verified all 50 source events in WC2014 game 8, including the four cube actions, through checker ply 47. The branch before the final corrections reproduced a wrong return to the checker after stepping backward onto the second Take. The corrected replay returned to the checker linked to that event. Switching the Cube list back to Inaccuracies preserved a cached cube review selected through the history. This replay verified the controls and occurrence IDs. The timing table above describes the earlier paired run.

## A4 Library column resizing

On `287850ee0c381fb500e150f8cbdbf64fbe2d20bb`, both clients resized White continuously without changing the active sort during the drag. The isolated Track A fixture contained 101 matches. Both clients started in English with the Standard profile, all databases, no search or player filter, 50 rows on page one, and a 1440 × 900 logical viewport.

The original baseline had a click-to-widen header. By this revision, the Library used the GPUI DataTable divider introduced in `2c6ca7eb`. Its column-width event updates the existing Library preferences. The remaining keyboard gap was in the **Columns** picker. After widening White by click, Shift-Tab and Space left the width at 200 px. The picker button and its localized width controls now participate in keyboard focus. The same sequence restores 180 px, and Tab followed by Enter widens the column to 200 px. The isolated native settings file retained that final width.

| Client | White width during drag (logical px) | Callback p50 | Callback p95 | Main-thread CPU | Gaps ≥25 ms | Elapsed per run |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| GPUI | 180 → 280 → 180 | 16.67 ms | 16.69 ms | 27.6% | 0 | 2003 / 2014 / 2008 ms |
| React | 140 → 240 → 140 | 16.70 ms | 17.60 ms | 11.9% | 0 | 4063 / 4048 / 4029 ms |

One warm-up was excluded per client. Callback and CPU values are medians of three per-run statistics. On the 60 Hz display GPUI sent one pointer move per callback. Its window was active for all 121 callbacks per run. The observer saw 60 distinct White widths and checked the header and first-row cell’s left edge and width at each interval. React used 120 Playwright pointer moves with a 16 ms pause and checked the same geometry at the start, peak and end. The alignment tolerance was one logical pixel. The input cadence differed, and one-minute host load ranged from 69.0 to 75.1 for GPUI and 63.5 to 66.8 for React. The callback counts do not measure compositor drops.

After resizing, both clients returned Akiko Yazawa first in ascending order and Atlas Track A first in descending order. The first click on a newly selected White sort is descending in GPUI and ascending in React. For keyboard resizing, React’s focused divider changed width in 10 px steps with the arrow keys. GPUI’s picker changed width in 20 px steps with Enter or Space. Sort and filter latency figures in the checklist still refer to the original baseline.

Local evidence is in `local-data/reviews/desktop-a4-287850ee/`. It includes the three retained runs and warm-up for each client, sampled geometry, screenshots, the timing calculation and the temporary native observer.

## A6 Analysis board splitter

At 1440 × 900, dragging the board to its limit now leaves **400 logical pixels** for the inspector in both clients. The first two move labels fit inside the window. Clicking candidate 2, `13/11 13/8`, selected its row and drew its two arrows on Douglas Mayfield’s board in both clients.

The comparison used the production React build and the release GPUI AppShell on macOS from base `13c5794f`, with the local splitter fix applied to GPUI. Both read the isolated Track A database `neondojo_e2e_eval_20d155ec_tracka` with English selected, the active **Standard** profile marked modified (`20e7108c-7ec9-4847-8eb8-3d73d3e3122f`) and BG Quantum board artwork for the paired check. From all databases, search `WC2014` with no player or date filter, open Akiko Yazawa vs. Douglas Mayfield and select game 8. The starting decision was checker ply 1, `411d0c93-f6e4-419d-86ca-0f0ab6692411`, at 5–5 with Douglas to play 5–2. The imported XG result lists `24/22 13/8` first at +0.005 and the selected candidate second at −0.004.

| Check, in logical pixels | GPUI | React |
| --- | ---: | ---: |
| Home, then drag 840 px to the right at 1440 × 900 | 320 → 762 | 320 → 750 |
| Inspector x range after drag | 1040–1440 | 1022–1422 |
| End, then one Left key | 762 → 746 | 750 → 740 |
| Set a 1200 px board at 2560 × 900, narrow to 1440, then widen again | 1200 → 762 → 1200 | 1200 → 750 → 1200 |

Before the fix, the same native drag grew the board from 320 to 1160 px. The inspector began at x=1438 and both candidate labels began at x=1483. The board-width controller applied its space allowance only to the automatic default. Dragging, keyboard edits and restored preferences could use the full configured maximum of 1680 px. React’s `useAnalysisBoardResize` reserves inspector space when measuring the grid. GPUI now subtracts its 272 px move history, 6 px splitter and 400 px inspector allowance when resolving or editing a width. Window resizing leaves the saved per-tab preference intact.

The focused regression failed on the old saved-width path and passed with the fix. A headless GPUI regression also drags to the window edge and checks that the inspector contains both corners of the second move label. All 156 desktop library tests, desktop Clippy, workspace formatting, the React production build and the macOS app bundle build passed. The live GPUI check measured the painted panes in a frontmost window and confirmed the candidate click through the board’s preview caption. Chrome confirmed the same move through its selected row. The clients retain their existing keyboard increments and layout. Additional outcome columns extend beyond the visible part of each table at maximum board width. These checks cover geometry and interaction. The subsequent [wide-window run](#a6-wide-window-splitter-timing) measured the full drag.

Local evidence is in `local-data/reviews/desktop-a6-13c5794f/`, including the pre-fix capture, paired peak and selected-candidate screenshots, measured bounds, native observer and tested source patch.

## A5 practice history hover comparison

Both clients showed **25 rounds initially and all 30 after loading older rounds**. We hovered every marker on each page, in chronological order, at 1440 × 900 logical pixels. Each of the 55 native selections matched the browser round’s UUID, local completion time, practice or retry type, and average equity loss. Both showed the same five-round rolling average on initial attempts and omitted it on retries. There were four retries on the first page and five in the complete history.

The release GPUI AppShell and production React reference used base `03a06a10`, with the Study chart change applied in the native worktree. Both read the same isolated database, `neondojo_e2e_eval_20d155ec_tracka`. In **Study → Practice history**, the active profile was **Standard** (`20e7108c-7ec9-4847-8eb8-3d73d3e3122f`), English, Europe/Berlin. All 30 synthetic similar-position rounds were eligible. There was no player filter or selected match decision. The starting selection was the newest round, `ffa99713-c033-4c8f-87c4-baee1ba37264`.

| Marker | Round ID | Local completion | Kind | Average loss | Rolling average |
| --- | --- | --- | --- | ---: | ---: |
| Oldest on first page | `f7f5d27c-84f8-4b8f-b304-74311bea17a4` | Nov 4, 5:25:32 PM | Practice | 0.018 | 0.018 |
| Oldest after loading more | `d291789d-0525-4b71-9d75-ce0ad8d2da35` | Oct 30, 5:25:32 PM | Retry | 0.038 | — |
| Newest on both pages | `ffa99713-c033-4c8f-87c4-baee1ba37264` | Nov 28, 5:25:32 PM | Practice | 0.010 | 0.018 |

React’s `GET /api/study/similar-practice` and GPUI’s `BackendFacade::list_similar_practice_history` use the same service and `SimilarPracticeSummary`. It pages newest first by completion time and ID. The old Study canvas discarded every round after the twentieth and had no hover target. Study now passes the loaded summaries to the interactive chart already used by Positions. The chart reverses the loaded pages for display.

The first interactive native replay showed all 55 timestamps one hour early in Berlin. It formatted UTC directly. Converting the completion instant to local time corrected both the callout and the sub-minute axis labels. The GPUI callout also shows scored moves, here 20/20. React displays that count in the adjacent table. The native sweep checked the selected UUID and visible callout text after pointer dispatch. The Chrome sweep checked each displayed tooltip against its marker and corresponding history response.

The A5 frame times in the original table still describe the original workload. This comparison verified round identity and interaction. The paired screenshots, both page responses with their hover texts, native selections before and after the time fix, and replay scripts are in `local-data/reviews/desktop-a5-hover-03a06a10/`.

### Native A5 timing before the timestamp correction

The native replay compared local main at `616e7edc` with the Study chart change. Both optimized GPUI probes used the same disposable Track A database, with the 100-point Atlas Track A rating series and 30 synthetic practice rounds. For each chart and revision, the probe excluded one warm-up and retained three foreground runs of 240 resize-and-pointer callbacks from 1440 × 900 to 1760 × 900 and back. The Players run took about 4.0 seconds and the Study run about 3.0 seconds at both revisions. The Mac mini used macOS 27.0.1, with the same 60 Hz display and scale 1.

| Native A5 scenario | Callback p50 before → after | Callback p95 before → after | Main-thread CPU before → after | Gaps ≥25 ms before → after |
| --- | ---: | ---: | ---: | ---: |
| Players rating trend at 100 points | 16.66 → 16.67 ms | 16.80 → 16.80 ms | 38.13% → 40.59% | 0 → 0 |
| Study practice history at 20 → 25 points | 12.29 → 12.15 ms | 16.76 → 16.75 ms | 32.97% → 29.95% | 0 → 0 |

Frame percentiles and CPU are medians of three runs. Gaps are totals across retained runs. The one-minute host-load readings ranged from 15.5 to 26.8 before and 27.5 to 32.3 after, which limits comparison of CPU values. These measurements describe GPUI callback intervals and main-thread CPU. The earlier browser measurements remain the browser reference. The native replay did not measure compositor presentation or GPU attribution.

Local evidence in `local-data/reviews/desktop-a5-practice-parity/` contains the two sets of raw samples, the replay driver and screenshots of the baseline, older-round hover and appended page.

## A6 wide-window splitter timing

Both clients completed the **320 → 1200 → 320 px** board-pane drag at **2560 × 900** on merged revision `48a725a1e958840a79cc636175579a0f4521bd43`. Every retained run recorded the peak and the return to minimum in rendered layout, with all 241 callbacks active and 240 positive intervals. Clicking the second candidate, `13/11 13/8`, before the run gave both boards the same arrow preview. The inspector and selected candidate remained visible at the peak in the separate screenshots.

| Client | Callback p50 | Callback p95 | Main-thread CPU | Callback intervals ≥25 ms | Elapsed per retained run |
| --- | ---: | ---: | ---: | ---: | --- |
| GPUI | 16.67 ms | 16.70 ms | 24.5% | 0 / 720 | 4.00 / 4.00 / 4.00 s |
| React | 16.70 ms | 17.30 ms | 30.9% | 0 / 720 | 4.00 / 4.00 / 4.00 s |

The macOS run used the M4 Pro and a 60 Hz display at scale 1. Both clients opened WC2014 game 8 at 5–5, checker occurrence `411d0c93-f6e4-419d-86ca-0f0ab6692411`, from an unrestricted Library search for `WC2014`. A disposable copy of the Track A fixture contained 101 matches and 1,260 checker positions. Both used the English Standard profile, BG Earth artwork and the imported XG analysis. The fixture had no queued or running analysis jobs before or after the replay.

Each trial started a fresh client, completed one untimed setup and one excluded warm-up sweep, then measured one out-and-back sweep. Pair order was GPUI/React, React/GPUI, GPUI/React. Each retained sweep produced 121 distinct pane widths. The release GPUI observer and headed Chrome 158.0.8127.37 delivered one synthetic pointer move per display callback, 120 steps in each direction, through the respective splitter handlers. Each run used a single callback chain. The observer sampled the native pane bounds or the browser board panel’s DOM bounds each frame. Screenshots came from a separate drag after timing.

Reported percentiles and CPU are medians of three per-run values. The gap count totals the three retained runs per client. GPUI CPU uses the macOS main-thread clock and React uses the Chrome renderer main-thread clock. One-minute host load ranged from 9.5–18.2 for GPUI and 8.8–15.7 for React. At peak width the GPUI canvas frame measured 1180 × 556 px and the React board SVG element measured 1178 × 327 px. The inspectors retained 1082 px and 960 px respectively. The different board framing, shell appearance and host load limit CPU comparisons. Callback timing includes the observers and leaves compositor presentation and per-app GPU usage unmeasured.

Local evidence is in `local-data/reviews/desktop-a6-wide-48a725a1/`, including per-frame widths and intervals for the warm-ups and retained runs, CPU samples, peak screenshots and the replay drivers.

## A3 long-game move history

On `7c7109b9e01cc606191701e1543a9808423cfe34`, GPUI and React each loaded **318 checker rows in one game**. Both displayed ply 318 halfway through the scroll and returned to ply 1 at the end of every sweep. Neither recorded a callback interval of 25 ms or longer.

| At 1440 × 900, three retained runs per client | GPUI | React |
| --- | ---: | ---: |
| Median callback p50 | 16.67 ms | 16.70 ms |
| Callback p95 per run | 16.71 / 16.71 / 16.70 ms | 18.60 / 18.50 / 18.50 ms |
| Median callback p95 | 16.71 ms | 18.50 ms |
| Longest callback interval (equivalent callback rate) | 16.77 ms (59.6 Hz) | 18.80 ms (53.2 Hz) |
| Gaps ≥25 ms across retained runs | 0 / 720 | 0 / 720 |
| Median main-thread CPU | 26.6% | 11.3% |
| Full scroll range, logical px | 0 → 16,604 → 0 | 0 → 13,874 → 0 |

**Fixture and selection.** Import the [long-game SGF](fixtures/track-a3-long-game.sgf) through the normal match importer. This synthetic game uses seed 1 and the shared `checker_paths` rule. Small dice and a preference for hits prolong contact during the early game. The opening turn carries the analysis from [analysis-game1.sgf](../../backend/tests/fixtures/analysis-game1.sgf). The other 317 checker turns have no evaluations. There are no cube actions. Both clients read the same imported match (`fc33d019-f504-42b3-8c0c-d1487edfc11c`) in the disposable Track A clone `neondojo_e2e_a3long_881faf2d6f`.

In the English Standard profile (`20e7108c-7ec9-4847-8eb8-3d73d3e3122f`, BG Earth), search all databases for `A3 Long White` with player and date unrestricted. Open game 1 with all history rows visible. At 0–0 in an 11-point match, the selected opener is White’s 6–2, `24/18 13/11` (`5d931e86-5489-4497-bf22-014423099522`). Scrolling leaves that decision selected. After timing, each client opened Black’s final 2–4, `1/off 1/off` (`ae2bbc74-10ea-4e9c-aff4-95ba8a34ae86`), by clicking the bottom row, then reopened the original decision by clicking the first row.

**Protocol.** The M4 Pro ran the release GPUI AppShell and production React in headed Chrome 158.0.8127.37, one foreground client at a time on the 60 Hz display at scale 1. Pair order was GPUI/React, React/GPUI, GPUI/React. Each fresh runtime performed one excluded warm-up and one retained four-second sweep. A temporary native observer read the existing history scroll handle. Both drivers set the list offset to the same fraction of its range on each display callback, with 120 steps down and 120 back. Every retained trial recorded 241 active callbacks and 240 positive intervals. Every observed offset was within one logical pixel of its target. At the three endpoints, the native observer checked the row center inside the list bounds and Chrome hit-tested the row. No analysis jobs were queued or running before any trial or after the last trial.

**Interpretation.** GPUI’s `uniform_list` builds the visible range. React mounts the game’s checker rows in the DOM and includes the game result inside the scrolling list. Row sizes, board preview defaults, and the amount of work per scroll update differ. One-minute host load ranged from 12.9–23.1 during native trials and 11.6–19.8 during browser trials. CPU uses the respective application or renderer main-thread clock. These measurements cover frame-callback cadence during programmatic list scrolling. Physical trackpad input, compositor presentation and per-app GPU time remain unmeasured.

Raw intervals, endpoint screenshots, fixture metadata and observer sources are in `local-data/reviews/desktop-a3-long-7c7109b9/`.
