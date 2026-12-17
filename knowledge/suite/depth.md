---
type: Reference
title: "Search depth across engines"
description: "Translate a displayed ply setting into the actual checker and cube depths at each engine boundary."
tags: [suite, neondojo, neongammon, puretd, ply, gnubg]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#ply-convention"
    title: "Engine settings, profiles and conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: adapter
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs#L127"
    title: "Embedded PureTD adapter"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:06:26Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: presets
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500"
    title: "Search presets and cube values"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: pr
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L61"
    title: "Rating calculation and profile labels"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
---

NeonDojo saves and displays XG and NeonGammon numbering. A raw network evaluation counts as 1-ply. PureTD and GNUbg start at zero. Convert once when calling the engine and preserve the depth actually returned for each candidate.[^settings][^adapter][^analysis]

# Depth lookup

| Further rolls | NeonDojo and NeonGammon | GNUbg native | PureTD native |
| --- | --- | --- | --- |
| None | 1 | 0 | 0 |
| One | 2 | 1 | 1 |
| Two | 3 | 2 | 2 |
| Three | 4 | 3 | 3 for cube, checker capped at 2 |

The final row describes PureTD’s `Analysis3PlyCube` preset. Its checker limit is two further rolls, so the app labels a four-ply PureTD profile with **3-ply checker**.[^presets][^pr][^settings]

# Comparing a played move

Inspect both alternatives’ recorded depth. [Move filters](../neongammon/search.md) can retain shallow scores alongside deeper ones. Also match the cube rules and the [rating convention](../metrics/performance-rating.md) before attributing a difference to search.[^engine][^analysis][^register]

[Across the suite](index.md) · [All topics](../index.md)

[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#ply-convention) · `docs/reference/settings.md`
[^adapter]: NeonDojo · [Embedded PureTD adapter](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs#L127) · `backend/src/engines/puretd.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^presets]: PureTD · [Search presets and cube values](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500) · `rust/puretd-search/src/expectimax/types.rs`
[^pr]: NeonDojo · [Rating calculation and profile labels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L61) · `backend/src/match_analysis.rs`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters) · `docs/engine.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
