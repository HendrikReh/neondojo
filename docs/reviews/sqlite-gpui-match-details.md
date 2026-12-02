# Editing match details in standalone GPUI

Open a match and choose **Edit match details** to change its name, played date, and event. The Match library displays the edited name and shows the original filename alongside the match information. Filename and player search still find the source match. The editor uses a revision to reject a stale save. Schema version 6 stores SQLite edits alongside the imported match and includes them in backups.

## WC2014 restart and recovery

The GPUI driver imported WC2014, saved a note on game 1 checker ply 1 and on Douglas Mayfield’s first double, and changed the name to `WC2014 final`, the date to `2014-08-03`, and the event to `World Championship`. It verified date validation, the updated library row, and all three fields, both notes, and the original decision IDs and imported analysis after restarting each backend. SQLite also reopened both Saved Positions after restart, restore, and restart of the restored library. An earlier version-4 snapshot restored all 112 matches and reopened its checker and cube notes after restart.

## Same-Mac comparison

Release-mode runs on an Apple M4 Pro with macOS 27.0.1 used SQLite 3.51.3 and native PostgreSQL 16.13. Each backend started with WC2014 loaded, then imported the same 112 distinct XG matches. Four paired blocks alternated backend order. Each block submitted 40 successive edits through the reviewer’s storage API, with a 12 ms pause between completions and the next submission. All timed edits started and finished during the folder import. The timings include work through the save acknowledgement. PostgreSQL uses its existing metadata service, so the timed call reads and carries through the fields outside this editor. The GPUI edit and recovery checks ran separately.

| Backend | Saves | Save p50 | Save p95 | Maximum | Over 250 ms | Median import throughput |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| SQLite | 160 | 4.43 ms | 17.53 ms | 58.31 ms | 0 | 21.23 matches/s |
| Native PostgreSQL | 160 | 10.84 ms | 32.15 ms | 68.85 ms | 0 | 7.72 matches/s |

SQLite used the immediate group writer with 4 KiB WAL pages, synchronous FULL, and fullfsync. PostgreSQL used a private Unix socket, synchronous commit, fsync, and `fsync_writethrough`. p50 is the median and p95 is the nearest-rank percentile across all 160 saves per backend. [Per-block measurements](sqlite-gpui-match-details.json)

## Reproduce

Use a flat directory of distinct XG files that excludes WC2014. Supply a new work directory for the disposable libraries and test logs. Omit `--xg-folder` to run the GPUI workflow alone.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 tools/perf/compare_match_details.py --pg-bin "$(pg_config --bindir)" \
  --xg-folder /path/to/xg/archive --work-dir /private/tmp/neondojo-match-details
```
