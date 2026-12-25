---
type: Metric
title: "Stage 13 rollout measurements"
description: "Separate the held-out results at seven half-moves from later tuning and the unfinished fresh-match test."
tags: [metrics, neongammon, stage13, checker, cube, rollout]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-01-24T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: study
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/model-benchmarks.md#L826-L905"
    title: "Confirmation sets, referees, later tuning and ungraded test"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: preset
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md#L150-L164"
    title: "Stage 13 truncated presets"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: setting
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/simulation.md#L127-L148"
    title: "Custom checker trials and 3T cube configuration"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: fresh
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/scripts/experiments/stage13_pr/fresh.py#L1-L20"
    title: "Fresh-match protocol and separate grading step"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:51Z"
---

For this standalone NeonGammon study, PR equals 500 times the mean equity loss per decision. The December 24 evaluation used 2T checker play with a 3-ply screen and 3T cube decisions with a single stop after seven half-moves. The [current standalone 3T preset](../neongammon/rollouts.md#which-stage-13-moves-get-a-rollout) uses two stops.[^study][^preset]

# Which scores came from held-out positions?

The study used the first 250 of 500 money games and the first 65 of 130 five-point matches for tuning. Three quarters of the confirmation positions contributed to the reported comparison. The table gives PR with 95% intervals from resampling whole games.[^study]

| Referee | Money, 6,436 decisions | Five-point matches, 6,710 decisions |
| --- | ---: | ---: |
| Referee selected for each play | 0.108 [0.088, 0.129] | 0.177 [0.133, 0.230] |
| First referee | 0.189 [0.143, 0.243] | 0.247 [0.190, 0.308] |
| Stage 11 files | 0.326 [0.243, 0.438] | 0.344 [0.267, 0.436] |

For the per-play method, the money interval lies below 0.2 and the match interval crosses it. The first referee used upstream Stage 13 files with fresh rollouts for unclear cube decisions. The per-play method also rechecked disagreements where the original checker reference used a search or truncated rollout. Researchers chose that method after seeing other results. The engine and referee share a network, so they can miss the same errors.[^study]

# What changed on December 25?

All 130 matches contributed to tuning. On 389 unclear cube decisions, loss per close decision on the same 500-point scale fell from 0.89 at seven half-moves to 0.40 when averaging values at seven and 21 half-moves across four seeds. For the default seed the two-stop loss was 0.32 and the reported difference was −0.57 [−1.12, −0.17]. The comparison used two full reference rollouts per decision. These figures describe a selected subset.[^study]

The suggested configuration pairs 1,296 checker trials with 3T cubes. The study also tested 1,440 checker trials on 1,128 close plays, with a loss of 0.215 versus 0.451 for 2T. Keep those trial counts separate.[^study][^setting]

# Did the fresh test establish a match PR below 0.2?

No. The protocol required the upper end of the 95% interval to fall below 0.2. The team played 60 fresh five-point matches and stopped before grading any decision. The experiment script separates playing, selecting moves, judging and grading.[^study][^fresh]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^study]: NeonGammon · [Confirmation sets, referees, later tuning and ungraded test](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/model-benchmarks.md#L826-L905) · `docs/model-benchmarks.md`
[^preset]: NeonGammon · [Stage 13 truncated presets](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md#L150-L164) · `docs/engine.md`
[^setting]: NeonGammon · [Custom checker trials and 3T cube configuration](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/simulation.md#L127-L148) · `docs/simulation.md`
[^fresh]: NeonGammon · [Fresh-match protocol and separate grading step](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/scripts/experiments/stage13_pr/fresh.py#L1-L20) · `scripts/experiments/stage13_pr/fresh.py`
