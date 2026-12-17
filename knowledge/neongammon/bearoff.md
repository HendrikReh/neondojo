---
type: Reference
title: "One-sided bearoff lookup"
description: "Recognize eligible endgames and interpret the distributions stored for each home board."
tags: [neongammon, bearoff, race]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: bear
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/bearoff.md"
    title: "One-sided bearoff distributions"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T07:36:57Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: db
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/bearoff_db.cpp"
    title: "Bearoff database lookup"
    author: "process:claude"
    last_modified: "2026-12-02T18:25:30Z"
  - id: ngroll
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md"
    title: "Trial phases and rollout statistics"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T08:48:17Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
---

`data/bearoff_1sided.db` covers 54,264 one-sided arrangements. Both bars must be empty and each player’s remaining checkers must be in that player’s home board. A pure race outside this coverage uses the [race network](routing.md).[^bear][^engine][^db]

# What a lookup answers

A six-point checker count maps to a table index. The record includes a distribution of rolls to finish and a mean roll count. With all fifteen checkers present it also stores the chance of still having none off after a given number of rolls. That extra distribution informs gammon estimates.[^bear][^db]

Combining the two sides accounts for who rolls first. On equal finishing roll counts the side on roll wins. Backgammons are impossible here. Eligible [rollout](rollouts.md) branches can finish from the table. [Stage 12](../suite/stage-12.md) can first consult a separate two-sided PureTD table for covered positions.[^bear][^ngroll][^native]

[NeonGammon](index.md) · [All topics](../index.md)

[^bear]: NeonGammon · [One-sided bearoff distributions](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/bearoff.md) · `docs/bearoff.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md) · `docs/engine.md`
[^db]: NeonGammon · [Bearoff database lookup](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/cpp/src/bearoff_db.cpp) · `cpp/src/bearoff_db.cpp`
[^ngroll]: NeonGammon · [Trial phases and rollout statistics](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/rollout.md) · `docs/rollout.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#experimental-stage-12) · `docs/neongammon-native.md`
