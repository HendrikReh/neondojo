---
type: Reference
title: "Expectimax, cube phases and match equity"
description: "Trace pre-cube and post-cube values and interpret the measured 5L-Wide money search latency."
tags: [puretd, rust, search, cube, expectimax]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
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
  - id: v17
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26"
    title: "PureTD 0.1.7 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
  - id: timing
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/experiments/grandmaster/MONEY_LATENCY.md#L1-L35"
    title: "Money search settings, parity and timing sample"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:54:25Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L45"
    title: "Embedded PureTD version"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: desktop
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/engines/puretd.rs#L1-L18"
    title: "Model selection for cubeful money play"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
---

The Rust engine distinguishes `V` before a cube decision from `W` after it. The cube action changes ownership or ends the game before dice expansion. The search represents the next roll with 21 pairs and their multiplicities, with deduplication for shared successors.[^search][^expand][^presets]

# Which value is being compared?

* Money modes distinguish directly learned cubeful equity from a Janowski layer applied to [Prob5](models.md). The centered Jacoby cash rule in `fold_money_cube` depends on the selected path. Keep no-double and double/take values in the same units when tracing it.[^presets]
* Match play uses win chances from a match equity table. The built-in Kazaross-XG2 table covers up to 25 away. Check the Crawford state and score before converting to normalized equity.[^met]
* Exact gammon-free [bearoff](exports.md) tiers can short-circuit parts of the search. Check eligibility before assuming a home-board position ends recursion.[^bearoff][^search]

`Play2Ply` narrows the move filters relative to `Analysis2Ply`. `Exact` is full-width at two. `Analysis3PlyCube` caps checker search at native two. Use the [depth table](../suite/depth.md) for desktop labels.[^presets]

# How fast was the 0.1.7 money search?

For 5L-Wide Prob5Jan, eligible money batches use 32-row SME kernels. Remaining rows use NEON. With caching enabled, flat 2-ply money searches starting at 96 distinct child tasks use a temporary 14 MiB table for repeated network outputs. Cube values still depend on the branch.[^v17][^timing]

On an idle M4 Pro with ten threads, 21 pre-bearoff positions at least 200 pips behind × three networks × two optimized passes gave 126 decisions under 200 ms. Ranked scores matched exactly. For the frozen parent, the maximum across positions fell from 429.47 to 177.69 ms. The two maxima came from different positions. The [NeonDojo checkout](interfaces.md#which-version-am-i-running) pins 0.1.8. The 0.1.7 timing study measured standalone Prob5Jan search. NeonDojo uses the cubeful money network for money games with the cube, so these numbers do not predict desktop latency.[^timing][^pin][^desktop]

[PureTD](index.md) · [All topics](../index.md)

[^search]: PureTD · [Expectimax engine and cube phases](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/engine.rs) · `rust/puretd-search/src/expectimax/engine.rs`
[^expand]: PureTD · [Dice weights and deduplicated expansion](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/expand.rs) · `rust/puretd-search/src/expectimax/expand.rs`
[^presets]: PureTD · [Search presets and cube values](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/expectimax/types.rs#L500) · `rust/puretd-search/src/expectimax/types.rs`
[^met]: PureTD · [Match equity table and score conversion](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/match_play/met.rs) · `rust/puretd-search/src/match_play/met.rs`
[^bearoff]: PureTD · [Exact bearoff tiers](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-search/src/bearoff/lookup.rs) · `rust/puretd-search/src/bearoff/lookup.rs`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
[^timing]: PureTD · [Money search settings, parity and timing sample](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/experiments/grandmaster/MONEY_LATENCY.md#L1-L35) · `experiments/grandmaster/MONEY_LATENCY.md`
[^pin]: NeonDojo · [Embedded PureTD version](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L45) · `docs/neongammon-native.md`
[^desktop]: NeonDojo · [Model selection for cubeful money play](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/src/engines/puretd.rs#L1-L18) · `backend/src/engines/puretd.rs`
