# Interrupted standalone restores

The SQLite reviewer with startup cleanup restarted with a complete library in all 20 forced process terminations on the Apple M4 Pro. The previous database file remained byte-for-byte identical in every trial. The input backup’s SHA-256 also remained identical. [Trial results](sqlite-gpui-interrupted-restore.json)

| Process killed at | Library opened on restart | Matches | Checker and cube note revisions | Startup cleanup | Trials |
| --- | --- | ---: | --- | --- | ---: |
| During the page copy, with pages remaining | Previous library | 126 | 2 and 2 | Abandoned directory removed | 4 |
| After staging and validation | Previous library | 126 | 2 and 2 | Abandoned directory removed | 4 |
| After syncing the temporary selector, before renaming it | Previous library | 126 | 2 and 2 | Abandoned directory removed | 4 |
| After renaming the selector, before syncing its directory | Restored snapshot | 112 | 1 and 1 | Active snapshot kept | 4 |
| After syncing the selector directory, before GPUI acknowledges restore | Restored snapshot | 112 | 1 and 1 | Active snapshot kept | 4 |

The fixture came from the [live backup and restore run](sqlite-gpui-backup-restore.md). The 112-match snapshot contained revision 1 of both notes. A disposable copy of the 126-match live library received distinguishable revision-2 note text while retaining the same note target IDs. Each phase was tested twice with the previous library at the original database path and twice with a previous generation already selected.

The release GPUI driver pauses on backend trace events. The harness sends `SIGKILL` to that child and starts a fresh process using the usual library path. The reopened window verifies the cube note, then navigates to the checker note. The harness checks the exact note text, revisions, occurrence IDs, GNUbg IDs, source analysis, SQLite integrity and foreign keys, original XG hashes, and catalog counts. It hashes the previous database before and after each trial and checks its logical contents separately whenever the snapshot becomes active.

Startup takes the library lock and resolves the current selector before cleaning any staging. It deletes only directories registered by the restore process and retires the marker of any registered generation that became active. All 12 pre-publication kills had their abandoned staging directories removed. All 8 post-publication kills kept the active snapshot and cleared its marker. Previously retained directories without markers stay on disk because earlier builds used the same filesystem layout for retained and abandoned generations. The harness removes its disposable cases after verification. These results cover process crashes with macOS and the filesystem still running.

## Reproduce

Use the stopped SQLite source library and its portable snapshot from the backup comparison, then run the native smoke driver through the interruption harness.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/check_interrupted_restore.py \
  --archive /path/to/snapshot-SQLite.neondojo-sqlite \
  --previous /path/to/library.sqlite3 \
  --work-dir /private/tmp/neondojo-interrupted-restore
```
