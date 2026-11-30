# Track B — Finder launch and PostgreSQL recovery

On 30 November 2026, the packaged GPUI client passed B1 and B2 on Apple Silicon macOS. The React reference reached the same Library and match in both checks. It scored **Friction** for each because starting and recovering the database connection required a separate server process. [Evaluation checklist](desktop-client-evaluation.md)

## B1 Cold launch

| Observed milestone, milliseconds | GPUI runs | GPUI median | React runs | React median |
| --- | ---: | ---: | ---: | ---: |
| Usable shell with Match database available | 851 / 846 / 837 | **846** | 554 / 550 / 542 | **550** |
| Library showing the Atlas Track A match rows | 1,266 / 1,266 / 1,297 | **1,266** | 943 / 932 / 930 | **932** |

**GPUI — Pass.** The timer started immediately before the mouse double-click on the selected app in Finder. It included LaunchServices, application startup, observation of the Home window, a click on **Match database**, and recognition of a populated row in the foreground window. The package located the checkout’s assessment `.env` after the copy was moved. Its access timestamp advanced on each retained launch. The file contained a harmless model setting. Three focused Rust tests covered the packaged path, dotenv parsing, and assessment configuration precedence. Live verification covered reading the file. No assessment was generated.

**React — Friction.** The timer started before spawning the release backend. The backend read its working directory’s `.env`; the first successful version response took 105 / 111 / 110 ms. The driver then started a fresh headed Chrome, navigated to the local service, clicked **Match database**, and waited for an enabled match row and two animation callbacks. A user needs a running backend and a browser navigation to reach the Library. A desktop launcher could perform both steps.

These are end-to-end observations with warm filesystem and database caches. GPUI used window capture and text recognition, while Chrome exposed the controls directly. The 334 ms difference between Library medians includes those different observation costs. It does not establish an application rendering speedup.

## B2 Unreachable PostgreSQL endpoint

| Client | Visible failure | Recovery and verification | Score |
| --- | --- | --- | --- |
| GPUI | After 15.87 s, Home showed “Settings could not be loaded.” The banner identified PostgreSQL and the pool timeout and offered **Try again**. | Click **Try again**, replace the URI in **PostgreSQL connection**, and click **Try again** in the dialog. The populated Library was observed 830 ms after the second click, in the same PID. A fresh Finder launch then used the saved URI and reopened WC2014. | **Pass** |
| React | The backend exited with status 1 after 15.01 s and logged `pool timed out while waiting for an open connection`. Chrome displayed `ERR_CONNECTION_REFUSED`. | Correct the URI in the server’s `.env`, restart the backend, and reload the same tab. The Library was observed 517 ms after restarting the server. The Standard profile and WC2014 match were available again. | **Friction** |

Recovery timings are single observations and exclude time spent editing the URI. The 15 s acquisition timeout belongs to the shared database pool. GPUI’s shell remains available to save a replacement bootstrap URI and restart its in-process runtime. The browser backend starts listening only after runtime initialization succeeds. Equivalent browser recovery would need a connection editor available while the server is down, or a change to server startup. [Database pool](../../backend/src/database_pool.rs) · [Native connection dialog](../../crates/neondojo-desktop/src/shell.rs) · [Browser server startup](../../backend/src/main.rs)

## Reproduction and scope

- Both clients used `b88c63e0b10f4a9e69212e1693efc8fc282878d1`, a Mac mini M4 Pro, 1440 × 900 logical content, and the same disposable PostgreSQL clone, `neondojo_e2e_b12boot_5b51f61265`. It contained 101 matches. The pretrial check found zero queued or running jobs. Chrome 158.0.8127.37 used port 18894; the existing 8787 service continued running.
- Start on Home with the English **Standard** profile. Open Match database with all databases selected and no player, date, or text filter. After timing, search for `WC2014` and open Akiko Yazawa vs. Douglas Mayfield. All six retained trials reached match `8ebc12e8-6947-4e55-9926-f97335970d6b`, game 1, checker ply 1, occurrence `78e7254b-3679-45d7-960e-58ddc1f4edad`. The browser checked the row ID, and GPUI recorded the selection in its isolated UI state.
- Build the package with `./tools/build_local_desktop.sh --locked` and the reference with `./tools/build_local_restart.sh`. The native test copy had a distinct bundle identifier and a small launcher to isolate its Application Support directory. Its shipped executable was byte-identical to the build output. Retained native launches read `bootstrap.json` with no exported database URL. A fallback pointed at a closed loopback port. For B2, set the bootstrap or server configuration to that closed port, then restore port 54329 through the respective recovery workflow.
- One client runtime ran at a time. Each client had an excluded warm-up followed by three fresh launches. Pair order was GPUI/React, React/GPUI, GPUI/React. Click timing, foreground window observations, selected-row IDs, and screenshots are in `local-data/reviews/desktop-b12-b88c63e0/`.
- An initial Finder pilot failed the disposable-database check. It was closed before Library interaction and excluded. The regular `ui-state.json` had a modification timestamp during that pilot; its prior contents were unavailable for comparison. The retained runs used a verified private state directory and checked live connections to the disposable database.
- A separate build setup issue surfaced in the fresh worktree. The browser restart script attempted `cargo clean` before its new target directory had a Cargo cache tag, and Cargo refused. Initializing the dedicated build directory and adding its cache tag allowed the documented script to finish. The failure occurred before any running service was stopped. [Restart script](../../tools/build_local_restart.sh)
