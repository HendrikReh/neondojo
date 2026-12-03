# Practice results in standalone GPUI

Open **Error search**, select a player and decision type, and choose **Practice results**. The round follows the current page in loss order. Each question starts with the original board, player, score, and cube state. Checker questions retain their dice and accept complete legal plays. A missed double shows the pre-roll board without dice and offers **No double** and **Double**. A cube response shows the pending offer and provides **Take** and **Pass**.

The dialog hides the original play and the best answer until you check or reveal the answer. It uses the saved XG result for a covered answer. Distinct checker plays must reach a legal recorded final board and have a comparable cubeful evaluation at the same recorded XG level. A legal move without one shows **Not evaluated** and reveals the original imported decision. Choose **Finish**, then **Close** to return to the same search page and selection.

## WC2014 comparison

On the same Mac, the comparison imported WC2014 into standalone SQLite 3.51.3 and native PostgreSQL 16.13. It checked the checker arrays, dice, player and GNUbg Position and Match IDs against PostgreSQL’s imported practice questions. It also checked the complete legal checker turn list. Each scored answer matched the PostgreSQL practice service’s stored-evaluation feedback, including the original decision and provenance.

| Question | Game and source event | Submitted answer | Best answer | Verdict | Normalized equity loss |
| --- | --- | --- | --- | --- | ---: |
| Checker play | Game 8, event 11 | `15/13 6/5` | `15/13 6/5` | Best | 0.000000 |
| Missed double | Game 6, event 7 | No double | Double | Error | 0.106936 |
| Cube response | Game 2, event 13 | Pass | Take | Error | 0.100557 |

Release GPUI smoke runs used the visible controls to play the checker move, select each cube action, and inspect the feedback. They also submitted an uncovered legal checker move and verified **Not evaluated**. Each run finished its rounds and returned to the original search result page.

## Practice history

Open **Practice history** from Error search to see answer counts, best-answer counts, and mean equity loss for the latest 500 day-and-player groups. The app uses the Mac’s local date at the time of each check. A scored check commits before feedback appears. **Reveal answer** and **Not evaluated** leave the totals unchanged.

The packaged standalone app reopened a saved missed-double attempt after restart. The WC2014 GPUI comparison recorded three scored answers for Douglas Mayfield, with one best answer and a mean equity loss of 0.069164333. Native PostgreSQL 16.13 produced the same totals. The SQLite backup test also verified that a restored snapshot recovered the history it contained at backup time.

SQLite schema version 9 adds the history. A copy of the earlier 112-match library upgraded from version 4, and both saved decisions reopened with their notes and imported analysis.

## Reproduce

```sh
./tools/with_standalone_sqlite.sh cargo build --locked --release --features standalone-sqlite \
  --target-dir target/local-desktop -p neondojo-desktop --example decision_review_smoke
python3 -B tools/perf/compare_practice_results.py --pg-bin "$(pg_config --bindir)" \
  --work-dir /private/tmp/neondojo-practice-results
```

The comparison creates disposable libraries. The PostgreSQL practice service records the scored attempts in its test library as it normally does.
