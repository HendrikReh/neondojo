<img src="assets/neondojo-logo.svg" alt="A torii gate formed by backgammon points, with a checker as the rising sun" width="128" height="128">

# NeonDojo

<!-- The repository is private. Update the release badge and its tag link when publishing a release. -->
[![NeonDojo 2.0.0 release notes](https://img.shields.io/badge/release-2.0.0-2E7D32)](https://github.com/HendrikReh/neondojo/releases/tag/v2.0.0)
[![Requirements: macOS 14+ on Apple Silicon](https://img.shields.io/badge/macOS_14%2B-Apple_Silicon-24292F?logo=apple&logoColor=white)](#requirements)
[![NeonDojo Noncommercial License 1.0](https://img.shields.io/badge/license-Noncommercial-6E5494)](LICENSE)
[![NeonDojo manual](https://img.shields.io/badge/manual-NeonDojo-0969DA)](docs/user-guide/README.md)
[![NeonGammon manual](https://img.shields.io/badge/manual-NeonGammon-0969DA)](https://hendrikreh.github.io/neongammon/)

NeonDojo is a native macOS backgammon study and play application for Apple Silicon Macs, designed for dense desktop use with mouse and keyboard in English and German. Import matches, compare your checker plays and cube decisions against engine analysis, turn mistakes into FSRS flashcards, and play point matches or money games against the built-in **NeonGammon** Rust engine, **GNU Backgammon (GNUbg)**, or optional **TachiAI** (NeonDojo’s native port of BGBlitz’s evaluator).

> **Name & architecture.** “Neon” is a nod to Arm’s Neon SIMD instructions on Apple Silicon. The native GPUI desktop app runs its Rust backend in-process and is NeonDojo’s only user interface; the former React browser client has been removed ([maintenance decision](docs/reviews/gpui-client-retirement.md)).
>
> **Library storage.** NeonDojo keeps matches, analyses and study history in a local SQLite library. The desktop can transfer an existing PostgreSQL library into a new file and verify its contents before switching.

[Quick start](#quick-start) · [Analyze your first match](#analyze-your-first-match) · [Features](#features) · [Configuration](#configuration) · [User guide](docs/user-guide/README.md) · [Documentation](#documentation) · [Changelog](CHANGELOG.md)

## Quick start

Run the following commands from the repository root on an Apple Silicon Mac.

### Requirements

- **Mac & toolchain:** Apple Silicon Mac running macOS 14 or later, Rust (tested with 1.100.1), and Xcode with the Metal toolchain for building the release `.app` bundle.
- **NeonGammon — built in:** The default analysis and playing engine for new installations. Bundles the networks and bearoff database of NeonGammon 5.0.0 and runs its in-process Rust port (`crates/neongammon-engine`) with no Python setup. Supports 1–4 ply analysis, 1–3 ply play, **2-ply + Top-2**, opponent presets, rollouts, benchmarks, and duels. To build the app from source, extract the pinned NeonGammon 5.0.0 wheel's assets under `local-data/`. [NeonGammon](docs/neongammon-native.md#developer-setup)
- **GNUbg:** Required for GNUbg analysis (1–5 ply), MAT conversion, and play rules (playing against GNUbg also requires its embedded Python module). Tested with GNUbg 1.08.003.
- **TachiAI — optional:** NeonDojo’s native Rust port of BGBlitz’s evaluator (`crates/neondojo-tachiai`) for analysis, play, benchmarks, duels, and rollouts at 1–4 ply. NeonDojo does not ship BGBlitz’s weights; install BGBlitz in `/Applications/BGBlitz` (or set `NEONDOJO_BGBLITZ_HOME`) so TachiAI can read its `v6_192_nf` networks and Bebop bearoff database. [TachiAI](docs/reference/settings.md#tachiai)
- **PureTD — optional:** Embedded Apple Silicon Rust engine (`puretd-search` / `puretd-nn`) for 1–3 ply analysis (PureTD 0–2 ply), bot play, engine duels, practice grading, play feedback, benchmarks, and all-core stratified variance-reduced position rollouts. Place the exported BGNV weights and `bg_bearoff_c.bin` in `local-data/puretd` or set `NEONDOJO_PURETD_HOME` (dev builds also detect a sibling `puretd/local-exports`). [PureTD](docs/reference/settings.md#puretd)

### Library storage

The main app uses a SQLite file under `~/Library/Application Support/NeonDojo/` by default. **File → Library File…** shows the current library and lets you create or open another file.

For an existing PostgreSQL installation, close other clients that can write to the library, keep the old server available and choose **Transfer from PostgreSQL…**. Choose a new destination. The transfer compares every table’s row count and content hash and checks foreign keys before opening the copy. Keep the old database available for recovery until you have checked your matches and study history. Subsequent edits are saved in the selected SQLite library.

### Native macOS desktop app (GPUI)

Build the release `.app` bundle and launch it:

```sh
./tools/build_local_desktop.sh --locked
open target/local-desktop/NeonDojo.app
```

When rebuilding while an older `NeonDojo.app` from that path is open, pass `--restart` (`./tools/build_local_desktop.sh --restart --locked`) to quit the running instance cleanly before replacing the bundle and relaunching; overwriting a running macOS `.app` bundle invalidates its code signature and breaks Accessibility window managers such as Raycast for the old process. For rapid development launches from the checkout, run `tools/with_standalone_sqlite.sh cargo run --locked -p neondojo-desktop`.

After launching:

- **NeonGammon** is ready immediately and is the default analysis and playing engine; the workspace footer reports its status alongside GNUbg.
- Open **Settings → Engines** and choose **Check installation** to verify GNUbg and its weights against a real position. If GNUbg is not found automatically, enter its executable path, run the check, and choose **Apply**.

### Standalone SQLite decision review

**NeonDojo Standalone** is the first desktop surface on embedded SQLite. It reviews imported XG matches from a single library file and needs neither PostgreSQL nor Docker. Build and open it with:

```sh
./tools/build_local_desktop.sh --standalone-sqlite --locked
open "target/local-desktop/NeonDojo Standalone.app"
```

The standalone library lives at `~/Library/Application Support/NeonDojo Standalone/library.sqlite3`. Pass `--sqlite-library /path/to/library.sqlite3` to the executable to open another file.

- **Single-file and folder XG import:** Choose **Import XG…** (for example with the included [WC2014.xg](backend/tests/fixtures/WC2014.xg)) or **Import XG folder…** to import a directory tree recursively, skipping hidden files and reporting duplicates, failures, and unsupported files. [SQLite and PostgreSQL catalog comparison](docs/reviews/sqlite-gpui-import-catalogs.md) · [Library workflow and timings](docs/reviews/sqlite-gpui-match-library.md)
- **Checker & cube review with notes:** Step through checker plays (or jump with **Last** to game 10, ply 65 in WC2014) and cube actions (**Next cube** / **Previous cube**), inspect imported analyses, and save notes. Relaunching reopens the most recently saved note and its board. [Cube decision and restart comparison](docs/reviews/sqlite-gpui-cube-review.md)
- **Match decision list:** Open **Decisions** to browse checker plays and cube decisions in game order, filter by type, player, or **All errors**, and inspect **No double** pre-roll boards with dice hidden. [WC2014 decision list comparison](docs/reviews/sqlite-gpui-decision-list.md)
- **Cross-library error search & practice:** Open **Error search** to rank one player’s imported checker and cube mistakes across the library by equity loss, then choose **Practice results** to replay the current page against imported XG evaluations and review daily accuracy in **Practice history**. [Library-wide error search comparison](docs/reviews/sqlite-gpui-error-search.md) · [WC2014 practice comparison](docs/reviews/sqlite-gpui-practice-results.md)
- **Match library, editing & saved positions:** Search matches by filename or player (3+ characters), edit display name, played date (`YYYY-MM-DD`), and event via **Edit match details**, bookmark decisions in **Saved Positions**, and delete source matches while retaining saved positions and their notes. [Match edit verification](docs/reviews/sqlite-gpui-match-details.md) · [Match deletion comparison](docs/reviews/sqlite-gpui-match-deletion.md)
- **Online backup & restore:** Choose **Back up…** to write a portable `.neondojo-sqlite` snapshot (even while a folder import is running), **Restore…** to validate and switch to a backup while keeping the prior library on disk, and **Switch to previous library** to toggle back. [Live backup and restore comparison](docs/reviews/sqlite-gpui-backup-restore.md)

Pass `--main-library <path>` to the main desktop executable to override the library saved in `bootstrap.json` for one launch.

## Analyze your first match

1. Press **⌘O** and select the included [WC2014.xg](backend/tests/fixtures/WC2014.xg) (Akiko Yazawa vs. Douglas Mayfield, 10 games, 460 positions) or the smaller [tutorial.mat](backend/tests/fixtures/tutorial.mat). It opens directly in **Analysis**.
2. In the header, pick a game between the arrows (for example, **Game 1/10 (0–0)**) and select a checker play in the move history to view the pre-move board. Open **Checker → Candidate moves** to inspect available evaluations.
3. Open **Analysis options** (the gear beside **Analyze**), choose **NeonGammon** or **GNUbg**, select a depth and scope (a single game or **Entire match**), and click **Start**. Progress updates live in the header.
4. Once the job finishes, switch **Displayed analysis** in the header selector (initially **Automatic**) to the saved engine result. Compare played lines with candidates or switch to **Cube** to inspect cube decisions. [Analysis reference](docs/reference/analysis.md#analysis-workspace)
5. To drill a decision later, open **Study cards**, pick or create a deck, and choose **Add current position**. Then open **Study → Flashcards & Anki**, select the deck, click **Review due cards**, check your answer, and submit an FSRS rating. [Studying a card](docs/user-guide/README.md#studying-a-card)

## Features

- **Match library:** Import MAT (including `.txt` transcripts), XG, SGF, BGF, and OGXM files individually or by folder (scanned in the background). Review import warnings, detect duplicates, filter by player or localized date, and export original files, SGF, or XG. [Match library](docs/reference/library.md#match-databases)
- **Positions:** Search by exact 80-bit GNUbg Position ID to jump to every occurrence in its game and match context, query analyzed decisions across the library, save positions and filters, and practice similar positions. [Saved positions](docs/reference/library.md#saved-positions-and-searches)
- **Analysis:** Evaluate positions, games, and matches with built-in **NeonGammon** (1–4 ply), **GNUbg** (1–5 ply), optional [**TachiAI**](docs/reference/settings.md#tachiai) (1–4 ply, reading a local BGBlitz install), or optional [**PureTD**](docs/reference/settings.md#puretd) (1–3 ply, embedded Rust engine). Review dice equity, error statistics, game plans, and opening books. Inspect imported XG rollouts or run local checker and cube rollouts with NeonGammon or TachiAI. [Ply convention](docs/reference/settings.md#ply-convention) · [Position rollouts](docs/reference/analysis.md#position-rollouts)
- **Playing:** Play point matches and money games in **Competition**, **Training**, **Coach**, or **Tutor** mode against NeonGammon, GNUbg, TachiAI, or PureTD, with calibrated NeonGammon difficulty presets and **2-ply + Top-2 (10 mEq)** for close checker decisions. [Playing](docs/reference/playing.md#playing-against-an-engine)
- **Study:** Review performance reports, optional OpenAI / Chat Completions AI match assessments, and recurring mistakes. Practice with FSRS-scheduled flashcards graded against your configured error threshold, and exchange decks and reviews with Anki. [Study](docs/reference/study.md#study)
- **Players and extras:** Merge player aliases, manage virtual player profiles, run engine benchmarks and resumable engine duels, and create portable database backups. [Player database](docs/reference/library.md#player-database) · [Extras](docs/reference/extras.md)

## Configuration

### Board artwork and appearance

NeonDojo ships with nine built-in boards and three interface themes (**Graphite**, **Club**, **Paper** in Light, Dark, or System mode). In **Settings → Board**, mix and match the playing surface, checker set, doubling cube, and dice independently, save combinations as named custom themes with **Save theme…**, or import third-party BGBlitz archives via **Import BGBlitz ZIPs…**. [Board artwork](docs/reference/settings.md#board-artwork)

### Optional AI assessments

Open **Settings → AI provider** to configure OpenAI (default `gpt-6.2-sol` with configurable reasoning effort) or any HTTPS Chat Completions endpoint. Credentials are stored in a private local file. Alternatively, configure `OPENAI_API_KEY` and `NEONDOJO_ASSESSMENT_MODEL` in `~/Library/Application Support/NeonDojo/.env` (values in the process environment take precedence over the file; restart the app after editing `.env`). [AI assessment](docs/reference/study.md#ai-assessment)

### Supported desktop resolutions

NeonDojo supports `1710×1112`, `1920×1080`, `2560×1440`, `2560×1664`, `3008×1692`, `3360×1890`, and `3840×2160` logical points (including macOS “Looks like” scaled sizes). The native app centers its window on first launch and restores its saved position and size afterwards. Mobile devices are outside the product scope.

### Environment variables

The native app reads bootstrap settings and `~/Library/Application Support/NeonDojo/.env`, plus a checkout’s `.env` during development launches. [Native settings lookup](crates/neondojo-desktop/src/app_context.rs)

| Variable | Default | Purpose |
| --- | --- | --- |
| `DATABASE_URL` | `postgres://neondojo:neondojo_local@127.0.0.1:54329/neondojo` | Legacy PostgreSQL source for a one-way library transfer |
| `GNUBG_BIN` | `gnubg` | GNUbg executable until saved in Settings (the native app also checks standard macOS binary directories) |
| `NEONDOJO_BGBLITZ_HOME` | `/Applications/BGBlitz` | Local BGBlitz installation directory from which optional TachiAI reads its `v6_192_nf` networks and Bebop bearoff database |
| `NEONDOJO_PURETD_HOME` | unset (`local-data/puretd` or sibling `puretd/local-exports`) | Directory holding PureTD's exported BGNV weights and `bg_bearoff_c.bin` bearoff tables |
| `NEONDOJO_ANKI_PYTHON` | Anki Desktop’s Python on macOS, else `python3` | Interpreter for third-party Anki `.apkg` deck imports |
| `NEONDOJO_ANKI_CONNECT_KEY` | unset | API key for a local AnkiConnect add-on when required |
| `OPENAI_API_KEY`, `NEONDOJO_ASSESSMENT_MODEL`, `NEONDOJO_ASSESSMENT_REASONING_EFFORT` | unset, `gpt-6.2-sol`, `high` | Environment fallback for optional AI assessments (`low`, `medium`, `high`, `xhigh`, or `max`) |

## Documentation

Browse the [NeonDojo user guide](docs/user-guide/README.md) or check [local verification and releases](docs/development/testing.md#local-verification) before committing or packaging.

| Audience | Document | Contents |
| --- | --- | --- |
| Players | [User guide](docs/user-guide/README.md) | Guided tour of every workspace, learning paths by level, keyboard reference, troubleshooting, and glossary |
| Feature reference | [Analysis](docs/reference/analysis.md) | Analysis workspace, candidate and cube review, displayed and imported analysis, opening books, game plans, error statistics, notes, time estimates, and analysis jobs |
| | [Match library, positions and players](docs/reference/library.md) | Match databases, duplicate detection, import formats and notes, saved positions, analyzed-decision search, similar positions and practice, player database, and virtual profiles |
| | [Playing](docs/reference/playing.md) | Matches against NeonGammon, GNUbg, or TachiAI, difficulty presets, 2-ply + Top-2, resigning, game results, feedback modes, and the play API |
| | [Study](docs/reference/study.md) | Overview, reports, AI assessment, recurring mistakes, flashcards, and Anki |
| | [Settings, engines and profiles](docs/reference/settings.md) | Settings, engine installations and thread budgets, configuration profiles, custom board themes, and languages |
| | [Extras](docs/reference/extras.md) | Version information, engine benchmarks, engine duels, and database backup |
| | [HedgeHog comparison](docs/reference/hedgehog-comparison.md) | Feature comparison with HedgeHog |
| Developers | [API reference](docs/development/api.md) | In-process desktop backend and archived REST contract |
| | [Verification and tests](docs/development/testing.md) | Quality checks, `tools/verify_local.sh`, SQLite tests, legacy transfer and GNUbg integration tests, TachiAI checks against BGBlitz, import corpus, and native play tests |
| | [Architecture and data](docs/development/architecture.md) | Repository layout, PostgreSQL-to-SQLite migration, SQLite stores, PostgreSQL schema baseline, match/position storage, and private demo data |
| | [UI navigation](docs/ui-navigation.md), [typography](docs/typography.md), and [action icons](docs/design/action-icons-proposal.md) | Text navigation, keyboard operation, type scale, tokens, and Lucide action icons |
| | [NeonGammon](docs/neongammon-native.md) | The built-in NeonGammon engine, its bundled assets, verification, measurements, and the history of the retired Python engine |
| | [Engine duel CPU budget](docs/engine-duel-cpu-budget.md) | Comparing engines under an equal CPU budget |
| | [Import corpus results](docs/import-corpus-results.md) | Results of importing the local match corpus |
| | [Repository guidance](AGENTS.md) | Rules and verification checklist for repository changes |

Historical design specs under [`docs/superpowers/`](docs/superpowers/) and product research under [`docs/research/`](docs/research/) document how features were planned; the reference docs above reflect current behavior.

## License

You may use, modify, and share NeonDojo for noncommercial purposes, including personal study and free, unpaid instruction. Commercial use and the use of NeonDojo to prepare or deliver paid courses or coaching are prohibited. See the [NeonDojo Noncommercial License](LICENSE) for the full terms.
