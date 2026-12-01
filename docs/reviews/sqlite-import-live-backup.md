# Browsing and saving notes during import and live backup on the M4 Pro

The single SQLite writer kept indexed browsing below 1 ms at p95 in every condition. Note saves competed with the import for the writer. With a backup running midway through the import, SQLite took **48.71 ms** to save at p95 versus **11.45 ms** on native PostgreSQL. Backup alone cost much less on both engines. These timings cover the storage calls on the M4 Pro. Desktop frame presentation and the full application import pipeline are still unmeasured.

[Raw request timestamps, transaction phases, trial windows, restore results and environment](sqlite-import-live-backup.zip)

## Foreground response times

Each cell gives the median and p95 in milliseconds. “Both, start” covers requests submitted while the early backup and import overlapped. “Both, midpoint” covers the same overlap starting halfway through the incoming batch.

| Background work | SQLite browse | PostgreSQL browse | SQLite save | PostgreSQL save |
| --- | ---: | ---: | ---: | ---: |
| Idle | 0.18 / 0.33 | 0.22 / 0.42 | 4.16 / 5.01 | 3.78 / 5.10 |
| Import | 0.07 / 0.22 | 0.08 / 1.55 | 35.03 / 52.91 | 4.47 / 8.36 |
| Backup | 0.10 / 0.62 | 0.13 / 0.27 | 4.26 / 7.60 | 4.23 / 5.45 |
| Both, start | 0.07 / 0.13 | 0.08 / 1.43 | 29.00 / 60.62 | 4.78 / 9.31 |
| Both, midpoint | 0.06 / 0.11 | 0.08 / 1.78 | 24.01 / 48.71 | 4.71 / 11.45 |

Idle note saves took about 5 ms at p95 on either engine. During import alone, SQLite spent 44.98 ms at p95 waiting to acquire the writer and 8.32 ms committing the note. PostgreSQL spent under 0.01 ms in the application queue and 8.18 ms in COMMIT. Each phase percentile describes a separate distribution. Of 1,540 SQLite saves issued during import alone, eight took over 250 ms. The longest took 803 ms, including 721 ms of queue wait. The longest of 2,055 PostgreSQL saves took 48 ms.

Across the four import-only rounds, the median import duration was 12.95 s for SQLite and 5.18 s for PostgreSQL. At an offered 100 note saves/s the median achieved rate, by request starts, was 30/s for SQLite and 100/s for PostgreSQL. Each handled approximately 200 page reads/s. The backup-only window lasted a median of 0.22 s for SQLite and 0.21 s for PostgreSQL (59.5 and 43.9 MiB archives). The early combined windows contained 33 SQLite saves and 146 PostgreSQL saves, so the first combined p95 has limited precision.

The midpoint confirmation captured 89 SQLite saves and 409 PostgreSQL saves. SQLite spent **40.79 ms** at p95 queued and **11.97 ms** in COMMIT. PostgreSQL spent under **0.01 ms** queued and **11.30 ms** in COMMIT. All eight paired rounds showed higher SQLite save p95 (45.79–51.74 ms versus 7.36–15.34 ms). The midpoint backup itself lasted a median of 0.27 s on SQLite and 0.45 s on PostgreSQL. The comparison plan allows a 20 ms difference at this PostgreSQL p95. The measured 37.26 ms save gap exceeds that allowance at the storage layer. [Performance budget](../superpowers/plans/2026-12-01-postgres-sqlite-performance.md#5-decide-from-the-results)

All **32 backups** restored successfully across **48 trials**. Each backup-only restore contained all 512 seed matches. Each early combined restore contained 513 complete matches and each midpoint restore contained 704. Every live import finished with 896 matches, 412,160 decisions and its last acknowledged note revision.

## What the two engines ran

Both engines started each trial with 512 matches and 235,520 decision occurrences on the same local APFS volume. Each import added 384 matches and 176,640 occurrences. For each match, a release build of NeonDojo's SGF parser replayed the ten-game WC2014 fixture with a distinct event name. A bounded channel fed one match at a time to the Rust transaction writer. Each commit stored the SGF and 460 decisions, including board, match context, notation and dice, and updated the same two decision indexes. Replaying a single fixture repeats the board and context distributions. The storage schema omits production catalogues, triggers and analysis indexes. [Fixture producer](../../backend/examples/storage_import_fixture.rs) · [Rust workload](../../tools/perf/rust-writer/src/load.rs)

- A browse read returned 25 ordered occurrences from a rotating seeded match and offset. Timing included materializing and checking the ordinals and identifiers. A save changed the saved text on the same seeded match, checked the previous revision, and waited for the commit acknowledgement.
- Independent foreground clients attempted a page every 5 ms and a save every 10 ms after a 250 ms warm-up. Each allowed one outstanding request and skipped missed timer ticks. Latency starts when the client issues the operation. Completion rate therefore matters alongside latency when saves take longer than 10 ms. The raw traces retain foreground requests before, during and after each load window.
- SQLite 3.51.3 used a FIFO Tokio mutex on one writer connection, a query-only browse connection, WAL, FULL synchronous and macOS fullfsync. Native ARM64 PostgreSQL 17.12 used separate connections for import, browsing and saving over a private Unix socket, with fsync, synchronous_commit and fsync_writethrough. The same optimized Rust SQLx 0.9 driver issued both workloads. The machine was a Mac mini M4 Pro with 64 GiB RAM running macOS 27.0.1.
- SQLite used its online backup API on an independent connection with a pinned read transaction, copying all pages in one step. PostgreSQL exported a read-only repeatable-read snapshot and ran an uncompressed custom-format pg_dump. Each backup targeted the same volume as its source. Backup windows start after obtaining the snapshot and end when the copy completes and the snapshot is released. The resulting archives have different physical layouts.
- Four paired rounds covered idle, import alone, backup alone, and backup starting after the first imported match committed. Scenario order rotated and engine order alternated. Eight additional paired rounds started the backup after transaction 192 of 384 to sample the middle of the import, with engine order alternating. This second release build added the midpoint trigger. Both runs recorded their driver and parser hashes. Each trial cloned the closed seed. Latencies are pooled by engine and condition using only foreground requests that **started inside** the measured window, including requests that finished after it. In combined trials that window is the intersection of import and backup. Setup, restoration and verification ran outside the window.
- The verifier reopened every source, checked its complete SGF sequence, compared each decision payload and both identifiers to the fixture, and reconciled the final note body and revision with all successful saves. Each snapshot was restored to a fresh database of its own engine. SQLite also passed integrity and foreign-key checks. A combined restore had to contain a complete prefix of the active import. [Runner and checks](../../tools/perf/compare_import_backup.py)

## Reproduction

The original driver and paired defaults are at commit `2969b58d`. The [shorter writer-hold experiment](sqlite-atomic-import.md) reruns the original writer as a same-session control. To reproduce this historical pair, run from that revision on macOS with a native PostgreSQL 17.12 bin directory and a Python environment containing psycopg 3. The runner creates and stops its own socket-only PostgreSQL cluster and disposable SQLite files under a private temporary directory. Each output directory must be new.

```sh
cargo build --release --locked -p neondojo --example storage_import_fixture --target-dir target/import-fixture
cargo build --release --locked --manifest-path tools/perf/rust-writer/Cargo.toml --target-dir target/writer-screen
run_load() {
  python3 -B tools/perf/compare_import_backup.py \
    --binary target/writer-screen/release/storage-writer-screen \
    --fixture target/import-fixture/release/examples/storage_import_fixture \
    --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" "$@"
}
run_load --out local-data/storage-perf/import-backup-repeat
run_load --midpoint --blocks 8 --out local-data/storage-perf/import-midpoint-repeat
```
