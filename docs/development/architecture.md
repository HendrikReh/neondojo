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
| [`backend/src/engines/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/engines) | Engine providers, capability checks, the in-process NeonGammon runtime (`native.rs`) and the in-process TachiAI adapter (`tachiai.rs`) |
| [`backend/src/jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/jobs.rs), [`backend/src/match_jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/match_jobs.rs)             | Job state, progress events, game checkpoints, and player statistics |
| [`backend/src/play/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/play), [`backend/src/play.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/play.rs) | Live play sessions, legal checker paths, rules process, and play rules |
| [`backend/src/learning/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/learning), [`backend/src/recurring_mistakes.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/recurring_mistakes.rs), [`backend/src/practice.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/practice.rs) | Flashcards and FSRS, recurring mistakes, and shared answer evaluation |
| [`backend/src/player_directory.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_directory.rs), [`backend/src/player_scope.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/player_scope.rs) | Player profiles, virtual player profiles, and PR scoping |
| [`backend/src/sqlite_store/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/sqlite_store) | Main desktop [SQLite store](#storage-migration): single-writer transactions, snapshot reads, schema versions, column codecs, schema functions and the library file lock |
| [`backend/src/library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/library) | The main SQLite library: schema version 1, its SQL functions, process ownership of the file, the one-way transfer from PostgreSQL and the parity harness |
| [`backend/src/decision_library/`](https://github.com/HendrikReh/neondojo/tree/main/backend/src/decision_library) | Embedded SQLite library of the standalone decision reviewer, the first storage on SQLite: single-writer storage, schema versions, `.neondojo-sqlite` backup and restore |
| [`crates/neondojo-desktop/src/decision_review.rs`](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/decision_review.rs), [`decision_review/`](https://github.com/HendrikReh/neondojo/tree/main/crates/neondojo-desktop/src/decision_review) | Standalone decision reviewer, the first desktop surface running on the SQLite library |

The desktop starts `CoreRuntime` on its SQLite library and obtains a typed `BackendFacade`. Each running instance owns its opening-book caches and its Study, Play and Anki operation limits.

### Engine providers

Stored snapshots, settings and HTTP contracts use the engine ID strings `gnubg`, `neongammon` (NeonGammon, the in-process Rust port in `crates/neongammon-engine`), `tachiai` (TachiAI, the in-process port in `crates/neondojo-tachiai`) and `puretd` (PureTD, embedded in process via `puretd-search` and `puretd-nn`). The retired Python engine's ID `bgsage` is rejected; PostgreSQL migration `0113_retire_python_neongammon.sql` removed the work saved on it. [Retirement of the Python engine](../neongammon-native.md#retirement-of-the-python-engine) [`engines/provider.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/provider.rs) parses them into `EngineId`, which owns the display and product names, the verified depths and thread minimums from [configuration options](https://github.com/HendrikReh/neondojo/blob/main/shared/configuration-options.json), and every capability that differs between engines: GNUbg as the rules engine, use of the GNUbg thread settings, verified NeonGammon profiles, difficulty presets, top-2 play and practice depth caps. Unknown IDs parse to nothing and fail; nothing falls back to another engine. `AnalysisEngine` in [`engines/dispatch.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/engines/dispatch.rs) dispatches the operations the engines share (analysis, cube equities, installation checks, benchmark binary identity, cold-worker restart). Feature modules that need an engine-specific implementation, such as play feedback, duel turns, the play benchmark and practice checker scoring, match `AnalysisEngine` exhaustively, so a new engine is a compile error at each of them.

### Native desktop tables

The Match Library uses GPUI Kit’s virtualized DataTable. Its delegate renders the visible match rows and forwards sorting to the existing server query. Bounded reports and settings previews use the stateless Table. Interactive comparisons and reports use the same semantic table primitives with NeonDojo’s row styling, shared column widths and per-cell actions. In Compare Moves, populated engine columns expand to fill the inspector and the table scrolls horizontally at its minimum width. [Shared renderer](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/ui/table.rs) · [GPUI Kit Table](https://gpui-kit.com/component/table/) · [GPUI Kit DataTable](https://gpui-kit.com/component/data-table/)

### Retired React client

The native GPUI app is NeonDojo’s only user interface. The React browser client, its Playwright suite, and the theme preparation for its build (`tools/prepare_themes.py`) were removed after commit [`861fe78f`](https://github.com/HendrikReh/neondojo/tree/861fe78f4d62c212c29fe562d4a252c84b8e8836/web). Many doc comments in the Rust crates still name the `web/src/…` module or the tool a native implementation was ported from; read those files at that commit. The command-line backend serves only the REST API, server-sent events, and the OpenAPI document.

## Storage migration

The desktop stores matches, analyses, practice history, play sessions and settings in the main SQLite library. `BackendFacade` runs in process. **File → Library File…** creates a library, opens an existing file or transfers a PostgreSQL installation. The chosen path is saved as `library_path` in the desktop bootstrap settings. `--main-library` selects a file for a single launch.

The transfer reads PostgreSQL inside a repeatable, read-only transaction. It creates a private staging file, compares counts and hashes for every table, preserves sequence counters and checks SQLite integrity and foreign keys before publishing the destination. Close other writers before beginning a final transfer. Writes made to the old library after the snapshot belong only to that database.

The Standalone reviewer uses its own SQLite format. Import an existing Standalone library under **Extras → Database backup** to bring it into a main library.

### Main-app SQLite store

[`sqlite_store`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/sqlite_store/mod.rs) is the store for the main application's library, one SQLite file accessed with `rusqlite`. [`library`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/mod.rs) defines that library on top of it: schema version 1 in `schema_v1.sql` mirrors the 64 PostgreSQL tables, and `transfer` copies an existing PostgreSQL library into a new file and reconciles row counts and content hashes per table.

**Running on a library.** The desktop starts the core on its selected library. The process owns the sibling `<library>.lock` file while open. Shutdown closes the database connections and releases the lock. Keep the active library on a local volume.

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

**Schema versions.** A library identifies itself by `application_id` `0x4e444a31` and `user_version`. [`schema.sql`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/decision_library/schema.sql) defines the consolidated version 9 schema (`SCHEMA_VERSION = 9` in `sqlite.rs`): `matches` (including `collection_only`), `decisions`, `match_moves`, `imported_analyses`, `cube_notes`, `resume`, the FTS5 trigram index `match_search`, `saved_positions`, `match_details`, `review_errors`, and `practice_attempts`. `configure_writer` initializes a new library directly at version 9 in one transaction and refuses files with another application ID, `user_version < 9`, or a newer version. Tables are `STRICT`, IDs are 16-byte BLOB UUIDs, and structured values are JSON text. `validate_schema` rebuilds the expected v9 schema from `schema.sql` to check backups.

**Backup and restore.** [`sqlite/backup.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/decision_library/sqlite/backup.rs) writes a `.neondojo-sqlite` snapshot with SQLite's online backup API and checks its integrity and foreign keys. A restore accepts a file with the library's application ID, version 9, 4 KiB pages and the exact v9 schema. It stages the snapshot as a new generation in `library.sqlite3.generations/`, keeps the destination's host paths, retires restored running work and Anki auto-sync opt-ins where those tables exist, and then publishes the generation in `library.sqlite3.current` under `library.sqlite3.lock`. The previous generation stays on disk for **Switch to previous library**; older generations are pruned to two. The format is separate from the PostgreSQL backup archive, and neither store restores the other's backups.

## Database schema

The main library has a versioned schema and an application identifier distinct from the Standalone reviewer. Read the [main library schema](https://github.com/HendrikReh/neondojo/blob/main/backend/src/library/schema_v1.sql) for tables and indexes. See the [archived PostgreSQL schema notes](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/architecture.md#database-schema) when working on the one-way transfer.

### Settings

Settings, configuration profiles and their revisions are stored in the library. Desktop bootstrap settings select the library file. Engine credentials remain in the local private configuration.

### Locking

One NeonDojo process owns an open library. The single writer serializes changes. Read operations use snapshots. See the [main-app SQLite store](#main-app-sqlite-store) for the transaction and durability rules.

## How matches and positions are stored

Imports store the original file, canonical SGF, resolved import warnings (`import_warnings`), and normalized positions together in PostgreSQL. A position records 26 signed checker counts including the bar, the player on roll, the dice, the game and move numbers, and the played move. Each library match also stores a `played_record_fingerprint` derived from its positions and kept current by database triggers for duplicate match detection. The game catalog also records games without checker moves, with their opening score and Crawford status. On first access, older imports build the catalog from stored SGF.

The **80-bit GNUbg Position ID** encodes checker counts as 14 Base64 characters. Exact board searches use its B-tree index without reparsing the original file. The separate **72-bit GNUbg Match ID** records match length, score, cube, dice and rules. A match, game and move-order index gives direct access to a late game without loading earlier games. Derived read models (`decision_index`, `decision_index_matches`, `native_analysis_revisions`, `imported_analysis_revisions`, `review_hits`, `review_hit_sets`) are excluded from backups and rebuilt on demand.

In the standalone SQLite library, `matches` holds the original file, its SHA-256 hash for duplicate detection, the canonical SGF and the player names. `decisions` holds each checker position with its note. `match_moves` lists every checker and cube event by game and move number and links a checker event to its position, and `imported_analyses` holds the imported evaluations of an event in source order. Deleting a match that hosts saved positions keeps those events and their analyses and marks the match `collection_only`.

## Private demo data

The Git-ignored folders `games/bgf`, `games/mat` and `games/xg` are for private matches. To build a demo library with the current schema, create **Demo BGF**, **Demo MAT** and **Demo XG** in **Match database** and import each folder's files into its corresponding database. The importer reports duplicates and rejected files individually.

The local rebuild on November 8, 2026 imported 5 BGF, 5 MAT and 23 XG matches, with 72,959 checker and cube analysis records and 98 additional source-statistics records. The private report lists nine XG files rejected for invalid or inconsistent moves. The previous library was backed up and the rebuild preserved the flashcards and review history. Public sources and product research are listed in the [BackgammonDB comparison](https://github.com/HendrikReh/neondojo/blob/main/docs/research/2026-11-08-backgammondb-product-ux.md).
