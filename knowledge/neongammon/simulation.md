---
type: Reference
title: "Recorded games and difficulty policies"
description: "Replay a game, separate policy choices from analysis and compare luck-adjusted points per game."
tags: [neongammon, simulation, difficulty, python]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md"
    title: "Simulation, difficulty and PureTD choices"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: simcode
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/simulation.py"
    title: "Player selection and turn sequence"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md"
    title: "Evaluation and policy selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: difficulty
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/difficulty.py"
    title: "Preset policy decisions"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: runner
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/h2h.py"
    title: "Head-to-head play, scoring and uncertainty"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

`simulate_game` and `simulate_match` record dice, turns and decisions. Python coordinates the game and native code generates legal moves and evaluates them. With no `players` argument both sides use the default Stage 13 1-ply [analyzer](analyzer.md). Explicit players take precedence.[^sim][^simcode][^engine]

# Replaying a game

Keep the game seed and the policies’ seeds. Use a fresh `DifficultyPolicy` per player and match or reseed the policy. Beginner, Casual and Intermediate sample alternatives within loss limits. Full Strength defaults to 3-ply checker and 2-ply cube. In a cube result, `should_double` and `should_take` describe the policy’s choices. The optimal action and equities describe the underlying evaluation.[^difficulty][^sim][^engine]

The opening contest, Crawford game, opponent-owned cube and cube cap rule out a double. After a take, checker play sees the doubled cube owned by the taker. An explicit [PureTDPolicy](puretd-policy.md) has further eligibility tests.[^engine][^simcode]

# Compare two policies

Use `run_head_to_head()` or `python -m neongammon.h2h` for unlimited games (`match_length=0`) or one-point matches (`1`). The runner supports NeonGammon (`sage`), GNUbg and PureTD. Record both models, depths, start board, opening convention and seed. In unlimited play distinguish game scoring with `gammonless=True` from the per-seat decision overrides `gammonless_a` and `gammonless_b`.[^sim][^runner]

The runner measures roll luck against a fixed 2-ply no-double reference. Compare raw and luck-adjusted points per game with the paired standard errors and 95% intervals. This reference differs from [NeonDojo’s stored luck](../metrics/dice-equity.md).[^sim][^runner][^behavior]

[NeonGammon](index.md) · [All topics](../index.md)

[^sim]: NeonGammon · [Simulation, difficulty and PureTD choices](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/simulation.md) · `docs/simulation.md`
[^simcode]: NeonGammon · [Player selection and turn sequence](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/simulation.py) · `python/neongammon/simulation.py`
[^engine]: NeonGammon · [Evaluation and policy selection](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md) · `docs/engine.md`
[^difficulty]: NeonGammon · [Preset policy decisions](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/difficulty.py) · `python/neongammon/difficulty.py`
[^runner]: NeonGammon · [Head-to-head play, scoring and uncertainty](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/h2h.py) · `python/neongammon/h2h.py`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
