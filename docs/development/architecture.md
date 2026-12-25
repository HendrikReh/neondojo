# Architecture and data

## Repository layout

| Path                                                                                                               | Responsibility                                                      |
| ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------- |
| [`backend/src/api.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/api.rs)                                                                         | Shared request types, application state and handlers used by the in-process facade |
| [`backend/src/facade/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/facade) | Typed in-process `BackendFacade` (9 domain modules + broadcast push channels) used by the native GPUI desktop client |
| [`crates/neongammon-engine/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neongammon-engine) | In-process NeonGammon 6.0.0 (**Stage 13**, `DCFN v6.3`) bridge compiled via `cc` against the pinned sibling `HendrikReh/neongammon` C++ core (`tools/neongammon/revision`), with Apple Silicon M2+ runtime guard, multi-ply search, difficulty presets, and rollouts |
| `../puretd/rust/puretd-{nn,search,sys}` | Sibling-repository embedded PureTD 0.1.8 Rust engine (`search` and `sys` linked via path dependencies in `backend/Cargo.toml`, `nn` through `search`) |
| [`crates/neondojo-rules/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-rules) | Pure-Rust backgammon board rules, legal checker turns, GNUbg IDs, notation, and embedded configuration options (zero async/DB deps) |
| [`crates/neondojo-i18n/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-i18n) | Native EN/DE localization catalog, ICU plural/variable formatter, live-retranslatable `AppError`, and locale-aware formatters |
| [`crates/neondojo-board/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-board) | GPU-accelerated GPUI `BoardView`, 11 built-in boards + direct Rust BGBlitz ZIP loader, `ThemeAtlasCache`, 60–120fps animation state, and `rodio` play audio |
| [`crates/neondojo-desktop/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-desktop) | Native macOS GPUI desktop shell (`AppShell`), `TokioBridge`, `NeonTheme` (5 interface palettes: Graphite, Club, Paper, Ocean, Leonie — 10 resolved Light/Dark palettes), `Settings`, shared `review/`, all 7 workspaces, and scoped `WKWebView` for third-party HTML/JS Anki cards |
| [`backend/src/lib.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/lib.rs) | Re-exports `neondojo_rules::backgammon` for backend callers |
| [`backend/src/import/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/import) | Import formats, replay, and match validation. [`format.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/import/format.rs) is the one list of match formats and of what differs between them |
| [`backend/src/engine.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engine.rs), [`backend/src/match_analysis.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/match_analysis.rs) | Isolated GNUbg processes and native checker and cube analysis       |
| [`backend/src/engines/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/engines) | Engine providers, capability checks, and in-process adapters for NeonGammon (`native.rs`), PureTD (`puretd.rs`) and TachiAI (`tachiai.rs`). PureTD and TachiAI share one analysis and bot-play driver (`in_process.rs`) |
| [`backend/src/jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/jobs.rs), [`backend/src/match_jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/match_jobs.rs)             | Job state, progress events, game checkpoints, and player statistics |
| [`backend/src/play/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/play), [`backend/src/play.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/play.rs) | Live play sessions, legal checker paths, rules process, and play rules |
| [`backend/src/learning/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/learning), [`backend/src/recurring_mistakes.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/recurring_mistakes.rs), [`backend/src/practice.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/practice.rs) | Flashcards and FSRS, recurring mistakes, and shared answer evaluation |
| [`backend/src/player_directory.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_directory.rs), [`backend/src/player_scope.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_scope.rs) | Player profiles, virtual player profiles, and PR scoping |
| [`backend/src/match_assessment/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/match_assessment), [`backend/src/position_facts.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/position_facts.rs), [`backend/src/position_explainer.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/position_explainer.rs), [`backend/src/neonjudge_trace.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/neonjudge_trace.rs), [`backend/src/bin/neonjudge_eval.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/bin/neonjudge_eval.rs) | Deterministic player-relative position/match facts, immutable `BASE_SYSTEM_PROMPT` grounding, local oMLX+Splash+DFlash2+Qwen4 default provider, and NeonJudge trace export ([AI Assessment Prompt Pipeline](ai-assessment-prompt-pipeline.md)) |
| [`backend/src/sqlite_store/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/sqlite_store) | Main desktop [SQLite store](#library-storage): single-writer transactions, snapshot reads, schema versions, column codecs, schema functions and the library file lock |
| [`backend/src/library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/library) | The main SQLite library: schema versions, SQL functions, process ownership, and backup/restore |

The desktop starts `CoreRuntime` on its SQLite library and obtains a typed `BackendFacade`. Each running instance owns its opening-book caches and its Study, Play and Anki operation limits.

### Engine providers

Engine IDs in stored snapshots and settings include `gnubg`, `neongammon` (NeonGammon 6.0.0 Stage 13 in-process engine in `crates/neongammon-engine`) and `puretd` (PureTD, embedded in process via `puretd-search` and `puretd-nn`). The retired Python engine's ID `bgsage` is rejected. [Retirement of the Python engine](../neongammon-native.md#retirement-of-the-python-engine) [`engines/provider.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/provider.rs) parses them into `EngineId`, which owns the display and product names, the verified depths and thread minimums from [configuration options](https://github.com/HendrikReh/neondojo/blob/main/shared/configuration-options.json), and every capability that differs between engines: GNUbg's own play process, use of the GNUbg thread settings, verified NeonGammon profiles, difficulty presets, top-2 play and practice depth caps. Unknown IDs parse to nothing and fail; nothing falls back to another engine. `AnalysisEngine` in [`engines/dispatch.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/dispatch.rs) dispatches the operations the engines share (analysis, cube equities, installation checks, benchmark binary identity, cold-worker restart). Feature modules that need an engine-specific implementation, such as play feedback, duel turns, the play benchmark and practice checker scoring, match `AnalysisEngine` exhaustively, so a new engine is a compile error at each of them.

### Integrating fast-moving engines

First-party engines that evolve rapidly — currently **NeonGammon** (`HendrikReh/neongammon`, C++17) and **PureTD** (`HendrikReh/puretd`, Rust) — stay in their own repositories and follow one generalized **sibling-pinned native integration** pattern. External engines (`gnubg` subprocess, local `tachiai` parity oracle) stay separate from this contract.

**Core principles:**

- **One source of truth per engine.** Do not re-implement or port engine neural networks, feature encoders, search trees, SIMD kernels, or rollout loops into NeonDojo, and do not vendor engine source trees or binary weights into this Git repository.
- **In-process native linking, zero runtime sidecars.** Every shipped first-party engine compiles directly into `neondojo-desktop` inside `NeonDojo.app` with no Python environment, IPC protocol, or external runtime dependency.
- **Thin adapter layer.** NeonDojo owns only the application boundary: board/score/cube conversion, ply-convention mapping (XG/NeonGammon `1-ply` = raw NN evaluation), CPU ISA feature guards, cooperative cancellation, asset digest verification, immutable job/session snapshots, and `EngineId` / `AnalysisEngine` dispatch.
- **Fail-closed asset discovery & integrity.** Release binaries outside `NeonDojo.app` never silently read checkout `local-data/` weights; missing, modified, or unsupported-CPU states report explicit errors without falling back to another engine.

| Integration layer | PureTD (`puretd`, Rust) | NeonGammon (`neongammon`, C++17) |
| --- | --- | --- |
| **Upstream revision pin** | [`tools/puretd/revision`](https://github.com/HendrikReh/neondojo/blob/main/tools/puretd/revision) | [`tools/neongammon/revision`](https://github.com/HendrikReh/neondojo/blob/main/tools/neongammon/revision) |
| **Sibling checkout resolution** | `../puretd/rust` from checkout root | `NEONDOJO_NEONGAMMON_SRC`, `../neongammon`, or `../bgsage` |
| **Native build linkage** | Cargo path dependencies (`puretd-{search,sys}`) in [`backend/Cargo.toml`](https://github.com/HendrikReh/neondojo/blob/main/backend/Cargo.toml) | Thin `cc` FFI adapter crate [`crates/neongammon-engine/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neongammon-engine) (`build.rs` + `cpp_shim/stage13_ffi.cpp`) |
| **Reproducible staging** | `tools/verify_local.sh` stages pinned commit via `git archive` into `target/worktrees/` | `tools/verify_local.sh` stages pinned commit via `git archive` and exports `NEONDOJO_NEONGAMMON_SRC` |
| **Pinned asset manifest** | [`tools/puretd/assets.sha256`](https://github.com/HendrikReh/neondojo/blob/main/tools/puretd/assets.sha256) | [`tools/neongammon/wheel-macos-arm64.sha256`](https://github.com/HendrikReh/neondojo/blob/main/tools/neongammon/wheel-macos-arm64.sha256) + pinned SHA-256 in `assets.rs` |
| **Runtime asset search order** | `NEONDOJO_PURETD_HOME` → `Contents/Resources/puretd` → debug-only `local-data/puretd` / `../puretd/local-exports` | `NEONDOJO_NEONGAMMON_ASSETS` → `Contents/Resources/neongammon` → debug-only `local-data/neongammon-6.0.0/assets` |
| **Startup verification** | SHA-256 digest check + opening-position probe | Runtime `FEAT_I8MM` M2+ CPU guard (`cpu.rs`) + SHA-256 digest check + opening-position probe |
| **Bundle packaging & checks** | `tools/package_macos_app.sh` → `tools/check_release_bundle.sh` → `bundled_engines_report_release_versions` | `tools/package_macos_app.sh` → `tools/check_release_bundle.sh` → `bundled_engines_report_release_versions` |

**Standard upgrade checklist** when bumping a fast-moving engine release (or onboarding a new sibling engine):

1. **Pin source & assets:** Update `tools/<engine>/revision` and the SHA-256 asset manifest (`tools/puretd/assets.sha256` or `tools/neongammon/wheel-macos-arm64.sha256` + crate digest constant).
2. **Update thin adapter only where contracts changed:** Adjust Cargo path deps or `build.rs` / FFI shim (`stage13_ffi.cpp`), ply/rule mappings, CPU guards, or calibrated presets in the engine adapter (`backend/src/engines/` and/or `crates/<engine>/`).
3. **Sync packaging & release probes:** Update `tools/package_macos_app.sh`, `tools/check_release_bundle.sh`, `tools/test_package_macos_app.py`, and the expected version/revision assertions in `backend/tests/native/engine_installation.rs`.
4. **Verify end to end:** Run `tools/verify_local.sh --in-place --neongammon --docs` (and `tools/build_local_desktop.sh --locked` + `tools/check_release_bundle.sh`) before merging, and update the relevant user, reference, and developer docs plus `CHANGELOG.md`.

### Study and Play workspaces

The GPUI entities in `workspaces/study/mod.rs` and `workspaces/play/mod.rs` own view state, subscriptions and the workspace lifecycle. Their child modules implement the workflows. The [desktop tests and benchmarks](testing.md#study-and-play-workspace-benchmarks) exercise the boundaries between them.

- **Study** routes keyboard and splitter events through `navigation.rs`. `loading.rs` handles overview, card and history reads. `report_actions.rs` handles the report archive and assessment requests. `reports/decisions.rs` borrows decisions from the saved review and resolves checker ordinals within each game. A no-double uses the same archived turn as the following checker play, with the dice hidden. The original history index identifies the preview. Attempts match by game, history index and decision kind. If no archived match is available, the next unused occurrence of the same notation and kind in that game supplies the attempts.
- **Play** handles accepted revisions in `session_events.rs`, actions in `actions.rs` and history selection in `history_review.rs`. `stage_sync.rs` shares immutable session and history data with the board through GPUI-thread `Rc` handles. Selection and display mode belong to each snapshot. A cached history is valid only for the corresponding session ID, version and history length.

### Native desktop tables

The Match Library uses GPUI Kit’s virtualized DataTable. Its delegate renders the visible match rows and forwards sorting to the SQLite library query. Bounded reports and settings previews use the stateless Table. Interactive comparisons and reports use the same semantic table primitives with NeonDojo’s row styling, shared column widths and per-cell actions. In Compare Moves, populated engine columns expand to fill the inspector and the table scrolls horizontally at its minimum width. [Shared renderer](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/ui/table.rs) · [GPUI Kit Table](https://gpui-kit.com/component/table/) · [GPUI Kit DataTable](https://gpui-kit.com/component/data-table/)

### Retired React client

The native GPUI app is NeonDojo’s only user interface. The React browser client, its Playwright suite, and the theme preparation for its build (`tools/prepare_themes.py`) were removed after commit [`861fe78f`](https://github.com/HendrikReh/neondojo/tree/861fe78f4d62c212c29fe562d4a252c84b8e8836/web). Many doc comments in the Rust crates still name the `web/src/…` module or the tool a native implementation was ported from; read those files at that commit.

## Library storage

The desktop stores matches, analyses, practice history, play sessions and settings in the main SQLite library. `BackendFacade` runs in process. **File → Library File…** creates a library or opens an existing file. The installed app saves `library_path` in `bootstrap.json`. Local builds read that path for the [library selector](../reference/library.md#choosing-a-library) and save their own choice in `bootstrap-local.json`. The executable path, commit and modification time identify a remembered build. The packaged app advertises its schema in `Contents/Resources/library-schema` so a local build can warn about a downgrade without launching the installed app. An explicit `--main-library` launch bypasses both defaults for one run and retains automatic migration for automation.

Before the backend starts, the selector reads the active generation through a read-only SQLite connection and checks the library lock. Copying pins a read transaction, includes committed WAL frames and verifies a temporary snapshot before publishing it at a new path. Interactive opens recheck the schema under the library lock. An upgrade requires consent for the displayed source version and the usual pre-upgrade snapshot.

A fresh installation creates `library.sqlite3` under the NeonDojo Application Support directory. Once a library path has been saved, a missing file produces an error. Existing bootstrap settings without a selected library prompt for a file.

### Main-app SQLite store

[`sqlite_store`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/mod.rs) provides transactions, readers and a writer for the main application. [`library`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/mod.rs) defines the schema, opens and locks the library file, and handles backups.

**Running on a library.** The desktop starts the core on its selected library. The process owns the sibling `<library>.lock` file while open. Shutdown closes the database connections and releases the lock. Keep the active library on a local volume.

**Writes and reads.** One thread (`neondojo-sqlite-writer`) owns the only read-write connection. A write is a closure passed to `Store::write`: it runs inside `BEGIN IMMEDIATE`, commits when it returns `Ok`, and rolls back on an error, a panic, or a caller that stopped waiting. Because the closure already holds the write lock, it reads its preconditions itself, and the store needs neither row locks nor advisory locks. Writes wait in two lanes; foreground writes overtake queued background writes, so an edit does not wait behind import or worker commits. A read is a closure passed to `Store::read` on one of four read-only connections and sees one snapshot; a read whose caller stopped waiting is interrupted. Nothing holds a transaction across an `.await`: engine calls, parsing and file work run between closures, followed by one write that compares and commits.

**Writer priority.** Use `Store::write` for interactive edits, job submissions, cancellations, lease renewals and shutdown releases. Use `Store::write_background` for match imports, worker claims and results, progress and checkpoints, Anki synchronization and derived index maintenance. The writer takes the oldest foreground entry first. Once a transaction starts it runs to completion. Sustained foreground traffic can delay background work. Keep ownership and revision checks inside the write so a cancellation or edit can safely overtake a pending update.

**Transaction timings.** Set `RUST_LOG=neondojo=info,neondojo::sqlite_store::timing=debug` when starting the desktop to log store operations. Each event identifies the Rust operation, lane (`Foreground`, `Background` or `Read`) and outcome (`ok`, `error` or `panic`). The operation comes from the Rust callable's type name and can change with refactoring. The events omit SQL, argument values and error text.

- `wait_us` measures submission to the start of the transaction attempt. For reads it includes waiting for a permit, blocking thread dispatch and connection setup.
- `transaction_us` measures the transaction attempt through commit or rollback, including work inside the closure. Post-commit hooks run outside that interval. Requests dropped before starting a transaction produce no timing event.

Timing is off at the normal log level. Enable it briefly when investigating contention because writing diagnostic logs can itself delay later work. See the [writer scheduling benchmarks](testing.md#writer-scheduling-under-contention).

**Time and notifications.** `WriteTx::now()` supplies the transaction's timestamp. Hooks registered with `WriteTx::after_commit` run after the commit, so subscribers never see an uncommitted change.

**Durability.** The writer uses WAL with 4 KiB pages, `synchronous=FULL`, `fullfsync=ON`, enforced foreign keys, `trusted_schema=OFF` and a five-second busy timeout. A separate thread (`neondojo-sqlite-checkpoint`) runs a passive checkpoint after 128 commits or about 4 MiB of new WAL. `ensure_supported_sqlite()` refuses to run on a linked SQLite older than 3.51.3.

**Allocation counters.** [.cargo/config.toml](https://github.com/HendrikReh/neondojo/blob/main/.cargo/config.toml) builds SQLite with `SQLITE_DEFAULT_MEMSTATUS=0`. With the counters on, every allocation takes one process-wide mutex, so connections to different databases wait for each other. Cargo does not override `LIBSQLITE3_FLAGS` when it is already set in the environment, so include this option when you set that variable yourself.

**Schema versions.** A `Schema` names the library's `application_id` (`0x4e444a32`, `NDJ2`), its [ordered upgrade steps](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/mod.rs), and the SQL functions it needs. Step *n* upgrades a library from `user_version` *n* − 1 to *n*. Opening an older library writes a `NeonDojo-before-v…-to-v…-….neondojo-sqlite` snapshot beside the file first, then applies all missing steps in one transaction so an interrupted upgrade leaves the previous version intact. A file with another application ID or a newer version is refused before anything is written to it. Released steps are immutable. Subsequent schema changes must append a new step and upgrade existing files cleanly.

**Schema functions.** SQLite's `lower()` folds ASCII only. [`functions.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/functions.rs) registers `nd_lower`, a deterministic Unicode lowercase, on every connection for case-insensitive names, search keys and unique indexes. A registered function is part of the file format: its results must stay stable once a released schema version uses it.

**Column codecs.** [`codec.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/codec.rs) fixes one encoding per type.

| Rust value | SQLite column |
| --- | --- |
| `Id` (UUID) | 16-byte `BLOB` |
| `Micros` (UTC instant) | `INTEGER`, signed microseconds since the Unix epoch |
| `Flag` (boolean) | `INTEGER` 0 or 1; any other value is an error |
| `Json<T>` | `TEXT` holding compact JSON |
| `Board` | 26-byte `BLOB`, one signed checker count per point |

`codec::finite` rejects non-finite numbers before they reach a `REAL` column.

## Database schema

The library has a versioned SQLite schema (`application_id` `0x4e444a32`, `NDJ2`, currently at **v21**). See the [main library schema](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/schema_v1.sql) and [`SCHEMA.steps`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/mod.rs) for tables, migrations, and indexes.

### Settings

Settings, configuration profiles and their revisions are stored in the library. Desktop bootstrap settings select the library file. AI provider credentials and the prompt library remain in local private configuration (`assessment-provider.json` and `assessment-prompts.json` in `~/Library/Application Support/NeonDojo/`).

### Locking

One NeonDojo process owns an open library. The single writer serializes changes. Read operations use snapshots. See the [main-app SQLite store](#main-app-sqlite-store) for the transaction and durability rules.

## How matches and positions are stored

Imports store the original file, canonical SGF, resolved import warnings (`import_warnings`), and normalized positions together in the SQLite library. A position records 26 signed checker counts including the bar, the player on roll, the dice, the game and move numbers, and the played move. Each library match also stores a `played_record_fingerprint` derived from its positions and updated in the same write transaction for duplicate match detection. The game catalog also records games without checker moves, with their opening score and Crawford status. On first access, older imports build the catalog from stored SGF.

The **80-bit GNUbg Position ID** encodes checker counts as 14 Base64 characters. Exact board searches use its B-tree index without reparsing the original file. The separate **72-bit GNUbg Match ID** records match length, score, cube, dice and rules. A match, game and move-order index gives direct access to a late game without loading earlier games. Derived read models (`decision_index`, `decision_index_matches`, `native_analysis_revisions`, `imported_analysis_revisions`, `review_hits`, `review_hit_sets`) are included in the exported snapshot. Restore clears their rows, rebuilds analysis revisions before activation, and lets the app rebuild browse indexes as needed.

For file imports and engine duels, a blocking task parses the canonical SGF once and shares that replay across metadata, move, fingerprint and analysis extraction. The writer receives one owned `PreparedImport` and checks the destination and duplicate hash in the transaction.

Anki imports prepare source faces on a blocking thread within the package's card-size budget. The writer resolves conflicts for each note and reuses a face only when its model digest, fields, tags and template number match the selected version. It renders changed projections as needed and publishes cards, schedules, memberships and media atomically. See the [match and Anki import benchmarks](testing.md#match-and-anki-import-benchmarks).

Live play prepares the played-record fingerprint during SGF replay. The writer verifies the surviving checker positions in ordinal order and reuses their UUIDs. An append skips each game's contiguous sequence of saved events, including cube and resignation actions. A gap causes that game to be replayed with conflict-safe inserts. Rewinds prune the removed tail while retaining notes and analyses on surviving occurrences.

Player Stats and Insights use the same match selection for decision-index refresh and reporting. Profile membership, eligibility, date, database and format filters apply before the last-N limit. Only stale matches in that selection are rebuilt. See the [SQLite regression tests and benchmarks](testing.md#scoped-player-statistics-and-live-match-saves).

## Private demo data

The Git-ignored folders `games/bgf`, `games/mat` and `games/xg` are for private matches. To build a demo library with the current schema, create **Demo BGF**, **Demo MAT** and **Demo XG** in **Match database** and import each folder's files into its corresponding database. The importer reports duplicates and rejected files individually.

The local rebuild on November 8, 2026 imported 5 BGF, 5 MAT and 23 XG matches, with 72,959 checker and cube analysis records and 98 additional source-statistics records. The private report lists nine XG files rejected for invalid or inconsistent moves. The previous library was backed up and the rebuild preserved the flashcards and review history. Public sources and product research are listed in the [BackgammonDB comparison](https://github.com/HendrikReh/neondojo/blob/main/docs/research/2026-11-08-backgammondb-product-ux.md).
