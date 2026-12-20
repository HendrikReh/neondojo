---
type: Reference
title: "PureTDPolicy in Python simulation"
description: "Determine which engine chooses a checker play and which one handles the cube in the optional hybrid."
tags: [neongammon, puretd, simulation, hybrid]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md#puretd-checker-policy"
    title: "Default 2-ply analyzer and explicit override"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: hybrid
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/puretd.py"
    title: "PureTD policy defaults and eligibility"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: weights
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73"
    title: "Default model and bundled alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522"
    title: "Analyzer initialization and model options"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
---

`PureTDPolicy` is an optional player for [standalone simulation](simulation.md). It requires a native PureTD ABI 7 library and exported cubeful model. Its analyzer handles every cube decision and defaults to [Stage 13](../suite/stage-13.md) at 2-ply. To reproduce a Stage 11R comparison, pass an explicit Stage 11R analyzer as `analysis`.[^weights][^analyzer] This policy is separate from [Stage 12](../suite/stage-12.md) and NeonDojo’s [embedded PureTD](../puretd/search.md).[^sim][^hybrid][^native]

# When the checker policy applies

The PureTD branch requires Jacoby money play without beavers. An uncapped game or a cap of at least 64 qualifies while the cube remains below any cap. Match play, Crawford, a lower cap or reaching the cap sends checker play to the analyzer. A sole legal result, including a pass, returns directly on the PureTD path.[^hybrid][^sim]

A directly constructed policy defaults to static evaluation. The optional filtered configuration uses `checker_plies=1` and `root_filter=0.075`. That expands one opponent reply in [PureTD’s numbering](../suite/depth.md). Record the policy parameters when comparing games.[^sim][^hybrid]

[NeonGammon](index.md) · [All topics](../index.md)

[^sim]: NeonGammon · [Default 2-ply analyzer and explicit override](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md#puretd-checker-policy) · `docs/simulation.md`
[^hybrid]: NeonGammon · [PureTD policy defaults and eligibility](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/puretd.py) · `python/neongammon/puretd.py`
[^native]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^weights]: NeonGammon · [Default model and bundled alternatives](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73) · `python/neongammon/weights.py`
[^analyzer]: NeonGammon · [Analyzer initialization and model options](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522) · `python/neongammon/facade.py`
