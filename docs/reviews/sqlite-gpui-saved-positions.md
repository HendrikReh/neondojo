# Saved Positions in the standalone reviewer

**Save position** adds the currently reviewed checker play or cube action to **Saved Positions**. The collection lists the newest saves first in pages of 25, with the original match filename, players, game, action and notation. Filename and player search use the match library’s literal text search. Selecting a result loads the original played event and its own analysis and note.

Each saved row references an immutable played-event UUID. A double and its response can be saved separately even when they share the same GNUbg Position ID. The SQLite writer acknowledges a save or removal after committing it. Removing a position from the collection preserves its note and original imported match. SQLite schema version 5 adds the collection through the existing library migration and backup paths.

## Verification

The native GPUI smoke workflow imports WC2014, saves game 1 checker ply 1 and Douglas Mayfield’s double at source event 9, then opens the saved double. A second process searches by player, opens both saved decisions and checks their GNUbg Position and Match IDs and imported analysis. It removes the checker from the collection and verifies the double is still listed.

The storage test saves 27 occurrences, checks both pages and duplicate-save behavior, and verifies that the double and its response remain independently saved. It reopens a saved cube analysis and a checker note, removes the saves, and restores a backup to verify the collection is recovered with the notes. Earlier SQLite schema versions are covered by the migration checks.

The signed standalone bundle also opened a migrated copy of the earlier 112-match backup. The native driver verified both original notes after restore and restart.

## Reproduce

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
target/local-desktop/release/examples/decision_review_smoke saved-import /private/tmp/neondojo-saved.sqlite3
target/local-desktop/release/examples/decision_review_smoke saved-reopen /private/tmp/neondojo-saved.sqlite3
```
