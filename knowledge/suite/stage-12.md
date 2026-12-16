---
type: Reference
title: "Stage 12 in NeonDojo"
description: "Identify the opt-in evaluator, the network selected for each position and the rules for money equity."
tags: [suite, stage12, neondojo, neongammon, puretd, snake]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs#L883"
    title: "NeonGammon snapshots and fingerprint checks"
  - id: tree
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/tree.rs#L277"
    title: "Native search and root routing"
  - id: stage
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191"
    title: "Stage 12 afterstates and money eligibility"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
---

Stage 11R is the default. With [both asset sets](../playbooks/desktop-setup.md), `NEONDOJO_NEONGAMMON_MODEL=stage12` selects a new NeonGammon profile for that process. **About NeonDojo** shows `5.0.0+stage12.1`. Saved jobs, duels and sessions keep their own version and fingerprint. Historical [dice luck](../metrics/dice-equity.md) stays on Stage 11R.[^native][^profile]

# Follow a position

1. NeonGammon owns move generation, search, rollouts and difficulty. When the root selects the [Snake specialist](../neongammon/routing.md), contact nodes retain it. Races and eligible bearoffs keep their own routes.[^native][^tree]
2. Elsewhere, `afterstates` flips each board for the next roller, clamps [Prob5](../puretd/models.md) and flips the probabilities back to the mover. Covered endings can use PureTD’s two-sided table before the one-sided lookup.[^stage][^native]
3. The scalar money path requires a non-Snake route, uncapped Jacoby money play without beavers, no cube-efficiency override and a cube value at most `2^27`. Its leaf value uses current cube units. The tree scales the doubled branch once. Other rule contexts use probability-based cube handling.[^stage][^native]

[Raw checker results](../metrics/checker-benchmark.md) leave [centered offers](../metrics/centered-offers.md) and [specialist behavior](snake-study.md) as separate evaluation questions.[^register]

[Across the suite](index.md) · [All topics](../index.md)

[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
[^profile]: NeonDojo · [NeonGammon snapshots and fingerprint checks](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs#L883) · `backend/src/engines/neongammon.rs`
[^tree]: NeonDojo · [Native search and root routing](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/tree.rs#L277) · `crates/neongammon-engine/src/tree.rs`
[^stage]: NeonDojo · [Stage 12 afterstates and money eligibility](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/src/stage12.rs#L191) · `crates/neongammon-engine/src/stage12.rs`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
