---
type: Metric
title: "Performance rating and decision counts"
description: "Compare PR on shared matches or common decisions and interpret the depth of a linked XG analysis."
tags: [neondojo, metrics, pr, rating, xg]
generated: { by: "codex/gpt-6", at: "2026-12-17T08:45:04Z" }
status: stable
stale_after: "2027-01-16T09:34:09Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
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
  - id: comparison
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/reference/library.md#L207-L213"
    title: "Shared matches, common decisions and linked XG files"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:51Z"
  - id: common
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/player_directory/common.rs#L40-L175"
    title: "Alignment and intersection of rated actions"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:51Z"
  - id: linked
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/player_directory/xg.rs#L32-L179"
    title: "Matching player sides and rejecting conflicting copies"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:51Z"
  - id: levels
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/import/xg/analysis.rs#L106-L148"
    title: "Recorded, requested and performed cube levels"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T20:44:19Z"
  - id: reference
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/import/xg/rating.rs#L49-L131"
    title: "Saved XG losses and cube depth counts"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:51Z"
---

Performance rating (PR) measures normalized equity lost per rated decision. Lower is better. At the usual scale, losing 1.000 across 100 counted decisions gives PR 5. Loss rate can include a different set of analyzed decisions. Check [eligibility](../neondojo/play.md) and complete [match coverage](../neondojo/analysis.md) first.[^results][^pr][^analysis]

# Which denominator applies?

**Classic** preserves GNUbg’s exported statistics or the original built-in rating calculation. **Settings → Analysis → PR calculation** can switch to **XG-style** using saved local evidence. This leaves engine evaluations, individual errors and live first-attempt feedback unchanged.[^settings][^pr]

XG-style counts a checker choice only when the saved equity range, including the played move, reaches 0.001. Forced moves are excluded. Takes and passes count separately. The offer filter excludes optional cashes within 0.001 of passing equity when the opponent should pass. It also excludes waiting when it is at least 0.200 better than doubling or when both waiting and taking fall below −0.900. Missing candidate evidence or a zero denominator can leave PR blank.[^xg][^settings]

The scale is 500 times average normalized loss, rising to 750 for XG-style PR in a one-point match. Double match point inside a longer match keeps 500. Keep method, engine and [depth](../suite/depth.md) together when reading player history.[^xg][^pr][^settings]

# Compare analysis profiles on the same matches

In **Player database → Profile**, **Comparison group** appears when the player has at least two analysis profiles. **All rated matches** gives each profile its own sample. To compare [engine profiles](../neondojo/engines.md), choose **Shared matches** and check at least two profiles. Each checked profile must have fully rated the same side of a match. If one profile rated only White and another only Black, that match drops out even when a virtual player represents both sides.[^profile][^sides]

By default, each profile keeps its own decision counts.[^comparison] The total weights decisions using unrounded losses, so averaging the displayed match PRs can give a different result. The table shows total, checker and cube PR to two decimal places. The shared set also filters the Profile match list and CSV export. The database selector can narrow both further. Each match keeps its displayed analysis, and Stats, Insights and bulk analysis stay unchanged.[^profile][^sides][^display]

# Compare the same decisions

With **XG-style PR**, select **Shared matches → Only common decisions**. NeonDojo lines up each side’s actions by game, decision number and action. It keeps only decisions all checked profiles count and uses each profile’s own loss on those decisions. A double and its response are separate actions. The one-point multiplier still applies.[^comparison][^common]

A side with missing or misaligned actions is skipped. A match needs at least one common decision. If the sample shrinks, check the skipped-side count before comparing PRs.[^common][^comparison]

# Read a linked XG result

In **Profile**, choose **Link XG folder…** with XG-style PR selected. Use completed XG 2.10 (v30) point matches saved with a 3-ply request. NeonDojo matches the replay, length and names even when the players swap sides. It excludes conflicting files and requires a complete local XG-style rating for that side. Linking leaves the library and displayed analysis unchanged.[^comparison][^linked]

The **XG** row uses saved XG losses and forced-move flags. A 3-ply request can include 2-ply cube results. Read the depth counts across linked matches. For both the offer and the reply, NeonDojo uses the depth that produced the equities (`DoubleD.Level`). The [importer](../neondojo/imports.md) keeps the recorded and requested levels separately.[^comparison][^reference][^levels]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^results]: NeonDojo · [Interpreting ratings and loss rates](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics) · `docs/user-guide/reading-results.md`
[^pr]: NeonDojo · [Rating calculation and profile labels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L25) · `backend/src/match_analysis.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation) · `docs/reference/settings.md`
[^xg]: NeonDojo · [XG-style decision counts and match multiplier](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis/xg.rs#L43) · `backend/src/match_analysis/xg.rs`
[^profile]: NeonDojo · [Player database and comparison groups](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/reference/library.md#player-database) · `docs/reference/library.md`
[^sides]: NeonDojo · [Intersecting rated sides and accumulating each profile separately](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/player_directory/comparison.rs#L11) · `backend/src/player_directory/comparison.rs`
[^display]: NeonDojo · [Profile filters and PR display precision](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neondojo-desktop/src/workspaces/players/comparison.rs#L8) · `crates/neondojo-desktop/src/workspaces/players/comparison.rs`
[^comparison]: NeonDojo · [Shared matches, common decisions and linked XG files](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/reference/library.md#L207-L213) · `docs/reference/library.md`
[^common]: NeonDojo · [Alignment and intersection of rated actions](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/player_directory/common.rs#L40-L175) · `backend/src/player_directory/common.rs`
[^linked]: NeonDojo · [Matching player sides and rejecting conflicting copies](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/player_directory/xg.rs#L32-L179) · `backend/src/player_directory/xg.rs`
[^levels]: NeonDojo · [Recorded, requested and performed cube levels](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/import/xg/analysis.rs#L106-L148) · `backend/src/import/xg/analysis.rs`
[^reference]: NeonDojo · [Saved XG losses and cube depth counts](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/import/xg/rating.rs#L49-L131) · `backend/src/import/xg/rating.rs`
