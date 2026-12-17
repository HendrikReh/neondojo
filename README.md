<h1 id="neondojo">
  <img src="assets/neondojo-banner.svg" alt="NeonDojo — Backgammon study &amp; play" width="100%">
</h1>

<!-- Update the release badge and its tag link when publishing a release. -->
[![NeonDojo 2.11.0 release notes](https://img.shields.io/badge/release-2.11.0-2E7D32)](https://github.com/HendrikReh/neondojo/releases/tag/v2.11.0)
[![Requirements: macOS 14+ on Apple Silicon](https://img.shields.io/badge/macOS_14%2B-Apple_Silicon-24292F?logo=apple&logoColor=white)](#requirements)
[![NeonDojo Noncommercial License 1.1](https://img.shields.io/badge/license-Noncommercial-6E5494)](LICENSE)
[![NeonDojo manual](https://img.shields.io/badge/manual-NeonDojo-0969DA)](docs/user-guide/README.md)
[![NeonGammon manual](https://img.shields.io/badge/manual-NeonGammon-0969DA)](https://hendrikreh.github.io/neongammon/)

NeonDojo is a native macOS backgammon study and play application for Apple Silicon Macs, designed for dense desktop use with mouse and keyboard in English and German. Import matches, compare checker plays and cube decisions across engines, run local rollouts, turn mistakes into FSRS flashcards (with native `.ndeck` and Anki `.apkg`/`.colpkg` support), and play matches or money sessions against built-in **NeonGammon**, embedded **PureTD**, **GNU Backgammon (GNUbg)**, or optional **TachiAI** (NeonDojo's native port of BGBlitz's evaluator).

[![NeonDojo in Tutor mode showing White’s legal moves for a 6–1 roll against NeonGammon](docs/user-guide/images/playing-match.webp)](docs/user-guide/images/playing-match.webp)

> **Name & architecture.** “Neon” nods to Arm's Neon SIMD instructions on Apple Silicon. The native GPUI desktop app runs its Rust backend in process over a local SQLite 3.51.3 library (`rusqlite` 0.39.0) and is NeonDojo's only user interface ([maintenance decision](docs/reviews/gpui-client-retirement.md)). Mobile devices are outside the product scope.

[Start by role](#start-by-role) · [Quick start](#quick-start) · [Analyze your first match](#analyze-your-first-match) · [Features](#features) · [Configuration](#configuration) · [Documentation](#documentation) · [Changelog](CHANGELOG.md)

---

## Start by role

| Who you are | Go here |
| --- | --- |
| **Player / Learner** | [Analyze your first match](#analyze-your-first-match) · [Illustrated User Guide](docs/user-guide/README.md) · [Feature Reference](docs/index.md#feature-reference) |
| **Tester / QA** | [Tester & QA Guide](docs/testing/README.md) · [Automated Verification & Test Suites](docs/development/testing.md) |
| **Engine researcher** | [NeonGammonSuite training](#neongammonsuite-training) · [Shared experiment register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md) |
| **Developer / Contributor** | [Building from source](#native-macos-desktop-app-gpui) · [Architecture & Storage](docs/development/architecture.md) · [Backend Facade & API](docs/development/api.md) · [Repository guidance](AGENTS.md) |

---

## Quick start

### Requirements

- **Mac:** Apple Silicon Mac running macOS 14 or later.
- **NeonGammon (5.0.0) — built in:** Default analysis and playing engine for new installations. Runs in process (`crates/neongammon-engine`) with bundled `stage11r` networks and bearoff database, requiring no Python setup. Supports 1–4 ply analysis, 1–2 ply play, **2-ply + Top-2 (10 mEq)**, four calibrated difficulty presets (including Full Strength at 3-ply checker / 2-ply cube), rollouts, benchmarks, and duels. When building from source, extract the pinned 5.0.0 wheel's assets under `local-data/` ([developer setup](docs/neongammon-native.md#developer-setup)).
- **PureTD (0.1.6) — embedded:** Self-play reinforcement-learning Rust engine (`puretd-search` / `puretd-nn`) supporting 1–4 ply analysis (4-ply cube, 3-ply checker), 1–3 ply play and duels, practice grading, benchmarks, and all-core stratified variance-reduced rollouts. App bundles include its two 5L-Wide networks and `bg_bearoff_c.bin` (the published 2.3.0, 2.4.0, 2.4.1 and 2.5.0 archives lack them; set `NEONDOJO_PURETD_HOME` there); source builds bundle them from `local-data/puretd`, `NEONDOJO_PURETD_HOME`, or a sibling `../puretd/local-exports` directory ([PureTD](docs/reference/settings.md#puretd)).
- **GNUbg (optional)** supports 1–5 ply analysis and 1–3 ply play. Playing against GNUbg requires embedded Python. Tested with GNUbg 1.08.003.
- **TachiAI — optional:** Native Rust port of BGBlitz's evaluator (`crates/neondojo-tachiai`) for 1–4 ply analysis, play, duels, benchmarks, and bit-exact rollouts. NeonDojo never ships BGBlitz's weights; install BGBlitz in `/Applications/BGBlitz` (or set `NEONDOJO_BGBLITZ_HOME`) to read its `v6_192_nf` networks and Bebop bearoff database ([TachiAI](docs/reference/settings.md#tachiai)).
- **Building from source:** Rust (tested with 1.100.1), Xcode with the Metal toolchain (`xcrun -f metal`), the sibling `../puretd` checkout at [v0.1.6](https://github.com/HendrikReh/puretd/releases/tag/v0.1.6) (required by [the backend](backend/Cargo.toml) and [the NeonGammon engine](crates/neongammon-engine/Cargo.toml)), and extracted NeonGammon 5.0.0 assets under `local-data/`.

### Library storage

NeonDojo stores matches, analyses, notes, and study history in `~/Library/Application Support/NeonDojo/library.sqlite3` by default. Use **File → Library File…** to create or switch libraries, or pass `--main-library <path>` to override `bootstrap.json` for a single launch.

- On its first open of an older main library, NeonDojo saves a pre-upgrade `NeonDojo-before-v…` snapshot beside the file before migrating.

### Native macOS desktop app (GPUI)

Build the release `.app` bundle from the repository root and launch it:

```sh
./tools/build_local_desktop.sh --locked
open target/local-desktop/NeonDojo.app
```

When rebuilding while an older `NeonDojo.app` from that path is running, pass `--restart` (`./tools/build_local_desktop.sh --restart --locked`) so the script quits the running instance cleanly before replacing the bundle (overwriting a running `.app` invalidates its macOS code signature and breaks Accessibility window managers such as Raycast for the old process). For fast dev launches from the checkout, run `cargo run --locked -p neondojo-desktop`.

After launching:

1. **NeonGammon** is ready immediately as the default engine; check status dots in the workspace footer and full engine details in **NeonDojo → About NeonDojo**.
2. Play and analyze with the bundled engines. If you choose GNUbg and need to verify its path or weights, use [**Settings → Engines → Check installation**](docs/user-guide/settings-and-extras.md#engines-on-this-computer).

### NeonGammonSuite training

PureTD trains the shared Prob5 and cubeful money networks. NeonGammon supplies the Stage 11R reference and specialists. NeonDojo tests them together, including checker search, cube decisions, PR calculations and difficulty presets. GNUbg is optional for standalone play and can serve as an offline referee.

Use the [shared roadmap and experiment register](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md) to choose work and [reserve the shared Mac](https://github.com/HendrikReh/puretd/blob/main/experiments/suite/README.md#reserve-the-mac) before a heavy run. Check centered Jacoby cube offers without beavers independently of raw checker strength. Keep ordinary games, targeted Snake tests and private scoring regressions separate. A default change requires [independent validation](docs/neongammon-native.md#reproduce-the-stage-12-comparison).

### Try NeonGammon Stage 12 from source

**Stage 11R remains the default.** [Experimental Stage 12](docs/neongammon-native.md#experimental-stage-12) uses PureTD’s 5L-Wide Prob5 network alongside the Stage 11R Snake specialist. It also uses PureTD’s money network for eligible uncapped Jacoby games without beavers and its two-sided table for covered bearoffs. NeonGammon handles 1–4 ply checker search, cube rules, rollouts and difficulty presets. You can also select PureTD separately.

Build the app above with both [NeonGammon](docs/neongammon-native.md#developer-setup) and [PureTD](docs/reference/settings.md#puretd) assets. Double-click [Stage12.command](tools/neongammon/Stage12.command) in Finder, select **NeonGammon** and check for `5.0.0+stage12.1` in **About NeonDojo**. The launcher keeps settings and a disposable library under `target/stage12/preview`. Cleaning `target/` deletes them. Launch the app normally to return to Stage 11R.

On 5,109 raw 1-ply checker decisions scored against an XG 4-ply export, Stage 12 measured **0.880 PR** (95% interval 0.772–1.002). The sample contained no Snake positions. The [Stage 12.1 checker benchmark](docs/neongammon-native.md#stage-121-independent-checker-benchmark) measured **0.670 PR** (0.629–0.712) on 31,365 decisions from 800 new GNUbg games and breaks down losses by position type. The [two protocols](docs/neongammon-native.md#reproduce-the-stage-12-comparison) use different referees and positions. The **0.6–0.8 PR** target is met on the GNUbg sample. Both samples lack Snake coverage. The [Stage 12.2 experiment](docs/neongammon-native.md#stage-122-contact-experiment) tests Snake and backgame positions separately and evaluates contact training on fresh games. [Stage 12.3](docs/neongammon-native.md#stage-123-selective-checker-experiment) tests board-based Snake selection and an isolated priming expert on a new sample. [Stage 12.4](docs/development/stage124.md) evaluates general contact distillation against GNUbg, an independent TachiAI sample and paired rollouts. [Stage 12.5](docs/development/stage125.md) combines the Snake selector and the contact network, with a separate XG comparison.

The [Stage 12.6 study](docs/development/stage126.md) reports the returned XG scores and tests a narrower Snake rule. It also found that Stage 12 misses doubles with a centered cube in Jacoby money games without beavers. On [512 new games with live doubling](docs/development/stage12-centered.md#games-with-live-doubling), an offline correction matched standalone PureTD and improved offer PR by 0.429 against Stage 12 under independent cubeful rollouts.

The opt-in `stage12-cash` profile addresses these offers at 1 ply. In [65,536 paired comparisons](docs/development/stage12-centered.md#independent-confirmation) it gained 4.21 points per 1,000 games against an equal mix of Stage 11R and original Stage 12. A [separate opponent study](docs/development/stage12-centered.md#cross-family-and-deeper-opponents) measured a gain of 8.44 points per 1,000 games against 1-ply TachiAI. The combined result against 2-ply opponents remains uncertain. Stage 11R is still the default.

---

## Analyze your first match

Start with [first-game.sgf](docs/user-guide/first-game.sgf). This short practice game works with the bundled NeonGammon engine.

1. Choose **Standard → Continue**. Press **⌘O** and open the file. Select White’s 3–1.
2. Open **Analysis options** beside **Analyze**. Choose **NeonGammon**, **2-ply**, **Entire match** and **Start**.
3. Under **Checker → Candidate moves**, choose **Arrows**. Select **Played** and click **Pin A**, then **Best** and **Pin B**.
4. Choose **Explore** and give Black 4–2 on both boards. Where can Black hit? [Compare the replies](docs/user-guide/analysis.md#trying-two-lines) and [save the question as a card](docs/user-guide/analysis.md#study-cards).

For a longer match try [WC2014.xg](backend/tests/fixtures/WC2014.xg) or [tutorial.mat](backend/tests/fixtures/tutorial.mat). The [illustrated lesson](docs/user-guide/README.md#your-first-decision) walks through the controls.

---

## Features

- **Match library:** Import MAT (including `.txt` transcripts), XG, SGF, BGF, and OGXM files individually or by folder (scanned in the background), detect duplicates by played record, filter by player/metadata/localized date, inspect import notes, and export originals, SGF, or XG ([Match library](docs/reference/library.md#match-databases)).
- **Positions:** Search exact 80-bit GNUbg Position IDs, query all analyzed decisions of a player by away score/cube/game plan/loss, bookmark positions, find and practice similar boards, and save reusable searches ([Saved positions](docs/reference/library.md#saved-positions-and-searches)).
- **Analysis & rollouts:** Evaluate positions, games, matches, and 36-roll **Dice equity** grids with **NeonGammon** (1–4 ply), **GNUbg** (1–5 ply), **PureTD** (1–4 ply), or optional **TachiAI** (1–4 ply). Compare candidates across engines, consult BackgammonDB or XG opening books, inspect imported XG rollouts, and run local checker and cube rollouts with NeonGammon, TachiAI, or PureTD ([Analysis](docs/reference/analysis.md#analysis-workspace) · [Rollouts](docs/reference/analysis.md#position-rollouts)).
- **Playing:** Play point matches or money games in **Competition**, **Training**, **Coach**, or **Tutor** mode against NeonGammon (with calibrated presets and **2-ply + Top-2**), GNUbg, PureTD, or TachiAI — or play **Two Humans** with optional **Manual** dice and **Take back** ([Playing](docs/reference/playing.md#playing-against-an-engine)).
- **Study & Anki:** Drill recurring mistakes by game plan, inspect learning reports and optional AI match assessments, practice with FSRS flashcards graded against your configured **Error** threshold, export portable `.ndeck` or `.apkg` decks, import third-party `.apkg`/`.colpkg` packages up to 1 GiB natively in Rust (including interactive XG2Anki boards), and sync reviews with Anki Desktop via AnkiConnect ([Study](docs/reference/study.md#study)).
- **Players & Extras:** Merge player aliases, consolidate accounts under virtual profiles, track PR trends, stats and insights against your opponents, run engine benchmarks and resumable paired engine duels, and create portable `.neondojo-sqlite` backups ([Player database](docs/reference/library.md#player-database) · [Extras](docs/reference/extras.md)).

---

## Configuration

### Board artwork and appearance

Eleven built-in boards (**Forest**, **Walnut**, **Slate**, **Moonstone**, **Viridian**, **Terra Rossa**, **Ion**, **Pelagic**, **Carbon**, **Leonie**, **Miami**) and five interface themes (**Graphite**, **Club**, **Paper**, **Ocean**, **Leonie** in Light, Dark, or System mode). In **Settings → Board**, mix surfaces, checkers, cubes, and dice independently, customize hover move-preview arrows, save custom combinations with **Save theme…**, or import BGBlitz archives via **Import theme ZIPs…** ([Board artwork](docs/reference/settings.md#board-artwork)).

### Optional AI assessments

In a point-match [report](docs/user-guide/study.md#reports), **Create AI assessment** opens a prompt menu. Choosing **Quick review**, **Match coach** or **Practice plan** submits one request. You can run all three on the same report and reopen each saved result by name. Use **Duplicate** in **Settings → AI provider → Assessment prompt** to try a variation.

Configure OpenAI (default `gpt-6.2-sol`, configurable reasoning effort) or any HTTPS Chat Completions endpoint in **Settings → AI provider** (credentials are saved with `0600` permissions in `~/Library/Application Support/NeonDojo/assessment-provider.json`). Environment fallback via `~/Library/Application Support/NeonDojo/.env` or process environment variables is also supported ([AI assessment](docs/reference/study.md#ai-assessment)).

### Supported desktop resolutions

`1710×1112`, `1920×1080`, `2560×1440`, `2560×1664`, `3008×1692`, `3360×1890`, and `3840×2160` logical points (including macOS “Looks like” scaled sizes). The app centers its window on first launch and persists window bounds locally.

### Environment variables

The native app reads `~/Library/Application Support/NeonDojo/bootstrap.json` and `.env` (plus a checkout `.env` during dev launches; see [`app_context.rs`](crates/neondojo-desktop/src/app_context.rs)).

| Variable | Default | Purpose |
| --- | --- | --- |
| `GNUBG_BIN` | `gnubg` | GNUbg executable fallback until saved in Settings (app also probes `/opt/homebrew/bin` and `/usr/local/bin`) |
| `NEONDOJO_NEONGAMMON_MODEL` | `stage11r` | Set to `stage12` at launch for new NeonGammon profiles. Saved jobs, duels and playing sessions retain their original model. |
| `NEONDOJO_NEONGAMMON_ASSETS` | bundled / `local-data/neongammon-5.0.0/assets` | Override directory for NeonGammon 5.0.0 models and `bearoff_1sided.db` |
| `NEONDOJO_PURETD_HOME` | bundled (debug builds: `local-data/puretd` / sibling `puretd/local-exports`) | Directory holding PureTD's BGNV weights and `bg_bearoff_c.bin` |
| `NEONDOJO_BGBLITZ_HOME` | `/Applications/BGBlitz` | Local BGBlitz installation directory for optional TachiAI weights and Bebop bearoff DB |
| `NEONDOJO_ANKI_CONNECT_KEY` | unset | API key for a local AnkiConnect add-on when required |
| `OPENAI_API_KEY`, `NEONDOJO_ASSESSMENT_MODEL`, `NEONDOJO_ASSESSMENT_REASONING_EFFORT` | unset, `gpt-6.2-sol`, `high` | Environment fallback for optional AI assessments (`low`, `medium`, `high`, `xhigh`, `max`) |

---

## Documentation

Use the [NeonGammonSuite knowledge base](knowledge/index.md) to trace decisions across NeonDojo, NeonGammon and PureTD. The OKF bundle links each topic to the documentation and code at the source revisions.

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
| [7. Reading Numbers and Reports](docs/user-guide/reading-results.md) | Worked examples for equity and win chances, ratings, luck, comparisons, uncertainty and practice results |
| [Feature Reference](docs/index.md#feature-reference) | Exact rules, limits, and edge cases for [Playing](docs/reference/playing.md), [Analysis](docs/reference/analysis.md), [Library & Positions](docs/reference/library.md), [Study & Anki](docs/reference/study.md), [Settings & Engines](docs/reference/settings.md), [Extras](docs/reference/extras.md), and [HedgeHog comparison](docs/reference/hedgehog-comparison.md) |

### For Testers & QA

| Document | Contents |
| --- | --- |
| [Tester & QA Guide](docs/testing/README.md) | Disposable library setup, release smoke checklists, opening-book & Anki `.apkg` checks |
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

The [NeonDojo Noncommercial License 1.1](LICENSE) permits personal study, free unpaid instruction, and noncommercial modification and sharing.

You may not use NeonDojo to create materials for sale or paid access, including training decks, position analyses, diagrams, slides, or recordings. This applies even if someone else sells them. You also may not use NeonDojo to prepare or deliver paid lectures, coaching, or training sessions, even if you only use the app during preparation.

Separately licensed components retain their own terms, including the [MPL-2.0](backend/licenses/MPL-2.0.txt) engine code.
