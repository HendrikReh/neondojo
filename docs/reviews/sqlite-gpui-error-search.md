# Library-wide error search in standalone GPUI

**Error search** looks through imported XG decisions for one player. Enter the full name and search by checker plays, cube decisions, or both. Player matching ignores case and surrounding spaces. The list includes **Questionable** and higher grades using the same loss thresholds as **All errors** inside a match. It orders results by descending normalized equity loss, then by XG source hash, game, event, and decision type. These keys keep pages stable even when two decisions have equal loss or share an event.

Each row opens the recorded board, imported analysis, and any note. A missed double at a checker event opens the pre-roll board as a read-only cube decision. Returning to **Error search** restores the player, decision type, page, and selected occurrence.

SQLite schema version 8 builds the search index for existing matches. New imports publish the index entries in the same transaction as the match. Deleting a match removes its errors from search, including any decision retained in **Saved Positions**.

## Paired comparison

The runners used disposable copies of the [112-match XG benchmark library](sqlite-gpui-large-match-library.md) with 24,755 checker plays on the same Apple M4 Pro running macOS 27.0.1. SQLite used the pinned 3.51.3 writer. The PostgreSQL reviewer used native PostgreSQL 16.13 and its existing decision index, restricted to imported XG decisions.

For all 27 players, the comparison checked each page with checker and cube errors together and with each decision-type filter applied separately. The ordered results and grades agreed across all 7,618 filtered rows, covering 3,809 distinct errors. Both reviewers opened every distinct result with the same board, dice, GNUbg IDs, source event, and imported analysis. This included 3,282 checker errors and 527 cube errors, of which 281 were pre-roll decisions.

| GPUI operation | SQLite p50 | SQLite p95 | PostgreSQL p50 | PostgreSQL p95 |
| --- | ---: | ---: | ---: | ---: |
| Search first page | 2.53 ms | 3.15 ms | 1.90 ms | 3.06 ms |
| Open decision | 0.93 ms | 1.14 ms | 2.45 ms | 3.63 ms |

Six paired blocks of 20 measured cycles per engine alternated engine order and used three warmups per block. Each case typed a player name, selected a decision type, checked the first-page labels, opened a result, and returned to the search. Timings cover dispatch until GPUI receives the page or applies the decision to the board and note editor. Typing, paint, application launch, and building the search indexes fall outside the timings.

For the highest-volume player, with 344 errors, SQLite's query plan used `review_errors_player_loss` and keyed joins for the page. PostgreSQL's `EXPLAIN (ANALYZE, BUFFERS)` used `decision_index_player_loss` and took 2.71 ms for the database query. The database plan was collected separately from the table's GPUI timings.

## Reproduce

Build the standalone bundle, then run the release driver against paired disposable libraries. Supply `--xg-folder` to import the same corpus into fresh libraries.

```sh
./tools/build_local_desktop.sh --standalone-sqlite --locked
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/compare_error_search.py \
  --xg-folder /path/to/xg/archive --pg-bin "$(pg_config --bindir)" \
  --work-dir /private/tmp/neondojo-error-search
```
