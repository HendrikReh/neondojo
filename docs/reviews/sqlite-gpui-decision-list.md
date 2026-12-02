# Decision list and All errors in standalone GPUI

**Decisions** browses the open match in game and source event order. A **No double** assessment appears before the checker play from the same event. Use **Checker**, **Cube**, a player name, or **All errors** to narrow the results. The list retains its page and filters when you open a row and return.

The reviewer uses the same normalized imported-analysis projection and default error thresholds as native PostgreSQL. Played events with insufficient analysis show **Not evaluated**. Played checker moves and cube actions open with their existing notes and bookmarks. Validated pre-roll assessments open as read-only cube previews with the dice hidden.

## WC2014 comparison

The release driver imported WC2014 into SQLite 3.51.3 and native PostgreSQL 16.13 on the same Mac. It compared each SQLite row with the PostgreSQL move catalog and imported review service. The source order, checker or cube decision, player, normalized equity loss, and grade matched for all 738 rows. The runner also compared checker-only, cube-only, all-error, and black-player cube error results across page boundaries.

| Decisions | Rows | Good | Questionable | Error | Blunder | Large Blunder | All errors |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Checker | 460 | 404 | 19 | 26 | 3 | 8 | 56 |
| Cube | 278 | 260 | 1 | 10 | 5 | 2 | 18 |

Cube rows comprise 24 played actions and 254 evaluated pre-roll decisions. The driver opened every row through the standalone reviewer’s target lookup and checked the board, dice, GNUbg Position and Match IDs, event number, and analysis kind. A separate GPUI process clicked a checker play, a played double, a pre-roll **No double**, a filtered cube error, and the first row on the next page. It checked the displayed grades, exact board IDs, and both saved notes. A storage test removed an evaluation from its disposable fixture and verified that the played row remained unevaluated.

## Reproduce

The runner creates disposable SQLite and native PostgreSQL libraries in a new work directory.

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 tools/perf/compare_decision_list.py --pg-bin "$(pg_config --bindir)" \
  --work-dir /private/tmp/neondojo-decision-list
```

Add `--storage-only` to run the same row and open-target comparison as macOS CI without opening a GPUI window.
