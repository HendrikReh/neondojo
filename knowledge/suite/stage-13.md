---
type: Reference
title: "Stage 13 in NeonDojo 3.0"
description: "Distinguish the embedded 6.0.0 engine from the standalone race correction and identify retired profiles."
tags: [suite, neondojo, neongammon, stage13]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-01-24T18:32:33Z"
verified:
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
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
  - id: race
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/model-history.md#L1649-L1696"
    title: "Stage 13 race readouts, test populations and remaining errors"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T19:04:33Z"
  - id: embedded
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/neongammon-native.md#L29-L46"
    title: "Pinned NeonGammon 6.0.0 model and build requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: digest
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/weights.py#L107"
    title: "Updated Stage 13 model digest"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T19:04:33Z"
  - id: racebuild
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L48"
    title: "Standalone race correction and search changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: readout
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/dcfn_v6_readout.cpp#L36-L45"
    title: "Race logits and impossible backgammon outcomes"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T19:04:33Z"
  - id: escape
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L683-L698"
    title: "Race probabilities and guaranteed escape examples"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
---

**NeonDojo 3.0.0 runs NeonGammon 6.0.0 with Stage 13 (DCFN v6.3)** whenever NeonGammon is selected. That includes analysis, play, rollouts, cubeless duels and [dice luck](../metrics/dice-equity.md). The Rust adapter calls the pinned C++17 core inside the app. [PureTD](../puretd/search.md) remains a separate engine.[^dojo][^native][^build][^pin]

# What does the network predict?

Shared FP16 features feed INT8 specialists for race, contact, backgame, containment and Snake. The 78-way output uses the cube value, owner, rule options and match score. It distinguishes settled cube levels from 1 through 32+, final ownership, passes and played-out results including gammons and backgammons. Another output supplies cubeless probabilities. The network evaluates bearoffs directly.[^model]

# Why can race probabilities differ between builds?

NeonDojo still pins the 6.0.0 model whose SHA-256 starts with `37fe7c59`. In the later standalone source checkout the file has the same name but a digest starting with `fa0ce129`. Use the [matching extension](../neongammon/analyzer.md#which-extension-should-i-load) with the standalone file.[^embedded][^digest][^racebuild]

Once contact ends, the updated model supplies separate race probabilities. If the last opposing checkers must escape the winner’s home board in time, the engine can rule out a backgammon. Search and rollout probabilities can change even from a contact position that later becomes a race.[^race][^readout][^escape]

The isolated race correction left cubeful equities, play order and cube decisions unchanged across 25,082 comparisons. On 400 game races at 1-ply, mean gammon probability error against Stage 11R at 4-ply fell from 0.0417 to 0.0024, while mean win probability error rose from 0.0032 to 0.0043. On 21 selected difficult synthetic positions, a full Stage 11R rollout comparison still found a backgammon probability error as large as 0.35. Separate [search](../neongammon/search.md) and [rollout](../neongammon/rollouts.md) changes affect decisions.[^race][^racebuild]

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
[^race]: NeonGammon · [Stage 13 race readouts, test populations and remaining errors](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/model-history.md#L1649-L1696) · `docs/model-history.md`
[^embedded]: NeonDojo · [Pinned NeonGammon 6.0.0 model and build requirements](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/neongammon-native.md#L29-L46) · `docs/neongammon-native.md`
[^digest]: NeonGammon · [Updated Stage 13 model digest](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/weights.py#L107) · `python/neongammon/weights.py`
[^racebuild]: NeonGammon · [Standalone race correction and search changes](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L48) · `CHANGELOG.md`
[^readout]: NeonGammon · [Race logits and impossible backgammon outcomes](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/dcfn_v6_readout.cpp#L36-L45) · `cpp/src/dcfn_v6_readout.cpp`
[^escape]: NeonGammon · [Race probabilities and guaranteed escape examples](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L683-L698) · `tests/test_stage13.py`
