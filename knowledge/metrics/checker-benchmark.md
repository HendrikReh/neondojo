---
type: Metric
title: "Reading the Stage 12 checker evidence"
description: "Compare raw checker measurements across referees and distinguish matched comparisons from independent samples."
tags: [neondojo, metrics, stage12, checker, pr, evidence]
generated: { by: "codex/gpt-6", at: "2026-12-17T06:54:07Z" }
status: stable
stale_after: "2027-01-16T07:52:40Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
sources:
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: benchmark
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/benchmark_stage12.py#L78"
    title: "Scoring against archived alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: holdout
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/holdout_stage12.py"
    title: "Stage 12 holdout scoring and exclusions"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:23:16Z"
  - id: matched
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#december-16-2026-results"
    title: "Matched referee scores for Stage 12 and 12.6"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: controls
    resource: "https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#decisions-already-made"
    title: "Raw checker sample and referee dependence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T18:01:07Z"
  - id: sample
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/tools/neongammon/stage126.py#L331"
    title: "Selecting the matched checker sample"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: referee
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage124.md#frozen-protocol"
    title: "Independent referee depth for grading all legal plays"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
---

The [Stage 12](../suite/stage-12.md) checker target concerns raw 1-ply selection without search, cube or bearoff lookup. These historical figures report different referees and position sets. They measure loss on retained decisions and do not form a time series.[^native][^register]

# Reported results

| Referee | Decisions | Stage 12 PR | 95% interval |
| --- | ---: | ---: | ---: |
| XG 4-ply export | 5,109 | 0.880 | 0.772–1.002[^native] |
| GNUbg native 2-ply, 800 new games | 31,365 | 0.670 | 0.629–0.712[^native] |

The XG export retained some shallower alternatives and charged missing picks the worst stored equity.[^benchmark] The GNUbg procedure required the complete legal set, removed forced plays and passes, and excluded known roots and successors in both orientations. Historical self-play coverage is incomplete.[^holdout][^native]

Neither sample exercised [Snake](../suite/snake-study.md). The GNUbg result meets the 0.6–0.8 target for that referee. Specialist selection, centered Jacoby cube offers without beavers, actual cube histories, presets and latency still require separate evidence under the [suite evaluation protocol](../playbooks/experiments.md).[^native][^register]

# What if only the referee changes?

In a separate 1,024-game study, Stage 12.6 and original Stage 12 chose the same moves on all 38,343 retained decisions. GNUbg at native 2-ply gave 0.6621 PR (95% interval 0.6313 to 0.6933). No natural Snake decisions survived the filters.[^matched][^controls]

On the same 2,048 sampled decisions, GNUbg at native 2-ply gave **0.7142 PR** and a second 2-ply referee gave **1.3051 PR** (95% interval 1.1294 to 1.4981). The target depends on who grades the moves. Keep [local verification](../playbooks/verification.md) separate from the evidence for adopting a route.[^matched][^sample][^referee]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison) · `docs/neongammon-native.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release) · `experiments/suite/README.md`
[^benchmark]: NeonDojo · [Scoring against archived alternatives](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/benchmark_stage12.py#L78) · `tools/neongammon/benchmark_stage12.py`
[^holdout]: NeonDojo · [Stage 12 holdout scoring and exclusions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/holdout_stage12.py) · `tools/neongammon/holdout_stage12.py`
[^matched]: NeonDojo · [Matched referee scores for Stage 12 and 12.6](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#december-16-2026-results) · `docs/development/stage126.md`
[^controls]: PureTD · [Raw checker sample and referee dependence](https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#decisions-already-made) · `experiments/suite/README.md`
[^sample]: NeonDojo · [Selecting the matched checker sample](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/tools/neongammon/stage126.py#L331) · `tools/neongammon/stage126.py`
[^referee]: NeonDojo · [Independent referee depth for grading all legal plays](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage124.md#frozen-protocol) · `docs/development/stage124.md`
