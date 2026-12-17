---
type: Reference
title: "Checker search and cube choices"
description: "Explain how filtering changes the depth of a candidate and how pre-roll cube branches are valued."
tags: [neongammon, search, cube, ply, checker]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: multi
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md"
    title: "Multi-ply search and equity conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: filter
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cubeful.py#L117"
    title: "Cubeful filtering and forced alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-05T23:29:33Z"
  - id: analyzer
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L463"
    title: "BgBotAnalyzer interface"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T07:36:57Z"
  - id: ngroll
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md"
    title: "Trial phases and rollout statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
---

[NeonGammon’s 1-ply](../suite/depth.md) evaluates moves statically. Its five post-move probabilities describe the mover. The evaluator clamps impossible outcomes. At a live cube, the one-ply Janowski calculation interpolates between dead and live cube values. Match play uses the score and match equity table with Jacoby disabled.[^multi][^engine]

# Why one move may be shallower

At cubeful 2-ply the initial filter takes up to five candidates within 0.08 equity and can promote more. Cubeful 3-ply and 4-ply send all legal root moves through the tree. Cubeless filters differ. Pass the legal post-move board in `force_boards` to give a played alternative the requested depth, then inspect its `eval_level`.[^engine][^filter][^analyzer]

# Cube context

Before the roll, compare no double, double/take and double/pass. Keep ownership, away scores, Crawford status, Jacoby, beavers and cap explicit. For a close decision, a [cube rollout](rollouts.md) starts at that same pre-roll board.[^multi][^analyzer][^ngroll]

[NeonGammon](index.md) · [All topics](../index.md)

[^multi]: NeonGammon · [Multi-ply search and equity conventions](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md) · `docs/multi-ply.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters) · `docs/engine.md`
[^filter]: NeonGammon · [Cubeful filtering and forced alternatives](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cubeful.py#L117) · `python/neongammon/cubeful.py`
[^analyzer]: NeonGammon · [BgBotAnalyzer interface](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/facade.py#L463) · `python/neongammon/facade.py`
[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md) · `docs/rollout.md`
