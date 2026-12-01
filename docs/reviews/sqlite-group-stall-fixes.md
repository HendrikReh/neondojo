# Tracing and tuning SQLite group-commit stalls

**Retain the immediate 4 KiB group writer as the benchmark baseline.** The 1 KiB candidate improved note-save p95 during backup overlap but slowed import-only saves and imports. The 1 ms coalescing candidate increased median import throughput but raised pooled note p95 in both workloads. Both preserved atomicity and durable acknowledgement. Neither candidate had a save above 250 ms in the new trials, but their contemporaneous controls produced only one and three such saves across all trial phases. These runs cannot establish that either change prevents the original long flushes.

On 1 December 2026 both experiments ran on the same Apple M4 Pro with 64 GiB RAM, macOS 27.0.1 and internal APFS. The controls differed between experiments, so compare each candidate within its own table. All 72 imports ended with 896 complete matches, 412,160 decisions and the final acknowledged note revision. All 36 backups restored with exactly 704 complete matches and a consistent note revision. No restored snapshot split a grouped transaction.

## Tracing the original stalls

All 15 notes above 250 ms in the [original group-commit archive](sqlite-group-commit.zip) came from block 4. Each issued one successful macOS F_FULLFSYNC. Thirteen spent more than half of their entire response in that call. Eight of the nine slow saves in the midpoint trial finished before backup started. The ninth started 3.29 seconds after backup ended. Five of those nine were standalone notes. Each wrote one 4,120-byte WAL frame. All six standalone stalls across both scenarios were submitted within 10 microseconds of a preceding match-and-note commit. The previous flush for the five midpoint notes took 112.9, 319.5, 62.3, 97.9 and 9.7 ms, respectively. The trace establishes wall time inside the macOS call. It cannot identify what the device or other processes were doing during the flush.

All timing columns are in milliseconds. The first column gives the distance in seconds from note completion to backup start, or from backup end to note submission. Match numbers count from the start of the import. Other native commit time is time between the pre-commit and WAL hooks outside the measured writes and syncs. BEGIN, statement and acknowledgement times are available in the event CSV. A displayed 0.0 ms is rounded.

| Import or gap from backup | Note revision | Joined match | Note total | Queue | Fullfsync | pwrite | Inline checkpoint | Other native commit |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Import only | 98 | 81 | 544.0 | 9.6 | 460.2 | 3.7 | 0.0 | 70.3 |
| Import only | 160 | 141 | 531.5 | 13.1 | 425.3 | 2.5 | 0.0 | 90.6 |
| Import only | 161 | Solo | 569.0 | 0.0 | 568.8 | 0.0 | 0.0 | 0.0 |
| Import only | 221 | 200 | 679.5 | 34.4 | 572.9 | 9.6 | 0.0 | 57.5 |
| Import only | 293 | 269 | 1,067.2 | 29.9 | 1,002.8 | 2.9 | 0.0 | 21.7 |
| Import only | 383 | 357 | 616.0 | 5.0 | 564.6 | 2.4 | 0.0 | 43.9 |
| 14.88 s before | 56 | 34 | 253.3 | 41.5 | 112.9 | 7.0 | 0.0 | 91.7 |
| 14.33 s before | 57 | Solo | 549.2 | 0.0 | 549.0 | 0.0 | 0.0 | 0.0 |
| 10.29 s before | 122 | 86 | 444.6 | 7.1 | 319.5 | 2.3 | 0.0 | 115.7 |
| 9.73 s before | 123 | Solo | 556.3 | 0.0 | 556.1 | 0.0 | 0.0 | 0.0 |
| 8.70 s before | 139 | 101 | 325.7 | 9.9 | 146.0 | 5.3 | 162.1 | 2.2 |
| 7.34 s before | 164 | Solo | 455.8 | 0.0 | 455.7 | 0.0 | 0.0 | 0.0 |
| 3.93 s before | 195 | Solo | 986.7 | 0.0 | 986.0 | 0.0 | 0.0 | 0.1 |
| 0.34 s before | 253 | 186 | 799.9 | 8.1 | 785.8 | 3.5 | 0.0 | 2.3 |
| 3.29 s after | 493 | Solo | 412.4 | 0.0 | 412.2 | 0.0 | 0.0 | 0.0 |

Revision 293 joined match 269, wrote 2,591,480 bytes in 2.9 ms and spent 1,002.8 ms in one durable flush. Its queue wait was 29.9 ms. No checkpoint overlapped the response. In the midpoint trial, revision 195 spent 986.0 ms flushing its single note frame, with negligible writer wait. Two cases had an additional mechanism. Revision 139 spent 162.1 ms in the inline checkpoint after a 146.0 ms flush. For revision 56, a background PASSIVE checkpoint overlapped 17.4 ms of the queue wait. The native commit also included 91.7 ms outside the measured calls. That overlap alone does not establish how much latency the background checkpoint caused.

## Smaller-page results

Latencies are pooled storage-request p95s in milliseconds. “Live backup” counts requests submitted while both import and backup were active. The throughput column is median matches per second for the whole 384-match import, including its final checkpoint. Stalls are responses strictly over 250 ms.

| Load | Writer | Save p95 | Queue p95 | Commit p95 | Stalls / saves | Max save | Matches/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Import | SQLite group, 4 KiB | 14.36 | 5.79 | 9.29 | 0 / 2,943 | 58.76 | 72.24 |
| Import | SQLite group, 1 KiB | 17.13 | 6.52 | 11.22 | 0 / 3,149 | 77.96 | 62.29 |
| Import | Native PostgreSQL | 7.94 | <0.01 | 7.88 | 0 / 2,905 | 26.77 | 79.26 |
| Live backup | SQLite group, 4 KiB | 38.87 | 10.91 | 31.02 | 0 / 128 | 186.37 | 61.11 |
| Live backup | SQLite group, 1 KiB | 22.91 | 10.53 | 13.02 | 0 / 257 | 42.09 | 62.10 |
| Live backup | Native PostgreSQL | 7.93 | <0.01 | 7.86 | 0 / 248 | 12.21 | 81.50 |

In the import-only rounds, median writes per match fell from 2.69 MB to 1.13 MB, but median pwrite calls rose from 1,306 to 2,160. Cumulative pwrite time per match rose from 2.38 to 3.84 ms at the median. Match fullfsync p95 was 5.21 versus 5.22 ms. The candidate had slower note p95 and throughput in every import-only round. During actual backup overlap, its note p95 improved in all six paired rounds, although median backup duration grew from 308 to 597 ms. Across the entire combined trials, the 4 KiB writer had one 267.83 ms standalone note before backup (267.59 ms in fullfsync) out of 3,134 saves. The 1 KiB writer had zero out of 3,174 and PostgreSQL zero out of 2,990.

## Bounded coalescing results

The grace period grouped every one of the 4,608 imported matches with a note. During import-only windows, standalone saves fell from 1,221/3,420 to 24/2,328. During backup overlap, they fell from 42/121 to 0/77. With one outstanding note and skipped ticks, that also meant fewer notes completed during each import. Across all six import-only trials including warm-up, foreground writer fullfsync calls fell from 3,702 to 2,505. The additional grouping put more notes on the commit path of a large match.

| Load | Writer | Save p95 | Queue p95 | Commit p95 | Stalls / saves | Max save | Matches/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Import | SQLite group, immediate | 16.60 | 5.58 | 11.44 | 1 / 3,420 | 284.33 | 55.78 |
| Import | SQLite group, 1 ms window | 27.52 | 8.29 | 14.55 | 0 / 2,328 | 227.80 | 62.80 |
| Import | Native PostgreSQL | 8.14 | <0.01 | 8.09 | 0 / 3,111 | 47.96 | 73.23 |
| Live backup | SQLite group, immediate | 38.80 | 14.11 | 29.82 | 0 / 121 | 81.90 | 53.13 |
| Live backup | SQLite group, 1 ms window | 59.24 | 20.26 | 45.95 | 0 / 77 | 72.10 | 61.45 |
| Live backup | Native PostgreSQL | 13.53 | <0.01 | 13.44 | 0 / 330 | 18.48 | 71.19 |

The grace period worsened note p95 in all six paired import-only rounds and five of six combined rounds. Median throughput rose 13% and 16%. Outside the reported overlap, the immediate writer had two slow saves before backup, giving two out of 3,677 notes across the six complete combined trials. Its longest was 319.79 ms with 310.85 ms in fullfsync. The corresponding whole-trial counts were zero out of 2,453 with the grace period and zero out of 3,361 on PostgreSQL. These figures measure storage requests from Rust. Desktop rendering is outside the experiment.

## Experiments

We tested whether reducing the bytes that each indexed match dirties can relieve flush pressure. The candidate builds a fresh 1 KiB-page SQLite seed from the same 512 matches, schema and indexes as the 4 KiB group control. Each trial clones its own seed and runs the same Rust writer, with at most one match and one note per transaction. Both writers use WAL, synchronous FULL, fullfsync enabled and a 16 MiB writer page-cache target. They request the same PASSIVE checkpoint every 32 matches and drain with FULL at the end. The inline fallback threshold is 32,768 frames for 4 KiB pages and 128,820 for 1 KiB pages, equal in bytes to within one frame including the 24-byte frame header. Page size is a creation-time choice in this experiment.

The second candidate retains 4 KiB pages. Between successful imports, a waiting note can collect the next match until a deadline 1 ms after the note was submitted. On arrival of a match, both operations can join one durable transaction. On timeout, the worker commits the note alone. The extra wait is disabled before the first match and after the last. Scheduler wakeup, admitted work and COMMIT can extend the observed response beyond the requested batching delay. Neither experiment changes the durability settings or acknowledges an uncommitted note.

Each three-way comparison uses six blocks in each scenario and all six engine orders on the same Mac. Each imports 384 WC2014 matches, offers a browse every 5 ms and offers a durable note every 10 ms. The midpoint scenario starts the engine's live backup after the 192nd imported match. Native PostgreSQL 17.12 uses a private Unix socket, synchronous commit and fsync_writethrough. The online backup or dump restores into a fresh database of its own engine. The verifier checks the complete match prefix, decision payloads and note revision, and that no snapshot split a grouped note from its match.

## Reproduction

Each candidate was compared with a contemporaneous 4 KiB immediate-dispatch group writer and native PostgreSQL. Build the fixture, benchmark driver and arm64 I/O probe as in the [macOS commit I/O experiment](sqlite-macos-commit-io.md#reproduction). Use the native PostgreSQL 17.12 binaries, Python with psycopg 3 and a fresh output directory.

```sh
python3 -B tools/perf/trace_note_stalls.py docs/reviews/sqlite-group-commit.zip \
  --out local-data/storage-perf/group-original-trace-repeat
run_comparison() {
  python3 -B tools/perf/compare_import_backup.py \
    --binary target/writer-screen/release/storage-writer-screen \
    --fixture target/import-fixture/release/examples/storage_import_fixture \
    --pg-bin "${NATIVE_PG17_BIN:?set the native PostgreSQL 17.12 bin directory}" \
    --io-probe target/writer-screen/commit-io.dylib --blocks 6 "$@"
}
run_comparison --small-pages --out local-data/storage-perf/group-pages-repeat
run_comparison --group-grace --out local-data/storage-perf/group-grace-repeat

unzip docs/reviews/sqlite-group-stall-fixes.zip -d local-data/storage-perf/group-stall-evidence
for variant in pages grace; do
  python3 -B tools/perf/trace_note_stalls.py \
    "local-data/storage-perf/group-stall-evidence/group-${variant}-01" \
    --out "local-data/storage-perf/group-${variant}-reanalysis"
done
```

The [evidence archive](sqlite-group-stall-fixes.zip) includes the original grouped stall event rows, the fresh samples, verified trial and restore results, binary hashes, WAL traces, and aggregated tables. [Runner](../../tools/perf/compare_import_backup.py) · [Event joins](../../tools/perf/trace_note_stalls.py)
