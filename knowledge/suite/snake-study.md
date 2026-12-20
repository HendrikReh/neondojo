---
type: Reference
title: "Snake routing in the Stage 12.6 study"
description: "Distinguish the offline opponent-bar rule from the original Stage 12 specialist and interpret its sampling limits."
tags: [suite, neondojo, neongammon, stage12, snake, evidence]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: bar
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126.py#L42"
    title: "Experimental checker selection and screening"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: controls
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L158"
    title: "Policy, perspective and sampling regression tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: stage126
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md"
    title: "Stage 12.6 checker and cube controls"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: synthetic
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#synthetic-snake-positions"
    title: "Synthetic bar and prime-holder controls"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: decision
    resource: "https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#decisions-already-made"
    title: "Specialist results and selection limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T18:01:07Z"
  - id: rollouts
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#independent-checks"
    title: "Snake rollout settings and treatment of agreements"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

NeonDojo retired Stage 12 when it adopted [Stage 13](stage-13.md). The results below describe the earlier hybrid.[^retired]

The offline experiment asked whether to use Prob5 for a narrow subset of [Snake](../neongammon/routing.md) roots. Its selector checks slot 22, an opponent checker on the bar at index 0 and an empty mover’s bar at index 25. Own-bar and mixed-bar cases keep the original [Stage 12](stage-12.md) choice. The test changes no application profile.[^bar][^controls][^stage126]

# How often did the rule apply?

The 1,024-game study retained 38,343 raw checker decisions. None activated the proposed route. A separate Stage 11R screen found six non-forced Snake decisions in 500,000 games, all with empty bars. Agreement on those samples gives no estimate of the benefit when the rule actually fires.[^stage126]

In the generated specialist sample, 214 of 3,200 positions met the rule and 177 changed moves. This sample probes behavior conditional on particular boards. Keep it separate from estimates of ordinary game frequency and from the [centered-cube experiment](../metrics/centered-offers.md).[^stage126][^register]

# Does the gain extend to prime holders?

An independent referee compared selected moves with 432 cubeless trials per disagreement, using common dice, 1-ply checker play and a cutoff of 14 half-moves. Both group estimates include agreements.[^rollouts]

On 200 synthetic bar positions the narrow rule scored −21.56 PR relative to original Stage 12 (95% interval −25.32 to −17.88). On 200 prime holders the change was +0.65 PR (95% interval −0.75 to +2.30). Only 14 prime holders had an opposing checker on the bar, and ten of those changed moves. The prime-holder result leaves the risk on those boards unresolved. Keep these cases separate when evaluating [specialist training](../neongammon/training.md).[^synthetic][^decision]

[Across the suite](index.md) · [All topics](../index.md)

[^bar]: NeonDojo · [Experimental checker selection and screening](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126.py#L42) · `tools/neongammon/stage126.py`
[^controls]: NeonDojo · [Policy, perspective and sampling regression tests](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L158) · `tools/test_stage126.py`
[^stage126]: NeonDojo · [Stage 12.6 checker and cube controls](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md) · `docs/development/stage126.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^synthetic]: NeonDojo · [Synthetic bar and prime-holder controls](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#synthetic-snake-positions) · `docs/development/stage126.md`
[^decision]: PureTD · [Specialist results and selection limits](https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#decisions-already-made) · `experiments/suite/README.md`
[^rollouts]: NeonDojo · [Snake rollout settings and treatment of agreements](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#independent-checks) · `docs/development/stage126.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
