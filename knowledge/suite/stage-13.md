---
type: Reference
title: "Stage 13 in NeonDojo 3.0"
description: "Identify the embedded engine, its direct cube predictions, its hardware requirements and the retired profiles."
tags: [suite, neondojo, neongammon, stage13]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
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
  - id: build
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs"
    title: "Compilation of the pinned C++ core"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/revision"
    title: "NeonGammon build revision"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: model
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94"
    title: "Stage 13 inputs, specialist trunks and outputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: weights
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73"
    title: "Default model and bundled alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: setup
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L29-L79"
    title: "Verified model, checkout layout and packaging"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

**NeonDojo 3.0.0 runs NeonGammon 6.0.0 with Stage 13 (DCFN v6.3)** whenever NeonGammon is selected. That includes analysis, play, rollouts, cubeless duels and [dice luck](../metrics/dice-equity.md). The Rust adapter calls the pinned C++17 core inside the app. [PureTD](../puretd/search.md) remains a separate engine.[^dojo][^native][^build][^pin]

# What does the network predict?

Shared FP16 features feed INT8 specialists for race, contact, backgame, containment and Snake. The 78-way output uses the cube value, owner, rule options and match score. It distinguishes settled cube levels from 1 through 32+, final ownership, passes and played-out results including gammons and backgammons. Another output supplies cubeless probabilities. The network evaluates bearoffs directly.[^model]

# Can I still choose the older profiles?

The desktop retired the Stage 11R Rust port and the experimental [Stage 12 profiles](stage-12.md), including the cash and Snake variants. The old rule for holding Snake through contact search belongs to that experiment. The [standalone analyzer](../neongammon/analyzer.md) still offers Stage 11R explicitly.[^retired][^weights][^model]

Check **About NeonDojo** for version 6.0.0. The [model loader](../playbooks/desktop-setup.md) checks CPU support and the model digest before testing the opening position. Apple M1 users should stay on NeonDojo 2.12.0 with NeonGammon 5.0.0.[^native][^setup]

[Across the suite](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo 3.0.0 release and system requirements](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L31) · `README.md`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
[^build]: NeonDojo · [Compilation of the pinned C++ core](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs) · `crates/neongammon-engine/build.rs`
[^pin]: NeonDojo · [NeonGammon build revision](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/revision) · `tools/neongammon/revision`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^weights]: NeonGammon · [Default model and bundled alternatives](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73) · `python/neongammon/weights.py`
[^setup]: NeonDojo · [Verified model, checkout layout and packaging](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L29-L79) · `docs/neongammon-native.md`
