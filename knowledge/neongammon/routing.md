---
type: Reference
title: "Stage 11R network selection"
description: "Trace the 24 model slots and check how Snake counts opposing checkers on the board and on the bar."
tags: [neongammon, stage11r, snake, routing]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T08:37:49Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: weights
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73"
    title: "Default model and bundled alternatives"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#bundled-assets"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: routing
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/cpp/src/neural_net_routing.cpp"
    title: "Stage 11R classifier and Snake detection"
    author: "human:HendrikReh"
    last_modified: "2026-12-05T23:40:46Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L94-L134"
    title: "Stage 11R classifier and search"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: shape
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L175"
    title: "Snake prime, straggler and home-board counts"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: selector
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L310"
    title: "Race check, both orientations and root selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: example
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/tests/stage12.rs#L20"
    title: "Empty-bar Snake board and Stage 12 routing test"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: slots
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118"
    title: "Stage 12 generalist and Snake slots"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: pinning
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339"
    title: "Contact search, race routing and exact bearoff priority"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: model
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94"
    title: "Stage 13 inputs, specialist trunks and outputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T11:34:41Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

NeonGammon 6.0.0 defaults to [Stage 13](../suite/stage-13.md), whose unified model includes a Snake specialist. The slot numbers and detector below describe the bundled `stage11r` model (S11R2) and the historical desktop implementation.[^model][^weights][^retired]

Stage 11R has a separate network registry. Its 24 logical slots use 21 distinct weights. Slot 0 covers pure races. The 16 ordered contact pair slots share 13 files through `canonical_map`. Seven specialist slots complete the model. This explains the 21 weight files in the earlier desktop asset set.[^weights][^native]

# Trace a contact decision

The classifier checks Snake, containment and massive backgames before deep, middle and double-anchor backgames. Early containment precedes ordinary game-plan pairs. The ordinary pair records each player’s plan in order, drawn from racing, attacking, priming and anchoring.[^routing][^engine]

# Does this position qualify for Snake?

After ruling out a pure race, the classifier checks both orientations. Number the [board](boards.md) from the potential prime holder’s perspective. All three conditions must hold in the same orientation.[^routing][^selector][^shape]

1. Within points 13–24, find the longest run of consecutive points with at least two of the holder’s checkers on each. It must span at least four points.
2. The opponent has at least ten checkers on points 19–24, their home board. **Checkers on the bar do not count toward this minimum.**[^shape]
3. At least one opposing checker is on the bar or on a point numbered below the start of the run. Either location satisfies the trapped-checker condition.[^shape]

With a qualifying prime, nine opposing checkers home and one on the bar fail the home-board test. Ten home and one on the bar satisfy both checker conditions.[^routing][^shape]

**Both bars can be empty.** In the Stage 12 test position the prime covers 20–23. The opponent has eight checkers on 19 and five on 24, for a total of 13 home. The checkers on 6 and 17 are trapped. Those on 19 also count as trapped because 19 is below the start of the prime. The board and its mirror select slot 22, and Stage 12 gives the same candidate probabilities as Stage 11R for a 6–4 roll.[^example][^shape]

NeonDojo’s retired [Stage 12](../suite/stage-12.md) kept this specialist. When the root selects Snake, [deeper search](search.md) keeps slot 22 for contact positions. Races and exact [bearoff](bearoff.md) lookups bypass the pin.[^slots][^pinning]

[NeonGammon](index.md) · [All topics](../index.md)

[^weights]: NeonGammon · [Default model and bundled alternatives](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/python/neongammon/weights.py#L22-L73) · `python/neongammon/weights.py`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#bundled-assets) · `docs/neongammon-native.md`
[^routing]: NeonGammon · [Stage 11R classifier and Snake detection](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/cpp/src/neural_net_routing.cpp) · `cpp/src/neural_net_routing.cpp`
[^engine]: NeonGammon · [Stage 11R classifier and search](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L94-L134) · `docs/engine.md`
[^shape]: NeonDojo · [Snake prime, straggler and home-board counts](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L175) · `crates/neongammon-engine/src/routing.rs`
[^selector]: NeonDojo · [Race check, both orientations and root selection](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L310) · `crates/neongammon-engine/src/routing.rs`
[^example]: NeonDojo · [Empty-bar Snake board and Stage 12 routing test](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/tests/stage12.rs#L20) · `crates/neongammon-engine/tests/stage12.rs`
[^slots]: NeonDojo · [Stage 12 generalist and Snake slots](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118) · `crates/neongammon-engine/src/stage12.rs`
[^pinning]: NeonDojo · [Contact search, race routing and exact bearoff priority](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339) · `crates/neongammon-engine/src/tree.rs`
[^model]: NeonGammon · [Stage 13 inputs, specialist trunks and outputs](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/docs/engine.md#L70-L94) · `docs/engine.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
