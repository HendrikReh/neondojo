---
type: Reference
title: "Specialist training and encoding regression"
description: "Locate the surviving training primitives and the regression tests for feature changes."
tags: [neongammon, training, encoding, mlx]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:08:56Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: ngtrain
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/training.md"
    title: "Feature encodings and supervised training"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: golden
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_encoding_golden.py"
    title: "Golden encoder regression tests"
    author: "human:HendrikReh"
    last_modified: "2026-11-27T10:10:31Z"
  - id: mlx
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/sl_train.py"
    title: "MLX supervised trainer"
    author: "human:HendrikReh"
    last_modified: "2026-12-05T23:40:46Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: model
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94"
    title: "Stage 13 inputs, specialist trunks and outputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
---

The older feature tests below cover a different model generation from [Stage 13](../suite/stage-13.md), which uses shared FP16 features and specialized INT8 trunks.[^model]

NeonGammon distinguishes 196 Tesauro inputs for the pure race from the 244-input extended contact encoding. Each contact half includes point occupancy, bar, three borne-off buckets and 22 further features.[^ngtrain]

The golden tests cover 1,000 positions, including 900 contact positions with blots and 100 races. For each board and its mirror, they require exact agreement for `hitting_shots`, `double_hitting_shots` and `compute_piploss`. For selected values from `compute_extended_contact_inputs`, they allow an absolute error of up to `1e-6`.[^golden]

# Follow the pipeline

The training guide describes temporal-difference self-play in `bgbot_cpp` followed by supervised learning against rollout targets. `neongammon.sl_train` provides the MLX trainer. Historical stage-specific scripts for stages 4–11 were removed from the current tree. Use the guide’s historical recipes with their original revision.[^ngtrain][^mlx]

For the earlier suite experiments, NeonGammon supplied [Stage 11R specialists](routing.md) and reference evidence. PureTD owns [shared network training](../puretd/training.md). The [experiment register](../playbooks/experiments.md) keeps naturally occurring positions separate from generated specialist stress tests.[^register]

[NeonGammon](index.md) · [All topics](../index.md)

[^ngtrain]: NeonGammon · [Feature encodings and supervised training](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/training.md) · `docs/training.md`
[^golden]: NeonGammon · [Golden encoder regression tests](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_encoding_golden.py) · `tests/test_encoding_golden.py`
[^mlx]: NeonGammon · [MLX supervised trainer](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/sl_train.py) · `python/neongammon/sl_train.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
