---
type: Reference
title: "Mover-relative boards and batch calls"
description: "Choose the correct orientation for a move, a reply, a blocked roll or a batch evaluation."
tags: [neongammon, python, board, perspective, batch]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/batch.py#L395"
    title: "Batch evaluation entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T07:36:57Z"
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
---

NeonGammon’s 26 integers are relative to the mover. Points 1–24 use positive counts for the mover and negative counts for the opponent. Both bars are nonnegative. Index 0 holds the opponent’s bar and 25 holds the mover’s.[^layout]

# At the turn boundary

`possible_moves(board, d1, d2)` returns distinct resulting boards. A blocked roll gives `[board]`. One changed board means a forced play. The [PureTD Python rules](../puretd/boards.md) use a different pass convention.[^board][^rules]

* Evaluate an already played move with `batch_post_move_evaluate`, keeping the mover’s view. To ask for the opponent’s next decision, use `flip_board` and express the cube and score in that player’s view.[^batch][^board][^gammon][^multi]
* Use `batch_evaluate` or `batch_cube_action` for pre-roll inputs. `batch_checker_play` takes pre-move positions and dice. Its `force_boards` entries are post-move boards. The [search filters](search.md) and batch parity tests are useful when the played move has an unexpected rank.[^batch][^batch-tests]

[NeonGammon](index.md) · [All topics](../index.md)

[^layout]: NeonGammon · [Board validation and orientation](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/_primitives.py#L35) · `python/neongammon/_primitives.py`
[^board]: NeonGammon · [Board helpers and forced passes](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/board.py#L37) · `python/neongammon/board.py`
[^rules]: PureTD · [BoardState and legal plays](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312) · `backgammon_engine.py`
[^batch]: NeonGammon · [Batch evaluation entry points](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/batch.py#L395) · `python/neongammon/batch.py`
[^gammon]: NeonGammon · [NeonGammon standalone interfaces](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md) · `README.md`
[^multi]: NeonGammon · [Multi-ply search and equity conventions](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/multi-ply.md) · `docs/multi-ply.md`
[^batch-tests]: NeonGammon · [Analyzer and batch parity tests](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/tests/test_batch_checker_play_parity.py#L258) · `tests/test_batch_checker_play_parity.py`
