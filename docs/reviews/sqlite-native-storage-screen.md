# First SQLite and native PostgreSQL storage measurements

On 1 December 2026, idle durable note edits took **4.39 ms p95 on SQLite and 4.31 ms on PostgreSQL**. With a concurrent stream of durable progress events, note edits reached **13.25 ms and 7.77 ms**, respectively. Indexed lookups remained under 0.3 ms p95 on both systems. These are client-observed SQL operations on a synthetic fixture. They support continuing the SQLite experiment and testing how NeonDojo schedules writers before drawing a desktop UX conclusion.

## Confirmation run

720 observations per cell per engine. Values are milliseconds. p50 is the median and p95 is the nearest-rank 95th percentile, pooled over six alternating paired blocks.

| Operation | PostgreSQL p50 | SQLite p50 | PostgreSQL p95 | SQLite p95 |
| --- | ---: | ---: | ---: | ---: |
| Idle indexed occurrence lookup | 0.048 | 0.045 | 0.176 | 0.085 |
| Idle substring count | 1.05 | 1.87 | 2.66 | 2.34 |
| Idle note edit and commit | 3.78 | 3.88 | 4.31 | 4.39 |
| Mixed indexed occurrence lookup | 0.148 | 0.061 | 0.273 | 0.109 |
| Mixed substring count | 2.53 | 2.38 | 3.34 | 3.48 |
| Mixed note edit and commit | 5.62 | 5.17 | 7.77 | 13.25 |
| Concurrent progress event and commit | 3.85 | 3.99 | 4.39 | 7.96 |
| Scheduled foreground cycle to completion | 8.40 | 51.51 | 9.50 | 147.67 |

The final row includes accumulated time behind schedule. Each foreground cycle performed a lookup, a full-table count and a durable edit. Both the foreground and event writer were offered 100 cycles/s. This intentionally stresses two independent SQLite writer connections. The proposed app uses one admitted writer, and a person editing notes would generate far fewer writes. The measurements do not identify how much delay an app-level queue or batching would remove.

In the preceding matched run, mixed note-edit p95 was **24.01 ms SQLite / 7.98 ms PostgreSQL**, and scheduled-cycle p95 was **162.04 ms / 10.03 ms**. The first matched run overlapped a short Python test suite; compilation and tests for this task had finished before confirmation. An earlier exploratory run used different search expressions and is excluded from these comparisons. [Raw samples, environments, plans and Rust probe](sqlite-native-storage-screen.zip)

## Conditions and correctness

- Apple M4 Pro, 64 GiB RAM, macOS 27.0.1 arm64. Both databases ran on the same local APFS SSD volume. PostgreSQL 17.12 was built natively from checksum-verified upstream source. The driver created a private cluster with an owner-only Unix socket directory and TCP disabled, then stopped it. All input was synthetic.
- Python 3.14.7 used psycopg 3.3.9 for PostgreSQL and sqlite3 with SQLite 3.53.4 for timing. PostgreSQL had fsync and synchronous commits enabled, WAL sync method fsync_writethrough, and JIT off. SQLite used WAL, synchronous FULL, fullfsync ON, foreign keys on and a 5-second busy timeout. Both engines acknowledged each mutation in its own transaction. No crash/power-loss test was run.
- Each fresh store received the same 20,000 ordered synthetic occurrences and five names, verified row-for-row and by digest. Each lookup returned one occurrence (0.005%). Substring counts on stored Unicode lowercase keys matched 4,000 rows (20%) or zero. PostgreSQL lowercasing matched the seeded keys. Both engines used the composite index for lookup and scanned for the substring count. The latter is a short-query control, without a trigram index.
- Each block had 120 idle cycles followed by 120 scheduled mixed cycles per engine. The wall-clock operation timer includes binding, driver and local transport, materializing results, and commit for writes. Connection creation and seeding are outside it. All rows and revisions were checked. Each engine finished with 720 distinct ordered progress events and note revision 1,441 after reconnect. A separately interrupted long read on each engine rolled back and the connection then committed an edit.
- The isolated Rust probe resolved SQLx 0.9.0 and rusqlite 0.39.0 to one libsqlite3-sys 0.37.0. SQLx queried the bundled **SQLite 3.51.3** using JSON and FTS5 trigrams. A rusqlite online backup reopened and returned the expected match. This proves dependency resolution and interoperability in the probe. Production workspace integration and timings with the Rust adapters are pending.

## Repeat the screen

Use native ARM64 PostgreSQL 17 binaries and a Python environment with SQLite FTS5 support and psycopg 3.3.9. For the measured PostgreSQL build the configure options were a private installation prefix, `--without-icu` and `--without-readline`. The cluster used the macOS en_US.UTF-8 locale. The harness provisions and retires its own cluster in /private/tmp. Supply a new output directory for each run. [Benchmark driver](../../tools/perf/compare_storage.py)

```sh
python3 -m venv /private/tmp/nd-storage-venv
/private/tmp/nd-storage-venv/bin/pip install 'psycopg[binary]==3.3.9'
/private/tmp/nd-storage-venv/bin/python tools/perf/compare_storage.py \
  --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17 bin directory}" \
  --out local-data/storage-perf/repeat-01
```

To repeat the dependency check, extract the evidence archive and run `cargo run --locked --manifest-path rust-probe/Cargo.toml -- "$PWD/probe.sqlite"` with a fresh database path. The archive includes the exact source and lockfile.

The next discriminating measurement is a Rust adapter run with one SQLite writer and the same offered trace, recording queue wait and commit time separately. The longer concurrent-backup/long-reader trace, real import, large query fixtures and input-to-frame measurements remain open in the [comparison plan](../superpowers/plans/2026-12-01-postgres-sqlite-performance.md).
