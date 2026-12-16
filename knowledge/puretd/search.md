---
type: Reference
title: "Expectimax, cube phases and match equity"
description: "Follow a PureTD search from pre-cube and post-cube values to a money or match result."
tags: [puretd, rust, search, cube, expectimax]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: search
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/engine.rs"
    title: "Expectimax engine and cube phases"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:54:25Z"
  - id: expand
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/expand.rs"
    title: "Dice weights and deduplicated expansion"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: presets
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500"
    title: "Search presets and cube values"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: met
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/match_play/met.rs"
    title: "Match equity table and score conversion"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: bearoff
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/bearoff/lookup.rs"
    title: "Exact bearoff tiers"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
---

The Rust engine distinguishes `V` before a cube decision from `W` after it. The cube action changes ownership or ends the game before dice expansion. The search represents the next roll with 21 pairs and their multiplicities, with deduplication for shared successors.[^search][^expand][^presets]

# Which value is being compared?

* Money modes distinguish directly learned cubeful equity from a Janowski layer applied to [Prob5](models.md). The centered Jacoby cash rule in `fold_money_cube` depends on the selected path. Keep no-double and double/take values in the same units when tracing it.[^presets]
* Match play uses win chances from a match equity table. The built-in Kazaross-XG2 table covers up to 25 away. Check the Crawford state and score before converting to normalized equity.[^met]
* Exact gammon-free [bearoff](exports.md) tiers can short-circuit parts of the search. Check eligibility before assuming a home-board position ends recursion.[^bearoff][^search]

`Play2Ply` narrows the move filters relative to `Analysis2Ply`. `Exact` is full-width at two. `Analysis3PlyCube` caps checker search at native two. Use the [depth table](../suite/depth.md) for desktop labels.[^presets]

[PureTD](index.md) · [All topics](../index.md)

[^search]: PureTD · [Expectimax engine and cube phases](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/engine.rs) · `rust/puretd-search/src/expectimax/engine.rs`
[^expand]: PureTD · [Dice weights and deduplicated expansion](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/expand.rs) · `rust/puretd-search/src/expectimax/expand.rs`
[^presets]: PureTD · [Search presets and cube values](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500) · `rust/puretd-search/src/expectimax/types.rs`
[^met]: PureTD · [Match equity table and score conversion](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/match_play/met.rs) · `rust/puretd-search/src/match_play/met.rs`
[^bearoff]: PureTD · [Exact bearoff tiers](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/bearoff/lookup.rs) · `rust/puretd-search/src/bearoff/lookup.rs`
