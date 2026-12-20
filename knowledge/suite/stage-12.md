---
type: Reference
title: "Stage 12 in NeonDojo through 2.12.0"
description: "Check the retired hybrid’s Snake trigger, home-board minimum, contact search and money equity rules."
tags: [suite, stage12, neondojo, neongammon, puretd, snake]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T08:37:49Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs#L883"
    title: "NeonGammon snapshots and fingerprint checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: tree
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/tree.rs#L277"
    title: "Native search and root routing"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: stage
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191"
    title: "Stage 12 afterstates and money eligibility"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: slots
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118"
    title: "Stage 12 generalist and Snake slots"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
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
  - id: pinning
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339"
    title: "Contact search, race routing and exact bearoff priority"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: control
    resource: "https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#what-changed"
    title: "Offline Stage 12.6 bar condition"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T16:35:55Z"
  - id: retired
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12"
    title: "Retired desktop profiles and historical reproduction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

**Historical profile through NeonDojo 2.12.0.** Stage 11R was the default. The optional Stage 12 profile reported `5.0.0+stage12.1`. The dice luck calculation still used Stage 11R.[^native][^profile] NeonDojo 3.0 replaced both with [Stage 13](stage-13.md).[^retired]

NeonGammon still generates moves, searches, runs rollouts and applies difficulty settings. **Stage 12 uses PureTD’s [Prob5](../puretd/models.md) for general evaluation and NeonGammon’s Stage 11R Snake network (slot 22) for Snake positions.** Selecting [PureTD directly](projects.md) runs a separate engine.[^native][^slots]

# When does Snake take over?

Either player can hold the prime. The [Snake detector](../neongammon/routing.md) looks for at least four consecutive made points on the far side. From the prime holder’s perspective, the opponent needs at least ten checkers on points 19–24 and at least one checker behind the prime or on the bar.[^shape][^selector]

**An opposing checker on the bar satisfies the trapped-checker condition but does not count toward the ten-checker home-board minimum.** Both bars can be empty if an opposing checker is behind the prime.[^shape]

If the starting position (the root) selects Snake, the search keeps slot 22 for subsequent contact positions **even if the prime breaks**. Without that pin, the search classifies each position normally. Pure races ignore the pin, and an available exact bearoff lookup takes priority.[^slots][^tree][^pinning]

The narrower bar condition belongs to an [offline Stage 12.6 experiment](snake-study.md) that tried Prob5 on a subset of Snake positions. It left the original Stage 12 profile unchanged.[^control]

# Probabilities and money equity

For a Prob5 evaluation, `afterstates` flips the board for the next roller, clamps the five probabilities and flips them back to the mover. Covered endings can use PureTD’s two-sided table before the one-sided lookup.[^stage][^native]

The scalar money path requires a non-Snake route, uncapped Jacoby money play without beavers, no cube-efficiency override and a cube value at most `2^27`. Its leaf value uses current cube units. The tree scales the doubled branch once. Other rule contexts use probability-based cube handling.[^stage][^native]

[Raw checker results](../metrics/checker-benchmark.md) leave [centered offers](../metrics/centered-offers.md) and [specialist behavior](snake-study.md) as separate evaluation questions.[^register]

[Across the suite](index.md) · [All topics](../index.md)

[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^profile]: NeonDojo · [NeonGammon snapshots and fingerprint checks](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs#L883) · `backend/src/engines/neongammon.rs`
[^tree]: NeonDojo · [Native search and root routing](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/tree.rs#L277) · `crates/neongammon-engine/src/tree.rs`
[^stage]: NeonDojo · [Stage 12 afterstates and money eligibility](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191) · `crates/neongammon-engine/src/stage12.rs`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^slots]: NeonDojo · [Stage 12 generalist and Snake slots](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/stage12.rs#L118) · `crates/neongammon-engine/src/stage12.rs`
[^shape]: NeonDojo · [Snake prime, straggler and home-board counts](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L175) · `crates/neongammon-engine/src/routing.rs`
[^selector]: NeonDojo · [Race check, both orientations and root selection](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/routing.rs#L310) · `crates/neongammon-engine/src/routing.rs`
[^pinning]: NeonDojo · [Contact search, race routing and exact bearoff priority](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/crates/neongammon-engine/src/tree.rs#L339) · `crates/neongammon-engine/src/tree.rs`
[^control]: NeonDojo · [Offline Stage 12.6 bar condition](https://github.com/HendrikReh/neondojo/blob/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7/docs/development/stage126.md#what-changed) · `docs/development/stage126.md`
[^retired]: NeonDojo · [Retired desktop profiles and historical reproduction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
