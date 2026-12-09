<img src="assets/neondojo-logo.svg" alt="A torii gate formed by backgammon points, with a checker as the rising sun" width="128" height="128">

# NeonDojo

<!-- The repository is private. Update the release badge and its tag link when publishing a release. -->
[![NeonDojo 2.0.1 release notes](https://img.shields.io/badge/release-2.0.1-2E7D32)](https://github.com/HendrikReh/neondojo/releases/tag/v2.0.1)
[![Requirements: macOS 14+ on Apple Silicon](https://img.shields.io/badge/macOS_14%2B-Apple_Silicon-24292F?logo=apple&logoColor=white)](#requirements)
[![NeonDojo Noncommercial License 1.0](https://img.shields.io/badge/license-Noncommercial-6E5494)](LICENSE)
[![NeonDojo manual](https://img.shields.io/badge/manual-NeonDojo-0969DA)](docs/user-guide/README.md)
[![NeonGammon manual](https://img.shields.io/badge/manual-NeonGammon-0969DA)](https://hendrikreh.github.io/neongammon/)

NeonDojo is a native macOS backgammon study and play application for Apple Silicon Macs, designed for dense desktop use with mouse and keyboard in English and German. Import matches, compare checker plays and cube decisions across engines, run local rollouts, turn mistakes into FSRS flashcards (with native `.ndeck` and Anki `.apkg`/`.colpkg` support), and play matches or money sessions against built-in **NeonGammon**, embedded **PureTD**, **GNU Backgammon (GNUbg)**, or optional **TachiAI** (NeonDojo's native port of BGBlitz's evaluator).

> **Name & architecture.** “Neon” nods to Arm's Neon SIMD instructions on Apple Silicon. The native GPUI desktop app runs its Rust backend in process over a local SQLite 3.51.3 library (`rusqlite` 0.39.0) and is NeonDojo's only user interface ([maintenance decision](docs/reviews/gpui-client-retirement.md)). Mobile devices are outside the product scope.

[Start by role](#start-by-role) · [Quick start](#quick-start) · [Analyze your first match](#analyze-your-first-match) · [Features](#features) · [Configuration](#configuration) · [Documentation](#documentation) · [Changelog](CHANGELOG.md)

---

## Start by role

| Who you are | Go here |
| --- | --- |
| **Player / Learner** | [Analyze your first match](#analyze-your-first-match) · [Illustrated User Guide](docs/user-guide/README.md) · [Feature Reference](docs/index.md#feature-reference) |
| **Tester / QA** | [Tester & QA Guide](docs/testing/README.md) · [Automated Verification & Test Suites](docs/development/testing.md) · [Standalone decision reviewer](#standalone-sqlite-decision-review) |
| **Developer / Contributor** | [Building from source](#native-macos-desktop-app-gpui) · [Architecture & Storage](docs/development/architecture.md) · [Backend Facade & API](docs/development/api.md) · [Repository guidance](AGENTS.md) |

---

## Quick start

### Requirements

- **Mac:** Apple Silicon Mac running macOS 14 or later.
- **NeonGammon (5.0.0) — built in:** Default analysis and playing engine for new installations. Runs in process (`crates/neongammon-engine`) with bundled `stage11r` networks and bearoff database, requiring no Python setup. Supports 1–4 ply analysis, 1–2 ply play, **2-ply + Top-2 (10 mEq)**, four calibrated difficulty presets (including Full Strength at 3-ply checker / 2-ply cube), rollouts, benchmarks, and duels. When building from source, extract the pinned 5.0.0 wheel's assets under `local-data/` ([developer setup](docs/neongammon-native.md#developer-setup)).
- **PureTD (0.1.2) — embedded:** Self-play reinforcement-learning Rust engine (`puretd-search` / `puretd-nn`) supporting 1–4 ply analysis (4-ply cube, 3-ply checker), 1–3 ply play and duels, practice grading, benchmarks, and all-core stratified variance-reduced rollouts. Release bundles include its two production networks and `bg_bearoff_c.bin`; for local source builds, place exported assets in `local-data/puretd`, set `NEONDOJO_PURETD_HOME`, or keep a sibling `../puretd/local-exports` directory ([PureTD](docs/reference/settings.md#puretd)).
- **GNUbg — required for GNUbg analysis, MAT imports, and play rules:** Supports 1–5 ply analysis and 1–3 ply play; playing against any engine also requires GNUbg's embedded Python module for rules and scoring. Tested with GNUbg 1.08.003.
- **TachiAI — optional:** Native Rust port of BGBlitz's evaluator (`crates/neondojo-tachiai`) for 1–4 ply analysis, play, duels, benchmarks, and bit-exact rollouts. NeonDojo never ships BGBlitz's weights; install BGBlitz in `/Applications/BGBlitz` (or set `NEONDOJO_BGBLITZ_HOME`) to read its `v6_192_nf` networks and Bebop bearoff database ([TachiAI](docs/reference/settings.md#tachiai)).
- **Building from source:** Rust (tested with 1.100.1), Xcode with the Metal toolchain (`xcrun -f metal`), the sibling `../puretd` checkout (referenced as path crates in `backend/Cargo.toml`), and extracted NeonGammon 5.0.0 assets under `local-data/`.

### Library storage

NeonDojo stores matches, analyses, notes, and study history in `~/Library/Application Support/NeonDojo/library.sqlite3` by default. Use **File → Library File…** to create or switch libraries, or pass `--main-library <path>` to override `bootstrap.json` for a single launch.

- On its first open of an older main library, NeonDojo saves a pre-upgrade `NeonDojo-before-v…` snapshot beside the file before migrating.
- To import an existing `NeonDojo Standalone` library, choose **Extras → Database backup → Import NeonDojo Standalone library**.

### Native macOS desktop app (GPUI)

Build the release `.app` bundle from the repository root and launch it:

```sh
./tools/build_local_desktop.sh --locked
open target/local-desktop/NeonDojo.app
```

When rebuilding while an older `NeonDojo.app` from that path is running, pass `--restart` (`./tools/build_local_desktop.sh --restart --locked`) so the script quits the running instance cleanly before replacing the bundle (overwriting a running `.app` invalidates its macOS code signature and breaks Accessibility window managers such as Raycast for the old process). For fast dev launches from the checkout, run `cargo run --locked -p neondojo-desktop`.

After launching:

1. **NeonGammon** is ready immediately as the default engine; check status dots in the workspace footer and full engine details in **NeonDojo → About NeonDojo**.
2. Open **Settings → Engines** and click **Check installation** to verify GNUbg and its weights against a real position (if not found automatically, enter its path, run the check, and click **Apply**).

### Standalone SQLite decision review

**NeonDojo Standalone** is a lightweight companion app for reviewing imported XG matches in its own SQLite library (`~/Library/Application Support/NeonDojo Standalone/library.sqlite3`; override with `--sqlite-library <path>`):

```sh
./tools/build_local_desktop.sh --standalone-sqlite --locked
open "target/local-desktop/NeonDojo Standalone.app"
```

It supports recursive XG folder import, checker and cube review with persistent notes, filterable match decision lists, cross-library error search and practice, match metadata editing, bookmarked **Saved Positions**, and online `.neondojo-sqlite` backup, restore, and previous-library switching. See the [Standalone QA checklist](docs/testing/README.md#standalone-sqlite-app-smoke-checklist) and [Standalone storage architecture](docs/development/architecture.md#standalone-sqlite-library).

---

## Analyze your first match

1. Press **⌘O** and select the included [WC2014.xg](backend/tests/fixtures/WC2014.xg) (Akiko Yazawa vs. Douglas Mayfield, 10 games, 460 positions) or [tutorial.mat](backend/tests/fixtures/tutorial.mat). It opens directly in **Analysis**.
2. Pick a game in the header (for example **Game 1/10 (0–0)**) and select a checker move in the move history to view the pre-move board and **Checker → Candidate moves**.
3. Open **Analysis options** (the gear beside **Analyze**), choose **NeonGammon**, **PureTD**, **GNUbg**, or **TachiAI**, pick a depth and scope (current game or **Entire match**), and click **Start**. Progress and remaining time update live in the header.
4. Once finished, select the saved result under **Displayed analysis** in the header (initially **Automatic**), inspect candidate moves or **Compare moves**, or switch to **Cube** to review doubling decisions ([Analysis guide](docs/user-guide/analysis.md)).
5. Open **Study cards**, pick or create a deck, and click **Add current position**. Then open **Study → Flashcards & Anki**, click **Review due cards**, play your answer on the board, and submit an FSRS rating ([Studying a card](docs/user-guide/study.md#studying-a-card)).

---

## Features

- **Match library:** Import MAT (including `.txt` transcripts), XG, SGF, BGF, and OGXM files individually or by folder (scanned in the background), detect duplicates by played record, filter by player/metadata/localized date, inspect import notes, and export originals, SGF, or XG ([Match library](docs/reference/library.md#match-databases)).
- **Positions:** Search exact 80-bit GNUbg Position IDs, query all analyzed decisions of a player by away score/cube/game plan/loss, bookmark positions, find and practice similar boards, and save reusable searches ([Saved positions](docs/reference/library.md#saved-positions-and-searches)).
- **Analysis & rollouts:** Evaluate positions, games, matches, and 36-roll **Dice equity** grids with **NeonGammon** (1–4 ply), **GNUbg** (1–5 ply), **PureTD** (1–4 ply), or optional **TachiAI** (1–4 ply). Compare candidates across engines, consult BackgammonDB or XG opening books, inspect imported XG rollouts, and run local checker and cube rollouts with NeonGammon, TachiAI, or PureTD ([Analysis](docs/reference/analysis.md#analysis-workspace) · [Rollouts](docs/reference/analysis.md#position-rollouts)).
- **Playing:** Play point matches or money games in **Competition**, **Training**, **Coach**, or **Tutor** mode against NeonGammon (with calibrated presets and **2-ply + Top-2**), GNUbg, PureTD, or TachiAI — or play **Two Humans** with optional **Manual** dice and **Take back** ([Playing](docs/reference/playing.md#playing-against-an-engine)).
- **Study & Anki:** Drill recurring mistakes by game plan, inspect learning reports and optional AI match assessments, practice with FSRS flashcards graded against your configured **Error** threshold, export portable `.ndeck` or `.apkg` decks, import third-party `.apkg`/`.colpkg` packages up to 1 GiB natively in Rust (including interactive XG2Anki boards), and sync reviews with Anki Desktop via AnkiConnect ([Study](docs/reference/study.md#study)).
- **Players & Extras:** Merge player aliases, consolidate accounts under virtual profiles, track PR trends, run engine benchmarks and resumable paired engine duels, and create portable `.neondojo-sqlite` backups ([Player database](docs/reference/library.md#player-database) · [Extras](docs/reference/extras.md)).

---

## Configuration

### Board artwork and appearance

Nine built-in boards (**Forest**, **Walnut**, **Slate**, **Moonstone**, **Viridian**, **Terra Rossa**, **Ion**, **Pelagic**, **Carbon**) and three interface themes (**Graphite**, **Club**, **Paper** in Light, Dark, or System mode). In **Settings → Board**, mix surfaces, checkers, cubes, and dice independently, customize hover move-preview arrows, save custom combinations with **Save theme…**, or import BGBlitz archives via **Import BGBlitz ZIPs…** ([Board artwork](docs/reference/settings.md#board-artwork)).

### Optional AI assessments

Configure OpenAI (default `gpt-6.2-sol`, configurable reasoning effort) or any HTTPS Chat Completions endpoint in **Settings → AI provider** (credentials are saved with `0600` permissions in `~/Library/Application Support/NeonDojo/assessment-provider.json`). Environment fallback via `~/Library/Application Support/NeonDojo/.env` or process environment variables is also supported ([AI assessment](docs/reference/study.md#ai-assessment)).

### Supported desktop resolutions

`1710×1112`, `1920×1080`, `2560×1440`, `2560×1664`, `3008×1692`, `3360×1890`, and `3840×2160` logical points (including macOS “Looks like” scaled sizes). The app centers its window on first launch and persists window bounds locally.

### Environment variables

The native app reads `~/Library/Application Support/NeonDojo/bootstrap.json` and `.env` (plus a checkout `.env` during dev launches; see [`app_context.rs`](crates/neondojo-desktop/src/app_context.rs)).

| Variable | Default | Purpose |
| --- | --- | --- |
| `GNUBG_BIN` | `gnubg` | GNUbg executable fallback until saved in Settings (app also probes `/opt/homebrew/bin` and `/usr/local/bin`) |
| `NEONDOJO_NEONGAMMON_ASSETS` | bundled / `local-data/neongammon-5.0.0/assets` | Override directory for NeonGammon 5.0.0 models and `bearoff_1sided.db` |
| `NEONDOJO_PURETD_HOME` | bundled / `local-data/puretd` / sibling `puretd/local-exports` | Directory holding PureTD's BGNV weights and `bg_bearoff_c.bin` |
| `NEONDOJO_BGBLITZ_HOME` | `/Applications/BGBlitz` | Local BGBlitz installation directory for optional TachiAI weights and Bebop bearoff DB |
| `NEONDOJO_ANKI_CONNECT_KEY` | unset | API key for a local AnkiConnect add-on when required |
| `OPENAI_API_KEY`, `NEONDOJO_ASSESSMENT_MODEL`, `NEONDOJO_ASSESSMENT_REASONING_EFFORT` | unset, `gpt-6.2-sol`, `high` | Environment fallback for optional AI assessments (`low`, `medium`, `high`, `xhigh`, `max`) |

---

## Documentation

Browse the [Documentation Home](docs/index.md) or jump straight to the track for your role:

### For Players & Learners

| Document | Contents |
| --- | --- |
| [User Guide: Overview](docs/user-guide/README.md) | Getting started, workspace map, typical study loop, and chapter index |
| [1. Playing](docs/user-guide/playing.md) | Bot and Two Humans setup, manual dice, play modes, moving checkers, cube, and hints |
| [2. Analysis](docs/user-guide/analysis.md) | Candidate moves, opening books, Compare moves, rollouts, dice equity, Statistics, Cube, Notes, and Study cards |
| [3. Study & Flashcards](docs/user-guide/study.md) | Daily overview, FSRS flashcards, `.ndeck` & Anki packages, AI assessments, recurring mistakes, and history |
| [4. Library, Positions & Players](docs/user-guide/library.md) | Saved positions, all analyzed decisions, match collections, imports, duplicates, and player profiles |
| [5. Extras, Profiles & Settings](docs/user-guide/settings-and-extras.md) | Benchmarks, engine duels, database backups, configuration profiles, themes, error grades, and engines |
| [6. Learning Paths, Shortcuts & Help](docs/user-guide/reference-and-help.md) | Study plans (Novice / Advanced / Pro), full keyboard reference, troubleshooting, and glossary |
| [Feature Reference](docs/index.md#feature-reference) | Exact rules, limits, and edge cases for [Playing](docs/reference/playing.md), [Analysis](docs/reference/analysis.md), [Library & Positions](docs/reference/library.md), [Study & Anki](docs/reference/study.md), [Settings & Engines](docs/reference/settings.md), [Extras](docs/reference/extras.md), and [HedgeHog comparison](docs/reference/hedgehog-comparison.md) |

### For Testers & QA

| Document | Contents |
| --- | --- |
| [Tester & QA Guide](docs/testing/README.md) | Disposable library setup, release smoke checklists, opening-book & Anki `.apkg` checks, Standalone checklist |
| [Automated Verification & Test Suites](docs/development/testing.md) | `tools/verify_local.sh`, Cargo/SQLite/query-plan tests, NeonGammon & TachiAI oracle parity, Anki fidelity, handbook checks, and release packaging |
| [Import Corpus Results](docs/import-corpus-results.md) | Historical local match-corpus import checks and corpus testing workflow |

### For Developers

| Document | Contents |
| --- | --- |
| [Architecture & Storage](docs/development/architecture.md) | Workspace crate layout, engine providers, SQLite single-writer stores and schemas, match/position storage, demo data |
| [Backend Facade & API](docs/development/api.md) | In-process `CoreRuntime`, `BackendFacade` domain modules, `TokioBridge`, errors, and push event streams |
| [NeonGammon Engine](docs/neongammon-native.md) | Built-in NeonGammon 5.0.0 Rust port, wheel extraction, packaging, parity checks, and history |
| [Engine Duel CPU Budget](docs/engine-duel-cpu-budget.md) | Measuring and comparing engines under a fair CPU budget |
| [UI Navigation](docs/ui-navigation.md), [Typography](docs/typography.md), [Action Icons](docs/design/action-icons-proposal.md) | Native GPUI navigation patterns, keyboard focus rules, type scale, and Lucide icon catalog |
| [Repository Guidance](AGENTS.md) & [Backend Guidance](backend/AGENTS.md) | Contributor rules, invariants, and verification checklists |

Historical design specs under [`docs/superpowers/`](docs/superpowers/), engineering measurements under [`docs/reviews/`](docs/reviews/), and product research under [`docs/research/`](docs/research/) document how features were planned and evaluated; the guides and references above reflect current behavior.

---

## License

You may use, modify, and share NeonDojo for noncommercial purposes, including personal study and free, unpaid instruction. Commercial use and the use of NeonDojo to prepare or deliver paid courses or coaching are prohibited. See the [NeonDojo Noncommercial License](LICENSE) for the full terms.
