# Track C2 — Match-analysis benchmark

**Pass, 30 November 2026.** The packaged GPUI app started and completed a GNUbg 1-ply match-analysis benchmark. Its history survived an app restart. The browser opened the same run from the shared isolated database.

The run used revision `fcede8b039e86431e7e59484eb7ac6148bbe619d` on the Mac mini M4 Pro with 64 GiB running macOS 27.0.1. In **Extras → Benchmark → Match analysis**, the driver selected GNUbg and 1-ply, then clicked **Start benchmark**. History was empty before the click.

| Check | Observation |
| --- | --- |
| Reference | WC2014 Yazawa / Mayfield, 11-point match, 10 games, 460 checker moves |
| Live progress in GPUI | The status advanced from 0/10 games and 0/460 moves to 2/10 and 19/460, then 4/10 and 58/460, then 5/10 and 104/460. |
| Completion | The stored run finished all 10 games and 460 moves. Both clients displayed **Completed**, **1.41 s** total and **3.07 ms** per checker move. |
| Reopen in GPUI | A fresh app process reopened Extras and displayed the completed history row. |
| Inspect in React | Chrome opened Extras on a separate backend connected to the same database. Expanding Details showed GNUbg 1.08.003, reference version 1 and protocol `gnubg-match-v4-unlimited`. The browser history response matched the stored run ID and both unrounded timings. |

Run `12fde332-c7c8-424a-99ea-952d62e26142` recorded 1,411.142 ms of analysis and 3.0677 ms per move. These are the application’s recorded analysis times for one run. The check verified progress and persistence. A cross-client speed comparison would require repeated measurements under controlled machine load. [Benchmark timing scope](../reference/extras.md#engine-benchmark)
