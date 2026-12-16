---
type: Metric
title: "Reading the Stage 12 checker evidence"
description: "Compare the scope and uncertainty of two documented raw checker measurements without pooling their samples."
tags: [neondojo, metrics, stage12, checker, pr, evidence]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison"
    title: "Native NeonGammon integration and experiments"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release"
    title: "NeonGammonSuite experiment register"
  - id: benchmark
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/benchmark_stage12.py#L78"
    title: "Scoring against archived alternatives"
  - id: holdout
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/holdout_stage12.py"
    title: "Stage 12 holdout scoring and exclusions"
---

The [Stage 12](../suite/stage-12.md) checker target concerns raw 1-ply selection without search, cube or bearoff lookup. These historical figures report different referees and position sets. They measure loss on retained decisions and do not form a time series.[^native][^register]

# Reported results

| Referee | Decisions | Stage 12 PR | 95% interval |
| --- | ---: | ---: | ---: |
| XG 4-ply export | 5,109 | 0.880 | 0.772–1.002[^native] |
| GNUbg native 2-ply, 800 new games | 31,365 | 0.670 | 0.629–0.712[^native] |

The XG export retained some shallower alternatives and charged missing picks the worst stored equity.[^benchmark] The GNUbg procedure required the complete legal set, removed forced plays and passes, and excluded known roots and successors in both orientations. Historical self-play coverage is incomplete.[^holdout][^native]

Neither sample exercised [Snake](../suite/snake-study.md). The GNUbg result meets the 0.6–0.8 target for that referee. Specialist selection, centered Jacoby cube offers without beavers, actual cube histories, presets and latency still require separate evidence under the [suite evaluation protocol](../playbooks/experiments.md).[^native][^register]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison) · `docs/neongammon-native.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release) · `experiments/suite/README.md`
[^benchmark]: NeonDojo · [Scoring against archived alternatives](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/benchmark_stage12.py#L78) · `tools/neongammon/benchmark_stage12.py`
[^holdout]: NeonDojo · [Stage 12 holdout scoring and exclusions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/holdout_stage12.py) · `tools/neongammon/holdout_stage12.py`
