# Tracing slow note saves during SQLite import

**The 2.18 s historical note was blocked by a match commit.** Exact WAL-level attribution is available for the new runs. They reproduce both long inline checkpoints and long commits with zero checkpoint overlap. Moving checkpoint work off the mutation connection eliminated the first mechanism and left the second intact. The prepared writer remains the default in the benchmark.

[Raw timings, WAL events, every slow note and per-trial comparisons](sqlite-note-stalls.zip)

## Testing the off-writer fix against native PostgreSQL

Six import-only rounds and six midpoint-backup rounds each used all six orders of the prepared SQLite control, the off-writer candidate and native PostgreSQL. The table counts only note requests started during the stated load. Throughput covers the full 384-match batch and its final drain. Native PostgreSQL has its own import and note connections, so application-level note queue wait is under 0.01 ms at p95.

| Load | Writer | Saves >250 ms / issued | Per 1,000 | Note p95 | Queue p95 | Longest save | Matches/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Import only | Prepared SQLite | 8 / 2,325 | 3.44 | 24.01 ms | 18.57 ms | 329.31 ms | 56.9 |
| | Off-writer SQLite | 9 / 2,885 | 3.12 | 31.52 ms | 19.71 ms | 1,916.82 ms | 42.3 |
| | Native PostgreSQL | 0 / 2,962 | 0 | 8.52 ms | <0.01 ms | 43.87 ms | 81.2 |
| Import and active midpoint backup | Prepared SQLite | 1 / 83 | 12.05 | 60.91 ms | 53.10 ms | 671.65 ms | 44.7 |
| | Off-writer SQLite | 0 / 91 | 0 | 36.87 ms | 30.98 ms | 46.46 ms | 37.3 |
| | Native PostgreSQL | 0 / 348 | 0 | 12.65 ms | <0.01 ms | 24.82 ms | 64.8 |

The prepared control's eight import-only stalls clustered in a single round. The candidate's nine occurred in two rounds. The small difference in stalls per 1,000 did not reproduce consistently across pairs. The candidate had slower note p95 in five of six import-only rounds and a higher pooled p95. The much longer maximum is one observation.

During actual midpoint backup overlap the candidate improved note-save p95, with 91 observed saves. Across all six import and six backup trials the control executed 130 inline checkpoints. The candidate executed zero. Its largest WAL file sampled before a maintenance pass was 85.2 MiB versus 139.7 MiB for the control. Of 304 nonblocking truncation attempts, 258 succeeded and 46 returned busy. These are observed sizes under short snapshots, rather than a hard storage bound.

Two candidate events illustrate the remaining failure modes.

- **1,916.82 ms, revision 360.** The writer queue accounted for 1,801.25 ms, with 307.29 ms behind match 272's inserts and 1,493.87 ms behind its commit. Of the latter, 1,493.58 ms were inside the pre-WAL part of SQLite's commit. There was zero background checkpoint overlap with the queue. A PASSIVE checkpoint overlapped 115.20 ms of the subsequent note transaction.
- **707.81 ms, revision 307.** The application queue was under 0.01 ms. The note spent 560.60 ms obtaining its SQLite write transaction and 147.18 ms in COMMIT. A maintenance TRUNCATE overlapped 526.48 ms of BEGIN. Zero busy timeout makes the maintenance worker abandon an unsuccessful lock attempt promptly. A successful truncation can still hold SQLite's write lock while another connection tries to begin.

In the control, revision 1 in the first confirmation trial started before the import and took 1.63 s. It already held the writer when the importer started. Its own native commit took 1.626 s with zero inline or background checkpoint overlap. The scoped table excludes this warm-up event. The event CSV retains it. Across both experiments, the verifier reconciled all 102 imports and restored all 66 backups into fresh databases of their own engines. The 12 backup-only snapshots had 512 complete matches, the 12 early snapshots had 513 and the 42 midpoint snapshots had 704. Each final import held 896 matches, all 412,160 decisions and its last acknowledged note revision. Every final FULL checkpoint reported complete backfill.

## The 2.18-second save

The longest historical save was revision 70, in the fourth import-only trial of the first series. It ran from 1.438 s to 3.620 s after the trial clock started. Incoming match 43 (library ID 555) held the shared writer. The note waited through the following portions of that match's transaction.

| Part of the 2,181.659 ms response | Time |
| --- | ---: |
| Waiting for the application writer | 1,954.365 ms |
| ↳ Overlap with match 43's BEGIN | 0.032 ms |
| ↳ Overlap with match 43's inserts and result check | 7.487 ms |
| ↳ Overlap with match 43's COMMIT through acknowledgement | **1,946.831 ms** |
| Note BEGIN | 2.589 ms |
| Note UPDATE and revision check | 0.383 ms |
| Note COMMIT | **224.322 ms** |

The three indented entries partition the matched portion of the queue wait. The archived outer timing envelope was 833 ns. The maintenance worker had received only its first request, after match 32. That PASSIVE call lasted 21.850 ms, which bounds its possible direct overlap with this note. The archive had neither a start timestamp for that pass nor an event for SQLite's automatic checkpoint on the mutation connection. It establishes which match and which API call blocked the note. The split between WAL writing, storage flushes, inline checkpoint work and scheduling is unknown for this historical event.

Across the ten historical import-only rounds, queueing was the largest phase for 36 of the 40 prepared-writer saves over 250 ms. The note's own commit was largest for the other four. Five queue waits exceeded 250 ms on their own. The longest note COMMIT was 224.322 ms, so the other 35 saves crossed the threshold through accumulated phases. Of the 11.953 seconds those 40 notes spent queued, 11.471 seconds overlapped match commits. Looking across every request in the [historical archive](sqlite-atomic-import.zip), including the portions of combined trials outside the active backup, there were 73 slow SQLite saves. All started during an import and outside the backup window. Of these, 49 used the prepared writer and 24 used the original writer.

## Where checkpoint timing changed the diagnosis

In the first fresh experiment the prepared control reproduced seven import-only saves over 250 ms in ten rounds. Revision 370 in confirmation block 0 took 422.9 ms. While it waited on match 350, 294.2 ms elapsed **inside** the automatic checkpoint on that match's COMMIT. None of the seven notes overlapped a maintenance checkpoint. For six of the seven, the majority of the response fell between the pre-commit and WAL hooks on the match or the note. For example, a 348.7 ms save spent 173.4 ms behind that portion of match 73's commit and another 154.9 ms in the same part of its own commit. The trace establishes the SQLite phase; a syscall-level attribution would require a storage trace.

Waiting every eight matches still allowed the automatic fallback to run. One save took 1,571.6 ms during the remainder of an early-backup import, after the backup had finished. It queued behind match 150 for 1,521.9 ms, including 1,337.7 ms of inline checkpoint work and 178.1 ms in the native commit before that checkpoint. The note's own commit took 49.5 ms. Background checkpoint overlap was zero. In another trial, 506.9 ms of inline checkpoint work accounted for most of a 529.1 ms save. These are newly traced stalls. The 2.18 s historical incident has different evidence.

For import-only traffic, the eight-match wait reduced the measured rate from 1.80 to 0.44 saves over 250 ms per 1,000 (7/3,881 to 2/4,588). Native PostgreSQL had 0/5,772. Across **all foreground requests** in that experiment, including warm-up and the portions of combined trials before or after a backup, the counts were 9/10,075 for the control, 18/11,650 for the eight-match wait and 0/13,876 for PostgreSQL. Three of the candidate's 18 stalls spent a majority of their response inside an inline checkpoint. Fifteen spent a majority in the pre-WAL portion of SQLite commits. Two overlapped a maintenance checkpoint for any part of their response. This first candidate still exposed foreground notes to expensive inline work.

## How the new trace distinguishes the causes

Both SQLite variants in each comparison used the same tracing code and monotonic clock. For every match and note, the runner verifies that its SQLite pre-commit hook, post-commit WAL hook and hook exit all fall inside the driver's COMMIT interval. All were matched one-to-one with successful transactions. The interval up to the WAL hook covers SQLite's commit path, including any time the worker was descheduled. Individual filesystem sync calls fall below this instrumentation boundary.

The WAL hook records the logical frame count and times the same passive checkpoint call that bundled SQLite 3.51.3's default hook makes at its configured threshold. It records the SQLite return code and preserves the successful hook return. With the threshold disabled it only records the commit. The separate maintenance connection timestamps every checkpoint on that same clock. A long inline call directly delays the commit acknowledgement. A background overlap establishes concurrency and can also coincide with storage contention or scheduler delays. The event CSV reports overlapping intervals separately to avoid double counting. [WAL observer](../../tools/perf/rust-writer/src/load/wal_trace.rs) · [Note-to-match interval joins](../../tools/perf/trace_note_stalls.py)

The unchanged prepared control requests PASSIVE checkpoints asynchronously every 32 matches and retains the 32,768-frame inline fallback. The first candidate waits for a PASSIVE attempt every eight matches, after releasing the FIFO writer mutex. The second candidate also removes the inline fallback on the mutation connection for import trials. After a successful backfill of at least 8,192 frames it attempts to truncate the WAL on the maintenance connection with zero busy timeout. An active reader or writer can defer recycling. Notes remain eligible for admission during maintenance. Both candidates include a verified final FULL checkpoint in import time and preserve one atomic transaction per match, both indexes, WAL, FULL synchronous and macOS fullfsync. [Importer](../../tools/perf/rust-writer/src/load.rs)

## Reproduction

Build the release fixture and driver as in the [original experiment](sqlite-import-live-backup.md#reproduction). Use the same native PostgreSQL 17.12 binaries, a Python environment with psycopg 3, and fresh output directories. Both experiments clone the same 512-match SQLite seed, import 384 ten-game WC2014 replays with 460 decisions each, and offer browsing every 5 ms and a durable note every 10 ms. Native PostgreSQL has dedicated import and note connections over a private Unix socket. The reported rates use requests that started inside the chosen load window and count a stall strictly above 250 ms. The event file also includes stalls outside those windows. Both experiments measured storage calls on the same Apple M4 Pro with 64 GiB RAM, macOS 27.0.1 and a local APFS volume, using a reduced schema. Each three-way comparison used a single release binary, with the binary and fixture hashes recorded in its environment files.

```sh
run_trace() {
  python3 -B tools/perf/compare_import_backup.py \
    --binary target/writer-screen/release/storage-writer-screen \
    --fixture target/import-fixture/release/examples/storage_import_fixture \
    --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" "$@"
}
run_trace --trace-stalls --blocks 4 --out local-data/storage-perf/stalls-main-repeat
run_trace --trace-stalls --import-only --blocks 6 --out local-data/storage-perf/stalls-import-repeat
run_trace --trace-stalls --midpoint --blocks 8 --out local-data/storage-perf/stalls-midpoint-repeat
run_trace --trace-managed --import-only --blocks 6 --out local-data/storage-perf/managed-import-repeat
run_trace --trace-managed --midpoint --blocks 6 --out local-data/storage-perf/managed-midpoint-repeat
```


To reproduce the event joins, pass the previous ZIP or a set of run directories to the analyzer. Use individual experiment groups to retain their contemporaneous controls. It writes one row per slow save, one row per trial and pooled latency/throughput by scenario.

```sh
python3 -B tools/perf/trace_note_stalls.py docs/reviews/sqlite-atomic-import.zip \
  --out local-data/storage-perf/historical-stall-analysis
python3 -B tools/perf/trace_note_stalls.py local-data/storage-perf/managed-{import,midpoint}-repeat \
  --out local-data/storage-perf/managed-stall-analysis
```
