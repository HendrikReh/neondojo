# Deleting a match in standalone GPUI

**Delete match…** in the Match library asks for confirmation by match name. Deleting a match removes it from browsing and search. Saved Positions still opens its saved checker and cube decisions with their notes, original board context, and imported analysis. A retained decision shows **Source match deleted** and can still be annotated. Reimporting the original XG creates a new match with its own decisions.

## WC2014 restart comparison

The standalone GPUI driver imported WC2014, saved and annotated the first checker play and Douglas Mayfield’s first double, and canceled the first deletion prompt. It then confirmed deletion and checked that WC2014 vanished from the Match library. A new process opened both decisions from Saved Positions and verified their notes, GNUbg Position and Match IDs, and imported analysis.

The native PostgreSQL run imported the same XG and saved the same notes. It called the app’s bookmark and match deletion services. The first checker play has a position UUID, which PostgreSQL bookmarked. The cube action has its own move UUID, and the PostgreSQL bookmark service returned `NotFound` for that UUID. PostgreSQL removed the unbookmarked cube event with the source match.

| After restart | Standalone SQLite 3.51.3 | Native PostgreSQL 16.13 |
| --- | --- | --- |
| Match library | WC2014 removed | WC2014 removed |
| Bookmarked checker play | Board, note, and imported analysis reopened | Same position and move IDs, note, and imported analysis reopened |
| First double | Board, note, and imported analysis reopened from Saved Positions | Cube event removed with the match |

SQLite schema version 7 preserves retained decisions in backups. The storage test confirms the original XG and SGF payloads are cleared, one checker position and two played events remain, and both saved notes survive a backup and restore. The migration test covers an existing version-6 library with edited match details.

## Reproduce

The runner creates disposable SQLite and native PostgreSQL libraries in a new work directory.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 tools/perf/compare_match_deletion.py --pg-bin "$(pg_config --bindir)" \
  --work-dir /private/tmp/neondojo-match-deletion
```
