# macOS write and flush time in SQLite commits

On 1 December 2026, four of 28,689 traced SQLite commits exceeded 250 ms on the M4 Pro. All four were checkpoint-free. Each spent 98.2–99.99% of its native commit in a single successful macOS `F_FULLFSYNC` call. Spacing import submissions 33 ms apart improved pooled note-save p95 in both workloads, but the paced writer still produced three stalls and cut median import throughput by 41–51%. Keep the prepared writer as the feasibility baseline and pacing as a benchmark option.

## Foreground latency and throughput

Six rounds per row on the same Apple M4 Pro, 64 GiB, macOS 27.0.1, local APFS. Latencies are pooled storage-request p95s in milliseconds. “Live backup” includes only foreground requests submitted while both the import and backup were active. The throughput column covers the entire 384-match import, including its final checkpoint, and reports the median of the six rounds.

| Load | Writer | Saves >250 ms / observed | Save p95 | Queue p95 | Note commit p95 | Browse p95 | Matches/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Import | SQLite prepared | 1 / 2,326 | 26.19 | 19.50 | 6.76 | 0.11 | 47.89 |
| Import | SQLite paced | 2 / 7,327 | 19.57 | 14.51 | 5.15 | 0.11 | 28.28 |
| Import | Native PostgreSQL | 0 / 3,144 | 8.59 | <0.01 | 8.40 | 2.37 | 72.53 |
| Live backup | SQLite prepared | 0 / 79 | 58.94 | 43.02 | 14.10 | 0.13 | 58.60 |
| Live backup | SQLite paced | 1 / 144 | 47.70 | 42.12 | 9.09 | 0.27 | 28.48 |
| Live backup | Native PostgreSQL | 0 / 345 | 13.66 | <0.01 | 12.11 | 2.17 | 74.81 |

Pacing lowered import-only note p95 in all six paired rounds and midpoint p95 in five. The longer paced imports also gave the single foreground client time to submit more notes. During backup overlap, paced queue p95 moved by only 0.90 ms, and the longest paced save reached 331.56 ms versus 119.00 ms for the control and 33.95 ms for PostgreSQL. With 79 control and 144 paced observations during backup overlap, these counts give limited precision for the rare-stall rate. PostgreSQL's queue measures admission to its dedicated note connection. The timings cover the reduced storage schema and exclude desktop rendering.

## What happened inside the four stalls

Of 27,794 commits with no checkpoint overlap, 9,135 used the prepared writer and 18,659 the paced writer. These are all SQLite transactions, including warm-up and the full import on either side of the midpoint snapshot. The table gives time between the pre-commit and WAL hooks, in milliseconds. Each row recorded exactly one full flush and zero ordinary fsync calls.

| Writer and trial | Transaction | Native commit | pwrite | F_FULLFSYNC | Remainder |
| --- | --- | ---: | ---: | ---: | ---: |
| Prepared, import block 1 | Note revision 312 | 291.269 | 0.012 | 291.211 | 0.045 |
| Paced, import block 0 | Note revision 594 | 317.321 | 0.016 | 317.293 | 0.011 |
| Paced, import block 4 | Note revision 691 | 321.037 | 0.009 | 320.388 | 0.641 |
| Paced, midpoint block 1 | Imported match 199 | 320.871 | 3.859 | 315.197 | 1.815 |

Prepared note 312 wrote 4,120 bytes, then spent 291.21 ms in its durable flush. Its total response was 305.11 ms, including 13.71 ms waiting for the writer. During live backup, paced note 627 spent 326.08 ms queued behind match 199. Its wait included the match's entire 315.20 ms flush. That match wrote 2,575,000 bytes. The note's own flush took 3.88 ms. Neither response overlapped a checkpoint.

For comparison, a typical checkpoint-free prepared match wrote 2.68 MB across 1,302 pwrite calls (separate medians). Median cumulative pwrite time was 2.52 ms and median full-flush time was 5.18 ms. A prepared note typically issued two pwrites and spent 0.015 ms writing and 4.57 ms in fullfsync. Across both SQLite variants, all commits used pwrite, none used plain write, and the 24 ordinary fsync calls each took under 0.004 ms. All 28,905 fullfsync calls succeeded. The [historical 2.18 s save](sqlite-note-stalls.md#the-218-second-save) predates syscall tracing, so its underlying I/O split remains unknown.

All 36 trials ended with 896 complete matches, 412,160 decisions and the final acknowledged note revision. All 18 live backups restored with exactly 704 complete matches and a consistent note revision.

## Experiment

The Rust driver runs one SQLite mutation connection shared by match imports and foreground note saves. The control prepares the 460 decision bindings before acquiring the writer. The candidate adds a minimum 33 ms between consecutive import submissions. It waits outside the writer and includes that time in import throughput. A slow transaction consumes its interval. Both configurations commit each match atomically, use WAL with synchronous FULL and fullfsync enabled, request a background PASSIVE checkpoint every 32 matches, keep the 32,768-frame inline fallback and finish with a FULL checkpoint. Native PostgreSQL 17.12 uses separate note and import connections on a private Unix socket, synchronous commit and fsync_writethrough.

Each trial clones the same logical 512-match seed and imports 384 WC2014 replays. Browse requests arrive every 5 ms and note saves every 10 ms, with one outstanding request of each type and missed ticks skipped. We ran six blocks each of import alone and import with a live backup starting after the 192nd match. Each scenario exercised all six permutations of the three engines. The SQLite backup uses the online backup API and PostgreSQL uses an exported snapshot with pg_dump. The runner restores each backup into a fresh database of its own engine, checks the complete match prefix, every decision payload and the note revision, and verifies the final live state.

## Measurement boundary

An Apple Silicon dyld interposer wraps the driver's imported libc functions. The SQLite pre-commit hook enables thread-local counters. The WAL hook reads and disables them before invoking the inline checkpoint. Each commit records completed bytes, calls, elapsed nanoseconds, maximum single-call duration and errors for write, pwrite, fsync and fcntl(F_FULLFSYNC). Other variadic fcntl commands pass through with their original arguments. The runner checks every commit for an observed write and durable flush, zero errors, and a sum of measured times that fits inside the observed commit. Neither the backup nor checkpoint thread contributes to those counters. The reported times are wall time inside the macOS calls and can include descheduling. Device service time and the cause of an operating-system delay are below this measurement boundary.

For checkpoint-free results we exclude transactions that invoked an inline checkpoint or whose driver COMMIT interval had any overlap with a maintenance checkpoint. Per-commit I/O totals cover the interval between the two SQLite hooks. The remainder includes SQLite work, hook overhead and scheduling outside the measured calls. For a note that joined the queue partway through a match commit, the analyzer reports lower and upper bounds on the portion of a call category that fell inside its wait.

## Reproduction

Build the release fixture and Rust driver as in the [import and backup experiment](sqlite-import-live-backup.md#reproduction). Use an Apple Silicon Mac, a native PostgreSQL 17.12 installation and a Python environment with psycopg 3. The runner requires a fresh output directory and starts its own temporary server.

```sh
clang -arch arm64 -O2 -Wall -Wextra -Werror -dynamiclib tools/perf/macos_commit_io.c \
  -o target/writer-screen/commit-io.dylib
python3 -B tools/perf/compare_import_backup.py \
  --binary target/writer-screen/release/storage-writer-screen \
  --fixture target/import-fixture/release/examples/storage_import_fixture \
  --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" \
  --io-probe target/writer-screen/commit-io.dylib --blocks 6 \
  --out local-data/storage-perf/io-repeat
python3 -B tools/perf/trace_note_stalls.py docs/reviews/sqlite-macos-commit-io.zip \
  --out local-data/storage-perf/io-reanalysis
```

The [evidence archive](sqlite-macos-commit-io.zip) includes the host and binary hashes, all request and transaction samples, checkpoint and syscall observations, restore counts, and analysis tables. In commits.csv, ordinal counts imports from 1 or gives the saved note revision. end_ns joins a transaction to its driver sample within the same engine, block and scenario. In outliers.csv, active distinguishes the warm-up and import-only portion of a combined trial from actual backup overlap. [Probe source](../../tools/perf/macos_commit_io.c) · [SQLite hook boundaries](../../tools/perf/rust-writer/src/load/wal_trace.rs) · [Analysis](../../tools/perf/trace_note_stalls.py)
