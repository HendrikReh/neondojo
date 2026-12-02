# Standalone match library on SQLite and native PostgreSQL

**Import XG folder…** walks the selected folder and its subfolders. In the comparison, both engines imported WC2014 and the rollout fixture, deduplicated a second copy of WC2014, reported a malformed XG file, skipped a text file and ignored a hidden file. Both stored the same source hashes, names, players and counts for 529 checker decisions across two matches.

The library orders matches by most recent import and displays 25 per page. Submitting a filename or player substring filters the library. Submitting an empty query returns to unfiltered browsing. The comparison opened WC2014 after searching for `wc2014.xg` and `mAYFIELD`. Both searches returned the same one match. Both reviewers opened game 1, source decision 1 with GNUbg IDs `4HPwATDgc/ABMA:cAlrAQAAAAAE` and displayed its imported checker analysis.

## Same-Mac comparison

Ten alternating pairs on the same Apple M4 Pro running macOS 27.0.1. Each run started with an empty library on the internal volume. SQLite 3.51.3 used the immediate 4 KiB writer with WAL, synchronous FULL and macOS fullfsync. Native PostgreSQL 16.13 used a private Unix socket, synchronous commit, fsync and fsync_writethrough. Values are medians in milliseconds with observed ranges.

| Operation | SQLite | PostgreSQL |
| --- | ---: | ---: |
| Import folder | 172.77 (169.97–280.48) | 361.85 (342.92–510.71) |
| Browse first page | 0.79 (0.73–3.21) | 0.39 (0.35–0.89) |
| Search by filename | 0.83 (0.69–4.30) | 0.62 (0.43–3.99) |
| Search by player | 0.73 (0.65–1.26) | 0.54 (0.36–1.25) |
| Open WC2014 with imported analysis | 0.99 (0.89–1.08) | 3.57 (3.00–3.95) |

Both searches returned one of two matches. The ranges overlapped for both search measurements. The two-match fixture provides a workflow baseline, and search latency at production library sizes remains unmeasured. [Individual timings and fixture hashes](sqlite-gpui-match-library.json)

The driver passes the test folder to the app at startup, then uses GPUI keyboard and pointer events to search and open a match. The timers run from operation dispatch until GPUI receives the page or applies the opened decision to the board and editor. They exclude app startup, the folder picker and paint. The folder import timer includes traversal and import attempts. The browse timer covers the first library page immediately after import.

SQLite schema version 4 backfills a trigram search index from existing matches and updates it within each match import transaction. The SQLite query plan used the FTS5 index and looked up match rows by ID. PostgreSQL used its default database index and filtered by search text for this two-match library.

## Reproduce

Build the release GPUI driver and use a fresh work directory on the volume under test.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/compare_match_library.py --pairs 10 \
  --pg-bin "$(pg_config --bindir)" --work-dir /private/tmp/neondojo-match-library
```
