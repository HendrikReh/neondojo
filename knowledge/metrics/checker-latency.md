---
type: Metric
title: "Stage 12 checker latency"
description: "Read the paired four-ply checker timings and see why double threes remains a regression case."
tags: [metrics, neondojo, stage12, latency]
generated: { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: measure
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-latency.md#L1-L15"
    title: "Paired timings, parity and the slow position"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T22:00:32Z"
  - id: method
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-latency.md#method-and-limitations"
    title: "Machine, process boundaries and sample size"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T22:00:32Z"
  - id: entry
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/nply.rs#L137-L153"
    title: "Four-ply eligibility at the root"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T22:00:32Z"
  - id: tree
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/tree.rs#L503-L557"
    title: "Grouping repeated boards across rolls"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T22:00:32Z"
  - id: node
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/tree.rs#L737-L749"
    title: "Money eligibility at interior nodes"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T22:00:32Z"
  - id: study
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#four-ply-checker-latency"
    title: "Suite decision on four-ply checker latency"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

[Stage 12](../suite/stage-12.md) could group repeated boards across rolls at the last checker decision. Its four-ply search enabled this at a root eligible for scalar money evaluation and checked eligibility again inside the tree. Stage 11R was the default at the time. These timings predate [Stage 13](../suite/stage-13.md).[^retired][^entry][^node][^tree][^study]

# How much time did grouping save?

The study paired release builds on an M4 Pro with four search threads. Each version started in a fresh process. Times exclude asset loading. The games used a centered unit cube, uncapped Jacoby rules and no beavers.[^method]

Across 32 ordinary positions from distinct games, total checker time fell from 182.200 to 166.896 seconds, an **8.40% reduction** (95% interval 6.67% to 9.82%). Median time fell from 3.152 to 2.863 seconds. The percentage uses the summed times. The eight [Snake](../neongammon/routing.md) controls and the cube timings showed no clear improvement.[^measure]

# What still needs checking?

All 1,115 ranked plays across the 40 positions matched the reference, including the probability and equity bits. Cube outputs matched too. Double threes still took over 33 seconds on the position with 213 legal plays. Keep that case for regression tests. This sample is too small to estimate how often such delays occur.[^measure][^method]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^measure]: NeonDojo · [Paired timings, parity and the slow position](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-latency.md#L1-L15) · `docs/development/stage12-latency.md`
[^method]: NeonDojo · [Machine, process boundaries and sample size](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-latency.md#method-and-limitations) · `docs/development/stage12-latency.md`
[^entry]: NeonDojo · [Four-ply eligibility at the root](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/nply.rs#L137-L153) · `crates/neongammon-engine/src/nply.rs`
[^tree]: NeonDojo · [Grouping repeated boards across rolls](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/tree.rs#L503-L557) · `crates/neongammon-engine/src/tree.rs`
[^node]: NeonDojo · [Money eligibility at interior nodes](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/crates/neongammon-engine/src/tree.rs#L737-L749) · `crates/neongammon-engine/src/tree.rs`
[^study]: PureTD · [Suite decision on four-ply checker latency](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#four-ply-checker-latency) · `experiments/suite/README.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
