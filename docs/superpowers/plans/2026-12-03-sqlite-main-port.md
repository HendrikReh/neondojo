# Porting the main NeonDojo app from PostgreSQL to SQLite

**3 December 2026 · branch `claude/sqlite-main-port` · baseline `fc857f35`**

Decisions taken on 3 December 2026: the main app moves to embedded SQLite and PostgreSQL is removed at cutover; an existing PostgreSQL library is carried over by a one-way transfer; the REST API on port 8787 is retired and its integration tests move to `BackendFacade`. This plan supersedes the product-decision sections of the [standalone plan](2026-12-01-standalone-mac-sqlite.md). Its [port contracts](2026-12-01-standalone-mac-sqlite.md#3-sqlite-implementation-if-selected) and [backup rules](2026-12-01-standalone-mac-sqlite.md#4-sqlite-native-backup-and-recovery) stay in force.

## Where the port stands

| | On SQLite | Still on PostgreSQL |
| --- | --- | --- |
| App | **NeonDojo Standalone**: XG import, decision and cube review, decision list, error search, practice results, match library, match edits and deletion, saved positions, backup, restore and library switch. [Workflows](../../../README.md#standalone-sqlite-decision-review) | The main app: every workspace behind `BackendFacade` |
| Code | `backend/src/decision_library/`, about 5,000 lines, 13 tables, schema version 8 | 926 SQL statements in 118 files, about 230 facade operations |
| Schema | Its own simplified match and decision model | 64 tables, 5 views, 23 triggers, 25 functions, 182 indexes, 179 check constraints |
| Tests | 21 plain tests on temporary files | 597 `#[sqlx::test]` cases; 516 of them drive the HTTP router |

The standalone library and the main schema model matches differently. The main library therefore gets its own schema that mirrors the PostgreSQL tables, and the standalone library is imported into it at the end ([step 8](#8-backup-standalone-libraries-and-first-launch)).

## How the code moves

**Storage.** [`sqlite_store`](../../../backend/src/sqlite_store/mod.rs) owns one writer thread and four read-only connections. A write is a closure that runs inside `BEGIN IMMEDIATE` and commits when it returns `Ok`. A read is a closure inside one snapshot. Nothing holds a transaction across an `.await`. Engine calls, parsing and file work happen between closures: read a versioned snapshot, compute, then compare and commit in one write.

**One function per storage operation, twice until cutover.** A ported module keeps its PostgreSQL functions and gains `<module>/sqlite.rs` with the same operations over `&Store`. `AppState` carries the active storage. Its service functions dispatch on it. An operation that is not ported yet fails in SQLite mode with a clear "not available on SQLite yet" error. At cutover the PostgreSQL arm and `AppState.pool` are deleted, and the compiler lists every leftover.

**Tests.** When an area is ported, its router-driven test file is rewritten to call `BackendFacade` on a backend-neutral harness and runs against both stores. The same assertions on both stores are the parity check the area needs before it switches. Raw `INSERT` seeding moves into harness helpers with one implementation per store.

### PostgreSQL constructs and their SQLite form

| PostgreSQL | Uses | SQLite form |
| --- | --- | --- |
| `FOR UPDATE`, `FOR SHARE`, `SKIP LOCKED`, `NOWAIT`, advisory locks | 60 + 23 + 6 + 3 + 25 | Removed. The write closure already holds the only write lock. Leases stay for crash recovery. |
| `now()`, `clock_timestamp()`, intervals | 111 + 17 + 43 | `WriteTx::now()` bound as microseconds; arithmetic in Rust |
| `= ANY($1)`, `unnest(...)` | 76 + 28 | `IN (SELECT value FROM json_each(?1))`, or chunked statements for bulk writes |
| `jsonb` operators `->`, `->>` | 141 | Same operators on JSON text |
| `#>`, `#>>` | 57 | `->>'$.a.b'` paths |
| `jsonb_build_object`, `jsonb_agg`, `jsonb_set`, `jsonb_array_elements` | 83 | `json_object`, `json_group_array`, `json_set`, `json_each` |
| `LATERAL` | 30 | Correlated subqueries or window functions; compare plans with `EXPLAIN QUERY PLAN` |
| `DISTINCT ON` | 3 | `row_number() OVER` |
| Data-modifying CTEs | 7 | Ordered statements in the same write closure |
| `lower(...)` search and unique keys, `COLLATE "C"` | 90 + 12 | `nd_lower(...)`, a deterministic Unicode lowercase registered on every connection, so expression indexes and generated columns keep their shape; `BINARY` collation |
| Trigram GIN indexes | 8 | FTS5 trigram index for three or more characters, scoped scan for shorter terms |
| Array columns (`board`, `dice`, `tags`) | 7 columns | `board` as a 26-byte BLOB, `dice` as two integers, tags as JSON text plus an indexed tag table |
| Triggers and PL/pgSQL functions | 23 + 25 | Pure functions used by the schema (decoded match context, pips, `has_values`) become registered SQL functions in [`sqlite_store::functions`](../../../backend/src/sqlite_store/functions.rs). Row triggers with plain SQL bodies stay triggers. Statement-level work (fingerprints, analysis revisions, player catalog) runs in Rust inside the same write closure. |
| `LISTEN`/`NOTIFY` | 2 channels | `WriteTx::after_commit` publishing to in-process broadcast channels |
| `COPY`, `pg_dump`-style archive | backup | `.neondojo-sqlite` snapshots and generations from `decision_library/sqlite/backup.rs` |

`FILTER (WHERE …)`, window functions, `RETURNING`, `ON CONFLICT`, `UPDATE … FROM`, `IS DISTINCT FROM`, `NULLS FIRST|LAST` and row-value comparisons work unchanged.

### Column codecs

[`sqlite_store::codec`](../../../backend/src/sqlite_store/codec.rs) fixes one encoding per type: UUIDs as 16-byte BLOBs, instants as signed UTC microseconds, booleans as checked 0 or 1, JSON as text with SQL `NULL` kept apart from JSON `null`, boards as 26 signed bytes. Non-finite numbers are refused before they reach a `REAL` column.

### SQLite version

Shipped builds must link SQLite 3.51.3 or later. `sqlx-sqlite` 0.8.6 in the lockfile pins `libsqlite3-sys` 0.30, which bundles 3.46.0. Until SQLx is removed, every packaged build links the pinned archive through [`with_standalone_sqlite.sh`](../../../tools/with_standalone_sqlite.sh) and calls `sqlite_store::ensure_supported_sqlite()` at startup. After cutover, `rusqlite` moves to 0.39 with its bundled 3.51.3 and the wrapper is deleted.

## Steps

Each step lands as its own pull requests on `main`. Steps 3 to 7 can run in parallel once step 2 is in, one worktree per area.

### 1. Storage foundation

- [x] `sqlite_store`: writer thread with foreground and background lanes, snapshot reads, interruption of cancelled reads, rollback on error, panic and cancellation, post-commit hooks, passive checkpoints, schema versions with atomic upgrade and refusal of foreign or newer files.
- [x] Column codecs.
- [x] Schema functions registered on every connection, starting with `nd_lower`. A file that uses them cannot be written by a connection without them.
- [ ] Main schema version 1: all 64 tables, views, indexes and constraints. A test compares table and column names with the PostgreSQL catalog while PostgreSQL exists. Version 1 stays editable until the cutover release; from then on released versions are immutable.
- [ ] One-way transfer from a selected PostgreSQL database inside one `REPEATABLE READ READ ONLY` snapshot into a fresh SQLite file. Derived indexes are rebuilt. The transfer reports row counts and a content hash per table and fails on any difference. Rehearse it on a copy of the real library and keep the timings.

### 2. Runtime on SQLite

- [ ] `AppState` storage dispatch and `CoreRuntime` start on a library file (`--sqlite-library <path>` during the port).
- [ ] One process owns the library: lockfile under the support directory, refusal of non-local volumes, complete shutdown before exit.
- [ ] Job and restore notifications over in-process broadcast, fed from `after_commit`. This builds on the `PgListener` replacement in issue 440.
- [ ] Settings, configuration profiles, engine installations and opening-book settings (38 statements). The main window opens on SQLite.

### 3. Library

Match import for all formats, collections, browse and search, match edits, deletion and retention, duplicates, annotations, saved positions and bookmarks, position browser and filters, player directory, profiles and virtual players. About 240 statements in `store`, `databases`, `position_retention`, `annotations`, `position_browser`, `position_bookmarks`, `player_directory`, `player_scope`, `profiles`, `duplicate_matches`, `move_catalog`.

### 4. Analysis and jobs

Job queue, claims, leases, checkpoints and recovery; match analysis; imported analyses and the analysis catalog; statistics and timing; review decisions and hits; browse indexes; similar positions; recurring mistakes; position rollouts; benchmarks; match assessments. About 330 statements. Workers claim inside one write closure and keep `lease_token` fencing for restarts.

### 5. Study

Cards, decks, FSRS schedules, rounds, queue, search, topics, transfer practice, reports, and Anki import, media and sync. About 175 statements in `learning` and `study`. Issue 448 builds the native flashcard system directly on this schema.

### 6. Play and engine duels

Play sessions, pause and feedback, play library, engine match series, progress and checkpoints. About 95 statements.

### 7. Desktop

Replace the PostgreSQL URL in `app_context.rs` with the library path, move the desktop's `sqlx` tests to the harness, and localize library file and upgrade errors.

### 8. Backup, standalone libraries and first launch

- [ ] `.neondojo-sqlite` backup and restore for the main schema. Restore keeps host paths and engine installations, retires running work and requires a new opt-in for Anki sync.
- [ ] Import of a standalone library: original match bytes, match details, notes and saved positions.
- [ ] First launch: create a library, or offer the transfer when a PostgreSQL library is configured.

### 9. Cutover

- [ ] The packaged app opens the SQLite library by default. Verify every workspace in the bundle and run the transfer on the real library.
- [ ] Delete the PostgreSQL arms, `AppState.pool`, SQLx, `backend/migrations/`, `schema_migrations.rs`, `database_backup*`, `database_pool.rs`, `advisory_locks.rs`, the Axum routers, `utoipa`, `docs/openapi.json`, the Compose database and the standalone feature flag.
- [ ] `rusqlite` 0.39, removal of the SQLite link wrapper, and updated README, AGENTS files, architecture, testing and API docs.

## Work in flight on 3 December 2026

| Branch | Content | Effect on this plan |
| --- | --- | --- |
| `codex/standalone-practice-history` (uncommitted) | Practice history in the standalone library | Lands first. Step 8 imports its tables. |
| `fix/nd-440-441-refactor-ci` (uncommitted) | `TokioBridge` simplification, removal of Tauri origins and `rebuild_demo.py` | Lands first. Step 2 builds on it. |
| Shared checkout (uncommitted) | AGENTS files describing SQLite as the target store | Lands first. Step 9 rewrites them for the final state. |
