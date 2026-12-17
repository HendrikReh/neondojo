---
type: Reference
title: "Which project owns a decision?"
description: "Trace a NeonDojo analysis through NeonGammon, its Snake specialist and PureTD’s models and search."
tags: [suite, neondojo, neongammon, puretd, architecture]
generated: { by: "codex/gpt-6", at: "2026-12-16T19:19:59Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:40:10Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: port
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/lib.rs"
    title: "Rust port and golden fixture origin"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L120"
    title: "BgBotAnalyzer interface"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T07:36:57Z"
  - id: td
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/README.md"
    title: "PureTD research and integration overview"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: rust
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs"
    title: "Rust search exports"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T16:05:09Z"
  - id: slots
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118"
    title: "Stage 12 generalist and Snake slots"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: pinning
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339"
    title: "Contact search, race routing and exact bearoff priority"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: direct
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/engines/puretd.rs#L276"
    title: "PureTD engines for direct analysis"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:06:26Z"
---

A NeonDojo analysis starts in the [native desktop](../neondojo/desktop.md). The app keeps the library, user settings, jobs and results. Its built-in NeonGammon engine runs Rust code in the app process. The standalone Python wheel supplies reference assets for that port.[^dojo][^native][^port]

# Where to look

| Question | Starting point |
| --- | --- |
| Why does a result appear here? | NeonDojo’s [analysis catalog](../neondojo/analysis.md) tracks source and coverage.[^analysis][^catalog] |
| How does the reference engine rank moves? | NeonGammon exposes its C++ engine through a [Python analyzer and CLI](../neongammon/analyzer.md). It supplies the Stage 11R reference and specialists.[^gammon][^analyzer] |
| Where do the shared networks originate? | PureTD develops the [self-play models](../puretd/models.md) and exposes a separate [Rust search engine](../puretd/search.md).[^td][^register][^rust] |

# Which engine evaluates my position?

NeonDojo defaults to NeonGammon Stage 11R. The opt-in [Stage 12](stage-12.md) profile keeps NeonGammon’s move generation, search, rollouts and difficulty. It uses PureTD’s Prob5 for general evaluation but keeps **NeonGammon’s Stage 11R Snake specialist** for [Snake positions](../neongammon/routing.md). If the starting position selects Snake, contact positions deeper in the search keep that specialist. Races and exact bearoffs follow their own routes.[^native][^slots][^pinning]

Selecting [PureTD directly](../puretd/search.md) runs PureTD’s own Rust expectimax search. The suite makes separate release decisions for each consumer.[^direct][^rust][^register]

[Across the suite](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md) · `README.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md) · `docs/neongammon-native.md`
[^port]: NeonDojo · [Rust port and golden fixture origin](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/lib.rs) · `crates/neongammon-engine/src/lib.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221) · `backend/src/facade/analysis.rs`
[^gammon]: NeonGammon · [NeonGammon standalone interfaces](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md) · `README.md`
[^analyzer]: NeonGammon · [BgBotAnalyzer interface](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L120) · `python/neongammon/facade.py`
[^td]: PureTD · [PureTD research and integration overview](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/README.md) · `README.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^rust]: PureTD · [Rust search exports](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs) · `rust/puretd-search/src/lib.rs`
[^slots]: NeonDojo · [Stage 12 generalist and Snake slots](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118) · `crates/neongammon-engine/src/stage12.rs`
[^pinning]: NeonDojo · [Contact search, race routing and exact bearoff priority](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339) · `crates/neongammon-engine/src/tree.rs`
[^direct]: NeonDojo · [PureTD engines for direct analysis](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/engines/puretd.rs#L276) · `backend/src/engines/puretd.rs`
