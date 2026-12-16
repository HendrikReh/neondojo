---
type: Metric
title: "Dice equity and historical luck"
description: "Read the weighted roll distribution, the opening-roll exception and the stored luck measure."
tags: [neondojo, metrics, dice, luck, equity]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#dice-equity"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: luck
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/player_insights/luck.rs#L105"
    title: "Per-roll expectation and historical luck"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T17:59:46Z"
  - id: library
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#player-database"
    title: "Match library, positions and player profiles"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
---

**Dice equity** asks how good each roll would be with best play. The 6 × 6 grid represents 36 ordered outcomes using 21 distinct evaluations. Each of six doubles has weight 1/36. Each of 15 unequal pairs has weight 2/36. A blocked roll contributes its forced pass.[^analysis]

# Read the baseline

The grid centers on the weighted mean and reports weighted volatility. For example, 6–5 and 5–6 contribute twice as much together as 6–6. The selected engine and actual [checker depth](../suite/depth.md) matter when comparing grids.[^analysis]

Historical luck takes the rolled best-play equity minus the expected equity. Opening rolls use the 15 non-doubles. The stored method `neongammon_5.0.0_1ply_v1` uses Stage 11R even when [Stage 12](../suite/stage-12.md) is selected. Unsupported rolls are omitted and counted. Net luck subtracts the opponent’s summed luck from the player’s sum.[^luck][^library][^native]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#dice-equity) · `docs/reference/analysis.md`
[^luck]: NeonDojo · [Per-roll expectation and historical luck](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/player_insights/luck.rs#L105) · `backend/src/player_insights/luck.rs`
[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#player-database) · `docs/reference/library.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
