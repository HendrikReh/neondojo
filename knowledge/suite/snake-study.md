---
type: Reference
title: "Snake routing in the Stage 12.6 study"
description: "Distinguish the offline opponent-bar rule from the deployed specialist and interpret its sampling limits."
tags: [suite, neondojo, neongammon, stage12, snake, evidence]
generated: { by: "codex/gpt-6", at: "2026-12-16T16:01:16Z" }
sources:
  - id: bar
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126.py#L42"
    title: "Experimental checker selection and screening"
  - id: controls
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L158"
    title: "Policy, perspective and sampling regression tests"
  - id: stage126
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md"
    title: "Stage 12.6 checker and cube controls"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
---

The offline experiment asked whether to use Prob5 for a narrow subset of [Snake](../neongammon/routing.md) roots. Its selector checks slot 22, an opponent checker on the bar at index 0 and an empty mover’s bar at index 25. Own-bar and mixed-bar cases keep the original [Stage 12](stage-12.md) choice. The test changes no application profile.[^bar][^controls][^stage126]

# How often did the rule apply?

The 1,024-game study retained 38,343 raw checker decisions. None activated the proposed route. A separate Stage 11R screen found six non-forced Snake decisions in 500,000 games, all with empty bars. Agreement on those samples gives no estimate of the benefit when the rule actually fires.[^stage126]

In the generated specialist sample, 214 of 3,200 positions met the rule and 177 changed moves. This sample probes behavior conditional on particular boards. Keep it separate from estimates of ordinary game frequency and from the [centered-cube experiment](../metrics/centered-offers.md).[^stage126][^register]

[Across the suite](index.md) · [All topics](../index.md)

[^bar]: NeonDojo · [Experimental checker selection and screening](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126.py#L42) · `tools/neongammon/stage126.py`
[^controls]: NeonDojo · [Policy, perspective and sampling regression tests](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L158) · `tools/test_stage126.py`
[^stage126]: NeonDojo · [Stage 12.6 checker and cube controls](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md) · `docs/development/stage126.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
