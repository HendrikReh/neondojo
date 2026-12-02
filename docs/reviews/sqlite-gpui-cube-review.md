# WC2014 cube action and note recovery

## Decision and imported analysis

From the first WC2014 checker position, **Next cube** opens Douglas Mayfield’s double in game 1, source event 9. The pre-action GNUbg Position ID is `4NvBAWBjnikBMA` and the Match ID is `cAlgAQAAAAAE`. Akiko Yazawa’s drop at event 10 shares the checker arrangement and has Match ID `cBFgAQAAAAAE`. Previous and next cube follow the 24 played cube actions across the ten games. Ordinary checker turns can carry imported cube evaluations of their own.

Both engines rendered the eXtreme Gammon **XGRoller++** evaluation for the double. The three values are cubeful equities from the doubler’s perspective.

| No double | Double / take | Double / pass |
| ---: | ---: | ---: |
| +1.044 | +1.704 | +1.000 |

The release GPUI driver clicked **Next cube**, checked the decision and analysis, typed “Revisit the opening-game double before the drop.” and saved it. A new process started without an XG path and checked the decision heading, both GNUbg IDs, rendered analysis and note. The harness compared the occurrence UUID before and after restart within each engine and checked revision 1 in storage. It also compared the complete ordered payloads of all 487 played events, 738 imported analyses and 460 checker positions across engines.

SQLite schema version 3 links the resume slot to the played event. A checker note still belongs to its checker position, and each played cube action has its own note. The immediate 4 KiB group writer commits the note revision and resume slot together. The migration test covers existing version 1 and version 2 libraries with a saved checker note.

## Restart timings

Five paired runs on the same Apple M4 Pro running macOS 27.0.1, alternating which engine ran first. Each pair used fresh libraries on the internal volume. SQLite 3.51.3 used WAL, synchronous FULL and macOS fullfsync. Native PostgreSQL 16.13 used a private Unix socket, synchronous commit, fsync and fsync_writethrough. Values are medians in milliseconds with observed ranges.

| Operation | SQLite | PostgreSQL |
| --- | ---: | ---: |
| Select double and load analysis | 1.91 (1.72–9.15) | 3.15 (2.17–4.35) |
| Save note and acknowledge revision 1 | 4.49 (3.20–6.61) | 5.88 (5.74–6.02) |
| Initialize library after restart | 43.61 (24.18–48.02) | 70.74 (66.08–72.77) |
| Reopen saved decision after initialization | 2.34 (1.17–23.62) | 11.56 (10.94–13.09) |
| Process entry to rendered decision, analysis and note | 281.20 (268.88–348.92) | 300.83 (299.76–308.52) |

The reopen operation begins after the library opens and ends when GPUI applies the recovered decision, board and editor state. The visible restart timer begins at process entry and ends when the driver observes the rendered action, IDs, analysis and note. The driver polls every 25 ms. Each restart follows a save on the same Mac. The native PostgreSQL server stays running across the app restart, and filesystem caches can be warm. [Individual timings and exact cube equities](sqlite-gpui-cube-review.json)

The median visible restart gap was 19.63 ms, smaller than one polling interval, and the ranges overlapped. SQLite also had the slowest individual reopen operation at 23.62 ms. Five pairs support a functional comparison and a local timing baseline. A separate launch of the signed app bundle on each engine recovered the measured occurrence, source event 9, one analysis record and note revision 1.

On this fixture, 24 of 487 played events are cube actions. SQLite’s query plan used the navigation index for all four neighboring-event lookups. Native PostgreSQL used its existing match/game/event index and filtered by kind.

## Reproduce

On an Apple Silicon Mac with native PostgreSQL available, build the release driver and give the comparison a new work directory.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 tools/perf/compare_decision_review.py --cube --pairs 5 \
  --pg-bin "$(pg_config --bindir)" --work-dir /private/tmp/neondojo-cube-review
```
