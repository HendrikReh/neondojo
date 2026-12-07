# Backend guidance (`backend/`)

These rules extend the root [AGENTS.md](../AGENTS.md) for Rust, the two SQLite stores, the PostgreSQL code they replace (SQLx, migrations, backups), and engine integration under `backend/`.

## Rust and Tokio

- Avoid `unwrap()` and `expect()` on untrusted input or fallible runtime resources. Propagate errors with context and map them deliberately at the API boundary (`backend/src/api.rs`).
- Take `Json`, `Query`, `Path` and `Multipart` from `crate::json_errors`, so rejected requests return the JSON `ErrorBody`; `clippy.toml` bans Axum's own. [Errors](../docs/development/api.md#errors)
- Run blocking and CPU-intensive work off Tokio's async worker threads.
- Keep `strip = "none"` in the workspace [Cargo.toml](../Cargo.toml) (`dev` and `release` profiles) for macOS 27 / Rust 1.94.1 procedural-macro compatibility.
- Keep study answer validation and equity evaluation in the shared practice module (`backend/src/practice.rs`).

## Integration tests

Exercise desktop behavior through `BackendFacade` on a temporary SQLite library. Register new integration modules in [tests/native/main.rs](tests/native/main.rs). Run them with `tools/with_standalone_sqlite.sh cargo test -p neondojo --test library_facade` from the repository root. Tests that share a process-wide engine resource use `-- --test-threads=1`.

## Main-app SQLite store

[src/sqlite_store/](src/sqlite_store/) is the main desktop store. The [port plan](../docs/superpowers/plans/2026-12-03-sqlite-main-port.md) lists the steps and the SQLite form of each PostgreSQL construct.

- **Writes and reads.** A write is a closure passed to `Store::write`. It runs inside `BEGIN IMMEDIATE` on the writer thread, commits on `Ok`, and rolls back on an error, a panic, or a cancelled caller. Read every precondition inside the closure. A read is a closure passed to `Store::read` and sees one snapshot. Never hold a transaction across an `.await`: call engines, parse files, and do other slow work between closures, then compare and commit. Use `Priority::Background` for import and worker commits so edits overtake them.
- **Time and events.** Bind `WriteTx::now()` where PostgreSQL used `now()`. Publish notifications from `WriteTx::after_commit`, so no subscriber sees an uncommitted change.
- **Columns.** Use the codecs in [codec.rs](src/sqlite_store/codec.rs): 16-byte UUIDs, UTC microseconds, checked booleans, JSON text, 26-byte boards. Reject non-finite numbers with `codec::finite`.
- **Schema functions.** `lower()` in SQLite folds ASCII only. Use `nd_lower` and the other functions registered in [functions.rs](src/sqlite_store/functions.rs) in indexes, generated columns, and queries. A registered function is part of the file format: keep its results stable once a released schema version uses it.
- **Library schema.** [src/library/](src/library/) holds the main schema in [schema_v1.sql](src/library/schema_v1.sql), the SQL functions it uses, and the [PostgreSQL transfer](src/library/transfer.rs). Version 1 is frozen. Add each subsequent change as a new step in `SCHEMA.steps` and test opening a library from the previous release. Lead an index with every foreign key, with no condition or only `key IS NOT NULL`: SQLite looks up the children of a deleted row by the key alone and cannot use an index whose condition names another column, so a delete then scans the child table once per row (`library::tests::every_foreign_key_leads_an_index_its_lookups_can_use`).
- **Query shape.** Keep large values (source files, SGF, job results, session state) as the last columns of their table: SQLite walks a row's overflow pages to read any column stored after them, so a join that reads one small column per row otherwise reads every source file. SQLite does not push a correlated `match_id` into a `UNION ALL` view; look up each branch view on its own, as the analysis catalog views in `schema_v1.sql` are used. Check plans with `EXPLAIN QUERY PLAN` and time a change on a transferred real library (`library::browse_tests::timings_on_a_library_file`).
- **Running on a library.** `CoreConfig::on_library(path)` starts the core on a library file that this process owns through [`library::Library`](src/library/mod.rs): a lock on `<library>.lock`, local volumes only, closed and unlocked by `CoreRuntime::shutdown`. Open a file without owning it only for the transfer and for tests (`library::open`).
- **Service operations.** Put queries for each area in its SQLite module. Where an engine check spans multiple transactions, read a snapshot, check, and commit only while its revisions still hold, as [configuration/sqlite.rs](src/configuration/sqlite.rs) does.
- **Legacy parity.** To exercise the one-way transfer or compare old PostgreSQL answers, enable the reference feature and use a disposable server. [Test isolation](#legacy-transfer-and-reference-tests)
- **Derived rows.** A library has no triggers that derive data. A write to `matches`, `positions`, `imported_analyses`, `move_analyses`, `match_analysis_games` or `annotations` calls the matching function in [`library::derived`](src/library/derived.rs) in the same write, where PostgreSQL's trigger would have run: player catalog, played-record fingerprint, imported and native analysis revisions, review hits, decision index invalidation, note search text. Compare the stored rows with PostgreSQL's, as [library/import_tests.rs](src/library/import_tests.rs) does for imports and [library/actions_tests.rs](src/library/actions_tests.rs) does table by table for library actions. Compare SQL that reads JSON with `->>` against PostgreSQL too: SQLite returns a JSON number as a number, so `->> 'n' = '0'` is false where PostgreSQL finds it true.
- **Tests.** Unit tests on a temporary library file: `cargo test -p neondojo --lib sqlite_store::` and `cargo test -p neondojo --lib library::`. The transfer tests under `library::transfer::` compare the schema, its functions, and a transferred library with PostgreSQL and need the [reference test setup](#legacy-transfer-and-reference-tests).

## SQLite library

The SQLite library in [src/decision_library/](src/decision_library/) backs NeonDojo Standalone. Main-app storage ported from PostgreSQL lands in the [main-app store](#main-app-sqlite-store). [Storage and user data](../AGENTS.md#storage-and-user-data)

- **Connections.** All writes go through one writer thread (`neondojo-sqlite-writer`); reads go through the bounded pool of read-only connections (`Library::read`). Open connections through `configure_writer` and `open_reader` in [sqlite.rs](src/decision_library/sqlite.rs), which set WAL, `synchronous=FULL`, `fullfsync=ON`, foreign keys, `trusted_schema=OFF`, and the busy timeout. `rusqlite` calls block: run them on the writer thread or under `spawn_blocking`.
- **Schema versions.** A library identifies itself by `application_id` and `user_version`. [schema.sql](src/decision_library/schema.sql) defines the consolidated version 9 baseline (`SCHEMA_VERSION = 9`); files with `user_version < 9` are rejected on open and backup validation. Released versions are immutable. Add future schema changes as the next version above 9: a new `.sql` file or migration function, the next `if current.1 < N` step in `configure_writer`, a raised `SCHEMA_VERSION`, and the same step in the expected-schema check of [sqlite/backup.rs](src/decision_library/sqlite/backup.rs), which otherwise rejects backups of the new version. Follow the existing table conventions: `STRICT` tables and 16-byte BLOB UUIDs.
- **Backup and restore.** A backup is a `.neondojo-sqlite` snapshot. Restore validates it, stages it as a new generation under `.generations/`, and keeps the previous library for switching back. Restore already keeps the destination's host paths and retires restored running work and Anki auto-sync (`sanitize_staged_restore`, modeled on the [PostgreSQL restore](src/database_backup/restore.rs)); it acts on the settings, job, play, and Anki tables once they exist in SQLite. Extend it when a ported table carries host paths or running work.
- **Tests.** Write them as unit tests on a temporary library file, next to the code (`#[test]` or `#[tokio::test]`, never `#[sqlx::test]`). They need neither `DATABASE_URL` nor a server: `cargo test -p neondojo --lib decision_library::`.
- **SQLite version.** Plain Cargo links the SQLite 3.46.0 bundled with `rusqlite`; the packaged app links 3.51.3 and `DecisionLibrary::sqlite` rejects anything older. Open a library through `sqlite_unchecked` only in tests. Test against the shipped SQLite, and compare with PostgreSQL, through `tools/verify_local.sh --standalone`. [SQLite tests](../docs/development/testing.md#sqlite-tests)

## Legacy transfer and reference tests

The production importer reads a consistent PostgreSQL snapshot and writes a new SQLite library. Preserve the source and verify the destination before switching startup settings. The historical schema under [tests/fixtures/postgres/migrations](tests/fixtures/postgres/migrations/) supports the transfer and reference tests. Add new application schema changes to the SQLite store.

Use a dedicated maintenance database for `--features postgres-reference`. SQLx creates test databases from test paths, so concurrent runs of the same suite require independent servers. [Reference tests](../docs/development/testing.md#postgresql-test-server)

## Engine integration

- Convert GNUbg's native 0-ply numbering only at the GNUbg process boundary (`engine::gnubg_plies`); keep everything stored and exposed in NeonDojo's unified 1-ply convention.
- NeonGammon runs in process as **NeonGammon** with the engine ID `neongammon`: the Rust port of release 5.0.0 in [neongammon-engine](../crates/neongammon-engine/), served by [native.rs](src/engines/native.rs) through the worker slots of [process.rs](src/engines/process.rs). The Python engine `bgsage` is retired; migration 0113 removed its saved work.
- Verify the bundled assets against the digests 5.0.0 pins and the opening position before serving a profile, and never silently fall back to another engine on failure. Check engine changes against the wheel's recorded answers in [native_tests.rs](src/engines/native_tests.rs).
- Run Python tests for the helper scripts with `python3 -m unittest discover -s tools -p 'test_*.py'`. [Verification](../docs/development/testing.md#verification)
