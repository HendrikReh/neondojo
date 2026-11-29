# NeonDojo Desktop Client Evaluation Checklist (GPUI vs. React Web)

This checklist provides a reproducible, measurement-driven framework for comparing the native macOS GPUI app (`crates/neondojo-desktop`) and the React desktop browser app (`web/`) on Apple Silicon macOS. Smartphones and tablets are explicitly outside product scope ([README](../../README.md)).

This is an unexecuted evaluation template. GPUI is currently the sole actively maintained macOS client, and React is retained as a browser reference. Use these measurements to evaluate that decision if product priorities change. A React-only feature trial in Track D requires a separate decision to resume React feature development. [Current client decision](gpui-client-retirement.md)

Reviewed against repository revision `29cc3c92`. Empty result cells represent measurements still to be collected.

## Run metadata

- **Baseline commit:** `<full SHA tested>` *(record the exact revision used by both clients)*
- **Machine / OS:** Apple Silicon Mac (`sysctl -n machdep.cpu.brand_string`, macOS version, RAM)
- **Isolated PostgreSQL database:** `neondojo_eval_<sha>` *(never run against the primary user library)*
- **GPUI release bundle:** `target/local-desktop/NeonDojo.app` via [`./tools/build_local_desktop.sh`](../../tools/build_local_desktop.sh)
- **Web production build:** Build with [`./tools/build_local_restart.sh`](../../tools/build_local_restart.sh), then launch its printed binary on a separate loopback port with `NEONDOJO_BIND`, `NEONDOJO_WEB_DIR`, and the isolated `DATABASE_URL`. Record the actual URL. [Build and launch procedure](../../README.md#restart-neondojo-locally-on-port-8787)
- **Desktop browser & version:** *(e.g. Safari XX.Y / Chrome XXX)*
- **Window geometry tested:** `1440 × 900` logical content pixels for the comparison, plus an optional wide monitor case. Record scale factor and outer-window bounds separately.
- **Local evidence folder (gitignored):** `local-data/reviews/desktop-eval-<sha>/` *(Instruments traces, DevTools profiles, screenshots)*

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
| **A1** | **Long-match cold open:** From Library, open a ≥250-decision analyzed match in Analysis | Click → board + move history + candidates painted (`ms`) | | | |
| **A2** | **Rapid move stepping:** 50 consecutive next-decision actions across checker and cube decisions, using each client’s controls or supported shortcut. Record the game and decision sequence | p50 / p95 frame time (`ms`), dropped frames, main-thread CPU `%` | | | |
| **A3** | **Move-history fast scroll:** In the same selected game, scroll Analysis move history top → bottom → top. Record its loaded row count. Use a separate long-game fixture for a ≥250-row case because a match’s total spans multiple games | FPS floor, layout/paint hitches (GPUI `uniform_list` vs. React DOM) | | | |
| **A4** | **Dense table interaction:** Library (≥100 matches) or Positions → All Analyzed Decisions (page size 50): column resize drag + sort toggle + filter change | Drag FPS, filter-to-paint latency (`ms`) | | | |
| **A5** | **Chart resize & hover scrub:** Players → Rating Trend and Study → Practice history → similar-position rounds: continuous window resize + rapid pointer sweep across points | p95 frame time (`ms`), CPU/GPU spike | | | |
| **A6** | **Board splitter drag & BGBlitz theme switch:** Analysis splitter `320px ↔ 1200px` with a BGBlitz ZIP theme active; switch across 4 BGBlitz themes | Drag FPS, theme-switch latency (`ms`), RSS delta (`MB`) | | | |
| **A7** | **60s steady-state idle:** (a) idle on Analysis; (b) idle on an Anki HTML card in Study | Avg CPU `%`, GPU `%` (Instruments / `powermetrics`), total physical RAM (`MB`, incl. helper/browser processes) | | | |

---

## Track B — Desktop workflows any replacement must match

Score each item **Pass**, **Friction**, or **Gap**, and record the concrete workaround or engineering cost if GPUI were later retired.

| ID | Desktop workflow | What to test | GPUI status | Web status | Replacement cost (if GPUI retired) |
| --- | --- | --- | --- | --- | --- |
| **B1** | **Finder launch & cold boot** | Double-click launch from Finder with Postgres running; record time to usable shell and `.env` / assessment config loading ([app_context.rs](../../crates/neondojo-desktop/src/app_context.rs)) | | | |
| **B2** | **PostgreSQL unreachable recovery** | Point the test launch at an unreachable PostgreSQL endpoint, then recover to the isolated DB URI. Record the native connection-dialog flow and the browser/backend recovery steps ([shell.rs](../../crates/neondojo-desktop/src/shell.rs)) | | | |
| **B3** | **Bulk local folder import** | Drag-and-drop and file-picker import of a folder with 50+ `.xg`/`.mat`/`.sgf` files (nested + mixed names): wall time, duplicate handling, peak memory | | | |
| **B4** | **Large backup & `.apkg` I/O (>16 MiB)** | Export full DB backup, restore into isolated DB, import/export a large Anki `.apkg`; check Save As UX and HTTP body-limit behavior ([api.rs](../../backend/src/api.rs)) | | | |
| **B5** | **Custom BGBlitz theme drop-in** | Add a new BGBlitz `.zip` to the themes directory and select it (runtime loading in [themes.rs](../../crates/neondojo-board/src/themes.rs) vs. build-time `prepare_themes.py`) | | | |
| **B6** | **Analytics reading & study ergonomics** | Select/copy text from AI assessments and tables, `Cmd+F` search, multi-window side-by-side comparison, window-bounds persistence, opening Settings (`Cmd+,`) over an Anki HTML card ([anki_webview.rs](../../crates/neondojo-desktop/src/anki_webview.rs)) | | | |

---

## Track C — Remaining live parity checks

Record current results and compare them with the earlier [parity review](gpui-browser-parity.md) and [final client comparison](gpui-client-retirement.md#final-comparison). That later comparison already verified complete NeonGammon games and cross-client backup restore. C1 and C4 are repeat checks at the newly selected revision. C5, C6, and C7 cover specific behaviors to inspect without presuming a current defect.

| ID | Workflow | Exact acceptance check | GPUI | Web | Defect / follow-up |
| --- | --- | --- | --- | --- | --- |
| **C1** | **Full NeonGammon 4.0.0 match** | Play a complete 3-point match against installed NeonGammon (turn flow, animations, audio, match completion, saved history) | | | |
| **C2** | **Match-analysis benchmark** | Start and complete a match-analysis benchmark run; verify live progress, persisted result, and cross-client history inspection | | | |
| **C3** | **Engine duel + SGF export** | Run short point-match and cubeless-money duels and export SGF through each client’s save flow. Check the interval is absent below its sample threshold. To check the 95% Student t interval, use at least 20 complete pairs for point matches and 20 blocks or block pairs for money play. [Interval definitions](../reference/extras.md#engine-duels) | | | |
| **C4** | **Backup export → restore** | Export backup from isolated DB, mutate a record, restore backup, verify state and UI refresh | | | |
| **C5** | **Fresh Training / Coach / Tutor session** | Start a fresh session, trigger Coach feedback bar & details modal, adjust Tutor threshold live, open Learning Review | | | |
| **C6** | **Local 1-ply rollout + XG rollout** | Run a local NeonGammon 1-ply checker & cube rollout ([worker.py](../../backend/src/engines/worker.py)) verifying live job progress and persisted history; inspect an imported XG rollout | | | |
| **C7** | **GPUI polish checks** | Triage `File → Export Current Match…` ([keybindings.rs](../../crates/neondojo-desktop/src/keybindings.rs)), `WKWebView` modal occlusion on Flashcards ([study/mod.rs](../../crates/neondojo-desktop/src/workspaces/study/mod.rs)), and remaining English strings in German locale | | | |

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
