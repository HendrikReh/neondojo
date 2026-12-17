---
type: Reference
title: "Model families and Prob5 perspective"
description: "Identify which model predicts a win probability, nested outcomes or a money equity and whose value it returns."
tags: [puretd, prob5, equity, models]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: training
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md#2-model-families--ply-numbering"
    title: "PureTD model families and training"
    author: "human:HendrikReh"
    last_modified: "2026-12-10T20:11:13Z"
  - id: encoding
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/encoding.py#L134"
    title: "Perspective and cube features"
    author: "human:alexstrehl"
    last_modified: "2026-10-15T04:18:01Z"
  - id: prob5
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/prob5.rs#L205"
    title: "Probability clamps, equity and perspective"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T22:16:50Z"
  - id: stage
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191"
    title: "Stage 12 afterstates and money eligibility"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: presets
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L645"
    title: "Search presets and cube values"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
---

PureTD uses different outputs for different objectives. Start from the [on-roll board](boards.md). The cubeful encoder adds four values to the 196 checker features for centered, own and opposing cube ownership and the cube-action phase.[^training][^encoding]

# Schema

| Family | Inputs | Meaning |
| --- | ---: | --- |
| Double match point | 196 | Win probability.[^training] |
| Cubeless money | 196 | Scalar money equity.[^training] |
| Cubeful money | 200 | Equity in cube units, with the cube phase included.[^training][^encoding] |
| Prob5 | 196 | Win, win gammon, win backgammon, lose gammon, lose backgammon. The events are nested.[^training][^prob5] |

Backgammon wins count within gammon wins, which count within wins. `prob5_clamp` enforces nesting. `flip_prob5` complements the win probability and swaps the two win/loss pairs. `equity5` converts nested outcomes to cubeless equity. For [Stage 12](../suite/stage-12.md) the caller needs the mover’s view of a successor, so the evaluator performs this perspective conversion once.[^prob5][^stage]

[Search](search.md) can apply a Janowski cube layer to Prob5 or use the directly trained money model. Record which path supplied an equity.[^presets]

[PureTD](index.md) · [All topics](../index.md)

[^training]: PureTD · [PureTD model families and training](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md#2-model-families--ply-numbering) · `docs/training-guide.md`
[^encoding]: PureTD · [Perspective and cube features](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/encoding.py#L134) · `encoding.py`
[^prob5]: PureTD · [Probability clamps, equity and perspective](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-nn/src/prob5.rs#L205) · `rust/puretd-nn/src/prob5.rs`
[^stage]: NeonDojo · [Stage 12 afterstates and money eligibility](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191) · `crates/neongammon-engine/src/stage12.rs`
[^presets]: PureTD · [Search presets and cube values](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L645) · `rust/puretd-search/src/expectimax/types.rs`
