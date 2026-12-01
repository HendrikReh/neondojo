# SQLite group commit during import and live backup

**Group commit lowered note-save p95 in every paired round.** Against the prepared SQLite control, pooled p95 fell from 133.66 to 59.52 ms during import and from 60.00 to 42.70 ms during live backup. Median import throughput rose 24% and 11%, respectively. Native PostgreSQL had the lowest note-save p95 and highest median throughput in both scenarios. Carry the group writer forward as a benchmark candidate. The reduced schema and observed storage stalls still leave application qualification open.

## Same-Mac comparison

Storage-level timings from 36 trials on 1 December 2026. A stall is a note response strictly over 250 ms. Latency percentiles pool individual requests and throughput is the median of six whole imports. The six-round range and per-round stall counts are available in the evidence archive.

| Load | Writer | Note p95 | Queue p95 | Commit p95 | Stalls / saves | Max save | Browse p95 | Matches/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Import | SQLite prepared | 133.66 ms | 105.33 ms | 29.80 ms | 25 / 2,450 | 2,351.14 ms | 0.90 ms | 48.69 |
| Import | SQLite group | 59.52 ms | 14.55 ms | 42.80 ms | 6 / 2,930 | 1,067.24 ms | 1.06 ms | 60.21 |
| Import | Native PostgreSQL | 17.18 ms | <0.01 ms | 16.71 ms | 4 / 3,764 | 575.90 ms | 2.19 ms | 74.23 |
| Import + live backup | SQLite prepared | 60.00 ms | 47.95 ms | 7.95 ms | 0 / 79 | 94.95 ms | 0.16 ms | 58.23 |
| Import + live backup | SQLite group | 42.70 ms | 14.49 ms | 32.31 ms | 0 / 118 | 78.94 ms | 0.17 ms | 64.35 |
| Import + live backup | Native PostgreSQL | 9.27 ms | <0.01 ms | 9.12 ms | 0 / 259 | 23.03 ms | 1.64 ms | 83.94 |

A grouped note can spend its commit phase flushing the match's larger write set. Its measured commit p95 increased even as its queue wait and end-to-end p95 fell. During import, the stall rate per 1,000 observed notes went from 10.20 with prepared SQLite to 2.05 with grouping. PostgreSQL recorded 1.06. The short backup-overlap windows limit conclusions about rare stalls.

Two import-only blocks were slow across all three engines. Those blocks account for all 35 import-only stalls and are included in the pooled results. Grouping improved throughput in all six import-only rounds and five of the six combined rounds. Combined block 4 was the exception, at 17.9 grouped versus 59.4 prepared matches/s. That grouped trial had nine slow notes elsewhere in the import, eight before the backup and one after it. Across **all** notes in the combined trials, including warm-up and the portions outside backup overlap, the counts were 9/3,228 grouped, 0/2,466 prepared and 0/2,958 PostgreSQL.

## Evidence of shared durability

Across the 12 grouped trials, 4,356 of 4,608 imported matches committed with a note. **4,302 shared transactions issued exactly one F_FULLFSYNC** during the measured commit path. The other 54 issued two. Across those trials, 10,895 logical operations produced 6,539 physical commits and 6,647 observed fullfsync calls. The prepared writer committed each of its 9,637 logical operations separately and recorded 9,745 fullfsync calls. The differing operation totals reflect how many notes the foreground client could submit. During actual backup overlap, 78 of 118 grouped notes shared a match commit and each of those 78 shared transactions issued one fullfsync. Grouped note delivery after physical commit took 0.016 ms at p95.

The longest grouped note took 1,067.24 ms. Revision 293 joined incoming match 269, waited 29.90 ms for admission and shared one flush that took 1,002.84 ms. No checkpoint overlapped the response. Grouping removed a separate note commit for that pair, but both callers still waited for the same slow durable flush.

All 36 live databases finished with 896 complete matches, 412,160 decisions and the final acknowledged note revision. All 18 live backups restored with exactly 704 complete matches and a consistent note revision. Every restored grouped snapshot passed the paired match/note visibility check.

## What the writer groups

The benchmark writer owns one SQLite connection. Each producer can have one request outstanding. An import starts an immediate transaction, inserts the original SGF and all 460 decisions, then checks the note queue once. If a revision-checked note is waiting, the writer updates it in that transaction and sends both success replies after COMMIT returns. An idle writer handles a lone note immediately. When both queues are ready at dispatch it selects the match first. There is no batching timer, import pacing or grouping of successive matches.

The candidate and prepared control use the same Rust bindings, schema, cache, checkpoint policy and WAL durability settings. Grouping changes how the writer admits work and where it commits. A malformed match rolls back before the writer takes a queued note. Once both operations have joined, a failing statement or outer COMMIT fails the group. A focused test forces a deferred constraint failure at COMMIT, checks that neither write survived, and retries successfully.

## Measurement

Six balanced blocks per scenario cover all permutations of the prepared SQLite writer, the group writer and native PostgreSQL 17.12. All run on the same M4 Pro with 64 GiB of RAM, macOS 27.0.1 and local APFS. Each trial starts from 512 matches and imports 384 more. The harness offers a browse every 5 ms and a note every 10 ms, with one outstanding request per client and missed ticks skipped. Matching the [preceding experiment](sqlite-macos-commit-io.md), the second scenario takes a live backup after match 192. Foreground results in that scenario use submissions during actual backup and import overlap. Throughput includes the entire import and its final checkpoint. PostgreSQL uses separate connections for imports and notes, with synchronous commit and fsync_writethrough.

A grouped note's queue wait ends when the worker admits it to the open match transaction. Its COMMIT interval is shared with the match and its response time extends through delivery to the awaiting caller. The driver records the durable completion separately so the analyzer counts each physical commit and its macOS calls once. The WAL probe counts F_FULLFSYNC calls between SQLite's pre-commit and WAL hooks, before any inline checkpoint. Each SQLite backup restores into a fresh SQLite database and each PostgreSQL dump restores into a fresh PostgreSQL database. The verifier also checks that the match and note from each shared transaction fall on the same side of the restored snapshot.

## Reproduction

Build the fixture, benchmark driver and arm64 I/O probe as in the [macOS commit I/O experiment](sqlite-macos-commit-io.md#reproduction). Use the native PostgreSQL 17.12 binaries, Python with psycopg 3 and a fresh output directory.

```sh
python3 -B tools/perf/compare_import_backup.py \
  --binary target/writer-screen/release/storage-writer-screen \
  --fixture target/import-fixture/release/examples/storage_import_fixture \
  --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" \
  --io-probe target/writer-screen/commit-io.dylib --group-commit --blocks 6 \
  --out local-data/storage-perf/group-repeat
python3 -B tools/perf/trace_note_stalls.py docs/reviews/sqlite-group-commit.zip \
  --out local-data/storage-perf/group-reanalysis
```

The [evidence archive](sqlite-group-commit.zip) contains request samples, WAL and syscall traces, per-round and pooled statistics, restore counts, and host and executable hashes. In trials.json each shared_commits entry gives the library match ID, note revision and fullfsync count. In commits.csv a match+save row counts the physical transaction once and lists the incoming match ordinal and note revision. [Rust group writer](../../tools/perf/rust-writer/src/load/group.rs) · [Trial verifier](../../tools/perf/compare_import_backup.py)
