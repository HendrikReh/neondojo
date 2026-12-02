# GPUI benchmark with 112 XG matches

Both engines imported 112 distinct XG files from the local backgammon archive, with zero rejections or duplicates. The populated libraries contain 24,755 checker decisions each, compared with two matches and 529 decisions in the previous benchmark. The libraries matched on newest-first order, filenames, players, source hashes and the first GNUbg position and match IDs. The recorded results contain aggregate corpus statistics and timings. [Previous two-match benchmark](sqlite-gpui-match-library.md)

## Timings

Same Apple M4 Pro running macOS 27.0.1. All times are in milliseconds.

| GPUI operation | SQLite 3.51.3 p50 | SQLite p95 | Native PostgreSQL 16.13 p50 | PostgreSQL p95 |
| --- | ---: | ---: | ---: | ---: |
| Browse first page | 3.77 | 4.08 | 0.53 | 0.90 |
| Browse next page | 3.99 | 4.22 | 0.86 | 0.94 |
| Search by filename | 0.91 | 1.04 | 0.76 | 1.00 |
| Search by player | 2.26 | 3.70 | 0.28 | 1.09 |
| Open match | 0.90 | 1.02 | 2.48 | 3.94 |

PostgreSQL had lower p95 for both browse pages and player search. Filename-search p95 was about 1 ms on both engines. SQLite opened matches in 1.02 ms at p95, compared with 3.94 ms on PostgreSQL.

## Workload

Both engines used the same six blocks of 20 measured cycles. The engine order alternated by block. Each block launched a fresh native GPUI process and ran three unmeasured warmup cycles. The libraries were populated once through the packaged app’s folder import, outside the measured runs. PostgreSQL was vacuumed and analyzed after import, and the SQLite WAL was checkpointed. SQLite used the production 4 KiB writer with WAL, synchronous FULL and macOS fullfsync. Native PostgreSQL used a private Unix socket, synchronous commit, fsync and fsync_writethrough.

Every cycle submitted an empty search for the first 25 matches, opened the next 25, submitted a full filename, and submitted a recurring player name with 6–47 matches. Each search compared all returned rows in order and checked whether another page was available. The driver clicked the first player result and verified both GNUbg IDs and the exact checker position occurrence. Match-open used the normal review data load. The driver opened 12 distinct matches across 112 filename queries and 25 player queries. The imported-analysis record counts on open matched in every measured cycle.

Times cover the GPUI operation from dispatch until the page is returned or the match is applied to the board and editor. Typing, paint and process launch fall outside the timings. p50 uses the median and p95 uses the nearest rank among 120 observations per engine per operation. The archive is 56 times the previous fixture count and all measurements are warm reads on this Mac. [Per-cycle timings and corpus fingerprint](sqlite-gpui-large-match-library.json)

## Reproduce

Build the release smoke driver and pass a local XG folder to the comparison. The workload requires at least two full browse pages and recurring player names. The default executable for seeding is the previously packaged standalone app.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/compare_large_match_library.py \
  --xg-folder /path/to/xg/archive --pg-bin "$(pg_config --bindir)" \
  --work-dir /private/tmp/neondojo-large-library
```
