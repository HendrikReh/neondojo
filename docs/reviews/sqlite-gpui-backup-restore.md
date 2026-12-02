# Standalone live backup and library restore

The same 112 source matches, 24,755 checker decisions, 26,288 played events and 38,323 imported analysis records were present in each restored library. The GPUI driver saved a checker note and a cube note on an already imported match. It started an XG folder import and then backed up the active library while the import was running. The import committed 14 additional matches. Both backups captured the original 112 matches and revision 1 of both notes. SQLite reported its snapshot pinned at 112 matches and logged all 14 import commits before export completed.

The driver restored each edition’s own backup into a fresh target and restarted the reviewer. It verified that the restored cube action reopened automatically, then navigated to the annotated checker play. It checked the exact note text, the GNUbg position and match IDs, and the presence of the source analysis in both views. The harness checked the original XG hashes and catalog counts in each restored database.

## Same-Mac restore comparison

Five alternating restore pairs on the same Apple M4 Pro running macOS 27.0.1. Both libraries and backups were on the internal volume.

| Measurement | SQLite 3.51.3 | Native PostgreSQL 16.13 |
| --- | ---: | ---: |
| Backup file size | 342.70 MiB | 73.96 MiB |
| Live backup elapsed | 0.88 s | 2.65 s |
| Restore median (range) | 0.72 s (0.71–0.75) | 9.08 s (8.95–16.47) |

Backup size and elapsed time come from one live export on each engine. Restore uses the resulting archives across five fresh targets per engine. [Per-run timings](sqlite-gpui-backup-restore.json)

Each trial starts with the reviewer running and a fresh restore target. The timer starts at GPUI action dispatch with the backup path selected. It covers validation and storage restore and ends when GPUI applies the recovered cube decision and note, before paint. The PostgreSQL mode calls the existing NeonDojo backup and restore facade. SQLite uses an uncompressed database snapshot and PostgreSQL uses NeonDojo’s compressed archive. Each edition uses its existing durable commit settings.

## SQLite recovery behavior

The online backup uses a separate reader with a pinned snapshot while XG imports continue on the writer. It validates the copy before publishing a self-contained file. Restore validates the application ID, supported schema, integrity, and references in a separate generation. It then opens the restored decision and publishes the generation selector. The previous database remains on disk. The signed standalone bundle selected the restored generation and reopened its cube note on launch. A regression test rejects a file with the wrong schema and confirms the active library and its newer note remain available.

The follow-up crash test interrupts the page copy, staging and selector publication, then checks the exact notes and the previous database file after restart. [Interrupted restore results](sqlite-gpui-interrupted-restore.md)

## Reproduce

Use the stopped libraries from the [112-match benchmark](sqlite-gpui-large-match-library.md) as the seed. Pass additional XG files in a separate import folder. The measured folder contained the two bundled XG files and 12 distinct files from a local tournament archive. The harness clones both source databases into a new private work directory and exercises the same restore code as the file chooser.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/compare_library_restore.py \
  --source-run /private/tmp/neondojo-large-library \
  --live-import /path/to/extra-xg-files \
  --work-dir /private/tmp/neondojo-library-recovery --pg-bin "$(pg_config --bindir)"
```
