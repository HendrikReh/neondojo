---
type: Metric
title: "Performance rating and decision counts"
description: "Interpret Classic and XG-style PR and compare analysis profiles on the same rated player sides."
tags: [neondojo, metrics, pr, rating, xg]
generated: { by: "codex/gpt-6", at: "2026-12-16T18:29:35Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: results
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics"
    title: "Interpreting ratings and loss rates"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: pr
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L25"
    title: "Rating calculation and profile labels"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation"
    title: "Engine settings, profiles and conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: xg
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis/xg.rs#L43"
    title: "XG-style decision counts and match multiplier"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/reference/library.md#player-database"
    title: "Player database and comparison groups"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:46:56Z"
  - id: sides
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/player_directory/comparison.rs#L11"
    title: "Intersecting rated sides and accumulating each profile separately"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:46:56Z"
  - id: display
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neondojo-desktop/src/workspaces/players/comparison.rs#L8"
    title: "Profile filters and PR display precision"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:46:56Z"
---

Performance rating (PR) measures normalized equity lost per rated decision. Lower is better. At the usual scale, losing 1.000 across 100 counted decisions gives PR 5. Loss rate can include a different set of analyzed decisions. Check [eligibility](../neondojo/play.md) and complete [match coverage](../neondojo/analysis.md) first.[^results][^pr][^analysis]

# Which denominator applies?

**Classic** preserves GNUbg’s exported statistics or the original built-in rating calculation. **Settings → Analysis → PR calculation** can switch to **XG-style** using saved local evidence. This leaves engine evaluations, individual errors and live first-attempt feedback unchanged.[^settings][^pr]

XG-style counts a checker choice only when the saved equity range, including the played move, reaches 0.001. Forced moves are excluded. Takes and passes count separately. The offer filter excludes optional cashes within 0.001 of passing equity when the opponent should pass. It also excludes waiting when it is at least 0.200 better than doubling or when both waiting and taking fall below −0.900. Missing candidate evidence or a zero denominator can leave PR blank.[^xg][^settings]

The scale is 500 times average normalized loss, rising to 750 for XG-style PR in a one-point match. Double match point inside a longer match keeps 500. Keep method, engine and [depth](../suite/depth.md) together when reading player history.[^xg][^pr][^settings]

# Compare analysis profiles on the same matches

In **Player database → Profile**, **Comparison group** appears when the player has at least two analysis profiles. **All rated matches** gives each profile its own sample. To compare [engine profiles](../neondojo/engines.md), choose **Shared matches** and check at least two profiles. Each checked profile must have fully rated the same side of a match. If one profile rated only White and another only Black, that match drops out even when a virtual player represents both sides.[^profile][^sides]

Each profile keeps its own decision counts. The total weights decisions using unrounded losses, so averaging the displayed match PRs can give a different result. The table shows total, checker and cube PR to two decimal places. The shared set also filters the Profile match list and CSV export. The database selector can narrow both further. Each match keeps its displayed analysis, and Stats, Insights and bulk analysis stay unchanged.[^profile][^sides][^display]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^results]: NeonDojo · [Interpreting ratings and loss rates](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics) · `docs/user-guide/reading-results.md`
[^pr]: NeonDojo · [Rating calculation and profile labels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L25) · `backend/src/match_analysis.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation) · `docs/reference/settings.md`
[^xg]: NeonDojo · [XG-style decision counts and match multiplier](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis/xg.rs#L43) · `backend/src/match_analysis/xg.rs`
[^profile]: NeonDojo · [Player database and comparison groups](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/reference/library.md#player-database) · `docs/reference/library.md`
[^sides]: NeonDojo · [Intersecting rated sides and accumulating each profile separately](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/player_directory/comparison.rs#L11) · `backend/src/player_directory/comparison.rs`
[^display]: NeonDojo · [Profile filters and PR display precision](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neondojo-desktop/src/workspaces/players/comparison.rs#L8) · `crates/neondojo-desktop/src/workspaces/players/comparison.rs`
