---
type: Reference
title: "Saved and local position rollouts"
description: "Choose a checker comparison or cube experiment and interpret its uncertainty alongside imported evidence."
tags: [neondojo, rollouts, checker, cube]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md#position-rollouts"
    title: "Position rollout choices and intervals"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: limits
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json"
    title: "Trial counts and limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: worker
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/position_rollouts/worker.rs"
    title: "Rollout execution and uncertainty"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

A local rollout records extra evidence for one decision. [Displayed analysis](analysis.md), match PR and card grading remain independent. An imported XG **Rollout details** record comes from the original match file and retains its own settings, units and perspective.[^analysis][^catalog]

# Choose the question

| Question | Action and initial settings |
| --- | --- |
| Which checker play is better? | **Roll out selected moves** accepts two distinct legal plays, including omitted alternatives. The default is 1,296 full games per play at 2-ply.[^analysis] |
| Should the player double? | **Roll out cube decision** starts from a legal offer. The default is 360 trials with five half-moves of truncation and 1-ply play.[^analysis] |

For [Stage 13](../suite/stage-13.md) the limits are 20,736 checker trials per line and 1,296 cube trials. Neither rollout needs a bearoff database.[^behavior][^limits]

Check the money rules first. A MAT file with unspecified beaver rules can prevent a run. In checker comparisons, an approximate 95% interval spanning zero yields **Too close to call**. NeonDojo combines independent standard errors for [NeonGammon](../neongammon/rollouts.md) and uses paired trial differences for [PureTD](../puretd/rollouts.md).[^analysis][^worker]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Position rollout choices and intervals](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/analysis.md#position-rollouts) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135) · `backend/src/facade/analysis.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^limits]: NeonDojo · [Trial counts and limits](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json) · `shared/configuration-options.json`
[^worker]: NeonDojo · [Rollout execution and uncertainty](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/position_rollouts/worker.rs) · `backend/src/position_rollouts/worker.rs`
