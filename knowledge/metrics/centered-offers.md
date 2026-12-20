---
type: Metric
title: "Centered Jacoby offers in Stage 12"
description: "Distinguish the opt-in one-ply cash rule from standard Stage 12 and compare offer losses with whole-game results."
tags: [metrics, neondojo, stage12, jacoby, cube]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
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
  - id: cash
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/neongammon-native.md#L47"
    title: "Selecting the cash profile and checking its version"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:53:40Z"
  - id: conditions
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/engines/native.rs#L316-L348"
    title: "Eligibility for the centered cash correction"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T19:05:58Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#compare-bot-play-with-saved-analysis"
    title: "Saved raw equities, bot play and review"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:54:07Z"
  - id: histories
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#games-with-live-doubling"
    title: "Live cube histories and exclusions"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:54:07Z"
  - id: live
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#live-cube-histories"
    title: "Paired offer loss in the live sample"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: games
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#whole-game-strength"
    title: "Paired scores by opponent and depth"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: wait
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#does-the-correction-cash-too-early"
    title: "Replaying the first cash on fresh dice"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:54:07Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

The Stage 12.6 money study examined [Stage 12](../suite/stage-12.md) with Jacoby on and beavers off. It sampled one ordinary contact position after the opening per game and assigned hypothetical cube states. The same 1,024 positions supplied both centered offers and owned redoubles. The scorer grades the receiver only when the referee recommends doubling. At native GNUbg 2-ply this yielded 292 centered responses and 150 owned responses. Offer and response loss use opposite perspectives.[^stage126][^offer][^controls]

# What changed in the follow-up?

In the first 1,024 centered offers, Stage 12 missed 102 doubles recommended by GNUbg at native 2-ply. In 96 of those cases both predicted a pass. The follow-up froze one offline change. When Stage 12 would wait while predicting a pass, the replay doubles. The engine’s own prediction triggers the change. The receiver’s choice stays intact.[^stage126][^offer]

On 512 further games the rule changed 74 offers. GNUbg at native 2-ply and 3-ply found the same 46 improvements and 28 ties. Across all 512 centered offers, the offline rule’s paired PR difference against Stage 11R at native GNUbg 3-ply was −0.3230 with a 95% interval of −0.8234 to +0.0316. That interval includes zero. Both depths share a referee family. The study called for [independent validation](../playbooks/disagreement.md) with cubeful rollouts and actual cube histories.[^stage126][^register]

# What did the independent referee find?

The offline correction matched native PureTD at 0-ply on all 512 hypothetical centered offers. The owned controls and receiver decisions also agreed. At a no-double equity of +1 and a double/take equity above +1, Stage 12’s strict comparison still waits. PureTD doubles on the predicted pass. Clamping the no-double value to +1 alone therefore leaves Stage 12 waiting.[^pilot][^parity]

An independent referee tested the 74 changed offers at 1-ply for both checker and cube decisions, using 1,296 pairs of full games with common dice per position. Doubling improved 43 mean results, tied 28 and worsened three. Counting the 438 unchanged offers at zero gives a paired difference of **−2.7496 PR** across all 512 offers (95% interval −3.9711 to −1.6856). The baseline here is original Stage 12. This measures a policy difference on the same positions and cannot establish absolute PR.[^rollout][^paired][^pilot]

# Which games count once?

In a separate set of 512 engine games, the NeonDojo SGF replay reproduced all 40 offer changes across 6,689 centered decisions and checked 4,467 owned controls at cube value two. The replay checks import and ownership on those same games. Count them once.[^replay][^histories]

The study excluded 2,400 of those 6,689 opportunities because a root or a legal successor overlapped earlier positions. The remaining **4,289 offers in 474 games** include agreements. Corrected minus original Stage 12 was −0.429 offer PR (95% interval −0.607 to −0.265). The interval resamples games with rollout means held fixed.[^histories][^live]

# Which profile applies the correction?

The experimental `stage12-cash` profile (`5.0.0+stage12.6.cash`) applied the correction at 1-ply. Ordinary `stage12` used the same weights and kept its original behavior.[^cash][^games] NeonDojo retired both profiles with [Stage 13](../suite/stage-13.md).[^retired]

The correction applies only to a direct, post-opening ordinary contact offer with a centered unit cube in uncapped Jacoby money play without beavers. When the original policy waits, predicts a pass and values waiting at least as highly as passing, the adapter preserves the raw values in `jacoby_cash` and caps waiting at +1. It recommends double/pass and charges zero loss for either choice. Replies, checker play and deeper searches are unchanged.[^conditions][^analysis][^cash]

# Does cashing win more points?

In 65,536 new pairs against an equal mix of Stage 11R and original Stage 12 at 1 ply, the correction gained **4.21 points per 1,000 games** over original Stage 12 (95% interval +1.56 to +6.99). A separate study found +8.44 against an independent 1-ply opponent in 65,536 pairs (+5.51 to +11.38). Against the two equally weighted 2-ply opponents the estimate was +3.05 (−4.15 to +10.25). The deeper comparison remains inconclusive.[^games]

The timing study measured a different quantity. On 64 selected offers from distinct streams, waiting once and then resuming the correction cost 0.0688 points per offer on average (95% interval 0.0241 to 0.1155). Keep this development sample separate from [whole-game strength](playing-strength.md).[^wait]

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
[^cash]: NeonDojo · [Selecting the cash profile and checking its version](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/neongammon-native.md#L47) · `docs/neongammon-native.md`
[^conditions]: NeonDojo · [Eligibility for the centered cash correction](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/backend/src/engines/native.rs#L316-L348) · `backend/src/engines/native.rs`
[^analysis]: NeonDojo · [Saved raw equities, bot play and review](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#compare-bot-play-with-saved-analysis) · `docs/development/stage12-centered.md`
[^histories]: NeonDojo · [Live cube histories and exclusions](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#games-with-live-doubling) · `docs/development/stage12-centered.md`
[^live]: PureTD · [Paired offer loss in the live sample](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#live-cube-histories) · `experiments/suite/README.md`
[^games]: PureTD · [Paired scores by opponent and depth](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#whole-game-strength) · `experiments/suite/README.md`
[^wait]: NeonDojo · [Replaying the first cash on fresh dice](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/stage12-centered.md#does-the-correction-cash-too-early) · `docs/development/stage12-centered.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
