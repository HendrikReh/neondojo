---
type: Reference
title: "Stage 11R network selection"
description: "Resolve the 24 model slots to their weight files and follow the specialist and race routes."
tags: [neongammon, stage11r, snake, routing]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: weights
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/weights.py#L22"
    title: "Production registry and canonical weight mapping"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#bundled-assets"
    title: "Native NeonGammon integration and experiments"
  - id: routing
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/neural_net_routing.cpp#L224"
    title: "C++ network selection and classifiers"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#how-stage-11-evaluates-board-positions"
    title: "Standalone evaluator behavior and filters"
---

The production registry names `stage11r`, also called S11R2. Its 24 logical slots use 21 distinct weights. Slot 0 covers pure races. The 16 ordered contact pair slots share 13 files through `canonical_map`. Seven specialist slots complete the model. This explains the 21 weight files in the desktop asset set.[^weights][^native]

# Trace a contact decision

The classifier checks Snake, containment and massive backgames before deep, middle and double-anchor backgames. Early containment precedes ordinary game-plan pairs. The ordinary pair records each player’s plan in order, drawn from racing, attacking, priming and anchoring.[^routing][^engine]

A Snake root can pin slot 22 across contact nodes in [deeper search](search.md). Race and [bearoff](bearoff.md) routes stay separate. NeonDojo’s [experimental Stage 12](../suite/stage-12.md) retains the Snake specialist while changing the general evaluator. Identify the root route before attributing a changed move to a specialist.[^weights][^engine][^native]

[NeonGammon](index.md) · [All topics](../index.md)

[^weights]: NeonGammon · [Production registry and canonical weight mapping](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/weights.py#L22) · `python/neongammon/weights.py`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#bundled-assets) · `docs/neongammon-native.md`
[^routing]: NeonGammon · [C++ network selection and classifiers](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/neural_net_routing.cpp#L224) · `cpp/src/neural_net_routing.cpp`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#how-stage-11-evaluates-board-positions) · `docs/engine.md`
