---
type: Reference
title: "PureTD board state and legal turns"
description: "Map a signed board to an on-roll feature vector without switching turns twice."
tags: [puretd, board, perspective, rules]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: rules
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312"
    title: "BoardState and legal plays"
    author: "human:alexstrehl"
    last_modified: "2026-10-15T04:18:01Z"
  - id: board
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/board.py#L37"
    title: "Board helpers and forced passes"
    author: "human:HendrikReh"
    last_modified: "2026-11-30T14:49:41Z"
  - id: encoding
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/encoding.py#L95"
    title: "Perspective and cube features"
    author: "human:alexstrehl"
    last_modified: "2026-10-15T04:18:01Z"
  - id: prob5
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/prob5.rs#L245"
    title: "Probability clamps, equity and perspective"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T22:16:50Z"
---

`BoardState` separates 24 signed points, two bar counts, two borne-off counts and `turn`. Positive checkers belong to White (0), moving from 24 to 1. Negative checkers belong to Black (1), moving from 1 to 24. `turn` identifies the next player to act.[^rules]

# Inspect a successor

`get_legal_plays` prioritizes bar entry, plays as many dice as possible, enforces the higher die when only one can play and deduplicates resulting boards. Every returned successor has **already switched turns**. At a terminal successor the winner just moved. A forced pass yields an empty list in this Python function. Compare [NeonGammon’s pass convention](../neongammon/boards.md) before translating data.[^rules][^board]

The `perspective196` encoder puts the on-roll side in the first 98 features and the opponent in the remaining 98. With Black on roll it mirrors the points. The resulting [model output](models.md) describes the next roller when the input is a successor.[^encoding][^prob5]

[PureTD](index.md) · [All topics](../index.md)

[^rules]: PureTD · [BoardState and legal plays](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312) · `backgammon_engine.py`
[^board]: NeonGammon · [Board helpers and forced passes](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/python/neongammon/board.py#L37) · `python/neongammon/board.py`
[^encoding]: PureTD · [Perspective and cube features](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/encoding.py#L95) · `encoding.py`
[^prob5]: PureTD · [Probability clamps, equity and perspective](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/prob5.rs#L245) · `rust/puretd-nn/src/prob5.rs`
