---
type: Reference
title: "Recorded games and difficulty policies"
description: "Compare Full Strength depths, replay seeded games and check GNUbg sessions and luck-adjusted scores."
tags: [neongammon, simulation, difficulty, python]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: sim
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/simulation.md"
    title: "Simulation, difficulty and PureTD choices"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: simcode
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/simulation.py"
    title: "Player selection and turn sequence"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md"
    title: "Evaluation and policy selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: difficulty
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/difficulty.py"
    title: "Preset policy decisions"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: runner
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/python/neongammon/h2h.py"
    title: "Head-to-head play, scoring and uncertainty"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T20:00:15Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: session
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/python/neongammon/gnubg.py#L112-L277"
    title: "GNUbg policy, session reuse and evaluation cache"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T05:11:27Z"
  - id: isolation
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_gnubg.py#L868-L899"
    title: "Reused policy and independent answers"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T05:11:27Z"
  - id: depths
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_difficulty.py#L17-L40"
    title: "Shared and explicit Full Strength analyzer depths"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
---

`simulate_game` and `simulate_match` record dice, turns and decisions. Python coordinates the game and native code generates legal moves and evaluates them. With no `players` argument both sides use the default Stage 13 1-ply [analyzer](analyzer.md). Explicit players take precedence.[^sim][^simcode][^engine]

# Replaying a game

Keep the game seed and the policies’ seeds. Use a fresh `DifficultyPolicy` per player and match or reseed the policy. Beginner, Casual and Intermediate sample alternatives within loss limits. In the standalone source checkout, Full Strength shares one 3-ply analyzer for checker and cube decisions by default. With `analyzer=` an explicit analyzer serves both roles. Supplying only `checker_analyzer=` leaves the cube default at 3-ply. Set `cube_analyzer=` to override it.[^difficulty][^depths] The [NeonDojo preset](../neondojo/play.md) still uses 3-ply checker and 2-ply cube decisions.[^behavior] In a cube result, `should_double` and `should_take` describe the policy’s choices. The optimal action and equities describe the underlying evaluation.[^difficulty][^sim][^engine]

The opening contest, Crawford game, opponent-owned cube and cube cap rule out a double. After a take, checker play sees the doubled cube owned by the taker. An explicit [PureTDPolicy](puretd-policy.md) has further eligibility tests.[^engine][^simcode]

# Compare two policies

Use `run_head_to_head()` or `python -m neongammon.h2h` for unlimited games (`match_length=0`) or one-point matches (`1`). The runner supports NeonGammon (`sage`), GNUbg and PureTD. Record both models, depths, start board, opening convention and seed. In unlimited play distinguish game scoring with `gammonless=True` from the per-seat decision overrides `gammonless_a` and `gammonless_b`.[^sim][^runner]

In the standalone source checkout, a `GnuBgPolicy` reuses its GNUbg process across decisions. Each command sequence clears the evaluation cache. The policy sets Jacoby before starting the session and disables it in a one-point match. The regression test compares answers from a reused policy with fresh ones.[^runner][^session][^isolation]

The runner measures roll luck against a fixed 2-ply no-double reference. Compare raw and luck-adjusted points per game with the paired standard errors and 95% intervals. This reference differs from [NeonDojo’s stored luck](../metrics/dice-equity.md).[^sim][^runner][^behavior]

[NeonGammon](index.md) · [All topics](../index.md)

[^sim]: NeonGammon · [Simulation, difficulty and PureTD choices](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/simulation.md) · `docs/simulation.md`
[^simcode]: NeonGammon · [Player selection and turn sequence](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/simulation.py) · `python/neongammon/simulation.py`
[^engine]: NeonGammon · [Evaluation and policy selection](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/engine.md) · `docs/engine.md`
[^difficulty]: NeonGammon · [Preset policy decisions](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/python/neongammon/difficulty.py) · `python/neongammon/difficulty.py`
[^runner]: NeonGammon · [Head-to-head play, scoring and uncertainty](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/python/neongammon/h2h.py) · `python/neongammon/h2h.py`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^session]: NeonGammon · [GNUbg policy, session reuse and evaluation cache](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/python/neongammon/gnubg.py#L112-L277) · `python/neongammon/gnubg.py`
[^isolation]: NeonGammon · [Reused policy and independent answers](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_gnubg.py#L868-L899) · `tests/test_gnubg.py`
[^depths]: NeonGammon · [Shared and explicit Full Strength analyzer depths](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_difficulty.py#L17-L40) · `tests/test_difficulty.py`
