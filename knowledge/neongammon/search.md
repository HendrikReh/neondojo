---
type: Reference
title: "Checker search and cube choices"
description: "Explain how filtering changes the depth of a candidate and how pre-roll cube branches are valued."
tags: [neongammon, search, cube, ply, checker]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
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
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py"
    title: "Cube and checker interface"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: ngroll
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md"
    title: "Trial phases and rollout statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: model
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94"
    title: "Stage 13 inputs, specialist trunks and outputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: direct
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/direct_cubeful.py#L954-L995"
    title: "Forced boards and returned depth"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: desktop
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428"
    title: "Requested depth and checker candidates"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: xg
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/scripts/xg_batch_common.py"
    title: "Benchmark file selection and ranked XG picks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T09:40:04Z"
---

[NeonGammon’s 1-ply](../suite/depth.md) evaluates moves statically. [Stage 13](../suite/stage-13.md) predicts settled cube outcomes directly and reports cubeless probabilities separately.[^model]

For Stage 11R, the five post-move probabilities describe the mover. The evaluator clamps impossible outcomes. At a live cube, the one-ply Janowski calculation interpolates between dead and live cube values. Match play uses the score and match equity table with Jacoby disabled.[^multi][^engine]

# Why one move may be shallower

For Stage 11R at cubeful 2-ply the initial filter takes up to five candidates within 0.08 equity and can promote more. Cubeful 3-ply and 4-ply send all legal root moves through the tree. Cubeless filters differ.[^engine][^filter]

For Stage 13, pass the legal post-move board in `force_boards` to give a played alternative the requested depth, then inspect its `eval_level`. [NeonDojo](../neondojo/analysis.md) discards shallow candidates after the search.[^direct][^desktop]

When reading an XG batch benchmark, use the first stored checker candidate as XG’s choice. A shallow alternative can have a higher numeric equity. The batch reader also recognizes `ply1` and `ply2` files.[^xg]

# Cube context

Before the roll, compare no double, double/take and double/pass. Keep ownership, away scores, Crawford status, Jacoby, beavers and cap explicit. For a close decision, a [cube rollout](rollouts.md) starts at that same pre-roll board.[^multi][^analyzer][^ngroll]

[NeonGammon](index.md) · [All topics](../index.md)

[^multi]: NeonGammon · [Multi-ply search and equity conventions](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md) · `docs/multi-ply.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters) · `docs/engine.md`
[^filter]: NeonGammon · [Cubeful filtering and forced alternatives](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cubeful.py#L117) · `python/neongammon/cubeful.py`
[^analyzer]: NeonGammon · [Cube and checker interface](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py) · `python/neongammon/facade.py`
[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md) · `docs/rollout.md`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^direct]: NeonGammon · [Forced boards and returned depth](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/direct_cubeful.py#L954-L995) · `python/neongammon/direct_cubeful.py`
[^desktop]: NeonDojo · [Requested depth and checker candidates](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428) · `backend/src/engines/native.rs`
[^xg]: NeonGammon · [Benchmark file selection and ranked XG picks](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/scripts/xg_batch_common.py) · `scripts/xg_batch_common.py`
