---
type: Reference
title: "Standalone analyzer and CLI"
description: "Match the extension ABI and race model to the build and select a standalone analyzer."
tags: [neongammon, python, cli, analyzer]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/README.md"
    title: "NeonGammon standalone installation and usage"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: ngapi
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/api.md"
    title: "Python analyzer API"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: cli
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/cli.py"
    title: "CLI implementation and options"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522"
    title: "Analyzer initialization and model options"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md"
    title: "Simulation, difficulty and PureTD choices"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43"
    title: "NeonGammon 6.0.0 model, ABI and API changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: weights
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73"
    title: "Default model and bundled alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27"
    title: "NeonGammon 6.0.0 in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: next
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L143"
    title: "Unreleased Stage 13 and Stage 11R changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: abi5
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/python/neongammon/_native.py#L10-L14"
    title: "Required extension ABI in the source checkout"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T06:56:38Z"
  - id: sharing
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L1087-L1136"
    title: "Sharing weights and separating analyzer state"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: cache
    resource: "https://github.com/HendrikReh/neongammon/blob/59bc5a4d763dfd50750c0198b12efb3596d06cf1/cpp/src/direct_cubeful.cpp#L53-L91"
    title: "How Stage 13 looks up shared weights"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T21:28:02Z"
  - id: fixed
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/facade.py#L653-L671"
    title: "Engine sharing by evaluation level"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: loader
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/dcfn_v6_load.cpp#L112-L121"
    title: "Header flag for the new race probabilities"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T19:04:33Z"
---

NeonGammon 6.0.0 combines a C++17 core, the `bgbot_cpp` extension (ABI 4) and a Python package. `BgBotAnalyzer()` defaults to cubeful [Stage 13](../suite/stage-13.md) at 1-ply. NeonDojo embeds the C++ core directly.[^release][^analyzer][^weights][^native]

Stage 13 rejects `cubeful=False`. For cubeless analysis or legacy Janowski comparisons select [Stage 11R](routing.md) with `WeightConfig.from_model("stage11r")`. The wheel includes both models and the one-sided bearoff table.[^release][^analyzer]

# Which extension should I load?

Use ABI 4 with the published 6.0.0 package. For the unreleased source checkout, rebuild `bgbot_cpp` for ABI 5. The native `DirectCubefulEngine` constructor and its `load` method now take just the `.dcfn` path. At truncated and rollout levels, Stage 13 analyzers can share weights while keeping cancellation, settings and search caches separate. Fixed-depth calls can share the engine itself.[^release][^next][^abi5][^sharing][^fixed]

The standalone `sl_s13_cubeful.dcfn` now stores separate [race probabilities](../suite/stage-13.md#why-can-race-probabilities-differ-between-builds). Rebuild the extension from the matching revision. An older build can ignore the new readouts even though the filename is unchanged. The loader checks bit 7 of the model header flags.[^next][^loader]

When loading weights, the engine looks up the canonical path, file size and modification time. If those three values match a copy still in use, a new engine can reuse it even after the file contents have changed. Once the last copy is released, the next load reads the file again.[^cache][^sharing]

In this checkout, both models accept the case-insensitive aliases `1p` through `4p`, `1t` through `3t` and `r`. They undergo the same option checks as the long forms. For example, `2p` rejects `n_trials`. When observing thread budgets on Stage 13, look for the opponent’s cube decision after a move. During rollouts, both `post_move_analytics` and `record_paths` report `rollout_evaluate`.[^next]

# Examples

From an environment with the standalone package installed, these commands inspect capabilities, run a live probe and compare the top three opening plays for 3–1 under both models.[^cli][^ngapi][^gammon]

```sh
python -m neongammon info --json
python -m neongammon probe --level 2ply --threads 2
python -m neongammon eval --dice 3 1 --level 2ply --top 3
python -m neongammon eval --model stage11r --dice 3 1 --level 2ply --top 3
```

The probe checks asset digests and finite checker and cube values. In Python, `checker_play` returns alternatives best first. Call `cube_action` before rolling, with the correct ownership and match context. Use [board conversion](boards.md) before asking about the opponent’s reply and [simulation](simulation.md) to record a game.[^cli][^analyzer][^sim]

[NeonGammon](index.md) · [All topics](../index.md)

[^gammon]: NeonGammon · [NeonGammon standalone installation and usage](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/README.md) · `README.md`
[^ngapi]: NeonGammon · [Python analyzer API](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/api.md) · `docs/api.md`
[^cli]: NeonGammon · [CLI implementation and options](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/cli.py) · `python/neongammon/cli.py`
[^analyzer]: NeonGammon · [Analyzer initialization and model options](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py#L399-L522) · `python/neongammon/facade.py`
[^sim]: NeonGammon · [Simulation, difficulty and PureTD choices](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md) · `docs/simulation.md`
[^release]: NeonGammon · [NeonGammon 6.0.0 model, ABI and API changes](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43) · `CHANGELOG.md`
[^weights]: NeonGammon · [Default model and bundled alternatives](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73) · `python/neongammon/weights.py`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
[^next]: NeonGammon · [Unreleased Stage 13 and Stage 11R changes](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L20-L143) · `CHANGELOG.md`
[^abi5]: NeonGammon · [Required extension ABI in the source checkout](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/python/neongammon/_native.py#L10-L14) · `python/neongammon/_native.py`
[^sharing]: NeonGammon · [Sharing weights and separating analyzer state](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L1087-L1136) · `tests/test_stage13.py`
[^cache]: NeonGammon · [How Stage 13 looks up shared weights](https://github.com/HendrikReh/neongammon/blob/59bc5a4d763dfd50750c0198b12efb3596d06cf1/cpp/src/direct_cubeful.cpp#L53-L91) · `cpp/src/direct_cubeful.cpp`
[^fixed]: NeonGammon · [Engine sharing by evaluation level](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/facade.py#L653-L671) · `python/neongammon/facade.py`
[^loader]: NeonGammon · [Header flag for the new race probabilities](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/dcfn_v6_load.cpp#L112-L121) · `cpp/src/dcfn_v6_load.cpp`
