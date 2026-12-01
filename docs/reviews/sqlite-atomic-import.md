# Shortening SQLite writer holds during atomic match import

With a backup starting halfway through the 384-match import, **per-match writer hold p95 fell 45%, note-save p95 fell 21%, and median batch throughput rose 90%** against the original SQLite importer rerun on the same Mac. Native PostgreSQL still acknowledged notes 39.02 ms sooner at p95. These are storage-driver timings with NeonDojo's real SGF parser and a reduced schema. They exclude GPUI presentation and the full catalogue import path.

[Raw traces, per-engine summaries, checkpoint logs and restore evidence](sqlite-atomic-import.zip)

## Import and backup results

The note and queue columns describe requests started during the selected load. Match hold p95 is calculated from individual transactions across the whole batch. PostgreSQL uses a separate connection for notes. Rates are median matches per second across rounds.

| Scenario | Writer | Note p95, ms | Note queue p95, ms | Match hold p95, ms | Batch matches/s | Matches/s while backup active |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Import only, first 4 | Original SQLite | 48.97 | 40.49 | 40.49 | 33.3 | — |
| | Revised SQLite | 60.88 | 53.97 | 54.78 | 42.5 | — |
| | Native PostgreSQL | 8.14 | <0.01 | 18.91 | 76.4 | — |
| Import only, 6 confirmation rounds | Original SQLite | 71.16 | 58.93 | 58.92 | 28.1 | — |
| | Revised SQLite | 48.08 | 40.04 | 40.42 | 35.4 | — |
| | Native PostgreSQL | 9.23 | <0.01 | 23.72 | 71.8 | — |
| Backup after match 1, 4 rounds | Original SQLite | 63.02 | 55.05 | 49.59 | 26.6 | 29.4 |
| | Revised SQLite | 35.88 | 30.88 | 20.91 | 51.4 | 34.9 |
| | Native PostgreSQL | 15.95 | <0.01 | 18.14 | 70.8 | 69.9 |
| Backup after match 192, 8 rounds | Original SQLite | 67.42 | 62.65 | 46.65 | 27.6 | 36.4 |
| | Revised SQLite | 52.94 | 44.96 | 25.76 | 52.5 | 43.2 |
| | Native PostgreSQL | 13.92 | <0.01 | 20.01 | 82.9 | 74.4 |

In all eight midpoint rounds the revised importer held its writer for less time at p95 and imported more matches per second. Note-save p95 improved in six of eight rounds. The pooled midpoint results comprise 80 original SQLite saves, 114 revised SQLite saves and 569 PostgreSQL saves. The actual midpoint backup windows were short compared with the batch. During those windows the revised import committed **43.2 matches/s**, compared with **36.4** for original SQLite and **74.4** for PostgreSQL. Revised SQLite note COMMIT p95 was 6.98 ms, with 44.96 ms of application queue wait at p95. PostgreSQL COMMIT p95 was 10.48 ms. Each percentile describes its own distribution.

Both SQLite writers restored a complete prefix of the active import. All 48 backups across the three variants restored into their own engines. The 12 backup-only snapshots contained 512 matches, the 12 early snapshots contained 513 and the 24 midpoint snapshots contained 704. Each of the 66 finished imports had 896 matches, all 412,160 decisions and its final acknowledged note revision. Sampled revised-writer WAL file sizes reached 142.4 MiB during the midpoint trials. This is the largest size observed at a checkpoint and includes space available for reuse. Every final FULL checkpoint reported all its WAL frames backfilled.

For context, the original writer measured 48.71 ms at midpoint note-save p95 in the [earlier run](sqlite-import-live-backup.md), compared with 67.42 ms in this rerun. All percentage changes above use the fresh three-way comparison.

## Variation across runs

In the first four import-only rounds, revised SQLite save p95 was 19, 139, 20 and 113 ms, respectively. Original SQLite ranged from 42 to 51 ms. The pooled result for the revised writer regressed to 60.88 ms, with 25 of 1,551 saves over 250 ms and a maximum of 2.18 s. The original had three of 1,538 over 250 ms and a maximum of 552 ms. Native PostgreSQL peaked at 28 ms. The revised path improved median batch throughput in this series despite the two slow rounds. The trace locates stalls in both statement execution and commit. The [follow-up stall trace](sqlite-note-stalls.md) reconstructs the longest save and instruments the WAL checkpoint boundaries.

The six additional import-only rounds covered every order of the three variants. Revised SQLite improved note p95, match hold p95 and throughput in five of the six comparisons. Across **all ten** import-only rounds, note-save p95 was **65.50 ms original, 52.27 ms revised and 8.61 ms PostgreSQL**. Respective queue p95 was 54.29, 42.79 and under 0.01 ms. Median throughput was 33.0, 35.4 and 76.4 matches/s. Typical SQLite writer holds shortened from a median of 29.09 to 14.44 ms, while long stalls became more frequent. **40 of 3,874 revised saves** exceeded 250 ms, versus **4 of 3,844 original saves** and **0 of 5,447 PostgreSQL saves**. The optimization improves typical service time and leaves a foreground tail-latency problem under sustained imports.

With the backup started immediately after the first commit, the revised writer reduced note-save p95 in all four rounds. Its median whole-batch throughput rose from 26.6 to 51.4 matches/s. During the actual backup window it advanced from 29.4 to 34.9 matches/s. Each early window was short, with 32 original SQLite saves, 36 revised SQLite saves and 132 PostgreSQL saves across the four rounds.

## What changed

The fixture parser still feeds a bounded channel of two matches. For the revised SQLite path the producer now extracts the decision ordinals, board IDs and match-context IDs and binds the 460 decision payloads before asking for the writer. Inside one `BEGIN IMMEDIATE`, the writer inserts the SGF and then the decisions with a single parameterized multi-row statement. Both decision indexes and foreign keys stay live throughout the import. The writer releases the FIFO mutex immediately after the durable commit acknowledgement. A regression test deliberately duplicates the last decision key, verifies that both tables are empty after rollback, and retries the same match ID successfully. [Rust importer and rollback test](../../tools/perf/rust-writer/src/load.rs)

The revised writer has a 16 MiB page-cache budget. Every 32 match commits it requests a passive checkpoint on a dedicated blocking connection. There is room for one pending request. This connection copies committed WAL frames to the database file. The single application writer still owns every match and note change. SQLite's foreground autocheckpoint remains as a fallback at 32,768 pages. After the last match, the importer waits for the maintenance worker and a verified FULL checkpoint. Import throughput includes this drain. All SQLite paths retain WAL, synchronous=FULL, fullfsync=ON and 4 KiB database pages. The comparison measures these changes together.

## Measurement protocol

- Ran three variants sequentially on the same Apple M4 Pro, 64 GiB RAM, macOS 27.0.1 and local APFS volume. Both SQLite variants used bundled 3.51.3 and copies of the same closed seed file. Native PostgreSQL 17.12 used a private Unix socket, synchronous commit, fsync and fsync_writethrough. The same optimized Rust binary and SGF parser drove all three.
- Replayed the [previous workload](sqlite-import-live-backup.md) with 512 seed matches and 384 incoming ten-game WC2014 replays. Each match carried 460 decisions. A separate reader requested a 25-row page every 5 ms, and a note writer attempted a revision-checked durable save every 10 ms. Each client had at most one outstanding request and skipped missed ticks. The four regular blocks and eight midpoint blocks rotated engine order. After the initial import-only results varied, six additional import-only blocks repeated the same trace with each engine order once. Both backup implementations and snapshot triggers match the prior test.
- Save p95 and queue p95 pool requests **started during** the selected load. The combined windows require both import and live backup to be active. A save is timed from submission through acknowledgement. Queue time ends when the application writer connection is acquired. PostgreSQL gives the note and import separate connections.
- Match hold p95 covers every imported match in that scenario, from writer admission to commit acknowledgement. The raw `match` row starts at admission. Its queue column records the preceding wait, and its begin, statement and commit columns sum to the hold duration. Batch throughput is the median across trials of 384 divided by elapsed import seconds, including parsing, queuing, commits and the revised writer's final checkpoint. To measure import progress during the backup itself, count match commit acknowledgements inside the overlap and divide by its duration for each trial.
- Each backup was restored into a fresh database of its own engine. The verifier compared the SGFs, parsed decisions, contiguous match IDs and note body/revision. For the revised writer, each trial's checkpoint records contain WAL file bytes sampled before the pass, SQLite's busy flag, log frames, backfilled frames and elapsed microseconds, in that order. [Runner and checks](../../tools/perf/compare_import_backup.py)

## Reproduction

Build both release binaries as in the [original experiment](sqlite-import-live-backup.md#reproduction), then run the following from the worktree using a Python environment with psycopg 3. Choose fresh output directories. Run the three series serially so they use the Mac independently.

```sh
compare() {
  python3 -B tools/perf/compare_import_backup.py --compare-writers \
    --binary target/writer-screen/release/storage-writer-screen \
    --fixture target/import-fixture/release/examples/storage_import_fixture \
    --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" "$@"
}
compare --out local-data/storage-perf/atomic-import-repeat
compare --midpoint --blocks 8 --out local-data/storage-perf/atomic-midpoint-repeat
compare --import-only --blocks 6 --out local-data/storage-perf/atomic-import-confirmation
```

With the current driver, omitting `--compare-writers` runs the revised SQLite writer and native PostgreSQL.
