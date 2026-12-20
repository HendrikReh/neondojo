---
type: Reference
title: "Search depth across engines"
description: "Translate a displayed ply setting into the actual checker and cube depths at each engine boundary."
tags: [suite, neondojo, neongammon, puretd, ply, gnubg]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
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
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md"
    title: "Analysis scope, eligible scores and result comparison"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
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
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/direct_cubeful.py#L954-L995"
    title: "Forced boards and returned depth"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: filter
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428"
    title: "Requested depth and checker candidates"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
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

Inspect both alternatives’ recorded depth. Standalone [move filters](../neongammon/search.md) can leave shallow scores in the list. NeonDojo keeps only the requested depth for Stage 13 and includes the played board in the deeper search.[^filter][^behavior] Also match the cube rules and the [rating convention](../metrics/performance-rating.md) before attributing a difference to search.[^engine][^analysis][^register]

[Across the suite](index.md) · [All topics](../index.md)

[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#ply-convention) · `docs/reference/settings.md`
[^adapter]: NeonDojo · [Embedded PureTD adapter](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/puretd.rs#L127) · `backend/src/engines/puretd.rs`
[^analysis]: NeonDojo · [Analysis scope, eligible scores and result comparison](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^presets]: PureTD · [Search presets and cube values](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500) · `rust/puretd-search/src/expectimax/types.rs`
[^pr]: NeonDojo · [Rating calculation and profile labels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/match_analysis.rs#L61) · `backend/src/match_analysis.rs`
[^engine]: NeonGammon · [Forced boards and returned depth](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/direct_cubeful.py#L954-L995) · `python/neongammon/direct_cubeful.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^filter]: NeonDojo · [Requested depth and checker candidates](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428) · `backend/src/engines/native.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
