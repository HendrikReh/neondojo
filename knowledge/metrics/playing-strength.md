---
type: Metric
title: "Head-to-head strength and promotion gates"
description: "Read a strength estimate in mEq per game and identify the additional evidence needed for promotion."
tags: [puretd, metrics, evaluation, strength]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: h2h
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/head_to_head/README.md"
    title: "Head-to-head comparisons and units"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T16:11:39Z"
  - id: results
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics"
    title: "Interpreting ratings and loss rates"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: variance
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/head_to_head/variance.py#L292"
    title: "Luck-adjusted paired results"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T22:17:41Z"
  - id: gates
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md"
    title: "Three evaluation tiers and deployment checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-09T16:28:45Z"
---

Head-to-head money play reports a side’s result in thousandths of a point per game (mEq/game). Positive values favor the measured side. A [performance rating](performance-rating.md) measures decision loss with a different denominator and direction. Keep the opponent, cube rules, effective depths and uncertainty with either result.[^h2h][^results][^register]

# Interpreting a screen

The luck-adjusted harness pairs dice, uses a fixed reference for roll corrections and checks replay outcomes and random state. It records a mean, standard error and 95% interval. Inspect luck centering as well as the estimated difference.[^variance]

PureTD’s published gates start with 5,000 pairs against the incumbent. The suite screens for gains of at least +1.5 mEq/game for Prob5 or +3.0 for cubeful money.[^register] The next tier requires a positive lower bound against that baseline, improvement against an external GNUbg reference and stable or better contact and cube results. Certification adds deeper play, applicable match checks, export parity and latency. A screening result alone leaves those questions open.[^gates]

[Suite adoption](../playbooks/experiments.md) is a separate decision for each consumer. Check the original referee and sample before reusing a [raw checker result](checker-benchmark.md).[^register]

[Metrics and evidence](index.md) · [All topics](../index.md)

[^h2h]: PureTD · [Head-to-head comparisons and units](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/head_to_head/README.md) · `experiments/head_to_head/README.md`
[^results]: NeonDojo · [Interpreting ratings and loss rates](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/user-guide/reading-results.md#player-statistics) · `docs/user-guide/reading-results.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release) · `experiments/suite/README.md`
[^variance]: PureTD · [Luck-adjusted paired results](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/head_to_head/variance.py#L292) · `experiments/head_to_head/variance.py`
[^gates]: PureTD · [Three evaluation tiers and deployment checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md) · `docs/evaluation-and-gates.md`
