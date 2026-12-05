# Architecture and data

## Repository layout

| Path                                                                                                               | Responsibility                                                      |
| ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------- |
| [`backend/src/api.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/api.rs)                                                                         | REST, SSE, and OpenAPI (thin HTTP wrapper over `CoreRuntime` / `BackendFacade`) |
| [`backend/src/facade/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/facade) | Typed in-process `BackendFacade` (8 domain modules + broadcast push channels) used by the native GPUI desktop client |
| [`crates/neondojo-rules/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-rules) | Pure-Rust backgammon board rules, legal checker turns, GNUbg IDs, notation, and embedded configuration options (zero async/DB deps) |
| [`crates/neondojo-i18n/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-i18n) | Native EN/DE localization catalog (2,088 keys), ICU plural/variable formatter, live-retranslatable `AppError`, and locale-aware formatters |
| [`crates/neondojo-board/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-board) | GPU-accelerated GPUI `BoardView`, 9 built-in themes + direct Rust BGBlitz ZIP loader, `ThemeAtlasCache`, 60–120fps animation state, and `rodio` play audio |
| [`crates/neondojo-tachiai/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-tachiai) | TachiAI, the native port of BGBlitz's evaluator: networks, Bebop bearoff database, multi-ply search, match equity tables, cube model, analysis values and rollouts. It has no dependencies and reads the weights of a local BGBlitz install. [`tools/tachiai-oracle/`](https://github.com/HendrikReh/neondojo/tree/main/tools/tachiai-oracle) holds the oracles that [check it against BGBlitz](testing.md#tachiai-checks-against-bgblitz) |
| [`crates/neondojo-desktop/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-desktop) | Native macOS GPUI desktop shell (`AppShell`), `TokioBridge`, `NeonTheme` (6 palettes), `Settings`, shared `review/`, all 7 workspaces, and scoped `WKWebView` for third-party HTML/JS Anki cards |
| [`backend/src/lib.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/lib.rs) | Re-exports `neondojo_rules::backgammon` for backend callers |
| [`backend/src/import/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/import) | Import formats, replay, and match validation. [`format.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/import/format.rs) is the one list of match formats and of what differs between them |
| [`backend/src/engine.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engine.rs), [`backend/src/match_analysis.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/match_analysis.rs) | Isolated GNUbg processes and native checker and cube analysis       |
| [`backend/src/engines/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/engines) | Engine providers, capability checks, NeonGammon sidecar (`worker.py`), and the in-process TachiAI adapter (`tachiai.rs`) |
| [`backend/src/jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/jobs.rs), [`backend/src/match_jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/match_jobs.rs)             | Job state, progress events, game checkpoints, and player statistics |
| [`backend/src/play/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/play), [`backend/src/play.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/play.rs) | Live play sessions, legal checker paths, rules process, and play rules |
| [`backend/src/learning/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/learning), [`backend/src/recurring_mistakes.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/recurring_mistakes.rs), [`backend/src/practice.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/practice.rs) | Flashcards and FSRS, recurring mistakes, and shared answer evaluation |
| [`backend/src/player_directory.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_directory.rs), [`backend/src/player_scope.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_scope.rs) | Player profiles, virtual player profiles, and PR scoping |
| [`backend/src/sqlite_store/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/sqlite_store) | SQLite store the main application is ported onto in the [storage migration](#storage-migration): single-writer transactions, snapshot reads, schema versions, column codecs, schema functions and the library file lock |
| [`backend/src/library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/library) | The main SQLite library: schema version 1, its SQL functions, process ownership of the file, the one-way transfer from PostgreSQL and the parity harness |
| [`backend/src/decision_library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/decision_library) | Embedded SQLite library of the standalone decision reviewer, the first storage on SQLite: single-writer storage, schema versions, `.neondojo-sqlite` backup and restore |
| [`crates/neondojo-desktop/src/decision_review.rs`](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/decision_review.rs), [`decision_review/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-desktop/src/decision_review) | Standalone decision reviewer, the first desktop surface running on the SQLite library |
| [`backend/src/schema_migrations.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/schema_migrations.rs), [`backend/src/database_backup.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/database_backup.rs) | PostgreSQL baseline adoption, sequential migrations, and portable backups |
| [`backend/src/store.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/store.rs), [`backend/migrations/`](https://github.com/HendrikReh/neondojo/tree/main/backend/migrations)                       | PostgreSQL persistence through SQLx, schema, and search indexes     |

The Rust backend runs independently of the desktop UI. [`neondojo::runtime::CoreRuntime::start`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/runtime.rs) starts the PostgreSQL pool, migrations, backfills, and background workers and exposes a typed in-process [`BackendFacade`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/mod.rs) for the native GPUI app (`crates/neondojo-desktop`). The CLI HTTP server wraps `CoreRuntime` via [`neondojo::runtime::start`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/runtime.rs), binding an Axum listener (including port zero for tests) and draining HTTP requests and background workers on `RunningServer::shutdown().await`. Each running instance owns its opening-book caches and its Study, Play, and Anki operation limits. The standalone decision reviewer starts without `CoreRuntime` and opens its SQLite library directly. [Storage migration](#storage-migration)

### Engine providers

Stored snapshots, settings and HTTP contracts keep the engine ID strings `gnubg` and `bgsage` (NeonGammon). [`engines/provider.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/provider.rs) parses them into `EngineId`, which owns the display and product names, the verified depths and thread minimums from [configuration options](https://github.com/HendrikReh/neondojo/blob/main/shared/configuration-options.json), and every capability that differs between engines: GNUbg as the rules engine, use of the GNUbg thread settings, verified sidecar profiles, difficulty presets, top-2 play and practice depth caps. Unknown IDs parse to nothing and fail; nothing falls back to another engine. `AnalysisEngine` in [`engines/mod.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/mod.rs) dispatches the operations both engines share (analysis, cube equities, installation checks, benchmark binary identity, cold-worker restart). Feature modules that need an engine-specific implementation, such as play feedback, duel turns, the play benchmark and practice checker scoring, match `AnalysisEngine` exhaustively, so a new engine is a compile error at each of them.

### Native desktop tables

The Match Library uses GPUI Kit’s virtualized DataTable. Its delegate renders the visible match rows and forwards sorting to the existing server query. Bounded reports and settings previews use the stateless Table. Interactive comparisons and reports use the same semantic table primitives with NeonDojo’s row styling, shared column widths and per-cell actions. In Compare Moves, populated engine columns expand to fill the inspector and the table scrolls horizontally at its minimum width. [Shared renderer](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/ui/table.rs) · [GPUI Kit Table](https://gpui-kit.com/component/table/) · [GPUI Kit DataTable](https://gpui-kit.com/component/data-table/)

### Retired React client

The native GPUI app is NeonDojo’s only user interface. The React browser client, its Playwright suite, and the theme preparation for its build (`tools/prepare_themes.py`) were removed after commit [`861fe78f`](https://github.com/HendrikReh/neondojo/tree/861fe78f4d62c212c29fe562d4a252c84b8e8836/web). Many doc comments in the Rust crates still name the `web/src/…` module or the tool a native implementation was ported from; read those files at that commit. The command-line backend serves only the REST API, server-sent events, and the OpenAPI document.

## Storage migration

NeonDojo is moving its persistence from PostgreSQL to embedded SQLite. SQLite is the target store. PostgreSQL is the store being replaced: it still backs the main application and is the parity reference while each area is ported.

| Store | Backs today | Code |
| --- | --- | --- |
| Standalone SQLite library | The standalone decision reviewer: XG file and folder import, match library and search, decision list, cube review, notes, saved positions, error search, practice from imported analysis, match details, match deletion, backup and restore | [`backend/src/decision_library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/decision_library) |
| Main-app SQLite library | The main app started with `--main-library <path>`, for the areas already ported: settings, configuration profiles, the NeonGammon installation and the opening-book settings. Every other area reports that the PostgreSQL store is closed. The remaining areas follow the [port plan](https://github.com/HendrikReh/neondojo/blob/main/docs/superpowers/plans/2026-12-03-sqlite-main-port.md) | [`backend/src/sqlite_store/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/sqlite_store), [`backend/src/library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/library) and the `sqlite.rs` of each ported module |
| PostgreSQL | The main application: everything `CoreRuntime` starts, including the Match Library, analysis, Study and flashcards, Play, settings, jobs and engine runs | [`backend/src/store.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/store.rs), [`backend/migrations/`](https://github.com/HendrikReh/neondojo/tree/main/backend/migrations) and the SQLx queries of each backend module |

New storage is designed for the main-app SQLite store, `sqlite_store`. The main application is ported onto it area by area behind `BackendFacade`: a ported module keeps its PostgreSQL functions and gains the same operations over the store in its `sqlite.rs`, and parity scenarios over `BackendFacade` must give the same answers on both stores before the area switches. PostgreSQL is removed at cutover. The standalone library has its own simplified match and decision model and is imported into the main library at the end of the port. The sections [Database schema](#database-schema), [Settings](#settings) and [Locking](#locking) describe PostgreSQL and apply to an area until it is ported.

The desktop binary selects the store at launch in [`main.rs`](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/main.rs). Built with the `standalone-sqlite` feature (`./tools/build_local_desktop.sh --standalone-sqlite --locked`), it is **NeonDojo Standalone** and opens `~/Library/Application Support/NeonDojo Standalone/library.sqlite3`. `--sqlite-library <path>` opens another library file. `--postgres-review` runs the same reviewer on PostgreSQL, which makes side-by-side comparisons possible. Without these, the binary starts the main application on PostgreSQL. In a build without the feature, `--main-library <path>` starts the main application on a SQLite library file instead; the build must link SQLite 3.51.3 through `tools/with_standalone_sqlite.sh`. The reviewer reaches both stores through [`DecisionLibrary`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/decision_library/mod.rs), an enum of the SQLite `Library` and a `CoreRuntime`.

Local verification packages the standalone app and compares its decision rows with a native PostgreSQL library on the Mac. [Local verification](testing.md#local-verification)

### Main-app SQLite store

[`sqlite_store`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/mod.rs) is the store for the main application's library, one SQLite file accessed with `rusqlite`. [`library`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/mod.rs) defines that library on top of it: schema version 1 in `schema_v1.sql` mirrors the 64 PostgreSQL tables, and `transfer` copies an existing PostgreSQL library into a new file and reconciles row counts and content hashes per table.

**Running on a library.** `CoreConfig::on_library(path)` starts the core on a library file. `Library::open` takes an exclusive lock on the sibling file `<library>.lock` and refuses network volumes, so one process owns the file; `CoreRuntime::shutdown` closes every connection before it releases the lock. A ported service function starts with `if let Some(library) = state.library()`. On a library the PostgreSQL pool is closed, so an area that has not moved fails with HTTP 503 (`ServiceUnavailable` through `BackendFacade`), and no background worker starts. Where PostgreSQL held a transaction across an engine or book check, the SQLite form reads a snapshot, runs the check, and commits only while the snapshot's revisions still hold; otherwise the caller gets the usual `revision_conflict`.

**Writes and reads.** One thread (`neondojo-sqlite-writer`) owns the only read-write connection. A write is a closure passed to `Store::write`: it runs inside `BEGIN IMMEDIATE`, commits when it returns `Ok`, and rolls back on an error, a panic, or a caller that stopped waiting. Because the closure already holds the write lock, it reads its preconditions itself, and the store needs neither row locks nor advisory locks. Writes wait in two lanes; foreground writes overtake queued background writes, so an edit does not wait behind import or worker commits. A read is a closure passed to `Store::read` on one of four read-only connections and sees one snapshot; a read whose caller stopped waiting is interrupted. Nothing holds a transaction across an `.await`: engine calls, parsing and file work run between closures, followed by one write that compares and commits.

**Time and notifications.** `WriteTx::now()` supplies the transaction's time where PostgreSQL used `now()`. Hooks registered with `WriteTx::after_commit` run after the commit, so subscribers never see an uncommitted change.

**Durability.** The writer uses WAL with 4 KiB pages, `synchronous=FULL`, `fullfsync=ON`, enforced foreign keys, `trusted_schema=OFF` and a five-second busy timeout. A separate thread (`neondojo-sqlite-checkpoint`) runs a passive checkpoint after 128 commits or about 4 MiB of new WAL. `ensure_supported_sqlite()` refuses to run on a linked SQLite older than 3.51.3.

**Schema versions.** A `Schema` names the library's `application_id`, its ordered upgrade steps and the SQL functions it needs. Step n upgrades a library from `user_version` n to n+1. Opening a library applies the missing steps in one transaction, so an interrupted upgrade leaves the previous version intact. A file with another application ID or a newer version is refused before anything is written to it. Released steps are immutable. While the last step is an unreleased draft (`latest_unreleased`, set for the main library until the cutover release), a file at that version must hold exactly the tables, views, indexes and triggers the steps build in a new database; a file from an earlier draft is refused at open and names the differing objects, so transfer the PostgreSQL library again or create a new file.

**Schema functions.** SQLite's `lower()` folds ASCII only. [`functions.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/functions.rs) registers `nd_lower`, a deterministic Unicode lowercase, on every connection for case-insensitive names, search keys and unique indexes. A registered function is part of the file format: its results must stay stable once a released schema version uses it.

**Column codecs.** [`codec.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/codec.rs) fixes one encoding per type.

| Rust value | SQLite column |
| --- | --- |
| `Id` (UUID) | 16-byte `BLOB` |
| `Micros` (UTC instant) | `INTEGER`, signed microseconds since the Unix epoch, the resolution of PostgreSQL `timestamptz` |
| `Flag` (boolean) | `INTEGER` 0 or 1; any other value is an error |
| `Json<T>` | `TEXT` holding compact JSON |
| `Board` | 26-byte `BLOB`, one signed checker count per point |

`codec::finite` rejects non-finite numbers before they reach a `REAL` column.

### Standalone SQLite library

The standalone library is one SQLite file, accessed with `rusqlite`. The standalone bundle links a pinned SQLite 3.51.3 through [`tools/with_standalone_sqlite.sh`](https://github.com/HendrikReh/neondojo/blob/main/tools/with_standalone_sqlite.sh), and the build stops when the packaged binary reports another version.

**Connections.** [`sqlite.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/decision_library/sqlite.rs) sends every write to one writer thread (`neondojo-sqlite-writer`) and serves reads from a pool of four read-only connections (`query_only`). Both run off Tokio's async worker threads. The writer uses WAL with 4 KiB pages, `synchronous=FULL`, `fullfsync=ON`, enforced foreign keys, `trusted_schema=OFF` and a five-second busy timeout. It starts a passive checkpoint after 128 commits, 32 imported matches, or about 4 MiB of new WAL.

**Schema versions.** A library identifies itself by `application_id` `0x4e444a31` and `user_version`. `configure_writer` creates a new library at version 1 and applies each later version in one transaction. A file with another application ID or a newer version is refused. Tables are `STRICT`, IDs are 16-byte BLOB UUIDs, and structured values are JSON text.

| Version | Source | Adds |
| --- | --- | --- |
| 1 | `schema.sql` | `matches`, `decisions` (checker positions with their note), `resume` |
| 2 | `catalogs.sql` | `match_moves` (every checker and cube event of a game) and `imported_analyses` |
| 3 | `cube_review.sql` | `cube_notes`, `resume` keyed by move, indexes for decision navigation |
| 4 | `library_search.sql` | `match_search`, an FTS5 trigram index over player names and filename |
| 5 | `saved_positions.sql` | `saved_positions` |
| 6 | `match_details.sql` | `match_details` (display name, played date, event) with a revision |
| 7 | `match_retention.sql` | `matches.collection_only`, which keeps a deleted match as the host of its saved positions |
| 8 | `error_search.sql` | `review_errors` with its player and loss index |

`SCHEMA_VERSION` in `sqlite.rs` is the current version. A new version needs its step in `configure_writer` and the same step in `validate_schema`, which rebuilds the expected schema of a backup from these files.

**Backup and restore.** [`sqlite/backup.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/decision_library/sqlite/backup.rs) writes a `.neondojo-sqlite` snapshot with SQLite's online backup API and checks its integrity and foreign keys. A restore accepts a file with the library's application ID, a supported version, 4 KiB pages and exactly the schema of that version. It stages the snapshot as a new generation in `library.sqlite3.generations/`, keeps the destination's host paths, retires restored running work and Anki auto-sync opt-ins where those tables exist, and then publishes the generation in `library.sqlite3.current` under `library.sqlite3.lock`. The previous generation stays on disk for **Switch to previous library**; older generations are pruned to two. The format is separate from the PostgreSQL backup archive, and neither store restores the other's backups.

## Database schema

This section describes the PostgreSQL schema.

[`0001_schema.sql`](https://github.com/HendrikReh/neondojo/blob/main/backend/migrations/0001_schema.sql) is the schema baseline. It consolidates the former migrations 0001–0084 and seeds the system databases, the NeonGammon installation record and the learning preferences. Add each schema change as a new sequential migration after the latest file in [`backend/migrations/`](https://github.com/HendrikReh/neondojo/tree/main/backend/migrations) and leave the baseline unchanged. Sequential migrations start at `0085_bot_match_players.sql`; the directory lists them all.

Before migrating, [`schema_migrations.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/schema_migrations.rs) adopts a database that was migrated with the former files. If its `_sqlx_migrations` records match versions 0001–0084 and their checksums exactly, it replaces them with the baseline record in one transaction and leaves tables and rows unchanged. A database from NeonDojo 1.0.0 records 0001–0083; it first receives the former 0084, embedded in `schema_migrations/`, in the same transaction. A database with any other incomplete or changed history fails to start; update it with a NeonDojo version from before the consolidation first.

The backup fingerprint in [`database_backup.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/database_backup.rs) expands the baseline record back to the former 0001–0084 checksums, so backups made before and after the consolidation stay compatible. The fingerprint skips migrations listed in `ARCHIVE_COMPATIBLE_MIGRATIONS`, currently 0089–0094 and 0096–0098. These migrations preserve the archived column layout. Migration 0094 also prunes finished jobs’ progress events. Older archives can still restore those rows. Migration 0095 introduced a new layout for game cube rules. When restoring the previous layout, NeonDojo recovers each game’s cube rule from its saved SGF.

The backup tests apply each allowlisted migration and compare the fingerprint and the names, types and order of the columns used by PostgreSQL COPY. The restore fixtures exercise both the 0094 game-rule conversion and a 0095 archive with an explicitly selected imported analysis restored on 0096. [Restore integration tests](https://github.com/HendrikReh/neondojo/blob/main/backend/tests/database_backup.rs)

### Settings

`configuration_state.current_configuration` owns every profile setting. [`configuration/store.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/configuration/store.rs) is the only writer: `write_state` saves the configuration and, in the same transaction, repeats the player name, engines, depths, play options and bear-off direction in `app_settings` and the book choice in `opening_book_settings`. Engine, job and book code reads these tables. `PUT /api/settings` and `PUT /api/opening-book` go through the same function; nothing copies from the tables back, except `initialize`, which imports them once when the configuration does not exist yet. The GNUbg path and version, the thread overrides and the number of parallel analysis jobs exist only in `app_settings`, belong to the installation, and are written by `PUT /api/settings`. Profiles do not contain them. A restore keeps them, and points the book paths of the configuration and of every profile at the target's files.

Host-only settings edits and repeated saves of the same opening-book choice preserve the current profile configuration revision. The settings and opening-book endpoints still check and advance their own versions on each accepted save.

### Locking

Both SQLite stores serialize writes through a single writer thread and need none of the following. On PostgreSQL, request handlers serialize with row locks (`SELECT … FOR UPDATE` on the edited record), unique constraints and transaction-scoped advisory locks, not table locks. [`advisory_locks.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/advisory_locks.rs) holds every fixed advisory key and every seed of a hashed per-entity key (`hashtextextended(id, seed)`), names the writers each key serializes, and tests that the keys are distinct. An advisory lock protects only the writers that take it: limits such as 200 card topics or saved position filters, the shared transfer-practice seen list and the choice of My player profile are each written only by the handler that takes its key. The remaining table locks belong to migrations (`schema_migrations.rs`) and to restore, which locks the restored tables in `ACCESS EXCLUSIVE` mode.

## How matches and positions are stored

Imports store the original file, canonical SGF, resolved import warnings (`import_warnings`), and normalized positions together in PostgreSQL. A position records 26 signed checker counts including the bar, the player on roll, the dice, the game and move numbers, and the played move. Each library match also stores a `played_record_fingerprint` derived from its positions and kept current by database triggers for duplicate match detection. The game catalog also records games without checker moves, with their opening score and Crawford status. On first access, older imports build the catalog from stored SGF.

The **80-bit GNUbg Position ID** encodes checker counts as 14 Base64 characters. Exact board searches use its B-tree index without reparsing the original file. The separate **72-bit GNUbg Match ID** records match length, score, cube, dice and rules. A match, game and move-order index gives direct access to a late game without loading earlier games. Derived read models (`decision_index`, `decision_index_matches`, `native_analysis_revisions`, `imported_analysis_revisions`, `review_hits`, `review_hit_sets`) are excluded from backups and rebuilt on demand.

In the standalone SQLite library, `matches` holds the original file, its SHA-256 hash for duplicate detection, the canonical SGF and the player names. `decisions` holds each checker position with its note. `match_moves` lists every checker and cube event by game and move number and links a checker event to its position, and `imported_analyses` holds the imported evaluations of an event in source order. Deleting a match that hosts saved positions keeps those events and their analyses and marks the match `collection_only`.

## Private demo data

The Git-ignored folders `games/bgf`, `games/mat` and `games/xg` are for private matches. To build a demo library with the current schema, create **Demo BGF**, **Demo MAT** and **Demo XG** in **Match database** and import each folder's files into its corresponding database. The importer reports duplicates and rejected files individually.

The local rebuild on November 8, 2026 imported 5 BGF, 5 MAT and 23 XG matches, with 72,959 checker and cube analysis records and 98 additional source-statistics records. The private report lists nine XG files rejected for invalid or inconsistent moves. The previous library was backed up and the rebuild preserved the flashcards and review history. Public sources and product research are listed in the [BackgammonDB comparison](https://github.com/HendrikReh/neondojo/blob/main/docs/research/2026-11-08-backgammondb-product-ux.md).
