# NeonDojo browser and GPUI parity review

The baseline was `6920f97` for both clients. The browser used the React production build on localhost. The macOS desktop used GPUI, `BoardView`, shared rules, the EN/DE catalogs, and the in-process `BackendFacade`. All session creation, imports, engine output, and annotation writes used the separate PostgreSQL database `neondojo_e2e_gpui_parity_6920f97`.

## Eight fixes and their evidence

| Area | Confirmed cause and change | Verification |
| --- | --- | --- |
| Playing [#220](https://github.com/HendrikReh/neondojo/issues/220) | The flex layout left the board canvas with effectively no height. The idle board painted at 1.45 × 1 logical pixels. The workspace now gives the board a definite rectangle, lays out the history and controls independently, and continues checker animations in the current window. | The fixed idle board painted at 1,143 × 790 in the 1440 × 900 shell. In the packaged Mac app, pointer clicks played **8/4 6/4** with 4–2. GNUbg replied **13/10 24/22**. History and turn controls remained visible at 1024 × 720. The browser screenshot reopens that exact saved session. |
| Positions → All analyzed decisions [#221](https://github.com/HendrikReh/neondojo/issues/221) | The shell missed the first activation of Positions. The subview consequently skipped profile resolution and search. Row decoding could discard individual hits silently. The shell now activates the workspace on first entry and backend connection. Search uses the resolved player from the facade, decodes the whole page, and distinguishes player selection, loading, zero results, and errors. Cube links now locate the requested decision within its game. | From a fresh client, the virtual player **WC parity profile** included Akiko Yazawa. Both clients used minimum loss 0.020, all decision kinds, default descending loss order, and page size 50. All **27 of 27** ordered references matched, including source UUIDs. Opening the checker play, cube response, and cube offer landed on game 7, decisions **22**, **26**, and **52** respectively. |
| Playing → New Match [#222](https://github.com/HendrikReh/neondojo/issues/222) | A vertical stack pushed the primary action beyond the viewport. The form uses two columns at desktop sizes and keeps its footer outside the scrolling body at smaller sizes. The dialog supports keyboard focus and Command-Return. | At 1440 × 900, geometry checks cover both languages, GNUbg and NeonGammon, and Training and Tutor with their extra controls. The entire form fits. At 680 × 520, scrolling the fields leaves Start match in place and the keyboard shortcut dispatches it. A separate OS-window capture shows the Coach configuration. |
| Analysis → Compare moves [#223](https://github.com/HendrikReh/neondojo/issues/223) | The Move column expanded with the window. Its header and rows now share a width measured from visible notation and the localized Played badge. Long entries can wrap. The initial catalog load also now seeds comparison sources, so imported candidates appear on first open. | Verified matching header and data bounds at widths 1440 and 1920 for **8/5 6/5** and **24/21 24/21 13/10 13/10**. The screenshots show the first checker play in game 1 of the imported WC2014 match. The equity presentation difference is recorded below. |
| Analysis → Dice equity [#224](https://github.com/HendrikReh/neondojo/issues/224) | The GPUI grid lacked the browser’s compact roll/equity layout and distinct actual and selected state indicators. The presentation now uses the existing distribution, highlights values relative to its mean, and projects the selected best play through the shared board. | Clicked all 36 cells on a completed GNUbg distribution covering 21 unordered outcomes. With actual roll **2–6**, both clients show **13/7 8/7**, equity **+0.137**, and **5.56%** for selected **1–6**. Both board previews draw the move. GPUI regression cases also cover mirrored cells, doubles, a blocked double-six forced pass, and a missing evaluation. |
| Positions naming [#225](https://github.com/HendrikReh/neondojo/issues/225) | The shell and saved collection shared a message key. The shell and native menu now use the workspace key. The collection still uses the saved-positions key. | Checked the English and German workspace and collection labels. The two levels now read **Positions / Saved positions** and **Positionen / Gemerkte Stellungen** in the current catalogs. |
| Analysis → Statistics [#226](https://github.com/HendrikReh/neondojo/issues/226) | The game action displayed an uninterpolated message. The game number now goes through the localized formatter for the visible button, tooltip, and accessibility description. Each button opens its own game number. | Imported a copy of reported match **#291** into the isolated database. Its one row reads **Game 1** or **Spiel 1** according to locale. The action descriptions are **Open game 1** and **Spiel 1 öffnen**. On the multi-game WC2014 fixture, clicking **Game 2** selected game 2 in Analysis. |
| Analysis → Notes [#227](https://github.com/HendrikReh/neondojo/issues/227) | Both comment editors used single-line inputs. Both now use four-row soft-wrapping text areas. Drafts are keyed by the annotation target and saves preserve edits made while a write is in flight. | Used Enter and clipboard paste, checked wrapping with a long paragraph, navigated between targets with an unsaved draft, then saved and reopened multiline annotations through PostgreSQL. Repeated the save/reopen check in the move-notes dialog. |

## Scope of the live review

All seven workspaces were opened in both clients. Playing used an actual macOS window and WindowServer pointer input. Analysis and Positions used the production shell, macOS Metal renderer, and live facade against the same fixtures. The review of Study covered its overview and player selection. Library covered its match list and opening a match. Players covered its directory, virtual profile, and match summary. Extras covered its benchmark landing screen and available tools.

The four screenshot pairs use **1440 × 900 logical content pixels**. Playing and New Match use dark appearance. The Analysis pairs use light appearance. Browser is on the left. Native is on the right. The local evidence index includes both originals, smaller-window and German captures, and the ordered decision references.

## Verification results

- The focused desktop, board, and localization suites passed all 152 tests.
- The complete Rust workspace passed 955 tests. The 175 opt-in tests marked ignored by the repository were skipped. SQLx used the maintenance database to create isolated test databases.
- Workspace Clippy with warnings denied, Rust formatting, and the whitespace diff check passed.
- The React production build and the native release build using `./tools/build_local_desktop.sh --offline` passed. macOS `codesign --verify --deep --strict` accepted the resulting app bundle.
- The screenshot gallery and the ordered decision references are saved locally under `local-data/reviews/gpui-parity-6920f97/` in the main checkout. Open `screenshots.md` in that directory.

## Remaining live checks

- A full match against an installed NeonGammon opponent was outside this run. The isolated live match used GNUbg. The setup geometry tests used both engine choices.
- Match-analysis benchmarks, engine duels, backup restore, and fresh training sessions still need a live comparison. The play-turn benchmark follow-up is recorded below.

## Prioritized findings from the initial review

| Priority | Workspace | Gap and next acceptance check |
| --- | --- | --- |
| P1 | Analysis [#228](https://github.com/HendrikReh/neondojo/issues/228) | Compare moves shows rank and **loss from the best move** in GPUI. React also displays the candidate’s actual equity and search depth. The native imported-candidate adapter expects a probability array, while the importer writes named fields, and it substitutes zero for missing equity. Compare an imported XG analysis and a native result side by side. Preserve missing values, label equity and loss separately, and show comparable units and depth. [Native comparison](../../crates/neondojo-desktop/src/workspaces/analysis/candidates.rs) · [Imported probabilities](../../backend/src/imported_analysis.rs) |
| P1 | Library [#229](https://github.com/HendrikReh/neondojo/issues/229) | The native row-job watcher opens the event stream at sequence zero, consumes one event, and resubscribes from zero. A replayed early event can prevent the UI from observing completion. Exercise a real queued → running → completed job while the list stays open and across a reconnect. Verify the row updates without a manual refresh. [Native job watcher](../../crates/neondojo-desktop/src/workspaces/library/mod.rs) |
| P2 | Playing [#230](https://github.com/HendrikReh/neondojo/issues/230) | React offers a **Paused matches** picker from New Match. GPUI’s setup action resumes the current session. With two paused matches, make either session reachable and verify restoration of its board, turn, and history. [Browser setup](../../web/src/workspaces/play/PlaySetupForm.tsx) · [Native setup](../../crates/neondojo-desktop/src/workspaces/play/setup_dialog.rs) |
| P2 | Study [#231](https://github.com/HendrikReh/neondojo/issues/231) | The native overview renders the first ten player choices and recurring mistakes renders the first twelve. With more eligible players, verify the last player can be selected and that the report uses that player. [Overview](../../crates/neondojo-desktop/src/workspaces/study/overview.rs) · [Recurring mistakes](../../crates/neondojo-desktop/src/workspaces/study/mistakes.rs) |
| P2 | Players [#232](https://github.com/HendrikReh/neondojo/issues/232) | GPUI’s opponent breakdown renders the first twelve rows. Verify access to the thirteenth opponent and navigation to that opponent’s profile on a representative library. [Native opponent breakdown](../../crates/neondojo-desktop/src/workspaces/players/mod.rs) |

## Follow-up on the two P1 issues

**Analysis.** On the first WC2014 checker decision, GPUI and React both show XG equity **+0.014604** with **Opening Book V2** and GNUbg equity **+0.015127** at **1-ply** for the played move 24/18 13/11. The GNUbg–XG difference is **+0.000523**. For 24/16 the imported equity is **−0.010413** and its loss against the XG best is **0.025017**. The browser candidate view rounds that loss to **0.025**. The native candidate view also reproduces the six browser outcome percentages. Missing evaluations remain missing, and cross-source differences require compatible equity units. [Issue #228](https://github.com/HendrikReh/neondojo/issues/228)

**Library.** On the baseline, the browser finished a ten-game analysis while the open native row still showed Queued. With the fix, a two-match GNUbg batch submitted in React updated the native Library while it stayed open. Both clients showed Queued, Running and Completed for the same job. Both test-database notification listeners were disconnected while it was running. They reconnected, and the row reached Completed without a user refresh. The watched job finished 10 of 10 games, and the browser batch counter reached 2 of 2. [Issue #229](https://github.com/HendrikReh/neondojo/issues/229)

The P1 revision passed 959 enabled Rust workspace tests and the separately invoked PostgreSQL disconnect regression. The normal workspace run skipped 176 opt-in tests, including that regression. All 21 focused browser tests passed, as did workspace Clippy with warnings denied, Rust formatting, the diff check, and the signed release app build. The screenshot pairs, browser table values, notification trace, and native row readings are in `local-data/reviews/gpui-p1-bc65800/index.md` in the feature checkout.

## Follow-up on the three P2 issues

The browser and native clients used the same isolated library with two paused GNUbg sessions, 31 analyzed match imports, and 32 eligible Study players. Both ran at 1440 × 900 logical pixels.

| Issue | Change | Browser and macOS GPUI verification |
| --- | --- | --- |
| [#230 · Paused matches](https://github.com/HendrikReh/neondojo/issues/230) | New Match opens the system Paused Matches collection. Opening it from setup clears the previous batch selection and starts on page one. | Resumed Copper (3-point match, White to roll, three history entries), paused it again, then resumed Indigo (7-point match, Black to roll, four entries). Both clients restored the exact session, board, turn, score, and history. In React the previous checkbox needed clearing on the second visit. |
| [#231 · Study player selection](https://github.com/HendrikReh/neondojo/issues/231) | Overview capped the list at ten players and My recurring mistakes capped it at twelve. Both now offer all eligible players through a searchable keyboard-accessible selector. A new selection supersedes any pending report for the previous player. | In each client and each tab, Zeta Rival 01 showed three analyzed decisions in one match. Selecting Zeta Rival 30, the last eligible player, showed six in two. |
| [#232 · Opponents](https://github.com/HendrikReh/neondojo/issues/232) | The breakdown truncated each match page to twelve opponents. It now shows every opponent on the page, names that scope, and includes page navigation. Profile UUID breaks ties between otherwise identical rows. | From Atlas Fixture, opponents 13 and 30 opened the same two profile UUIDs in both clients. GPUI showed opponent 13 on the first 25-match page and opponent 30 on the second. React exposed both links in its match table on page one. |

The [paired screenshots](gpui-player-and-match-parity.webp) show the resumed Indigo board, both Study reports, and opponent 30. All eight full-resolution pairs and the observed values are in `local-data/reviews/gpui-p2-e9427070/index.md` in the feature checkout. The integrated branch passed 962 enabled Rust tests, the opt-in PostgreSQL reconnect regression, and all 930 React unit tests. The standard workspace run skipped 176 opt-in tests. Workspace Clippy, formatting, the diff check, the release app build, and macOS signature verification passed.

## Findings during PR review

- **Analysis sources and units.** The native catalog now scopes position jobs before pagination. Moving between checker positions discards old pages and cursors. Both clients use the equity unit recorded for the calculation, including cubeless GNUbg analysis. They omit comparisons when a legacy result's unit cannot be established.
- **Library progress.** A game or position job now refreshes its owning match, which can show **Partial** as soon as that result commits. The match row and bulk panel read the same database snapshot when both are visible. The PostgreSQL reconnect regression runs in the default backend CI suite.
- **Notes.** The inspector and Move notes dialog share drafts by annotation target. Switching matches or closing the dialog preserves unsaved text, including a paste over the save limit. A delayed conflict response cannot replace another target’s draft.
- **Positions.** A failed or unreadable result page clears its decision references, preview and deck actions. The bookmark button reads membership for the selected occurrence before choosing Save or Remove.

## Extras → Play-turn latency

Both clients ran from `a766a2ec` for reproduction and `d700b7a1` for verification. They opened the same isolated PostgreSQL database on the same Mac, one client runtime at a time. History was filtered to **Play-turn latency**, newest first. The selected engine was GNUbg 1.08.003. This benchmark is independent of player identity. The **Standard** configuration preset stored 1-ply. Applying 2-ply in Settings without updating the preset made 2-ply the effective depth.

The fixture was `wc2014-checker-turns-v1`, protocol `gnubg-checker-turn-v2`, SHA-256 `a8a62033a61fc94cc9c7999bc16648ebd28acb3a75eeb8fdd126e6bcaba36230`. The first of 11 independent checkpoints is game 1, checker turn 1 of an 11-point match at 0–0. White has already rolled 6–2. Its GNUbg ID is `4HPwATDgc/ABMA:MAFrAQAAAAAE`. [Fixture](../../backend/src/benchmarks/play_turns_v1.json)

| Confirmed gap | Baseline observation | Correction |
| --- | --- | --- |
| Effective depth | React selected 2-ply. GPUI displayed 1-ply and submitted a run that completed at 1-ply. | GPUI now calls `BackendFacade::get_settings`. React’s `GET /api/settings` and the facade both read the effective `AppSettings`. An explicit benchmark depth selection still takes precedence. |
| Historical reference | For the same 126.44 ms result, React displayed the fixture ID, protocol, and checksum. GPUI omitted the ID. The German details also labeled the executable path with the English word “Path.” | The native row now shows the reference ID stored on the run next to its protocol and checksum. Its accessibility label uses the existing EN/DE catalog. Both clients show the executable path directly. |

React submits `POST /api/benchmarks/play` and reloads history with `GET /api/benchmarks`. GPUI uses `start_play_benchmark` and `list_benchmarks` on the facade. Both enter the same backend queue with a `PlayBenchmarkRequest`. The worker restores each checkpoint through the Playing adapter, records completed turns, and stores elapsed time divided by completed turns in `BenchmarkRun.average_turn_ms`. The recorded `play_reference` identifies the workload shown in history. [React requests](../../web/src/workspaces/extras/useBenchmarkRuns.ts) · [Native workspace](../../crates/neondojo-desktop/src/workspaces/extras/benchmark.rs) · [Facade](../../backend/src/facade/extras.rs) · [Measurement](../../backend/src/benchmarks/play_latency.rs) · [Persisted mean](../../backend/src/benchmarks/runner.rs)

| Run started in | Persisted run ID | Turns at 2-ply | React history | GPUI history |
| --- | --- | --- | --- | --- |
| React | `fead639a-d801-4488-8254-c45b7cd95c1f` | 11/11 | 129.92 ms | 129.92 ms |
| GPUI | `1b688233-80ab-4115-8489-49ed6376d6a6` | 11/11 | 127.60 ms | 127.60 ms |

Each result was reopened in the other client. Both showed **Completed** and the same fixture ID, protocol and SHA-256. German displayed decimal commas. English displayed decimal points. Running the measurements created zero library matches. React uses a depth dropdown and GPUI uses depth buttons.

The native check used the production shell, real backend, and a native macOS window at 1440 × 900. A temporary driver dispatched pointer events to the rendered controls and captured the window’s Metal frames. The macOS console was locked, so physical mouse input on an unlocked desktop remains unverified. Paired screenshots and the run records are in `local-data/reviews/play-benchmark-a766a2ec/` in the feature checkout.

The GPUI regression opens and closes a historical row and checks its recorded reference. It failed on the baseline and passed after the change. All 125 desktop tests, 13 backend benchmark tests (including seven opt-in cases), 14 React benchmark tests, and both play-turn Playwright tests passed. The feature-worktree release app built for Apple Silicon and passed strict code-signature verification.

## Prompt for the next migration pass

Choose an unverified workflow from the remaining live checks above. Review it against React on the same commit and fixture. Record the relevant profile, filters, and starting decision. Trace the browser result and native result through their existing interfaces to the owning backend type or rule. For each confirmed gap, reproduce the failure and implement the smallest change using the existing facade, shared board and localization. Run the focused regression, exercise the actual macOS workflow, and report both the matching result and any remaining difference.
