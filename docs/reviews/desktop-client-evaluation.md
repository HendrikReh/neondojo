# NeonDojo Desktop Client Evaluation Checklist (GPUI vs. React Web)

This checklist provides a reproducible, measurement-driven framework for comparing the native macOS GPUI app (`crates/neondojo-desktop`) and the React desktop browser app (`web/`) on Apple Silicon macOS. Smartphones and tablets are explicitly outside product scope ([README](../../README.md)).

Track A was exercised on 29 November 2026. See the [measurements, bottlenecks and limitations](desktop-track-a-20d155ec.md). The [A2 follow-up](desktop-track-a-20d155ec.md#a2-follow-up-on-29-november-2026) completed the fifty-decision replay on both clients. The [A3 long-game follow-up](desktop-track-a-20d155ec.md#a3-long-game-move-history) verified a 318-row round trip at matched cadence. The [A4 follow-up](desktop-track-a-20d155ec.md#a4-library-column-resizing) verified continuous Library resizing. The [A5 hover comparison](desktop-track-a-20d155ec.md#a5-practice-history-hover-comparison) verified every practice round on the first and expanded pages. The [A6 splitter follow-up](desktop-track-a-20d155ec.md#a6-analysis-board-splitter) verified that the inspector and candidate moves remain accessible at 1440 × 900. The [A6 wide timing](desktop-track-a-20d155ec.md#a6-wide-window-splitter-timing) completed the full drag. Per-app GPU remains unmeasured. [B1 and B2](desktop-track-b-b88c63e0.md) were exercised on 30 November 2026. [B3 folder import](desktop-track-b3-5ea1a297.md) was exercised on both clients. The [C1 matches](desktop-track-c1-fcede8b0.md) passed on both clients. [C2](desktop-track-c2-fcede8b0.md) verified native benchmark execution and history inspection in both clients. The [C3 short duels](desktop-track-c3-fcede8b0.md) passed both save flows. The [C3 interval check](desktop-track-c3-fcede8b0.md#threshold-verification-on-the-m4-pro) verified both displays at 19 and 20 pairs. [C4](desktop-track-c4-fcede8b0.md) originally found stale Library data in the other open client. The follow-up verified automatic refresh in both directions. [B4 large transfers](desktop-track-b4-5463437f.md) passed in GPUI and identified a 16 MiB browser limit on structured deck uploads. [B5 custom themes](desktop-track-b5-b7b31055.md) found that both clients require registration and a rebuild to save a new theme ID. [B6 reading and study](desktop-track-b6-3873f696.md) completed the six Track B comparisons and reproduced a blank native HTML card. [C5](desktop-track-c5-745e4045.md) passed after the packaged GPUI follow-up verified both Tutor threshold edits. [C6](desktop-track-c6-e367abc8.md) verified live progress, saved history and XG details in both clients. The [checker depth follow-up](desktop-track-c6-e367abc8.md#selectable-checker-depth-follow-up) passed at 1-ply and confirmed the 2-ply default. [C7](desktop-track-c7-153270db.md#fix-verification-on-the-m4-pro) passed after the native File export command and German labels were corrected. Track D remains open. GPUI is currently the sole actively maintained macOS client, and React is retained as a browser reference. Use these measurements to evaluate that decision if product priorities change. A React-only feature trial in Track D requires a separate decision to resume React feature development. [Current client decision](gpui-client-retirement.md)

Checklist reviewed against repository revision `29cc3c92`; Track A tested at `20d155ec87f87984a2dd525b43ce39526a6d5cb8`. Empty result cells represent measurements still to be collected.

## Run metadata

- **Baseline commit:** `20d155ec87f87984a2dd525b43ce39526a6d5cb8` (both clients)
- **Machine / OS:** Mac mini M4 Pro, 14 CPU / 20 GPU cores, 64 GiB; macOS 27.0.1 (26A434)
- **Isolated PostgreSQL database:** `neondojo_e2e_eval_20d155ec_tracka` (isolated, port 54329)
- **GPUI release bundle:** `target/local-desktop/NeonDojo.app` via [`./tools/build_local_desktop.sh`](../../tools/build_local_desktop.sh)
- **Web production build:** Build with [`./tools/build_local_restart.sh`](../../tools/build_local_restart.sh), then launch its printed binary on a separate loopback port with `NEONDOJO_BIND`, `NEONDOJO_WEB_DIR`, and the isolated `DATABASE_URL`. Record the actual URL. [Build and launch procedure](../../README.md#restart-neondojo-locally-on-port-8787)
- **Desktop browser & version:** Chrome 158.0.8127.37; production server http://127.0.0.1:18886
- **Window geometry tested:** `1440 × 900` logical content pixels for the comparison, plus an optional wide monitor case. Record scale factor and outer-window bounds separately.
- **Local evidence folder (gitignored):** `local-data/reviews/desktop-eval-20d155ec/` (samples, sanitized trace exports, screenshots, harness)

## Controlled test setup

1. Seed the isolated PostgreSQL database with a representative library snapshot:
   - ≥100 matches in Library, including at least one analyzed long match (**≥250 decisions**, e.g. the WC2014 fixture),
   - ≥20 players with rating history and completed similar-position practice rounds for the Study chart,
   - ≥1 imported Anki deck containing HTML and media cards,
   - local BGBlitz `themes/*.zip` archives available for both clients.
2. Run **one client runtime at a time** against the isolated database, using release builds and a production React bundle. Export the isolated `DATABASE_URL` for both launches. Record engine paths, versions, profile, filters, selected analysis source, match UUID, game number, and starting checker or cube decision for each scenario. Stop the temporary runtime before launching the other client.
3. Perform one warm-up pass per warm scenario, then record the **median of 3 runs** and retain all samples. For cold-open measurements, restart the relevant client and backend before each sample and record whether filesystem and database caches were warm. Run timing measurements with analysis jobs idle unless the scenario explicitly measures engine work.
4. **Measurement tools:**
   - **GPUI:** Xcode Instruments (**Core Animation / Metal System Trace**, **Time Profiler**, **Allocations**) and Activity Monitor / `powermetrics` for idle footprint.
   - **Web:** Browser DevTools **Performance** trace (FPS, main-thread JS, Layout/Paint) and Activity Monitor / browser Task Manager summing `neondojo` + browser tab renderer + GPU process delta.

---

## Track A — Measured UI & runtime performance

| ID | Scenario & exact action | Primary metrics | GPUI result | Web result | Trace / bottleneck notes |
| --- | --- | --- | --- | --- | --- |
| **A1** | **Long-match cold open:** From Library, open a ≥250-decision analyzed match in Analysis | Click → board + move history + candidates painted (`ms`) | 416.5 ms | 938.7 ms | Fresh runtimes/warm DB caches; unequal host load and defaults; no speedup claim |
| **A2** | **Rapid move stepping:** 50 consecutive next-decision actions across checker and cube decisions, using each client’s controls or supported shortcut. Record the game and decision sequence | p50 / p95 frame time (`ms`), dropped frames, main-thread CPU `%` | p50 16.67 / p95 16.69 ms, main CPU 16.3% | p50 16.70 / p95 17.60 ms, main CPU 58.5% | Both reached game 8 ply 47 on `f249e6fa`. Neither had a callback gap ≥25 ms. See the [A2 follow-up](desktop-track-a-20d155ec.md#a2-follow-up-on-29-november-2026) for foreground verification, input cadence and host load. |
| **A3** | **Move-history fast scroll:** In the same selected game, scroll Analysis move history top → bottom → top. Record its loaded row count. Use a separate long-game fixture for a ≥250-row case because a match’s total spans multiple games | FPS floor, layout/paint hitches (GPUI `uniform_list` vs. React DOM) | p95 16.71 ms, main CPU 26.6% | p95 18.50 ms, main CPU 11.3% | [318 checker rows in one game](desktop-track-a-20d155ec.md#a3-long-game-move-history) on `7c7109b9`. Both reached ply 318 and returned to ply 1, with 0/720 callback gaps ≥25 ms per client. The report retains the original WC2014 baseline. |
| **A4** | **Dense table interaction:** Library (≥100 matches) or Positions → All Analyzed Decisions (page size 50): column resize drag + sort toggle + filter change | Drag FPS, filter-to-paint latency (`ms`) | Drag p95 16.69 ms, sort 35.9 ms, Search click 34.4 ms | Drag p95 17.60 ms, sort 160.0 ms, filter incl. debounce 389.3 ms | [A4 drag replay](desktop-track-a-20d155ec.md#a4-library-column-resizing) on `287850ee`, 101 matches and 50 rows per page. Sort and filter timings from `20d155ec`. |
| **A5** | **Chart resize & hover scrub:** Players → Rating Trend and Study → Practice history → similar-position rounds: continuous window resize + rapid pointer sweep across points | p95 frame time (`ms`), CPU/GPU spike | Player/practice p95 16.80 / 16.84 ms | Player/practice p95 17.6 / 17.4 ms | Baseline used 100 player points and 20 GPUI / 25 React practice points. [A5 recheck](desktop-track-a-20d155ec.md#a5-practice-history-hover-comparison) matched 25 then 30 hoverable rounds. |
| **A6** | **Board splitter drag & BGBlitz theme switch:** Analysis splitter `320px ↔ 1200px` with a BGBlitz ZIP theme active; switch across 4 BGBlitz themes | Drag FPS, theme-switch latency (`ms`), RSS delta (`MB`) | Drag p95 16.70 ms; warm previews 16.9–17.4 ms | Drag p95 17.2 ms; warm previews 66.2–79.9 ms | Four BGBlitz themes. [Splitter recheck](desktop-track-a-20d155ec.md#a6-analysis-board-splitter) at 1440 × 900 left 400 px for the inspector in both clients. Both restored a 1200 px board at 2560. At 2560 × 900, drag p95 was 16.70 ms GPUI and 17.30 ms React. [Wide timing](desktop-track-a-20d155ec.md#a6-wide-window-splitter-timing) |
| **A7** | **60s steady-state idle:** (a) idle on Analysis; (b) idle on an Anki HTML card in Study | Avg CPU `%`, GPU `%` (Instruments / `powermetrics`), total physical RAM (`MB`, incl. helper/browser processes) | See three 60 s samples per state in report | See three 60 s samples per state in report | Physical footprint includes owned helpers; GPU is device-wide, not per-app |

---

## Track B — Desktop workflows any replacement must match

Score each item **Pass**, **Friction**, or **Gap**, and record the concrete workaround or engineering cost if GPUI were later retired.

| ID | Desktop workflow | What to test | GPUI status | Web status | Replacement cost (if GPUI retired) |
| --- | --- | --- | --- | --- | --- |
| **B1** | **Finder launch & cold boot** | Double-click launch from Finder with Postgres running; record time to usable shell and `.env` / assessment config loading ([app_context.rs](../../crates/neondojo-desktop/src/app_context.rs)) | **Pass** — Finder to populated Library, median 1,266 ms | **Friction** — start backend and open browser, median 932 ms | A launcher would need to start the backend and open the local URL. [B1 results](desktop-track-b-b88c63e0.md#b1-cold-launch) |
| **B2** | **PostgreSQL unreachable recovery** | Point the test launch at an unreachable PostgreSQL endpoint, then recover to the isolated DB URI. Record the native connection-dialog flow and the browser/backend recovery steps ([shell.rs](../../crates/neondojo-desktop/src/shell.rs)) | **Pass** — corrected URI in the app and verified it after relaunch | **Friction** — edit server configuration, restart, and reload | Recovery controls must be available when the backend cannot serve React. [B2 results](desktop-track-b-b88c63e0.md#b2-unreachable-postgresql-endpoint) |
| **B3** | **Bulk local folder import** | Drag-and-drop and file-picker import of a folder with 50+ `.xg`/`.mat`/`.sgf` files (nested + mixed names): wall time, duplicate handling, peak memory | **Pass** — both routes preserved all 54 matches. A [follow-up with same-named files](desktop-track-b3-5ea1a297.md#folder-label-follow-up) verified distinct paths on import and reimport. | **Pass** — the picker and Finder drop preserved all matches on reimport and showed relative paths. | Chrome supports the recursive upload workflow directly. [B3 measurements and limitations](desktop-track-b3-5ea1a297.md) |
| **B4** | **Large backup & `.apkg` I/O (>16 MiB)** | Export full DB backup, restore into isolated DB, import/export a large Anki `.apkg`; check Save As UX and HTTP body-limit behavior ([api.rs](../../backend/src/api.rs)) | **Pass** — restored the full backup and reopened the 392-card deck. | **Gap** — backup and third-party import passed. The structured upload returned HTTP 413. | Two smaller decks restored all 392 memberships. [B4 results and route limits](desktop-track-b4-5463437f.md) |
| **B5** | **Custom BGBlitz theme drop-in** | Add a new BGBlitz `.zip` to the themes directory and select it (runtime loading in [themes.rs](../../crates/neondojo-board/src/themes.rs) vs. build-time `prepare_themes.py`) | **Gap** — the dropped ZIP rendered in Settings, but Apply rejected its new ID. | **Gap** — the shipped gallery omitted the ZIP. The registered build also needed two optional cube images. | Registration and rebuild worked in both clients with the full artwork. [B5 controls and remaining gaps](desktop-track-b5-b7b31055.md) |
| **B6** | **Analytics reading & study ergonomics** | Select/copy text from AI assessments and tables, `Cmd+F` search, multi-window side-by-side comparison, window-bounds persistence, opening Settings (`Cmd+,`) over an Anki HTML card ([anki_webview.rs](../../crates/neondojo-desktop/src/anki_webview.rs)) | **Gap** — the [native follow-up](desktop-track-b6-3873f696.md#native-fixes-verified-on-30-november-2026) verified card rendering and scrolling, report copy and Find, and exact window restoration. Side-by-side windows remain open. | **Friction** — copy, Find, side-by-side windows and bounds passed. Use the app button for Settings over a card. | Chrome can show a report and Library in separate windows. [B6 results and card-height control](desktop-track-b6-3873f696.md) |

---

## Track C — Remaining live parity checks

Record current results and compare them with the earlier [parity review](gpui-browser-parity.md) and [final client comparison](gpui-client-retirement.md#final-comparison). That later comparison already verified complete NeonGammon games and cross-client backup restore. C1 and C4 are repeat checks at the newly selected revision. C5, C6, and C7 cover specific behaviors to inspect without presuming a current defect.

| ID | Workflow | Exact acceptance check | GPUI | Web | Defect / follow-up |
| --- | --- | --- | --- | --- | --- |
| **C1** | **Full NeonGammon 4.0.0 match** | Play a complete 3-point match against installed NeonGammon (turn flow, animations, audio, match completion, saved history) | [Pass](desktop-track-c1-fcede8b0.md) · 3–0 to NeonGammon, all 70 entries verified after relaunch | [Pass](desktop-track-c1-fcede8b0.md#react-browser-reference) · 3–0 to NeonGammon, all 82 entries verified after restart | GPUI ignores a second source click during animation. React queues legal clicks. |
| **C2** | **Match-analysis benchmark** | Start and complete a match-analysis benchmark run; verify live progress, persisted result, and cross-client history inspection | [Pass](desktop-track-c2-fcede8b0.md) · live progress, completion and relaunch | Pass · inspected the same completed run and protocol in history | |
| **C3** | **Engine duel + SGF export** | Run short point-match and cubeless-money duels and export SGF through each client’s save flow. Check the interval is absent below its sample threshold. To check the 95% Student t interval, use at least 20 complete pairs for point matches and 20 blocks or block pairs for money play. [Interval definitions](../reference/extras.md#engine-duels) | [Pass](desktop-track-c3-fcede8b0.md) · native Save dialog, both formats | Pass · browser download, both formats | All four files reopened with identical history and results. Both clients showed the independently calculated intervals at 20 pairs. |
| **C4** | **Backup export → restore** | Export backup from isolated DB, mutate a record, restore backup, verify state and UI refresh | [Pass](desktop-track-c4-fcede8b0.md#automatic-refresh-follow-up) · open Library showed the restored name | Pass · open Library showed the restored name | Both restores preserved the collection ID, 89 matches, four series and 84 duel legs. |
| **C5** | **Fresh Training / Coach / Tutor session** | Start a fresh session, trigger Coach feedback bar & details modal, adjust Tutor threshold live, open Learning Review | [Pass](desktop-track-c5-745e4045.md#native-tutor-threshold-follow-up) · saved 0.075 and 0.085 exactly | Pass · exact threshold saved | Both Coach Details views showed alternatives and both Learning Reviews retained the first attempt. |
| **C6** | **Local 1-ply rollout + XG rollout** | Run a local NeonGammon 1-ply checker & cube rollout ([worker.py](../../backend/src/engines/worker.py)) verifying live job progress and persisted history; inspect an imported XG rollout | [Pass](desktop-track-c6-e367abc8.md#selectable-checker-depth-follow-up) · 1-ply checker and cube | Pass · 1-ply checker and cube | Both clients showed live progress, retained the selected depth and result after relaunch, and displayed the recorded XG rollout details. Checker defaults to 2-ply. |
| **C7** | **GPUI polish checks** | Triage `File → Export Current Match…` ([keybindings.rs](../../crates/neondojo-desktop/src/keybindings.rs)), `WKWebView` modal occlusion on Flashcards ([study/mod.rs](../../crates/neondojo-desktop/src/workspaces/study/mod.rs)), and remaining English strings in German locale | [Pass](desktop-track-c7-153270db.md#fix-verification-on-the-m4-pro) · File export, Flashcard dialogs and German labels | Native-only check | File export preserved all 487 entries. Verified the German corrections in the five affected workspaces. |

---

## Track D — Single-client feature log (next report-heavy feature in React)

If a product decision authorizes a React-only experiment, record actual effort on the selected report- or analytics-heavy feature. Record the decision and scope before starting. New macOS interface work currently belongs in GPUI. [Maintenance policy](../../README.md)

- **Feature name & spec:** *(link)*
- **Commit range:** `<start>..<end>`
- **Effort & code breakdown:**
  - Backend + OpenAPI schema: `___` hrs / `___` prod LOC / `___` test LOC
  - React UI (`web/src/`): `___` hrs / `___` prod LOC / `___` unit test LOC
  - Playwright E2E (`web/e2e/`): `___` hrs / `___` test LOC
- **Friction observed:**
  - OpenAPI regeneration (`npm run api:types --prefix web`) or contract drift:
  - `themes:prepare` / worktree setup issues:
  - Polling vs. SSE responsiveness:
  - Browser-tab UX friction vs. `NeonDojo.app`:
- **2–4 week real-usage signal:** During daily study sessions, how often did opening this feature in the browser feel disruptive vs. natural?
- **Concrete GPUI port estimate:** Missing primitives (tables, rich prose/HTML, charts, text selection) and estimated effort if ported later.

---

## Decision rubric

Use the following alternatives only when reopening the current client decision. Evaluate Tracks A–C together, adding Track D after an authorized React experiment has seen 2–4 weeks of real study use. Record the measured benefit and maintenance cost behind any revised decision.

1. **Keep asymmetric dual-client** *(GPUI for daily Play/Analysis/Import; React for report-heavy/new analytics)* if:
   - GPUI shows a **clear, felt win** on Track A (e.g., visible browser hitches on A2/A3/A6) and/or Track B (Finder launch, DB recovery, bulk local imports) remains high value, **and**
   - keeping GPUI in maintenance-only mode for new report features imposes minimal ongoing churn.
2. **Consolidate on Web (+ thin Tauri shell only if Track B proves it necessary)** if:
   - Track A shows **no perceptible interaction penalty** in React on ≥250-decision matches, scrolling, and chart/splitter resizes, **and**
   - Track D confirms fast single-client React delivery with reliable Playwright coverage, **and**
   - Track B gaps have clear, bounded fixes (e.g., backend-served BGBlitz ZIP themes + a lightweight native wrapper or launcher for Finder/DB recovery).
3. **Consolidate on GPUI** if:
   - Track A reveals material browser/SVG performance or memory regressions on large matches/tables that are expensive to fix in React, **and**
   - Track B native Mac workflows are indispensable, **and**
   - Track D shows the team is willing to invest in reusable GPUI visualization/text primitives and automated macOS UI testing.
