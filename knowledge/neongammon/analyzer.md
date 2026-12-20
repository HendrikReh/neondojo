---
type: Reference
title: "Standalone analyzer and CLI"
description: "Check the ABI, compare Stage 13 and Stage 11R and choose a model for cubeless analysis."
tags: [neongammon, python, cli, analyzer]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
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
---

NeonGammon 6.0.0 combines a C++17 core, the `bgbot_cpp` extension (ABI 4) and a Python package. `BgBotAnalyzer()` defaults to cubeful [Stage 13](../suite/stage-13.md) at 1-ply. NeonDojo embeds the C++ core directly.[^release][^analyzer][^weights][^native]

Stage 13 rejects `cubeful=False`. For cubeless analysis or legacy Janowski comparisons select [Stage 11R](routing.md) with `WeightConfig.from_model("stage11r")`. The wheel includes both models and the one-sided bearoff table.[^release][^analyzer]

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
