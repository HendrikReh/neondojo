# Backend guidance (`backend/`)

These rules extend the root [AGENTS.md](../AGENTS.md) for Rust, the two SQLite stores, the PostgreSQL code they replace (SQLx, migrations, backups), and engine integration under `backend/`.

## Rust and Tokio

- Avoid `unwrap()` and `expect()` on untrusted input or fallible runtime resources. Propagate errors with context and map them deliberately at the API boundary (`backend/src/api.rs`).
- Take `Json`, `Query`, `Path` and `Multipart` from `crate::json_errors`, so rejected requests return the JSON `ErrorBody`; `clippy.toml` bans Axum's own. [Errors](../docs/development/api.md#errors)
- Run blocking and CPU-intensive work off Tokio's async worker threads.
- Keep `strip = "none"` in the workspace [Cargo.toml](../Cargo.toml) (`dev` and `release` profiles) for macOS 27 / Rust 1.94.1 procedural-macro compatibility.
- Keep study answer validation and equity evaluation in the shared practice module (`backend/src/practice.rs`).

## Integration tests (`backend/tests/`)

- `backend/Cargo.toml` sets `autotests = false` and links all integration tests into one binary (`integration`) via [backend/tests/integration.rs](tests/integration.rs). When adding a new test file under `backend/tests/`, register it with a `mod` line in `integration.rs`; the test `every_test_file_is_a_module` fails until you do. A large module is a directory whose `mod.rs` holds the shared helpers and the `mod` lines of its topics, like [backend/tests/play/](tests/play/mod.rs).
- Filter a single test module with:

  ```sh
  cargo test -p neondojo --test integration <module>::
  ```

  Watch for substring overlaps: `play::` also selects `open_sage_play::`, and `settings::` also selects `open_sage_settings::`. Exclude overlaps with `-- --skip open_sage_play::` (or use `cargo nextest run -E 'binary(integration) & test(/^play::/)'`).
- Because all integration test modules share one process, pass `-- --test-threads=1` when running tests that need exclusive access to a process-wide resource (such as the NeonGammon worker).
- Reuse shared HTTP helpers from [backend/tests/support/mod.rs](tests/support/mod.rs) (`use crate::support;`).
- These tests drive the Axum router on PostgreSQL. Porting an area to SQLite rewrites its test file onto `BackendFacade`. [Porting an area](#main-app-sqlite-store)

## Main-app SQLite store

[PR #449](https://github.com/HendrikReh/neondojo/pull/449) proposes `src/sqlite_store/` for the main app. Apply these rules when working on that store. The [port plan](https://github.com/HendrikReh/neondojo/blob/8b7714b3d312508eacc5f4299fccfde9acc37c83/docs/superpowers/plans/2026-12-03-sqlite-main-port.md) lists the steps and SQLite equivalents for PostgreSQL constructs.

- **Writes and reads.** A write is a closure passed to `Store::write`. It runs inside `BEGIN IMMEDIATE` on the writer thread, commits on `Ok`, and rolls back on an error, a panic, or a cancelled caller. Read every precondition inside the closure. A read is a closure passed to `Store::read` and sees one snapshot. Never hold a transaction across an `.await`: call engines, parse files, and do other slow work between closures, then compare and commit. Use `Priority::Background` for import and worker commits so edits overtake them.
- **Time and events.** Bind `WriteTx::now()` where PostgreSQL used `now()`. Publish notifications from `WriteTx::after_commit`, so no subscriber sees an uncommitted change.
- **Columns.** Use the codecs in [codec.rs](https://github.com/HendrikReh/neondojo/blob/8b7714b3d312508eacc5f4299fccfde9acc37c83/backend/src/sqlite_store/codec.rs): 16-byte UUIDs, UTC microseconds, checked booleans, JSON text, 26-byte boards. Reject non-finite numbers with `codec::finite`.
- **Schema functions.** `lower()` in SQLite folds ASCII only. Use `nd_lower` and the other functions registered in [functions.rs](https://github.com/HendrikReh/neondojo/blob/8b7714b3d312508eacc5f4299fccfde9acc37c83/backend/src/sqlite_store/functions.rs) in indexes, generated columns, and queries. A registered function is part of the file format: keep its results stable once a released schema version uses it.
- **Porting an area.** Keep the module's PostgreSQL functions and add `<module>/sqlite.rs` with the same operations over `&Store`. The service functions dispatch on the storage `AppState` carries, and an operation that is not ported fails in SQLite mode with a "not available on SQLite yet" error. Rewrite the area's router-driven test file to call `BackendFacade` on the backend-neutral harness, so the same assertions run against both stores: that is the parity check the area needs before it switches. Move raw `INSERT` seeding into harness helpers, one implementation per store.
- **Tests.** Unit tests on a temporary library file: `cargo test -p neondojo --lib sqlite_store::`.

## Main-app SQLite store

[src/sqlite_store/](src/sqlite_store/) is the store the main app moves onto. The [port plan](../docs/superpowers/plans/2026-12-03-sqlite-main-port.md) lists the steps and the SQLite form of each PostgreSQL construct.

- **Writes and reads.** A write is a closure passed to `Store::write`. It runs inside `BEGIN IMMEDIATE` on the writer thread, commits on `Ok`, and rolls back on an error, a panic, or a cancelled caller. Read every precondition inside the closure. A read is a closure passed to `Store::read` and sees one snapshot. Never hold a transaction across an `.await`: call engines, parse files, and do other slow work between closures, then compare and commit. Use `Priority::Background` for import and worker commits so edits overtake them.
- **Time and events.** Bind `WriteTx::now()` where PostgreSQL used `now()`. Publish notifications from `WriteTx::after_commit`, so no subscriber sees an uncommitted change.
- **Columns.** Use the codecs in [codec.rs](src/sqlite_store/codec.rs): 16-byte UUIDs, UTC microseconds, checked booleans, JSON text, 26-byte boards. Reject non-finite numbers with `codec::finite`.
- **Schema functions.** `lower()` in SQLite folds ASCII only. Use `nd_lower` and the other functions registered in [functions.rs](src/sqlite_store/functions.rs) in indexes, generated columns, and queries. A registered function is part of the file format: keep its results stable once a released schema version uses it.
- **Library schema.** [src/library/](src/library/) holds the main schema in [schema_v1.sql](src/library/schema_v1.sql), the SQL functions it uses, and the [PostgreSQL transfer](src/library/transfer.rs). Version 1 mirrors the PostgreSQL tables and stays editable until the cutover release. The transfer derives its column mapping from both catalogs, so a PostgreSQL migration that adds, drops, or retypes a column needs the same change in `schema_v1.sql`, and a new sequence needs a row in `counters`. Add views, triggers, and search indexes with the area that owns them.
- **Running on a library.** `CoreConfig::on_library(path)` starts the core on a library file that this process owns through [`library::Library`](src/library/mod.rs): a lock on `<library>.lock`, local volumes only, closed and unlocked by `CoreRuntime::shutdown`. Open a file without owning it only for the transfer and for tests (`library::open`).
- **Porting an area.** Put its storage in `<module>/sqlite.rs` and start each service function with `if let Some(library) = state.library()`. `AppState.pool` is closed on a library, so an operation that has not moved answers HTTP 503 with `api::STORE_CLOSED`; start a worker on a library only once its area has moved. Where PostgreSQL held a transaction across an engine check, read a snapshot, check, and commit only while the snapshot's revisions still hold, as [configuration/sqlite.rs](src/configuration/sqlite.rs) does. To publish a change, clone the state into `WriteTx::after_commit` and call its `notify_*` method there.
- **Parity.** Write the area's behavior as scenarios over `BackendFacade` and run them through [`library::parity`](src/library/parity.rs): `on_library` tests the library alone, `compare` also requires the same recorded answers from PostgreSQL and needs the [SQLx test server](#sqlx-and-test-isolation). [configuration/sqlite_tests.rs](src/configuration/sqlite_tests.rs) is the model.
- **Derived rows.** A library has no triggers that derive data. A write to `matches`, `positions` or `imported_analyses` calls the matching function in [`library::derived`](src/library/derived.rs) in the same write, where PostgreSQL's trigger would have run: player catalog, played-record fingerprint, analysis revision. Compare the stored rows with PostgreSQL's, as [library/import_tests.rs](src/library/import_tests.rs) does for imports. Compare SQL that reads JSON with `->>` against PostgreSQL too: SQLite returns a JSON number as a number, so `->> 'n' = '0'` is false where PostgreSQL finds it true.
- **Tests.** Unit tests on a temporary library file: `cargo test -p neondojo --lib sqlite_store::` and `cargo test -p neondojo --lib library::`. The transfer tests under `library::transfer::` compare the schema, its functions, and a transferred library with PostgreSQL and need the [SQLx test server](#sqlx-and-test-isolation).

## SQLite library

The SQLite library in [src/decision_library/](src/decision_library/) backs NeonDojo Standalone. Main-app storage ported from PostgreSQL lands in the [main-app store](#main-app-sqlite-store). [Storage and user data](../AGENTS.md#storage-and-user-data)

- **Connections.** All writes go through one writer thread (`neondojo-sqlite-writer`); reads go through the bounded pool of read-only connections (`Library::read`). Open connections through `configure_writer` and `open_reader` in [sqlite.rs](src/decision_library/sqlite.rs), which set WAL, `synchronous=FULL`, `fullfsync=ON`, foreign keys, `trusted_schema=OFF`, and the busy timeout. `rusqlite` calls block: run them on the writer thread or under `spawn_blocking`.
- **Schema versions.** A library identifies itself by `application_id` and `user_version`. Released versions are immutable. Add a schema change as the next version: its own `.sql` file or migration function, the next `if current.1 < N` step in `configure_writer`, a raised `SCHEMA_VERSION`, and the same step in the expected-schema check of [sqlite/backup.rs](src/decision_library/sqlite/backup.rs), which otherwise rejects backups of the new version. Follow the existing table conventions: `STRICT` tables and 16-byte BLOB UUIDs.
- **Backup and restore.** A backup is a `.neondojo-sqlite` snapshot. Restore validates it, stages it as a new generation under `.generations/`, and keeps the previous library for switching back. Restore already keeps the destination's host paths and retires restored running work and Anki auto-sync (`sanitize_staged_restore`, modeled on the [PostgreSQL restore](src/database_backup/restore.rs)); it acts on the settings, job, play, and Anki tables once they exist in SQLite. Extend it when a ported table carries host paths or running work.
- **Tests.** Write them as unit tests on a temporary library file, next to the code (`#[test]` or `#[tokio::test]`, never `#[sqlx::test]`). They need neither `DATABASE_URL` nor a server: `cargo test -p neondojo --lib decision_library::`.
- **SQLite version.** Plain Cargo links the SQLite 3.46.0 bundled with `rusqlite`; the packaged app links 3.51.3 and `DecisionLibrary::sqlite` rejects anything older. Open a library through `sqlite_unchecked` only in tests. Test against the shipped SQLite, and compare with PostgreSQL, through `tools/verify_local.sh --standalone`. [SQLite tests](../docs/development/testing.md#sqlite-tests)

## SQLx and test isolation

These rules apply to the tests of areas still on PostgreSQL.

- `cargo test --workspace` runs all PostgreSQL-only `#[sqlx::test]` cases by default. Always export a maintenance `DATABASE_URL` with `CREATEDB` before running it:

  ```sh
  export DATABASE_URL=postgres://neondojo:neondojo_local@127.0.0.1:54329/postgres
  ```

  Without an exported value, tests read `.env`, which points at the local user library (`.../neondojo`). The library sources hold `#[sqlx::test]` cases too, so `cargo test --workspace --lib` needs the same export. Only a filter that selects no SQLx case, such as `decision_library::`, runs without PostgreSQL.
- Mark a test `#[ignore = "requires …"]` **only** when it needs an external resource beyond a SQLite library file or PostgreSQL (GNUbg, NeonGammon, Anki, opening books, local corpora, or large synthetic datasets), and name that resource in the reason. Keep long waits out of the default suite by injecting short intervals (as `AppState::with_job_heartbeat` does).
- Pure OpenAPI or fixed-reference checks need no database; write them as `#[test]` using `api::ApiDoc::openapi()`.
- Do not run two test processes against the same PostgreSQL test server simultaneously for the same test paths — SQLx derives database names from test paths and will collide on `_sqlx_test.databases`.

## PostgreSQL migrations and backups

These rules apply to areas still on PostgreSQL. Put new schema in the SQLite store that owns the workflow. [Main-app store](#main-app-sqlite-store) · [Standalone library](#sqlite-library)

- [backend/migrations/0001_schema.sql](migrations/0001_schema.sql) is the immutable schema baseline consolidating former migrations 0001–0084; [backend/src/schema_migrations.rs](src/schema_migrations.rs) adopts older databases automatically. Never edit `0001_schema.sql` or already-applied migrations.
- Add new schema changes as sequential migrations after the latest file in `backend/migrations/`. Remember that every migration changes the backup schema fingerprint — verify backup/restore impact in [backend/src/database_backup.rs](src/database_backup.rs).

## Engine integration

- Convert GNUbg's native 0-ply numbering only at the GNUbg process boundary (`engine::gnubg_plies`); keep everything stored and exposed in NeonDojo's unified 1-ply convention.
- Keep NeonGammon's internal identifier as `bgsage` across DB schemas, settings, and APIs, while presenting it as **NeonGammon** in user-facing output.
- Enforce wheel/model integrity and real-position capability probes in [backend/src/engines/](src/engines/) (`worker.py` and `process.rs`), and never silently fall back to another engine on failure.
- Run Python tests for the sidecar and helper scripts with `python3 -m unittest discover -s tools -p 'test_*.py'`. [Verification](../docs/development/testing.md#verification)
