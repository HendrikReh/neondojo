---
type: Reference
title: "Which project owns a decision?"
description: "Trace the app’s Stage 13 integration, standalone NeonGammon analysis and PureTD’s own search."
tags: [suite, neondojo, neongammon, puretd, architecture]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L31"
    title: "NeonDojo 3.0.0 release and system requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27"
    title: "NeonGammon 6.0.0 in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: port
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs"
    title: "C++ compilation in the Rust adapter"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md"
    title: "Analysis scope, eligible scores and result comparison"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73"
    title: "Default model and bundled alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522"
    title: "Analyzer initialization and model options"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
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
  - id: direct
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/engines/puretd.rs#L276"
    title: "PureTD engines for direct analysis"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:06:26Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: policy
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/puretd.py"
    title: "Hybrid Python policy"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
---

A NeonDojo analysis starts in the [native desktop](../neondojo/desktop.md). The app keeps the library, user settings, jobs and results. Its Rust adapter calls the pinned NeonGammon C++17 engine in process. The wheel supplies the Stage 13 model.[^dojo][^native][^port]

# Where to look

| Question | Starting point |
| --- | --- |
| Why does a result appear here? | NeonDojo’s [analysis catalog](../neondojo/analysis.md) tracks source and coverage.[^analysis][^catalog] |
| How does the reference engine rank moves? | NeonGammon exposes its C++ engine through a [Python analyzer and CLI](../neongammon/analyzer.md). The default is Stage 13. Stage 11R remains available there.[^gammon][^analyzer] |
| Where do the shared networks originate? | PureTD develops the [self-play models](../puretd/models.md) and exposes a separate [Rust search engine](../puretd/search.md).[^td][^register][^rust] |

# Which engine evaluates my position?

NeonDojo defaults to [NeonGammon Stage 13](stage-13.md). The retired [Stage 12 experiment](stage-12.md) combined PureTD Prob5 with NeonGammon’s Stage 11R Snake network. The standalone [PureTDPolicy](../neongammon/puretd-policy.md) is a separate Python simulation option.[^native][^retired][^slots][^policy]

Selecting [PureTD directly](../puretd/search.md) runs PureTD’s own Rust expectimax search. The suite makes separate release decisions for each consumer.[^direct][^rust][^register]

[Across the suite](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo 3.0.0 release and system requirements](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L31) · `README.md`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
[^port]: NeonDojo · [C++ compilation in the Rust adapter](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs) · `crates/neongammon-engine/build.rs`
[^analysis]: NeonDojo · [Analysis scope, eligible scores and result comparison](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221) · `backend/src/facade/analysis.rs`
[^gammon]: NeonGammon · [Default model and bundled alternatives](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73) · `python/neongammon/weights.py`
[^analyzer]: NeonGammon · [Analyzer initialization and model options](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522) · `python/neongammon/facade.py`
[^td]: PureTD · [PureTD research and integration overview](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/README.md) · `README.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^rust]: PureTD · [Rust search exports](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs) · `rust/puretd-search/src/lib.rs`
[^slots]: NeonDojo · [Stage 12 generalist and Snake slots](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118) · `crates/neongammon-engine/src/stage12.rs`
[^direct]: NeonDojo · [PureTD engines for direct analysis](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/backend/src/engines/puretd.rs#L276) · `backend/src/engines/puretd.rs`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^policy]: NeonGammon · [Hybrid Python policy](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/puretd.py) · `python/neongammon/puretd.py`
