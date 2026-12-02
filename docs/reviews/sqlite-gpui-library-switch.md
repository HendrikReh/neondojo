# Switching back to a previous standalone library

The reviewer restored the 112-match snapshot into a disposable copy of the 126-match live library. **Switch to previous library** reopened the 126-match library. A new GPUI process reopened its revision-2 cube note and recovered the revision-2 checker note when navigating to that decision. Switching again reopened the 112-match snapshot with both notes at revision 1. The test switched back to the 126-match library and restarted once more.

The test ran with the previous library at the original database path and in an already-selected restore generation. Both cases verified the exact note text, position and match IDs, source analysis, original XG hashes and catalog counts. SQLite integrity and foreign-key checks passed for both libraries. Both database SHA-256 digests matched their values before switching, and the input backup’s digest also matched. The signed standalone app reopened the 126-match selection at the saved cube note in both cases. [Trial results](sqlite-gpui-library-switch.json)

## Selection and recovery

Restore records the old active library as the previous library. Switching opens and reads the target before publishing a single selector that swaps both roles. The two database files stay at their existing paths. The reviewer keeps the switch control disabled while a note has unsaved edits or another operation is running. Startup cleanup protects both selector entries.

Older selectors still open their active library. The previous-library control becomes available after a restore records the predecessor. Earlier selectors stored only the active generation.

All 20 restore interruption cases passed with the updated selector. Startup removed abandoned staging for pre-publication kills, and the published selection retained its predecessor for post-publication kills. [Interrupted restore protocol](sqlite-gpui-interrupted-restore.md)

## Reproduce

Use the stopped 126-match live library and the 112-match snapshot from the [backup comparison](sqlite-gpui-backup-restore.md).

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/check_library_switch.py \
  --archive /path/to/snapshot-SQLite.neondojo-sqlite \
  --previous /path/to/library.sqlite3 \
  --work-dir /private/tmp/neondojo-library-switch
```
