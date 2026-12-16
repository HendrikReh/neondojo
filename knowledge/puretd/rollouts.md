---
type: Reference
title: "PureTD rollout presets"
description: "Compare trial count, truncation and the variance-reduction horizon in the Rust rollout presets."
tags: [puretd, rust, rollout, variance]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: roll
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/rollout/types.rs#L17"
    title: "Rollout presets and configuration"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: rng
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/rollout/rng.rs"
    title: "Trial dice and paired statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: integration
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md"
    title: "Native integration and deployment guide"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:48:36Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#position-rollouts"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
---

`RolloutConfig::from_preset` configures the number of trials **per candidate**. One complete stratum is 36 × 36 ordered dice outcomes over the first two plies. A deterministic trial stream and fixed-order statistics support common dice and paired differences.[^roll][^rng]

# Presets

| Preset | Trials | Stopping point | Variance reduction |
| --- | ---: | --- | --- |
| `Fast` | 1,296 | Full game | Off[^roll] |
| `Std` | 1,296 | 12 half-moves | First 12 half-moves[^roll] |
| `Deep` | 2,592 | Full game | First six half-moves[^roll] |

All three set `playout_plies` to zero. A variance-reduction horizon controls how long to estimate luck. Only `truncate_plies` sets a fixed evaluation horizon. In particular, `Deep` continues after its sixth half-move.[^roll][^integration]

For a comparison, read the standard error of the paired difference. [NeonDojo’s rollout dialog](../neondojo/rollouts.md) specifies its own defaults, so recover the actual trial settings from the saved result.[^rng][^analysis]

[PureTD](index.md) · [All topics](../index.md)

[^roll]: PureTD · [Rollout presets and configuration](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/rollout/types.rs#L17) · `rust/puretd-search/src/rollout/types.rs`
[^rng]: PureTD · [Trial dice and paired statistics](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/rollout/rng.rs) · `rust/puretd-search/src/rollout/rng.rs`
[^integration]: PureTD · [Native integration and deployment guide](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/integration-guide.md) · `docs/integration-guide.md`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#position-rollouts) · `docs/reference/analysis.md`
