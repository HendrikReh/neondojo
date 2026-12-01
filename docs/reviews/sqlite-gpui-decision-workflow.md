# WC2014 from XG import to a reopened decision note

The standalone GPUI reviewer opened Akiko Yazawa vs Douglas Mayfield, accepted a note on the final checker decision, and recovered its board and note after a process restart. The native PostgreSQL reviewer passed the same checks. Both used the same GPUI board, note editor, navigation buttons and desktop Tokio bridge.

These measurements describe commit `2006b1e9`. The [follow-up benchmark](sqlite-gpui-import-catalogs.md) includes the played-move and imported-analysis catalogs in SQLite.

## What was verified

- The source was the 196,780-byte binary [WC2014.xg](../../backend/tests/fixtures/WC2014.xg). Each library contained one source match, ten games and 460 checker decisions. The original bytes matched the fixture. The comparison checked every decision’s ordinal, game, ply, player, ordered dice, board, GNUbg Position ID, GNUbg Match ID and notation.
- The driver supplied the fixture path to the native window at launch, clicked **Last**, typed `Recheck the final bearoff in game 10.` into the GPUI editor and clicked **Save note**. The first save advanced the revision from zero to one. A new process launched with only the library location. Its rendered editor contained the exact note on the same occurrence UUID. The two engines generate their own UUIDs.
- The selected occurrence was game **10**, ply **65**, decision **460 of 460**, dice **4–3**, played **1/off 1/off**. Its GNUbg IDs were `FAAAGAAAAAAAAA` and `EQFuAZAASAAE`. Independent database reads also verified the note and revision. SQLite passed integrity and foreign-key checks.
- A separate run used the signed standalone bundle to import the fixture on each engine, the native GPUI driver to save the note, and the bundle again to reopen the acknowledged revision. The bundle starts its SQLite reviewer on a normal launch. **Import XG…** opens the macOS picker for interactive use.

## Same-Mac comparison

Five alternating pairs used a fresh database for each engine in each pair and a new process for each restart. Values below are medians, with the observed minimum and maximum in parentheses, in milliseconds. [Individual samples](sqlite-gpui-decision-workflow.json)

| Operation | SQLite 3.51.3 | Native PostgreSQL 16.13 |
| --- | ---: | ---: |
| Initialize an empty library | 52.06 (24.05–54.88) | 1,459.26 (1,395.28–1,515.73) |
| Import XG and bind the first decision | 37.59 (36.52–38.56) | 216.82 (208.45–253.26) |
| Jump to the last decision | 2.59 (2.40–6.74) | 2.63 (2.45–2.90) |
| Save and acknowledge the note | 4.72 (4.43–5.13) | 6.34 (5.45–6.76) |
| Open the existing library on restart | 46.15 (23.62–49.43) | 66.88 (65.07–70.13) |
| Load the saved occurrence and bind the note | 1.45 (0.82–24.09) | 11.19 (10.18–11.84) |
| Restart to verified rendered editor | 276.88 (270.09–471.23) | 322.43 (304.25–343.16) |

The Mac was an Apple M4 Pro running macOS 27.0.1. SQLite 3.51.3 was linked statically from the same locked native archive as the writer soak. PostgreSQL 16.13 (Homebrew) ran on a private Unix socket, with fsync and synchronous commits enabled and `wal_sync_method=fsync_writethrough`. The [earlier load soak](sqlite-group-stall-soak.md) used PostgreSQL 17.12.

The release driver opened a real macOS GPUI window. Import, select, save and reopen-read timers start at the view’s operation handler and stop after the backend result has been applied to the board and note editor. Library opening is separate. The restart-to-editor timer runs from entry to the new process’s `main` until the driver observes the rendered note with the correct selection and a completed save. It includes a 25 ms polling interval. The raw samples also include process lifetime through exit. These phases overlap, and each median is computed independently.

PostgreSQL runs the existing importer, including its played-move and imported-analysis catalogs and associated indexes. The first SQLite schema stores the original XG, canonical SGF, game metadata, checker occurrences and revisioned notes. The import times describe the work each implementation currently performs. This one-match workflow exercises a solo note commit. Large imports, concurrent note stalls and live backup have separate workloads.

## Durability and recovery

The standalone reviewer parses and serializes the XG outside its dedicated SQLite writer. With 4 KiB pages, WAL, synchronous FULL and macOS fullfsync enabled, the writer begins an immediate transaction for one complete match. It checks for a queued note immediately before commit. A solo note commits immediately. The note text, expected revision and resume target are written together. Both grouped callers receive success only after the physical commit returns. The checkpoint policy schedules a background PASSIVE checkpoint after 32 new imports, with a 32,768-frame inline fallback.

A focused test attaches a waiting note to a decision created by the same transaction. A second case forces a deferred constraint error at commit. A separate reader observes all 460 decisions and the note on success, and zero rows from either request on failure. Another test verifies duplicate-file import, stale-revision rejection and recovery of the original occurrence and note after reopening.

## Reproduce

From the repository root, with the native PostgreSQL binaries and Metal developer tools available, run the following. Choose a new, short work directory for each run. The comparison creates and stops its own private cluster and retains the samples, database files and per-process logs in the work directory.

```sh
./tools/build_local_desktop.sh --standalone-sqlite --locked
./tools/with_standalone_sqlite.sh cargo build --locked --release \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 tools/perf/compare_decision_review.py --pg-bin "$(pg_config --bindir)" \
  --work-dir "$(mktemp -d /tmp/nd-review.XXXXXX)/trial" --pairs 5
```

To select an explicit library in the packaged app, run the bundle executable with `--sqlite-library PATH`. For the identical PostgreSQL view, set `DATABASE_URL` to a disposable native database and pass `--postgres-review`. Both accept an optional XG path following the storage argument. Omit the XG path on restart. The PostgreSQL view opens the normal backend and applies its schema migrations.
