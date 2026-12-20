---
type: Reference
title: "Mover-relative boards and batch calls"
description: "Choose the correct orientation for a move, a reply, a blocked roll or a batch evaluation."
tags: [neongammon, python, board, perspective, batch]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: layout
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/_primitives.py#L35"
    title: "Board validation and orientation"
    author: "human:HendrikReh"
    last_modified: "2026-11-30T16:36:35Z"
  - id: board
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/board.py#L37"
    title: "Board helpers and forced passes"
    author: "human:HendrikReh"
    last_modified: "2026-11-30T14:49:41Z"
  - id: rules
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312"
    title: "BoardState and legal plays"
    author: "human:alexstrehl"
    last_modified: "2026-10-15T04:18:01Z"
  - id: batch
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/batch.py"
    title: "Batch orientation, forced boards and gammonless options"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: multi
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md"
    title: "Multi-ply search and equity conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: batch-tests
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_batch_checker_play_parity.py#L258"
    title: "Analyzer and batch parity tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-05T23:29:33Z"
  - id: rulescheck
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/tests/test_gammonless.py"
    title: "Single-game scoring and rule checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43"
    title: "NeonGammon 6.0.0 model, ABI and API changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
---

NeonGammon’s 26 integers are relative to the mover. Points 1–24 use positive counts for the mover and negative counts for the opponent. Both bars are nonnegative. Index 0 holds the opponent’s bar and 25 holds the mover’s.[^layout]

# At the turn boundary

`possible_moves(board, d1, d2)` returns distinct resulting boards. A blocked roll gives `[board]`. One changed board means a forced play. The [PureTD Python rules](../puretd/boards.md) use a different pass convention.[^board][^rules]

* Evaluate an already played move with `batch_post_move_evaluate`, keeping the mover’s view. To ask for the opponent’s next decision, use `flip_board` and express the cube and score in that player’s view.[^batch][^board][^gammon][^multi]
* Use `batch_evaluate` or `batch_cube_action` for pre-roll inputs. `batch_checker_play` takes pre-move positions and dice. Its `force_boards` entries are post-move boards. The [search filters](search.md) and batch parity tests are useful when the played move has an unexpected rank.[^batch][^batch-tests]

For Stage 13 unlimited play, `gammonless=True` scores wins as singles. Batch evaluation accepts a default and a per-position setting. Confirm the rule alongside the orientation when comparing values. The option is unavailable in match play.[^batch][^rulescheck][^release]

[NeonGammon](index.md) · [All topics](../index.md)

[^layout]: NeonGammon · [Board validation and orientation](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/_primitives.py#L35) · `python/neongammon/_primitives.py`
[^board]: NeonGammon · [Board helpers and forced passes](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/board.py#L37) · `python/neongammon/board.py`
[^rules]: PureTD · [BoardState and legal plays](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312) · `backgammon_engine.py`
[^batch]: NeonGammon · [Batch orientation, forced boards and gammonless options](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/batch.py) · `python/neongammon/batch.py`
[^gammon]: NeonGammon · [NeonGammon standalone interfaces](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md) · `README.md`
[^multi]: NeonGammon · [Multi-ply search and equity conventions](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md) · `docs/multi-ply.md`
[^batch-tests]: NeonGammon · [Analyzer and batch parity tests](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_batch_checker_play_parity.py#L258) · `tests/test_batch_checker_play_parity.py`
[^rulescheck]: NeonGammon · [Single-game scoring and rule checks](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/tests/test_gammonless.py) · `tests/test_gammonless.py`
[^release]: NeonGammon · [NeonGammon 6.0.0 model, ABI and API changes](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43) · `CHANGELOG.md`
