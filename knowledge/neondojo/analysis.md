---
type: Reference
title: "Displayed analysis and missing results"
description: "Explain which source drives a decision, how comparison works and why a result can be partial."
tags: [neondojo, analysis, comparison, coverage]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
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
  - id: long
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/tests/native/neongammon.rs#L92-L111"
    title: "Analysis beyond 25-away"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: filter
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428"
    title: "Requested depth and checker candidates"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

**Displayed analysis** is a persistent per-match selection. It controls Checker, Cube, Statistics, history colors and new [flashcards](study.md). **Automatic** prefers a complete current whole-match result, then meaningful imported evidence, then a completed scoped or partial analysis. Time and identity break ties. Selecting an entry explicitly preserves its gaps.[^analysis][^catalog]

# Which positions can the engine score?

[Stage 13](../suite/stage-13.md) uses an analytic match equity table beyond 25-away. GNUbg also supports longer matches. For PureTD, select individual games within the 25-away limit.[^analysis][^long]

At 1-ply NeonGammon scores every legal play. At 2–4 ply it searches the filter survivors and any forced or played board at full depth. NeonDojo removes shallower rows. Hints and live feedback request all legal plays at the chosen depth.[^behavior][^filter]

# Read a disagreement

1. Confirm the [occurrence](positions.md), question, rules, source and [actual depth](../suite/depth.md). **Compare moves** aligns final boards, so notation differences can still describe the same move.[^analysis]
2. Check units. Equivalent Money Game (EMG) normalizes a single win to +1 at the current cube. Match Winning Chance (MWC) measures the chance of winning the match. A change from 55% to 54% costs one percentage point.[^analysis]
3. Distinguish a forced pass with zero loss from an unevaluated decision. For example, a recorded dead-cube double and response can leave a PureTD analysis partial and its [performance rating](../metrics/performance-rating.md) blank.[^analysis]

Use a separate [position rollout](rollouts.md) to investigate close choices while retaining the original evaluation.[^catalog][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis scope, eligible scores and result comparison](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221) · `backend/src/facade/analysis.rs`
[^long]: NeonDojo · [Analysis beyond 25-away](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/tests/native/neongammon.rs#L92-L111) · `backend/tests/native/neongammon.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^filter]: NeonDojo · [Requested depth and checker candidates](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428) · `backend/src/engines/native.rs`
