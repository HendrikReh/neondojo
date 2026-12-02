# Rust single-writer SQLite compared with native PostgreSQL

On the Apple M4 Pro, sharing one SQLite write connection brought scheduled foreground-cycle p95 down to **10.57 ms**, compared with **229.61 ms** using two SQLite writers and **10.50 ms** on native PostgreSQL. The first run showed the same ordering at **10.74, 202.17 and 10.51 ms** respectively. This supports a single admitted writer for the standalone prototype at this offered load.

## Where the time went

Confirmation run, client-observed p95 in milliseconds. Each cell has 720 observations. The two PostgreSQL producers and the SQLite two-writer control have dedicated connections, so their application-level admission times are negligible. Engine-side waiting can still appear in BEGIN, DML or COMMIT. Percentiles of separate phases do not add up to the total percentile.

| Mixed note edit | Application queue | BEGIN | UPDATE/RETURNING | COMMIT | Total |
| --- | ---: | ---: | ---: | ---: | ---: |
| SQLite, one writer | 3.571 | 0.038 | 0.056 | 4.044 | 7.571 |
| SQLite, two writers | 0.001 | 10.037 | 0.091 | 4.629 | 13.620 |
| PostgreSQL, two writers | <0.001 | 0.034 | 0.060 | 7.142 | 7.226 |

| Confirmation p95, ms | SQLite, one writer | SQLite, two writers | PostgreSQL |
| --- | ---: | ---: | ---: |
| Idle note edit including commit | 4.65 | 4.67 | 4.61 |
| Mixed progress event including commit | 4.52 | 8.30 | 4.80 |
| Mixed lookup | 0.25 | 0.28 | 0.12 |
| Mixed substring count | 2.50 | 2.59 | 2.68 |
| Scheduled foreground cycle | 10.57 | 229.61 | 10.50 |

A single-writer note spent 2.62 ms at the median waiting for admission, versus less than 0.001 ms for a progress event. Each cycle schedules the event immediately and does two reads before submitting the note, so the two types of write encounter the queue at different times. With two SQLite writers, note BEGIN p95 rose to 10.04 ms. The scheduled cycle captures delays carried forward from earlier cycles while both producers catch up. The confirmation repeated the first run's mixed note totals of 7.10 ms for one SQLite writer, 9.91 ms for two SQLite writers and 6.42 ms for PostgreSQL.

## Protocol and checks

- Reused the [previous screen’s](sqlite-native-storage-screen.md) canonical 20,000 occurrences, folded German names, deterministic keys, 120 cycles per block, six blocks and 10 ms scheduled interval. Each idle or mixed cycle does an indexed lookup, a full-table substring count and a durable note edit. The mixed case adds a second producer committing one progress event per scheduled interval. Each write is a separate transaction. The workload offers 100 notes/s and 100 events/s, with each producer waiting for its own acknowledgement and retaining the original schedule when late.
- All timed operations ran through the same optimized Rust binary with SQLx 0.9.0. SQLite used bundled 3.51.3 with WAL, FULL synchronous and macOS fullfsync. The read connection had query_only enabled. The single-writer variant uses a FIFO Tokio mutex around one owned SQLx write connection. The control uses two identically configured writer connections. PostgreSQL 17.12 used two writer connections over a private Unix socket, with fsync, synchronous_commit and fsync_writethrough. All three used a separate foreground read connection. Each connection checked its configuration. The driver timed explicit transactions for all variants.
- Queue wait runs from submission to acquiring the application mutex. BEGIN covers obtaining the database transaction, including engine-side writer lock acquisition. The statement phase ends after the Rust result check. COMMIT runs from that boundary until the driver acknowledges the commit. Per sample, these four durations sum exactly to the write total. The cycle timer measures scheduled arrival through note completion and includes pacing jitter, reads and any backlog.
- Same local APFS SSD and Mac, 64 GiB RAM, macOS 27.0.1 arm64. Each run used a new private native PostgreSQL cluster and separate disposable SQLite files. Python seeded and verified the data outside all timings. All six variant orders were used once per run and reversed in the confirmation. The harness checked lookup IDs, Unicode hit counts, note revisions and individual event inserts. After reconnect, all three stores had note revision 1,441 and exactly the 720 expected event keys in each run. Both clusters stopped cleanly.
- The previous Python two-writer benchmark used implicit transactions and a different SQLite version. The Rust two-writer control isolates the admission change in this experiment. These short blocks test a synthetic SQL workload. Large imports, long readers, concurrent backups and UI frame times are still unmeasured.

[Raw nanosecond samples, medians, p95s and environments for both runs](sqlite-rust-single-writer.zip)

## Reproduction

Use an ARM64 PostgreSQL 17.12 installation and a Python environment with psycopg 3.3.9. Run from the worktree root on macOS and choose fresh output directories. The build has an isolated manifest and lockfile. Arguments to the runner identify the private-server binaries and the compiled benchmark. [Rust driver](../../tools/perf/rust-writer/src/main.rs) · [Fixture and verification runner](../../tools/perf/compare_rust_writers.py)

```sh
cargo build --release --locked --manifest-path tools/perf/rust-writer/Cargo.toml --target-dir target/writer-screen
python3 -B tools/perf/compare_rust_writers.py \
  --binary target/writer-screen/release/storage-writer-screen \
  --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" \
  --out local-data/storage-perf/rust-repeat-01
```

Repeat with a new output directory and `--reverse`. Each output directory contains the raw samples, per-phase summary and build/environment identifier.
