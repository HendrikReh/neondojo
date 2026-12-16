---
type: Metric
title: "Centered Jacoby offers in Stage 12"
description: "Separate missed doubles from take decisions and interpret the limits of the Stage 12.6 money experiment."
tags: [metrics, neondojo, stage12, jacoby, cube]
generated: { by: "codex/gpt-6", at: "2026-12-16T16:43:13Z" }
sources:
  - id: stage126
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md#direct-money-cube"
    title: "Stage 12.6 checker and cube controls"
  - id: offer
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126_money.py#L55"
    title: "Contact sampling, cube grading and offline offer replay"
  - id: controls
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L90"
    title: "Policy, perspective and sampling regression tests"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
---

The Stage 12.6 money study examined [Stage 12](../suite/stage-12.md) with Jacoby on and beavers off. It sampled one ordinary contact position after the opening per game and assigned hypothetical cube states. The same 1,024 positions supplied both centered offers and owned redoubles. The scorer grades the receiver only when the referee recommends doubling. At native GNUbg 2-ply this yielded 292 centered responses and 150 owned responses. Offer and response loss use opposite perspectives.[^stage126][^offer][^controls]

# What changed in the follow-up?

In the first 1,024 centered offers, Stage 12 missed 102 doubles recommended by GNUbg at native 2-ply. In 96 of those cases both predicted a pass. The follow-up froze one offline change. When Stage 12 would wait while predicting a pass, the replay doubles. The engine’s own prediction triggers the change. The receiver’s choice stays intact.[^stage126][^offer]

On 512 further games the rule changed 74 offers. GNUbg at native 2-ply and 3-ply found the same 46 improvements and 28 ties. Across all 512 centered offers, the offline rule’s paired PR difference against Stage 11R at native GNUbg 3-ply was −0.3230 with a 95% interval of −0.8234 to +0.0316. That interval includes zero. Both depths share a referee family. The study called for [independent validation](../playbooks/disagreement.md) with cubeful rollouts and actual cube histories.[^stage126][^register]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^stage126]: NeonDojo · [Stage 12.6 checker and cube controls](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md#direct-money-cube) · `docs/development/stage126.md`
[^offer]: NeonDojo · [Contact sampling, cube grading and offline offer replay](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126_money.py#L55) · `tools/neongammon/stage126_money.py`
[^controls]: NeonDojo · [Policy, perspective and sampling regression tests](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L90) · `tools/test_stage126.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
