---
type: Reference
title: "Saved and local position rollouts"
description: "Choose a checker comparison or cube experiment and interpret its uncertainty alongside imported evidence."
tags: [neondojo, rollouts, checker, cube]
generated: { by: "codex/gpt-6", at: "2026-12-17T06:54:07Z" }
status: stable
stale_after: "2027-03-17T07:52:40Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#position-rollouts"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
---

A local rollout records extra evidence for one decision. [Displayed analysis](analysis.md), match PR and card grading remain independent. An imported XG **Rollout details** record comes from the original match file and retains its own settings, units and perspective.[^analysis][^catalog]

# Choose the question

| Question | Action and initial settings |
| --- | --- |
| Which checker play is better? | **Roll out selected moves** accepts two distinct legal plays, including omitted alternatives. The default is 1,296 full games per play at 2-ply.[^analysis] |
| Should the player double? | **Roll out cube decision** starts from a legal offer. The default is 360 trials with five half-moves of truncation and 1-ply play.[^analysis] |

Check the money rules first. A MAT file with unspecified beaver rules can prevent a run. In checker comparisons, an approximate 95% interval spanning zero yields **Too close to call**. NeonDojo combines independent standard errors for [NeonGammon](../neongammon/rollouts.md) and uses paired trial differences for [PureTD](../puretd/rollouts.md).[^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#position-rollouts) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135) · `backend/src/facade/analysis.rs`
