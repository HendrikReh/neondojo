---
type: Reference
title: "Checker search and cube choices"
description: "Trace Stage 13 reply limits and free doubles, parallel evaluation and XG reference moves."
tags: [neongammon, search, cube, ply, checker]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: multi
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/multi-ply.md"
    title: "Multi-ply search and equity conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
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
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/xg_batch_common.py"
    title: "Benchmark file selection and ranked XG picks"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:31:42Z"
  - id: parallel
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/cpp/src/multipy.cpp#L509-L611"
    title: "Cubeful filter steps and thread limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T09:24:02Z"
  - id: scoring
    resource: "https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_xg_benchmark_scoring.py#L60-L85"
    title: "Missing checker picks and ranked rollout references"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T19:40:59Z"
  - id: changes
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L29-L31"
    title: "Earlier and current Stage 13 reply limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: limits
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_internal.h#L126-L130"
    title: "PubEval threshold and shortlist size"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: inner
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_nply.cpp#L255-L289"
    title: "Internal search conditions for the PubEval shortlist"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
  - id: free
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_1ply.cpp#L125-L155"
    title: "Explicit free double comparison and playing on"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T18:10:17Z"
  - id: decision
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_rules.cpp#L271-L283"
    title: "No-double cap and offer tie rule"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T18:10:17Z"
  - id: after
    resource: "https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L489-L499"
    title: "Playing on for an undoubled gammon after Crawford"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:24:50Z"
---

[NeonGammon’s 1-ply](../suite/depth.md) evaluates moves statically. [Stage 13](../suite/stage-13.md) predicts settled cube outcomes directly and reports cubeless probabilities separately.[^model]

For Stage 11R, the five post-move probabilities describe the mover. The evaluator clamps impossible outcomes. At a live cube, the one-ply Janowski calculation interpolates between dead and live cube values. Match play uses the score and match equity table with Jacoby disabled.[^multi][^engine]

# Why one move may be shallower

For Stage 11R at cubeful 2-ply the initial filter takes up to five candidates within 0.08 equity and can promote more. Cubeful 3-ply and 4-ply send all legal root moves through the tree. Cubeless filters differ.[^engine][^filter]

In the standalone source checkout, `MultiPlyStrategy` can split the 3-ply filter of a 4-ply cubeful search across threads. It needs parallel evaluation enabled and multiple survivors. The number of workers is bounded by the survivors and the thread budget for that step.[^multi][^parallel]

For Stage 13, pass the legal post-move board in `force_boards` to give a played alternative the requested depth, then inspect its `eval_level`. [NeonDojo](../neondojo/analysis.md) discards shallow candidates after the search.[^direct][^desktop]

When reading an XG batch benchmark, use the first stored checker candidate as XG’s choice. A shallow alternative can have a higher numeric equity. The batch reader also recognizes `ply1` and `ply2` files. When building a reference from cached equities, `xg_reference_equities` instead sorts by equity and by default uses only rolled moves if any exist. Check the [benchmark sample](../metrics/benchmark-pr.md) before comparing scores.[^xg][^scoring]

# Which replies reach Stage 13?

In the standalone source checkout, a contact roll with more than 16 legal plays inside a 3-ply or 4-ply search normally sends the 15 highest-ranked PubEval plays to the network. The old limit kept four when there were more than five. This shortcut skips races, backgames and the fixed search root. The [rollout candidate screen](rollouts.md#which-stage-13-moves-get-a-rollout) is a separate step.[^multi][^limits][^inner][^changes]

# Cube context

Before the roll, compare no double, double/take and double/pass. Keep ownership, away scores, Crawford status, Jacoby, beavers and cap explicit. For a close decision, a [cube rollout](rollouts.md) starts at that same pre-roll board.[^multi][^analyzer][^ngroll]

# When is a double free?

In match play a legal double risks no extra match points when a loss at the current cube already loses the match. At 5-away against 2-away with the cube on 2, the trailer has this opportunity if entitled to turn the cube. It also arises for the trailer after Crawford.[^multi]

The updated standalone Stage 13 explicitly compares the branches. It caps no-double equity at double/take and doubles on a tie with the offer. Playing on for a gammon can still be better than accepting a pass. At 2-away against 1-away after Crawford, the regression test has four opposing checkers closed out and chooses to play on. The cap can make the reported no-double equity lower than the weighted average of the roll details.[^multi][^free][^decision][^after]

[NeonGammon](index.md) · [All topics](../index.md)

[^multi]: NeonGammon · [Multi-ply search and equity conventions](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/docs/multi-ply.md) · `docs/multi-ply.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters) · `docs/engine.md`
[^filter]: NeonGammon · [Cubeful filtering and forced alternatives](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/cubeful.py#L117) · `python/neongammon/cubeful.py`
[^analyzer]: NeonGammon · [Cube and checker interface](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/facade.py) · `python/neongammon/facade.py`
[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md) · `docs/rollout.md`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^direct]: NeonGammon · [Forced boards and returned depth](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/direct_cubeful.py#L954-L995) · `python/neongammon/direct_cubeful.py`
[^desktop]: NeonDojo · [Requested depth and checker candidates](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428) · `backend/src/engines/native.rs`
[^xg]: NeonGammon · [Benchmark file selection and ranked XG picks](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/scripts/xg_batch_common.py) · `scripts/xg_batch_common.py`
[^parallel]: NeonGammon · [Cubeful filter steps and thread limits](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/cpp/src/multipy.cpp#L509-L611) · `cpp/src/multipy.cpp`
[^scoring]: NeonGammon · [Missing checker picks and ranked rollout references](https://github.com/HendrikReh/neongammon/blob/bc24d76a84b6df038fc696065d7eb380cbd9002f/tests/test_xg_benchmark_scoring.py#L60-L85) · `tests/test_xg_benchmark_scoring.py`
[^changes]: NeonGammon · [Earlier and current Stage 13 reply limits](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/CHANGELOG.md#L29-L31) · `CHANGELOG.md`
[^limits]: NeonGammon · [PubEval threshold and shortlist size](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_internal.h#L126-L130) · `cpp/src/direct_cubeful_internal.h`
[^inner]: NeonGammon · [Internal search conditions for the PubEval shortlist](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_nply.cpp#L255-L289) · `cpp/src/direct_cubeful_nply.cpp`
[^free]: NeonGammon · [Explicit free double comparison and playing on](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_1ply.cpp#L125-L155) · `cpp/src/direct_cubeful_1ply.cpp`
[^decision]: NeonGammon · [No-double cap and offer tie rule](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/cpp/src/direct_cubeful_rules.cpp#L271-L283) · `cpp/src/direct_cubeful_rules.cpp`
[^after]: NeonGammon · [Playing on for an undoubled gammon after Crawford](https://github.com/HendrikReh/neongammon/blob/e9584e0042d6f3471ee863dcc72670d704395e9d/tests/test_stage13.py#L489-L499) · `tests/test_stage13.py`
