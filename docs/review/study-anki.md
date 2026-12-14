# Study and Anki review

Reviewed on December 13, 2026 at `965a6e4d`. These findings describe the baseline. The [Study reference](../reference/study.md) describes the current behavior.

## A daily study session

Keep the three-pane desktop browser. Make one action start scheduled review of a named deck and another practice precisely the selected card. The old preview chose the first alphabetically sorted membership, then opened that deck’s next eligible card. A shared card could take the player to a different position in another deck. Keep the active deck, query, selected row, checked cards and scroll position when returning.

Use the same ready count on the tab, in the deck picker and in the deck header, with the appropriate scope. Count shared cards once in the collection. Separate eligible reviews, eligible new cards, cards held by limits and total membership. A deck can have zero new slots and still have a checked answer waiting for a rating.

Identify the actual scheduling policy. A fixed 90% FSRS label is wrong for an imported SM-2 preset or another target. Distinguish original Anki faces, XG2Anki boards and native decisions. Explain suspension, burial and delays. Keep answer checking and scheduling separate.

## Measurements

The release [SQLite query fixture](../development/testing.md#study-browser-and-queue-query-plans) used 48,000 cards in 64 decks, 1,548 shared memberships, 230,400 reviews and a selected deck of 775 cards. Seven selected cards matched the literal search for `anchor`. Each figure is the median of five warm executions after one warm-up. These measurements exclude query preparation, JSON decoding, GPUI layout and WebKit rendering.

| Operation | Baseline |
|---|---:|
| Selected deck cursor page | 0.03 ms |
| Selected deck search page | 1.11 ms |
| Selected deck queue | 2.92 ms |
| All decks search page | 6.06 ms |
| All decks search count | 52.01 ms |
| All deck queue counts | 72.93 ms |
| Overview queue | 94.60 ms |

A rating triggered a full Overview reload alongside the next card. Prioritize the next question, refresh counts separately and defer unrelated analytics. Load results before exact totals, reuse totals for unchanged filters where safe and invalidate on writes. Profile row construction, cache formatted summaries and virtualize visible rows. Give the three panes independent scrolling and keep WebKit reuse for consecutive imported faces.

## Layout and feedback

- Keep actions near the relevant card or deck. Replace ambiguous Practice results buttons with a round-size choice. Separate deck management, package transfer and Anki sync. Show sync outcome, profile, last attempt and recovery actions.
- Offer an import preview covering contents, media, duplicates, progress and merge policy. Explain how rating history and due dates interact across devices.
- Focus the review on a large board, a compact verdict with loss and provenance, and a stable rating bar. Compare the chosen and best move on the same board. Show elapsed time, graded accuracy, mean loss and retryable errors. Protect undo against later edits and synchronization.
- The old history line joined different groups on the same day. Aggregate total loss and graded attempts per local day before taking the mean. Show coverage, and distinguish non-Again ratings from evaluated decision accuracy.
- Show a 7, 14 or 30-day forecast, activity calendar, estimated workload and the impact of recurring mistakes. Compare original errors, rehearsed decisions and unseen transfer attempts separately.

## Delivery sequence

1. Correct targeting, counts, policy labels and stale data.
2. Remove redundant reads, separate search totals and reduce rendering work.
3. Improve keyboard navigation, focus, feedback and session summaries.
4. Improve trend accuracy, workload planning and progress visualization.
5. Clarify package import and Anki synchronization.
6. Combine daily review, recurring mistakes and unseen transfer work. Add difficult-card practice, confidence calibration, blind mixed practice, follow-up reminders, goals and related positions. Group related checker arrangements without collapsing match context or question identity.

## Verification

The baseline passed 47 Study, 10 WebView and four Anki scheduling tests and the release SQLite fixture. The review used the source, guide screenshots and headless tests. It did not measure live frame times. Check wide and narrow Mac windows, long card answers, English and German, shared cards, capped and suspended decks, pending attempts, sync failures and search changes during loading.

## Implementation notes

The browser reads one extra row to establish whether another page exists. It can show results while the exact count runs. On a final page the offset and number of rows give the total directly. In the repeated release fixture the all-decks text page used 434,953 SQLite virtual-machine steps and its count used 3,996,045. Returning the page first moves roughly 90% of the work in these two statements off the path to the first results. This does not measure end-to-end latency. Concurrent builds affected elapsed times, so the baseline table above remains a separate measurement.

The activity strip tracks local ratings. Accuracy and mean loss use the checked subset. The forecast assumes 30 seconds per scheduled review, goals start disabled, and a scored transfer baseline becomes eligible for follow-up after seven days. The Difficult filter uses two Again ratings or two checked errors. These choices do not change scheduling thresholds.

Third-party Anki confirmation covers one file at a time. A note GUID and template match is an indication of overlap. The existing note policy resolves actual conflicts at import. Rating undo applies to the most recent unchanged native schedule in the current session, before Anki has reserved the review for export.

The packaged desktop check used a disposable library with 80 synthetic cards across 14 decks. It exposed two issues that were hard to see from the source alone. The fixed row-list height left too little room for pagination after controls wrapped, and opening review from a keyboard-focused button could lose the keyboard shortcuts when that button disappeared.

The browser now reserves room for pagination, and opening review returns keyboard focus to the workspace. At 1280 × 800 the full pager and board remained visible in both English and German. The panes use the space remaining after the actual toolbar, deck summary and notices. Secondary preview actions and details scroll within their pane. A keyboard-only run opened the suggested deck, revealed a card with **A**, rated it **Good** with **3**, and used **Undo last rating**. The disposable review log went from zero ratings to one and back to zero. A separate backend test confirmed that undo preserves a checked answer. Anki package and scheduling tests used fixtures. Live AnkiConnect sync and frame times remain unverified.
