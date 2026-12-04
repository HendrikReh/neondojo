<img src="assets/neondojo-logo.svg" alt="A torii gate formed by backgammon points, with a checker as the rising sun" width="128" height="128">

# NeonDojo

<!-- The repository is private. Update the release badge and its tag link when publishing a release. -->
[![NeonDojo 2.0.0 release notes](https://img.shields.io/badge/release-2.0.0-2E7D32)](https://github.com/HendrikReh/neondojo/releases/tag/v2.0.0)
[![Requirements: macOS 14+ on Apple Silicon](https://img.shields.io/badge/macOS_14%2B-Apple_Silicon-24292F?logo=apple&logoColor=white)](#requirements)
[![NeonDojo Noncommercial License 1.0](https://img.shields.io/badge/license-Noncommercial-6E5494)](LICENSE)
[![NeonDojo manual](https://img.shields.io/badge/manual-NeonDojo-0969DA)](docs/user-guide/README.md)
[![NeonGammon manual](https://img.shields.io/badge/manual-NeonGammon-0969DA)](https://hendrikreh.github.io/neongammon/)

NeonDojo is a local backgammon study app for Apple Silicon Macs. Import a match, compare the checker plays and cube decisions you made with engine analysis, and turn missed decisions into practice cards. You can also play point matches and money games against GNU Backgammon (GNUbg) or the optional [NeonGammon](https://github.com/HendrikReh/neongammon) engine. The interface is available in English and German.

“Neon” is a nod to Arm’s Neon SIMD instructions, which let Apple Silicon apply one operation to several values at once.

The native macOS app uses GPUI and runs its Rust backend in-process. It is NeonDojo’s only user interface; the former React browser client has been removed. [Client comparison and maintenance decision](docs/reviews/gpui-client-retirement.md)

NeonDojo is moving its library from PostgreSQL to an embedded SQLite file. Today the main app keeps matches, analyses, and study history in PostgreSQL. [NeonDojo Standalone](#standalone-sqlite-decision-review) already runs its decision review on SQLite and needs no database server. The main app follows area by area. When it switches, a one-way transfer carries an existing PostgreSQL library into the new SQLite library. [Storage migration](docs/development/architecture.md#storage-migration) · [Port plan](docs/superpowers/plans/2026-12-03-sqlite-main-port.md)

[Quick start](#quick-start) · [Analyze your first match](#analyze-your-first-match) · [Features](#features) · [User guide](docs/user-guide/README.md) · [Developer documentation](#documentation) · [Changelog](CHANGELOG.md)

## Quick start

Run the following commands from the repository root on your Mac.

### Requirements

- An Apple Silicon Mac running macOS 14 or later, Rust (tested with 1.100.1), and Xcode with the Metal toolchain for the release app bundle.
- Docker Compose for the bundled PostgreSQL 17 database, or an existing PostgreSQL database for your library. The main app needs PostgreSQL until it has moved to SQLite. NeonDojo Standalone runs without it.
- GNUbg with its neural-network weights for analysis. Playing with GNUbg also requires its embedded Python module. Analysis and play have been tested with GNUbg 1.08.003.
- Optional NeonGammon engine. Install the locked ARM64 Python 3.12 environment. After launching the native app, enter the full path to that environment’s Python interpreter in **Settings → Engines → NeonGammon** and choose **Verify and save**. [Local NeonGammon installation](docs/open-sage-local.md#reproducible-installation)
- Optional TachiAI analysis, play, benchmarks and rollouts. Install BGBlitz in `/Applications/BGBlitz`; TachiAI reads its weights from there. [TachiAI](docs/reference/settings.md#tachiai)

### Database and engine

The main app stores its library in PostgreSQL. For the bundled database, start PostgreSQL and wait for its health check. Compose publishes it on `127.0.0.1:54329` by default and keeps the library in the `neondojo_postgres_data` volume. On first launch, NeonDojo initializes the schema in an empty database. Future releases may require a fresh database.

```sh
docker compose up -d --wait db
```

If you already have a library on another server or port, set `database_url` in `~/Library/Application Support/NeonDojo/bootstrap.json` before launch. If the app reports a connection failure, choose **Try again**, enter the connection URI for your library, and choose **Try again** to reconnect. [Connection troubleshooting](docs/user-guide/README.md#12-troubleshooting)

### Native macOS desktop app (GPUI)

Build the release bundle and open it.

```sh
./tools/build_local_desktop.sh --locked
open target/local-desktop/NeonDojo.app
```

When rebuilding while an older `NeonDojo.app` from that path is still open, pass `--restart` (`./tools/build_local_desktop.sh --restart --locked`) to quit the running instance cleanly before replacing the bundle and relaunch the new build; replacing a running macOS `.app` bundle on disk otherwise invalidates its code signature and breaks Accessibility window managers such as Raycast for the old process.

In **Settings → Engines**, choose **Check installation**. It evaluates a real position to verify GNUbg and its weights. If Finder cannot locate GNUbg, enter its full executable path, run the check, and choose **Apply**. For development, `cargo run --locked -p neondojo-desktop` starts the app from the checkout.

### Standalone SQLite decision review

NeonDojo Standalone is the first part of NeonDojo on SQLite. It reviews imported XG matches from one library file and needs neither PostgreSQL nor Docker. Build the standalone review bundle and launch it from Finder or the terminal.

```sh
./tools/build_local_desktop.sh --standalone-sqlite --locked
open "target/local-desktop/NeonDojo Standalone.app"
```

Choose **Import XG…** and select [WC2014.xg](backend/tests/fixtures/WC2014.xg). Choose **Last** to jump to game 10, ply 65, inspect the imported 3-ply bearoff evaluation, enter a decision note, and click **Save note**. After quitting and relaunching, the reviewer opens the most recently saved note and its board. The standalone app keeps its library in `~/Library/Application Support/NeonDojo Standalone/library.sqlite3`. To open another library file, start the app’s executable with `--sqlite-library /path/to/library.sqlite3`. [SQLite and native PostgreSQL catalog comparison](docs/reviews/sqlite-gpui-import-catalogs.md)

**Next cube** and **Previous cube** step through played cube actions across games. From the first WC2014 position, **Next cube** opens Douglas Mayfield’s game 1 double. The next cube action is Akiko Yazawa’s drop. Each has its own note and imported analysis. Saving a cube note makes that action the one the reviewer reopens on launch. [Cube decision and restart comparison](docs/reviews/sqlite-gpui-cube-review.md)

Choose **Decisions** in an open match to browse checker plays and cube decisions in game order. Filter by decision type or player, or choose **All errors** for graded mistakes. Select a row to open its board and imported analysis. A **No double** row opens the pre-roll board with the dice hidden. [WC2014 decision list comparison](docs/reviews/sqlite-gpui-decision-list.md)

Choose **Error search** to review one player’s imported mistakes across the library. Enter the full player name and choose checker plays, cube decisions, or both. Results start with the largest equity loss. Select a row to open its board and imported analysis. Choose **Error search** again to return to the same page and selection. [Library-wide error search comparison](docs/reviews/sqlite-gpui-error-search.md)

From **Error search**, choose **Practice results** to work through the current results page. Play a legal checker move or choose a cube action, then review the feedback from the imported XG evaluation. A legal answer without a comparable evaluation shows **Not evaluated**. Finish the round and choose **Close** to return to the same search. Open **Practice history** from Error search to see answer counts, best-answer counts, and mean equity loss by local day and player. Only scored answers count. Each is saved when you check it and included in SQLite backups. [WC2014 practice comparison](docs/reviews/sqlite-gpui-practice-results.md)

Choose **Import XG folder…** to import XG files from a folder and its subfolders. The importer skips hidden files and reports duplicates, failures, and unsupported files. Open **Match library** to browse the latest imports, or search for a filename or player using at least three characters. Clear the query and submit it to browse all matches again. Select a match to open its first checker decision. [Library workflow and timings](docs/reviews/sqlite-gpui-match-library.md)

Open a match and choose **Edit match details** to change its display name, played date, and event. Enter dates as `YYYY-MM-DD`. Clear the match name to display the original filename in the library. Edits are included in standalone backups. [Match edit verification and timings](docs/reviews/sqlite-gpui-match-details.md)

Choose **Back up…** to save a portable `.neondojo-sqlite` snapshot, including during an XG folder import. The snapshot contains matches and notes committed when the backup starts. Choose **Restore…** to validate a backup and open it as the active library. The app retains the previous library on disk and reopens the restored library on launch. Choose **Switch to previous library** to reopen the library that was active before the restore. You can use the same control to return to the restored library. [Live backup and restore comparison](docs/reviews/sqlite-gpui-backup-restore.md)

Choose **Save position** on a checker play or cube action, then open **Saved Positions** to find it by filename or player. Select the saved row to reopen that exact decision with its original board, note, and imported analysis. **Remove saved position** removes it from the collection.

In **Match library**, choose **Delete match…** and confirm the named match. Saved decisions remain available in **Saved Positions** with their notes and imported analysis. The source match and its unsaved decisions are removed. [WC2014 restart and PostgreSQL comparison](docs/reviews/sqlite-gpui-match-deletion.md)

## Analyze your first match

1. Press **⌘O** and choose the included [WC2014.xg](backend/tests/fixtures/WC2014.xg). It opens in **Analysis** with Akiko Yazawa and Douglas Mayfield, 10 games, and 460 positions. You can also import the smaller [tutorial.mat](backend/tests/fixtures/tutorial.mat).
2. In the header, open the numbered game between the arrows (for example, **Game 1/10 (0–0)**), or use the arrows to step through the games. Select a checker play in the move history to see the board before the play. Open **Checker → Candidate moves** to inspect the available analysis.
3. To analyze just that game, open **Analysis options** (the gear beside **Analyze**). Choose GNUbg, a depth, and the numbered game under **Analysis scope**, then click **Start**. The header shows the job’s progress. Choose **Entire match** when you want every game.
4. Once the job finishes, open the analysis selector in the header (initially **Automatic**). Under **Displayed analysis**, choose the saved GNUbg result. Select a move to compare the played line with the engine’s candidates, or open **Cube** to review cube decisions. [Analysis reference](docs/reference/analysis.md#analysis-workspace)
5. To practice that decision later, open **Study cards**, choose a deck (or enter a name and click **Create deck**), and select **Add current position**. In **Study → Flashcards & Anki**, select that deck and click **Review due cards**. Check your answer and rate the card to schedule the next review. [Studying a card](docs/user-guide/README.md#studying-a-card)

## Features

- **Match library.** Import MAT (including plain-text `.txt` transcripts), XG, SGF, BGF, and OGXM files individually or by folder. Review import notes, find duplicate matches, and export the original file, SGF, or XG. [Match library](docs/reference/library.md#match-databases)
- **Positions.** Search for an exact GNUbg Position ID to find each occurrence in its game and match context. Search analyzed decisions, save positions and searches, and practice similar positions. [Saved positions](docs/reference/library.md#saved-positions-and-searches)
- **Analysis.** Evaluate positions, games, and matches with GNUbg up to 5-ply, NeonGammon up to 4-ply, or [TachiAI](docs/reference/settings.md#tachiai), NeonDojo's port of BGBlitz's evaluator, up to 4-ply with the weights of a local BGBlitz install. Review dice equity, error statistics, and opening books. Inspect imported XG rollouts or use a verified NeonGammon 4.0.0 or later installation to roll out two checker plays or a cube decision. [Ply convention](docs/reference/settings.md#ply-convention) · [Position rollouts](docs/reference/analysis.md#position-rollouts)
- **Playing.** Play against GNUbg, NeonGammon or TachiAI in Competition, Training, Coach, or Tutor mode. NeonGammon offers difficulty presets and a 2-ply + Top-2 option for close checker decisions. [Playing](docs/reference/playing.md#playing-against-an-engine)
- **Study.** Review reports, optional AI assessments, and recurring mistakes. Practice with FSRS-scheduled flashcards and exchange decks and reviews with Anki. [Study](docs/reference/study.md#study)
- **Players and extras.** Merge player aliases, group profiles, run engine benchmarks and duels, or back up your library. [Player database](docs/reference/library.md#player-database) · [Extras](docs/reference/extras.md)

## Configuration

The native app includes nine built-in boards. To add your own BGBlitz archives, use **Settings → Board → Import BGBlitz ZIPs…**. [Board artwork](docs/reference/settings.md#board-artwork)

For optional AI assessments, open **Settings → AI provider**. Keep the default URL for OpenAI or enter an HTTPS base URL for a provider that implements Chat Completions. Choose a model, enter the API key, and select **Save provider**. Newly queued assessments use the saved settings immediately. [AI assessment](docs/reference/study.md#ai-assessment)

If you use the environment fallback, put `OPENAI_API_KEY` and optionally `NEONDOJO_ASSESSMENT_MODEL` in `~/Library/Application Support/NeonDojo/.env`. When upgrading from a bundle that read the packaging checkout’s `.env`, copy those entries into the per-user file, preserving any existing settings. Quit and reopen the app. This location works after moving or rebuilding the bundle. Values set in the app process’s environment take precedence over the file.

### Supported desktop resolutions

NeonDojo supports 1710×1112, 1920×1080, 2560×1440, 2560×1664, 3008×1692, 3360×1890, and 3840×2160. These are logical sizes, including the “Looks like” size on a scaled Mac display. The native app centers the window on first launch and restores the saved position and size on later launches. Both NeonDojo and NeonGammon target desktop use.

### Environment variables

The command-line backend reads its process environment and the `.env` in its working directory. To configure it, copy [.env.example](.env.example) to `.env` if you do not already have one. The native app reads bootstrap settings and supports a per-user `.env` in `~/Library/Application Support/NeonDojo/`. A development launch from the repository root can also read the checkout’s `.env`. [Native settings lookup](crates/neondojo-desktop/src/app_context.rs)

| Variable | Default | Purpose |
| --- | --- | --- |
| `DATABASE_URL` | `postgres://neondojo:neondojo_local@127.0.0.1:54329/neondojo` | PostgreSQL library connection of the main app |
| `NEONDOJO_DB_MAX_CONNECTIONS` | `32` | Connection pool limit per backend (1–1000). Allow room for all clients within the server’s `max_connections`. |
| `GNUBG_BIN` | `gnubg` | GNUbg executable until a path is saved in Settings. The native app also checks standard macOS binary directories. |
| `NEONDOJO_ANKI_PYTHON` | Anki Desktop’s Python on macOS when available, otherwise `python3` | Interpreter for third-party Anki deck imports |
| `NEONDOJO_ANKI_CONNECT_KEY` | unset | Key for a local AnkiConnect add-on that requires one |
| `OPENAI_API_KEY`, `NEONDOJO_ASSESSMENT_MODEL`, `NEONDOJO_ASSESSMENT_REASONING_EFFORT` | unset, `gpt-6.2-sol`, `high` | Environment configuration for optional AI assessment. Effort: `low`, `medium`, `high`, `xhigh` or `max` |
| `NEONDOJO_BIND` | `127.0.0.1:8787` | HTTP listen address of the command-line backend’s REST API. Requests must address `localhost`, `127.0.0.1`, or `[::1]`. [Local access](docs/development/api.md#local-access) |
| `RUST_LOG` | `neondojo=info,tower_http=info` | Command-line backend log filter |

Set `NEONDOJO_DB_PORT` to change the Compose host port (default `54329`), then update the app’s library connection to match. [Compose configuration](compose.yaml)

## Command-line backend and REST API

The native app is NeonDojo’s only user interface. The command-line backend `neondojo` serves the REST API, server-sent events, and the OpenAPI document on a loopback address for local tools and scripts. It does not serve a web interface. The storage migration retires the REST API when the main app switches to SQLite. [Health](http://127.0.0.1:8787/api/health) · [OpenAPI](http://127.0.0.1:8787/api/openapi.json) · [API reference](docs/development/api.md) · [Local access](docs/development/api.md#local-access)

### Restart NeonDojo locally on port 8787

1. Keep the existing library and `.env`, including any `DATABASE_URL` or `GNUBG_BIN` overrides from the previous launch. Start PostgreSQL if needed.
2. Run `./tools/build_local_restart.sh` from the repository root. It builds the Rust server from the current checkout and embeds the current migrations. Wait for it to print the new binary path before stopping the running server.
3. If a server is running, stop it with **Ctrl+C** in its terminal. For a background process, use `lsof -nP -iTCP:8787 -sTCP:LISTEN`, confirm the listener is `neondojo`, and send that PID `SIGTERM`. Wait for the port to be free.
4. Start the new binary from the repository root.

   ```sh
   NEONDOJO_BIND=127.0.0.1:8787 ./target/local-restart/neondojo
   ```

5. From another terminal, run `curl --fail --silent --show-error http://127.0.0.1:8787/api/health`. A status of `ok` confirms PostgreSQL responds and the GNUbg version is available. If either check fails, the endpoint returns HTTP 503 with `degraded`.

## Documentation

Read the [NeonDojo user guide](docs/user-guide/README.md) in this repository. [Local verification and releases](docs/development/testing.md#local-verification)

| Audience | Document | Contents |
| --- | --- | --- |
| Players | [User guide](docs/user-guide/README.md) | Guided tour of every workspace, learning paths by level, keyboard reference, troubleshooting and glossary |
| Detailed behavior | [Analysis](docs/reference/analysis.md) | Analysis workspace, candidate and cube review, displayed and imported analysis, opening books, game plans, error statistics, notes, time estimates and analysis jobs |
| | [Match library, positions and players](docs/reference/library.md) | Match databases, duplicate match finder, import formats and notes, saved positions, analyzed-decision search, similar positions and their practice, player database and virtual player profiles |
| | [Playing](docs/reference/playing.md) | Matches against GNUbg, NeonGammon or TachiAI, NeonGammon difficulty presets and 2-ply + Top-2, resigning, game results, feedback modes and the play API |
| | [Study](docs/reference/study.md) | Overview, reports, AI assessment, recurring mistakes, flashcards and Anki |
| | [Settings, engines and profiles](docs/reference/settings.md) | Settings, engine installations and threads, configuration profiles, themes and languages |
| | [Extras](docs/reference/extras.md) | Version information, engine benchmark, engine duels and database backup |
| | [HedgeHog comparison](docs/reference/hedgehog-comparison.md) | Feature comparison with HedgeHog |
| Developers | [API reference](docs/development/api.md) | Common REST endpoints, other endpoint groups and OpenAPI generation |
| | [Verification and tests](docs/development/testing.md) | Quality checks, local verification, SQLite tests, PostgreSQL and GNUbg integration tests, import corpus and native play tests |
| | [Architecture and data](docs/development/architecture.md) | Repository layout, storage migration from PostgreSQL to SQLite, SQLite stores, PostgreSQL schema baseline, storage of matches and positions, private demo data |
| | [UI navigation](docs/ui-navigation.md), [typography](docs/typography.md) and [action icons](docs/design/action-icons-proposal.md) | Text navigation, keyboard operation, type scale, tokens and Lucide action icons for interface changes |
| | [Local NeonGammon setup](docs/open-sage-local.md) | Installing and verifying the pinned NeonGammon release, measurements and limits |
| | [Engine duel CPU budget](docs/engine-duel-cpu-budget.md) | Concept for comparing engines with the same computing budget |
| | [Import corpus results](docs/import-corpus-results.md) | Results of importing the local match corpus |
| | [Repository guidance](AGENTS.md) | Rules for changes to this repository |

Dated plans and design specifications under [`docs/superpowers/`](docs/superpowers/) and product research under [`docs/research/`](docs/research/) record how features were planned. They are historical; the reference documents above describe the current behavior.

## License

You may use, modify, and share NeonDojo for noncommercial purposes, including personal study and free, unpaid instruction. Commercial use and the use of NeonDojo to prepare or deliver paid courses or coaching are prohibited. See the [NeonDojo Noncommercial License](LICENSE) for the full terms.
