---
type: Reference
title: "Checkpoints, BGNV weights and bearoff data"
description: "Track a training checkpoint into the binary model and separate endgame table used by native consumers."
tags: [puretd, bgnv, assets, export]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: export
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/export_bgnv_stdlib.py"
    title: "Checkpoint export and binary header"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:48:36Z"
  - id: loader
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/bgnv.rs"
    title: "BGNV v2 loader"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T22:16:50Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#run-record"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: digests
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/assets.sha256"
    title: "PureTD asset manifest"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: bearoff
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/bearoff/lookup.rs"
    title: "Exact bearoff tiers"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: integration
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md"
    title: "Native integration and deployment guide"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:48:36Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision"
    title: "PureTD build revision"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
---

PureTD’s standard-library exporter reads PyTorch `.pt` checkpoints and writes BGNV version 2 for C and Rust. The header records the encoder name, input width, activation, output mode and hidden layers. `puretd-nn` validates the format and resolves the model kind. Keep checkpoint and binary digests distinct.[^export][^loader][^register]

# Handing off a model

NeonDojo pins two 5L-Wide files, `cubeless_prob5_768_768_512_256_256.bin` and `cubeful_money_768_768_512_256_256.bin`. They target different [outputs](models.md). The separate `bg_bearoff_c.bin` is a BGBO table used by endgame lookup. The package manifest also includes the PureTD license.[^digests][^bearoff][^integration]

A candidate export does not change the app’s [build revision](../playbooks/desktop-setup.md) or accepted assets. The suite records the training revision, evaluation results and exported hashes before a consumer can adopt the files. Keep experimental outputs separate from packaged weights.[^pin][^register][^native]

[PureTD](index.md) · [All topics](../index.md)

[^export]: PureTD · [Checkpoint export and binary header](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/export_bgnv_stdlib.py) · `tools/export_bgnv_stdlib.py`
[^loader]: PureTD · [BGNV v2 loader](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/bgnv.rs) · `rust/puretd-nn/src/bgnv.rs`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#run-record) · `experiments/suite/README.md`
[^digests]: NeonDojo · [PureTD asset manifest](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/assets.sha256) · `tools/puretd/assets.sha256`
[^bearoff]: PureTD · [Exact bearoff tiers](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/bearoff/lookup.rs) · `rust/puretd-search/src/bearoff/lookup.rs`
[^integration]: PureTD · [Native integration and deployment guide](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md) · `docs/integration-guide.md`
[^pin]: NeonDojo · [PureTD build revision](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision) · `tools/puretd/revision`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
