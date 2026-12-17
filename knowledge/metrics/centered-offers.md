---
type: Metric
title: "Centered Jacoby offers in Stage 12"
description: "Separate offers from responses and distinguish the hypothetical rollout sample from the replay of recorded cube histories."
tags: [metrics, neondojo, stage12, jacoby, cube]
generated: { by: "codex/gpt-6", at: "2026-12-17T06:54:07Z" }
status: stable
stale_after: "2027-01-16T07:52:40Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
sources:
  - id: stage126
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md#direct-money-cube"
    title: "Stage 12.6 checker and cube controls"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: offer
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126_money.py#L55"
    title: "Contact sampling, cube grading and offline offer replay"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: controls
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L90"
    title: "Policy, perspective and sampling regression tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: pilot
    resource: "https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#centered-cube-pilot"
    title: "Centered cube pilot and adoption decision"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T18:01:07Z"
  - id: parity
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage12-centered.md#which-decision-changes"
    title: "Offer parity and the tie at one"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: rollout
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage12-centered.md#independent-rollout-results"
    title: "Paired cubeful rollouts and sampling limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: paired
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/tools/neongammon/stage12_centered.py#L74"
    title: "Signed offer loss and agreement handling"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: replay
    resource: "https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#data-catalogue"
    title: "Recorded cube replay and protected samples"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T18:01:07Z"
---

The Stage 12.6 money study examined [Stage 12](../suite/stage-12.md) with Jacoby on and beavers off. It sampled one ordinary contact position after the opening per game and assigned hypothetical cube states. The same 1,024 positions supplied both centered offers and owned redoubles. The scorer grades the receiver only when the referee recommends doubling. At native GNUbg 2-ply this yielded 292 centered responses and 150 owned responses. Offer and response loss use opposite perspectives.[^stage126][^offer][^controls]

# What changed in the follow-up?

In the first 1,024 centered offers, Stage 12 missed 102 doubles recommended by GNUbg at native 2-ply. In 96 of those cases both predicted a pass. The follow-up froze one offline change. When Stage 12 would wait while predicting a pass, the replay doubles. The engine’s own prediction triggers the change. The receiver’s choice stays intact.[^stage126][^offer]

On 512 further games the rule changed 74 offers. GNUbg at native 2-ply and 3-ply found the same 46 improvements and 28 ties. Across all 512 centered offers, the offline rule’s paired PR difference against Stage 11R at native GNUbg 3-ply was −0.3230 with a 95% interval of −0.8234 to +0.0316. That interval includes zero. Both depths share a referee family. The study called for [independent validation](../playbooks/disagreement.md) with cubeful rollouts and actual cube histories.[^stage126][^register]

# What did the independent referee find?

The offline correction matched native PureTD at 0-ply on all 512 hypothetical centered offers. The owned controls and receiver decisions also agreed. At a no-double equity of +1 and a double/take equity above +1, Stage 12’s strict comparison still waits. PureTD doubles on the predicted pass. Clamping the no-double value to +1 alone therefore leaves Stage 12 waiting.[^pilot][^parity]

An independent referee tested the 74 changed offers at 1-ply for both checker and cube decisions, using 1,296 pairs of full games with common dice per position. Doubling improved 43 mean results, tied 28 and worsened three. Counting the 438 unchanged offers at zero gives a paired difference of **−2.7496 PR** across all 512 offers (95% interval −3.9711 to −1.6856). The baseline here is original Stage 12. This measures a policy difference on the same positions and cannot establish absolute PR.[^rollout][^paired][^pilot]

# Which games count once?

In a separate set of 512 engine games, the NeonDojo SGF replay reproduced all 40 offer changes across 6,689 centered decisions and checked 4,467 owned controls at cube value two. The replay checks import and ownership on those same games. Count them once. The register keeps play and analysis recommendations under review. Stage 11R remains the default.[^replay][^pilot][^rollout]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^stage126]: NeonDojo · [Stage 12.6 checker and cube controls](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/stage126.md#direct-money-cube) · `docs/development/stage126.md`
[^offer]: NeonDojo · [Contact sampling, cube grading and offline offer replay](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/stage126_money.py#L55) · `tools/neongammon/stage126_money.py`
[^controls]: NeonDojo · [Policy, perspective and sampling regression tests](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/test_stage126.py#L90) · `tools/test_stage126.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^pilot]: PureTD · [Centered cube pilot and adoption decision](https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#centered-cube-pilot) · `experiments/suite/README.md`
[^parity]: NeonDojo · [Offer parity and the tie at one](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage12-centered.md#which-decision-changes) · `docs/development/stage12-centered.md`
[^rollout]: NeonDojo · [Paired cubeful rollouts and sampling limits](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage12-centered.md#independent-rollout-results) · `docs/development/stage12-centered.md`
[^paired]: NeonDojo · [Signed offer loss and agreement handling](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/tools/neongammon/stage12_centered.py#L74) · `tools/neongammon/stage12_centered.py`
[^replay]: PureTD · [Recorded cube replay and protected samples](https://github.com/HendrikReh/puretd/blob/1db3fa51024ca3779494efc676791c65869d8f3a/experiments/suite/README.md#data-catalogue) · `experiments/suite/README.md`
