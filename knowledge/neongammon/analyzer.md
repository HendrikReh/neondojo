---
type: Reference
title: "Standalone analyzer and CLI"
description: "Select the standalone entry point for inspecting an installation, ranking checker plays or evaluating a cube."
tags: [neongammon, python, cli, analyzer]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: ngapi
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/api.md"
    title: "Python analyzer and CLI reference"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: cli
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cli.py#L100"
    title: "CLI probe and evaluation"
    author: "human:HendrikReh"
    last_modified: "2026-12-02T22:37:14Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L463"
    title: "BgBotAnalyzer interface"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T07:36:57Z"
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md"
    title: "Recorded games and policy selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
---

NeonGammon combines a C++17 core, the `bgbot_cpp` extension and a Python package. Engine exports check the extension ABI on first use. `BgBotAnalyzer` defaults to cubeful [Stage 11R](routing.md) at 1-ply. NeonDojo embeds a separate [Rust implementation](../suite/projects.md).[^gammon][^ngapi][^engine]

# Examples

From an environment with the standalone package installed, these commands inspect capabilities, run a live probe and rank three opening plays for 3–1.[^cli][^ngapi][^gammon]

```sh
python -m neongammon info --json
python -m neongammon probe --level 2ply --threads 2
python -m neongammon eval --dice 3 1 --level 2ply --top 3
```

The probe checks asset digests and finite checker and cube values. In Python, `checker_play` returns alternatives best first. Call `cube_action` before rolling, with the correct ownership and match context. Use [board conversion](boards.md) before asking about the opponent’s reply and [simulation](simulation.md) to record a game.[^cli][^analyzer][^sim]

[NeonGammon](index.md) · [All topics](../index.md)

[^gammon]: NeonGammon · [NeonGammon standalone interfaces](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md) · `README.md`
[^ngapi]: NeonGammon · [Python analyzer and CLI reference](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/api.md) · `docs/api.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md) · `docs/engine.md`
[^cli]: NeonGammon · [CLI probe and evaluation](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cli.py#L100) · `python/neongammon/cli.py`
[^analyzer]: NeonGammon · [BgBotAnalyzer interface](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L463) · `python/neongammon/facade.py`
[^sim]: NeonGammon · [Recorded games and policy selection](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md) · `docs/simulation.md`
