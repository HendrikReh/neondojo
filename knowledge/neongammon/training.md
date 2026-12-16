---
type: Reference
title: "Specialist training and encoding regression"
description: "Locate the surviving training primitives and the regression tests for feature changes."
tags: [neongammon, training, encoding, mlx]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: ngtrain
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/training.md"
    title: "Feature encodings and supervised training"
  - id: golden
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_encoding_golden.py"
    title: "Golden encoder regression tests"
  - id: mlx
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/sl_train.py"
    title: "MLX supervised trainer"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
---

NeonGammon distinguishes 196 Tesauro inputs for the pure race from the 244-input extended contact encoding. Each contact half includes point occupancy, bar, three borne-off buckets and 22 further features. The golden encoder test compares 1,000 positions, including 900 contact cases and 100 races, for exact agreement.[^ngtrain][^golden]

# Follow the pipeline

The training guide describes temporal-difference self-play in `bgbot_cpp` followed by supervised learning against rollout targets. `neongammon.sl_train` provides the MLX trainer. Historical stage-specific scripts for stages 4–11 were removed from the current tree. Use the guide’s historical recipes with their original revision.[^ngtrain][^mlx]

For current suite work, NeonGammon supplies [Stage 11R specialists](routing.md) and reference evidence. PureTD owns [shared network training](../puretd/training.md). The [experiment register](../playbooks/experiments.md) keeps naturally occurring positions separate from generated specialist stress tests.[^register]

[NeonGammon](index.md) · [All topics](../index.md)

[^ngtrain]: NeonGammon · [Feature encodings and supervised training](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/training.md) · `docs/training.md`
[^golden]: NeonGammon · [Golden encoder regression tests](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_encoding_golden.py) · `tests/test_encoding_golden.py`
[^mlx]: NeonGammon · [MLX supervised trainer](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/sl_train.py) · `python/neongammon/sl_train.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
