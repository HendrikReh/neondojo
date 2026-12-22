# Backend guidance

Apply the [root guidance](../AGENTS.md) as well. Run commands from the repository root.

## Contracts and runtime

- Expose desktop operations through the [in-process facade](src/facade/mod.rs). Preserve the shared database access guard for normal requests and exclusive access for restore. Map errors to [DomainError](src/domain_error.rs) with structured conflicts intact. Propagate input and resource errors with context. Avoid `unwrap()` and `expect()` on fallible runtime paths.
- NeonDojo ships no HTTP server (the desktop talks solely to the in-process `BackendFacade`). For remaining internal `ApiError`/Axum request/response types, use `Json`, `Query` and `Path` from [crate::json_errors](src/json_errors.rs) to preserve `ErrorBody` rejections. Keep blocking I/O and CPU-heavy work off Tokio worker threads.
- Keep answer validation and equity evaluation in [practice.rs](src/practice.rs). Register new facade scenarios in [tests/native/main.rs](tests/native/main.rs) because [Cargo](Cargo.toml) disables automatic test discovery.
- Start the core with `CoreConfig::on_library(path)` on a local volume. Each process owns its library through the sibling `<library>.lock`. Call `CoreRuntime::shutdown()` to close connections and release the lock. Test backup, restore and recovery across library generations.

## SQLite transactions

Use the workflow’s SQLite module and the [single-writer store](src/sqlite_store/mod.rs). Preserve WAL, `synchronous=FULL` and `fullfsync=ON`.

| Operation | Store method |
| --- | --- |
| Read one consistent snapshot | `Store::read` |
| Interactive edit, job submission, cancellation, lease renewal or shutdown release | `Store::write` |
| Import, worker claim, progress, checkpoint, result, Anki sync or deferred index maintenance | `Store::write_background` |

Foreground requests can overtake queued background work. They cannot interrupt an active transaction. Parse files, replay games and call engines outside transactions. Never hold a transaction across `.await`. Recheck preconditions inside the final write, including [configuration revisions](src/configuration/sqlite.rs) and [worker ownership](src/jobs/sqlite.rs).

- Writes use `BEGIN IMMEDIATE`. Return `Ok` to commit. Errors, panics and cancellation detected before commit roll back. Use `WriteTx::now()` for transaction time and `WriteTx::after_commit` for notifications.
- Keep imports and job transitions atomic and idempotent under concurrency. Persist long analyses as background jobs. Preserve deduplication, atomic claims, checkpoints and lease recovery. Reject updates from stale workers. Keep each started job’s engine and profile snapshots immutable.
- Update or invalidate affected [derived rows](src/library/derived.rs) in the source transaction, including player catalog entries, played-record fingerprints, analysis revisions, review hits, decision indexes and note search text. Recheck fingerprints before publishing deferred work.
- For [live saves](src/play/sqlite.rs), verify the retained decisions and reuse occurrence UUIDs. Include cube and resignation events even when they have no checker position. Repair gaps with conflict-safe inserts. Rewinds must preserve surviving annotations and analyses.
- For [Stats and Insights](src/player_insights/sqlite.rs), use the same `scope_sql` for refresh and reporting. Apply profile membership, eligibility and filters before the last-N limit. Rebuild only stale matches within that selection.

## Schema and query performance

- Treat [SCHEMA.steps](src/library/mod.rs) as the migration history. Preserve released steps, including [schema_v1.sql](src/library/schema_v1.sql). Append a step for each schema change and [test upgrades](src/library/tests.rs) from an existing file.
- Use [column codecs](src/sqlite_store/codec.rs) and `codec::finite`. Compare numeric JSON fields to numbers. Use `nd_lower` for Unicode case folding. Preserve [store](src/sqlite_store/functions.rs) and [library](src/library/functions.rs) SQL function results once a released schema depends on them.
- For each child foreign key, start an index with its columns in order. Parent deletes need an unconditional index or one filtered only by `IS NOT NULL` on the first key column. Place large values such as SGF, source files and job results last to avoid reading overflow pages for small columns.
- For single-match lookups, constrain each relevant catalog branch directly. SQLite may scan a whole `UNION ALL` view for a correlated lookup. Match partial-index predicates when polling active jobs. Avoid per-row queries.
- For search and index changes, inspect `EXPLAIN QUERY PLAN` on representative data. Report dataset size, selectivity and the measured interval (SQL, store, facade or UI). Assert results and work counts instead of machine-specific timing thresholds. For contention, distinguish [queue wait from transaction time](../docs/development/architecture.md#main-app-sqlite-store).
- Read third-party Anki and opening-book databases through [untrusted_sqlite](src/untrusted_sqlite.rs). Check expected tables with `is_regular_table`. Use immutable reads for detached images and WAL-aware reads only for app-owned files or private copies.

## Engine integration

Use [EngineId](src/engines/provider.rs) for names, capabilities and supported depths, and [AnalysisEngine](src/engines/dispatch.rs) for shared operations. PureTD and TachiAI implement `Backend` for the [shared driver](src/engines/in_process.rs), which decodes decisions, walks games and grades played moves. Keep their adapters to board, score and ply conversion and engine calls. Keep saved engine IDs stable. Add `--in-place` to engine verification commands for uncommitted edits.

For fast-moving first-party engines (`neongammon`, `puretd`), follow the [generalized sibling-pinned integration contract](../docs/development/architecture.md#integrating-fast-moving-engines): pin the upstream commit in `tools/<engine>/revision`, link the engine natively in process (Cargo path dependency for Rust engines or a thin `cc` FFI crate for C/C++ engines — never port or vendor engine internals into NeonDojo), keep model files out of Git with SHA-256 pinning, resolve env override → bundle `Resources/<engine>` → debug-only `local-data/` (failing closed in release outside the bundle), and verify CPU features, digests, and the opening position before serving a profile.

- **GNUbg** (`gnubg`). External subprocess engine. Use [gnubg_plies and plies_from_gnubg](src/engine.rs) at the process boundary. Control arguments, runtime, concurrency, output, cancellation and cleanup. Verify weights with a real position. Playing against GNUbg also requires embedded Python.
- **PureTD** (`puretd`). Rust sibling engine pinned in [`tools/puretd/revision`](../tools/puretd/revision) and linked via Cargo path dependencies (`../puretd/rust`). Use [puretd_plies](src/engines/puretd.rs) at the search boundary. At 4-ply, checker analysis caps at 3-ply. Verify [both networks, bearoff data and packaging license](../docs/reference/settings.md#puretd). When testing a different revision, select matching assets with a command-scoped `NEONDOJO_PURETD_HOME` and leave shared files intact.
- **NeonGammon** (`neongammon`). C++17 sibling engine pinned in [`tools/neongammon/revision`](../tools/neongammon/revision) and linked via the thin `cc` FFI crate [crates/neongammon-engine](../crates/neongammon-engine/). Loads the [verified `sl_s13_cubeful.dcfn` model](../docs/neongammon-native.md) from the [pinned wheel](../tools/neongammon/wheel-macos-arm64.sha256). Requires Apple Silicon M2+ (`FEAT_I8MM`). Reject the retired `bgsage` ID. Run `tools/verify_local.sh --neongammon` for [live Stage 13 tests](src/engines/native_tests.rs).
- **TachiAI** (`tachiai`). Local parity/dev engine loading BGBlitz weights from the local installation. Keep oracle data under ignored `local-data/` and exclude both from bundles. After evaluation, search, cube, analysis or rollout changes, run [`tools/verify_local.sh --tachiai`](../docs/development/testing.md#engine-parity-checks). Require bit-identical results and bump the [crate version](../crates/neondojo-tachiai/Cargo.toml) when results change.

## Focused checks

Use temporary SQLite libraries. Append `-- --test-threads=1` to Cargo test commands that share process-wide engine resources.

```sh
cargo test --locked -p neondojo --lib sqlite_store::
cargo test --locked -p neondojo --lib library::
cargo test --locked -p neondojo --test library_facade
cargo test --locked -p neondojo --lib position_facts::
cargo test --locked -p neondojo --lib match_assessment::
cargo test --locked -p neondojo --lib position_explainer::
cargo test --locked -p neondojo --lib neonjudge_trace::
```

For end-to-end NeonJudge benchmark trace generation against local oMLX, run `cargo run --locked -p neondojo --bin neonjudge_eval -- ...` (see [AI Assessment Prompt Pipeline](../docs/development/ai-assessment-prompt-pipeline.md#phase-6--tester-guide--neonjudge-evaluation-loop)).

For performance changes, use the relevant [report and live-save](../docs/development/testing.md#scoped-player-statistics-and-live-match-saves), [writer scheduling](../docs/development/testing.md#writer-scheduling-under-contention) or [query plan](../docs/development/testing.md#decision-index-job-polling-and-bookmark-query-plans) fixtures. Set `NEONDOJO_SQLITE_BENCH=1` to print measurements.
