---
type: Metric
title: "Performance rating and decision counts"
description: "Interpret Classic and XG-style PR, including one-point matches, missing evaluations and excluded decisions."
tags: [neondojo, metrics, pr, rating, xg]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: results
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics"
    title: "Interpreting ratings and loss rates"
  - id: pr
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L25"
    title: "Rating calculation and profile labels"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation"
    title: "Engine settings, profiles and conventions"
  - id: xg
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis/xg.rs#L43"
    title: "XG-style decision counts and match multiplier"
---

Performance rating (PR) measures normalized equity lost per rated decision. Lower is better. At the usual scale, losing 1.000 across 100 counted decisions gives PR 5. Loss rate can include a different set of analyzed decisions. Check [eligibility](../neondojo/play.md) and complete [match coverage](../neondojo/analysis.md) first.[^results][^pr][^analysis]

# Which denominator applies?

**Classic** preserves GNUbg’s exported statistics or the original built-in rating calculation. **Settings → Analysis → PR calculation** can switch to **XG-style** using saved local evidence. This leaves engine evaluations, individual errors and live first-attempt feedback unchanged.[^settings][^pr]

XG-style counts a checker choice only when the saved equity range, including the played move, reaches 0.001. Forced moves are excluded. Takes and passes count separately. The offer filter excludes optional cashes within 0.001 of passing equity when the opponent should pass. It also excludes waiting when it is at least 0.200 better than doubling or when both waiting and taking fall below −0.900. Missing candidate evidence or a zero denominator can leave PR blank.[^xg][^settings]

The scale is 500 times average normalized loss, rising to 750 for XG-style PR in a one-point match. Double match point inside a longer match keeps 500. Keep method, engine and [depth](../suite/depth.md) together when reading player history.[^xg][^pr][^settings]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^results]: NeonDojo · [Interpreting ratings and loss rates](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics) · `docs/user-guide/reading-results.md`
[^pr]: NeonDojo · [Rating calculation and profile labels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L25) · `backend/src/match_analysis.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation) · `docs/reference/settings.md`
[^xg]: NeonDojo · [XG-style decision counts and match multiplier](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis/xg.rs#L43) · `backend/src/match_analysis/xg.rs`
