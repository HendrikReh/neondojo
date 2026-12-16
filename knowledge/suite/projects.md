---
type: Reference
title: "Which project owns a decision?"
description: "Trace a desktop decision through the app, standalone engine and self-play research repositories."
tags: [suite, neondojo, neongammon, puretd, architecture]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md"
    title: "Native NeonGammon integration and experiments"
  - id: port
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/lib.rs"
    title: "Rust port and golden fixture origin"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221"
    title: "Analysis catalog, import and rollout entry points"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L120"
    title: "BgBotAnalyzer interface"
  - id: td
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/README.md"
    title: "PureTD research and integration overview"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
  - id: rust
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/lib.rs"
    title: "Rust search exports"
---

A NeonDojo analysis starts in the [native desktop](../neondojo/desktop.md). The app keeps the library, user settings, jobs and results. Its built-in NeonGammon engine runs Rust code in the app process. The standalone Python wheel supplies reference assets for that port.[^dojo][^native][^port]

# Where to look

| Question | Starting point |
| --- | --- |
| Why does a result appear here? | NeonDojo’s [analysis catalog](../neondojo/analysis.md) tracks source and coverage.[^analysis][^catalog] |
| How does the reference engine rank moves? | NeonGammon exposes its C++ engine through a [Python analyzer and CLI](../neongammon/analyzer.md). It supplies the Stage 11R reference and specialists.[^gammon][^analyzer] |
| Where do the shared networks originate? | PureTD develops the [self-play models](../puretd/models.md) and exposes a separate [Rust search engine](../puretd/search.md).[^td][^register][^rust] |

The suite makes separate release decisions for each consumer. In particular, [Stage 12](stage-12.md) combines parts of both engines under NeonDojo’s NeonGammon ID. Selecting PureTD directly follows a different search path.[^register][^native]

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
