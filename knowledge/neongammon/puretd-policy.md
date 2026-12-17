---
type: Reference
title: "PureTDPolicy in Python simulation"
description: "Determine which engine chooses a checker play and which one handles the cube in the optional hybrid."
tags: [neongammon, puretd, simulation, hybrid]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md#puretd-checker-policy"
    title: "Recorded games and policy selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: hybrid
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/puretd.py#L95"
    title: "PureTDPolicy eligibility and adapter"
    author: "human:HendrikReh"
    last_modified: "2026-11-30T10:02:02Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
---

`PureTDPolicy` is an optional player for [standalone simulation](simulation.md). It requires a compatible native PureTD library and exported cubeful model. Its analyzer handles every cube decision and defaults to Stage 11R at 2-ply. This policy is separate from [Stage 12](../suite/stage-12.md) and NeonDojo’s [embedded PureTD](../puretd/search.md).[^sim][^hybrid][^native]

# When the checker policy applies

The PureTD branch requires Jacoby money play without beavers. An uncapped game or a cap of at least 64 qualifies while the cube remains below any cap. Match play, Crawford, a lower cap or reaching the cap sends checker play to the analyzer. A sole legal result, including a pass, returns directly on the PureTD path.[^hybrid][^engine]

A directly constructed policy defaults to static evaluation. The optional filtered configuration uses `checker_plies=1` and `root_filter=0.075`. That expands one opponent reply in [PureTD’s numbering](../suite/depth.md). Record the policy parameters when comparing games.[^engine][^hybrid]

[NeonGammon](index.md) · [All topics](../index.md)

[^sim]: NeonGammon · [Recorded games and policy selection](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md#puretd-checker-policy) · `docs/simulation.md`
[^hybrid]: NeonGammon · [PureTDPolicy eligibility and adapter](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/puretd.py#L95) · `python/neongammon/puretd.py`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md) · `docs/engine.md`
