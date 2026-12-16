---
type: Reference
title: "Recorded games and difficulty policies"
description: "Separate the analyzer’s recommendation from the action a simulated player actually chooses."
tags: [neongammon, simulation, difficulty, python]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md#opponent-difficulty"
    title: "Recorded games and policy selection"
  - id: simcode
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/simulation.py#L99"
    title: "Simulation rules and player defaults"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
  - id: difficulty
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/difficulty.py#L69"
    title: "Difficulty policies and sampling"
---

`simulate_game` and `simulate_match` record dice, turns and decisions. Python coordinates the game and native code generates legal moves and evaluates them. With no `players` argument both sides use the default 1-ply [analyzer](analyzer.md). Explicit players take precedence.[^sim][^simcode][^engine]

# Replaying a game

Keep the game seed and the policies’ seeds. Use a fresh `DifficultyPolicy` per player and match or reseed the policy. Beginner, Casual and Intermediate sample alternatives within loss limits. Full Strength defaults to 3-ply checker and 2-ply cube. In a cube result, `should_double` and `should_take` describe the policy’s choices. The optimal action and equities describe the underlying evaluation.[^difficulty][^sim][^engine]

The opening contest, Crawford game, opponent-owned cube and cube cap rule out a double. After a take, checker play sees the doubled cube owned by the taker. An explicit [PureTDPolicy](puretd-policy.md) has further eligibility tests.[^engine][^simcode]

[NeonGammon](index.md) · [All topics](../index.md)

[^sim]: NeonGammon · [Recorded games and policy selection](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/simulation.md#opponent-difficulty) · `docs/simulation.md`
[^simcode]: NeonGammon · [Simulation rules and player defaults](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/simulation.py#L99) · `python/neongammon/simulation.py`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md) · `docs/engine.md`
[^difficulty]: NeonGammon · [Difficulty policies and sampling](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/difficulty.py#L69) · `python/neongammon/difficulty.py`
