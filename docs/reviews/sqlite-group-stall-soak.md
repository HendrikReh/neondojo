# Note-save stalls in a paired SQLite and PostgreSQL soak

On 1 December 2026 the immediate 4 KiB SQLite group writer recorded **5 stalls in 27,603 saves (0.181 per 1,000)**. Native PostgreSQL recorded **1 in 25,328 (0.039 per 1,000)**. SQLite's five stalls occurred in four blocks and PostgreSQL's one occurred in a different block. Nineteen of 24 blocks had no stall on either engine. Six events on one Mac give a descriptive comparison with limited precision for the long-run rate.

All 96 imports ended with 896 complete matches, 412,160 decisions and the final acknowledged note revision. All 48 backups restored with exactly 704 matches and a consistent note revision. The stall ledger reconciles one-to-one with every raw note duration above the threshold across all 52,931 saves.

## Stall rates and latency

The 24 blocks took 11.6 minutes wall clock, including seed creation, cloning, verification and restores. In each scenario each engine ran first in 12 of the 24 pairs.

| Notes submitted | SQLite stalls / saves | Per 1,000 | PostgreSQL stalls / saves | Per 1,000 |
| --- | ---: | ---: | ---: | ---: |
| All trial phases | 5 / 27,603 | 0.181 | 1 / 25,328 | 0.039 |
| Import-only trials, whole trial | 2 / 13,769 | 0.145 | 0 / 12,620 | 0.000 |
| Import-only trials, during import | 2 / 13,219 | 0.151 | 0 / 12,012 | 0.000 |
| Live-backup trials, whole trial | 3 / 13,834 | 0.217 | 1 / 12,708 | 0.079 |
| ↳ During import, before backup | 2 / 6,565 | 0.305 | 0 / 6,018 | 0.000 |
| ↳ During import and backup | 0 / 477 | 0.000 | 1 / 1,213 | 0.824 |
| ↳ During import, after backup | 1 / 6,222 | 0.161 | 0 / 4,873 | 0.000 |

Whole-trial rows include warm-up and post-import submissions. The three indented rows partition submissions during the import in the live-backup trials. Counts for every phase and the number of trials with a stall are in exposure.csv.

| Workload | Engine | Note p95 | Longest note | Median matches/s |
| --- | --- | ---: | ---: | ---: |
| Import only | SQLite | 17.07 ms | 339.50 ms | 60.99 |
| Import only | PostgreSQL | 8.04 ms | 242.43 ms | 77.57 |
| Import and backup overlap | SQLite | 38.67 ms | 92.20 ms | 61.03 |
| Import and backup overlap | PostgreSQL | 12.63 ms | 327.04 ms | 77.19 |

Latency percentiles pool individual submissions inside the named window. Matches/s covers the entire 384-match import, including its final checkpoint where applicable.

## Slow saves

The event ledger includes both engines and every trial phase. Block numbers start at zero and note revisions restart with each seed clone. COMMIT is a component of the total. The SQLite fullfsync column is time within COMMIT. A shared physical commit is counted once for its note.

| Engine | Block / revision | Trial | Backup relation | Joined match | Total ms | Queue ms | COMMIT ms | SQLite fullfsync ms |
| --- | ---: | --- | --- | ---: | ---: | ---: | ---: | ---: |
| PostgreSQL | 1 / 343 | Live backup | overlap | — | 327.04 | 0.00 | 326.98 | — |
| SQLite | 10 / 103 | Live backup | before (2.68 s) | 54 | 461.70 | 3.59 | 458.08 | 454.60 |
| SQLite | 10 / 111 | Live backup | before (2.36 s) | 59 | 250.52 | 0.03 | 250.44 | 247.02 |
| SQLite | 14 / 327 | Import | — | — | 339.50 | 0.00 | 339.44 | 338.75 |
| SQLite | 15 / 445 | Live backup | after (1.73 s) | — | 301.80 | 296.57 | 4.81 | 4.55 |
| SQLite | 17 / 76 | Import | — | — | 265.01 | 0.00 | 264.97 | 264.91 |

Four SQLite stalls spent a majority of their response inside their own physical commit's F_FULLFSYNC. Revision 445 in block 15 accounted for the fifth. It waited 296.57 ms for the writer, including 292.34–293.48 ms inside match 322's flush, then spent 4.55 ms in its own flush. The range bounds the part of the match flush that overlapped the note's wait. None of the five ran an inline checkpoint on the note commit. A background PASSIVE checkpoint overlapped the 339.50 ms save in block 14. In that case 338.75 ms of that save elapsed inside its own flush. The overlap cannot establish how much time the checkpoint added. PostgreSQL's single stall spent 326.98 ms in the client's COMMIT call during backup.

## Workload and tracing

The run length was fixed at 24 blocks before starting. Each block contains an import-only trial and an import with a live backup for each engine. Engine and scenario order alternate. The engines run sequentially on the same Apple M4 Pro, with 64 GiB RAM, macOS 27.0.1 and internal APFS. Each trial starts a fresh driver and clones the 512-match logical seed. The soak measures repeated work at the same library size. Continuous library growth and a long-lived desktop process are outside this measurement.

Each import appends 384 ten-game WC2014 replays with 460 decisions per match. A note client attempts a revision-checked durable save every 10 ms and a separate browse client requests a page every 5 ms, with a 250 ms warm-up. Each client permits one outstanding request and skips missed ticks. The rate denominator is completed, acknowledged saves. A save stalls when its end-to-end response strictly exceeds 250 ms. Requests are assigned to phases by submission time. A separate trace field indicates whether any part of their response overlapped backup. Whole-trial totals include warm-up and any requests submitted after import finished.

SQLite 3.51.3 uses the immediate group writer on a 4 KiB database. A waiting note can join the current match transaction. Both callers receive success after COMMIT. The writer uses WAL, synchronous FULL, fullfsync enabled, a 16 MiB cache, background PASSIVE checkpoints every 32 matches, a 32,768-frame inline fallback, and a final FULL checkpoint. PostgreSQL 17.12 uses separate note and import connections on a private Unix socket, with fsync, synchronous commit and fsync_writethrough. The midpoint snapshot starts after 192 imported matches. The harness restores every SQLite online backup and PostgreSQL dump into a fresh database of its own engine, verifies the complete match prefix, decision payloads and note revision, and checks visibility of grouped writes.

Every slow save has a (block, engine, scenario, note revision) identity, submission and completion timestamps, and elapsed queue, BEGIN, statement and COMMIT times. SQLite also has measured macOS write and flush times for its physical commit, WAL hook and checkpoint intervals, shared match identity and the time it waited behind an import. PostgreSQL timings come from the Rust client. A slow PostgreSQL COMMIT includes server work and response delivery. Matching import intervals show concurrent work without establishing the cause of the delay.

## Reproduction and evidence

Build the release fixture, writer and arm64 I/O probe as in the [macOS commit I/O report](sqlite-macos-commit-io.md#reproduction). Use native PostgreSQL 17.12 and Python with psycopg 3.

```sh
python3 -B tools/perf/compare_import_backup.py \
  --binary target/writer-screen/release/storage-writer-screen \
  --fixture target/import-fixture/release/examples/storage_import_fixture \
  --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" \
  --io-probe target/writer-screen/commit-io.dylib --group-soak --blocks 24 \
  --out local-data/storage-perf/group-soak-repeat
python3 -B tools/perf/trace_note_stalls.py docs/reviews/sqlite-group-stall-soak.zip \
  --out local-data/storage-perf/group-soak-reanalysis
```

[Every note-save stall (CSV)](sqlite-group-soak-outliers.csv) · [Raw samples, WAL traces, trial and restore results, exposure counts and environment hashes (ZIP)](sqlite-group-stall-soak.zip) · [Runner](../../tools/perf/compare_import_backup.py) · [Interval analysis](../../tools/perf/trace_note_stalls.py)
