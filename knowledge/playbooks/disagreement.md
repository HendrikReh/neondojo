---
type: Playbook
title: "Investigate an engine disagreement"
description: "Reconstruct a disputed checker play or cube action before comparing recommendations."
tags: [suite, neondojo, neongammon, puretd, comparison]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#displayed-analysis"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: engine
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters"
    title: "Standalone evaluator behavior and filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: rules
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312"
    title: "BoardState and legal plays"
    author: "human:alexstrehl"
    last_modified: "2026-10-15T04:18:01Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation"
    title: "Engine settings, profiles and conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
---

Start with one recorded decision. A disagreement can come from board orientation, evaluation rules, candidate coverage or scoring. The desktop’s [comparison](../neondojo/analysis.md) and the suite’s evaluation protocol expose different parts of that evidence.[^analysis][^register]

# Steps

1. Recover both GNUbg IDs and the [occurrence](../neondojo/positions.md). Record the player, question, score, Crawford status, cube value and owner, rules and dice where applicable.[^arch][^register]
2. For checker play, match final boards. Check for a forced pass, then check the [depth](../suite/depth.md) of both the played and best moves. In standalone [NeonGammon](../neongammon/search.md), include an omitted legal move through `force_boards`.[^engine][^analysis]
3. Confirm whose equity is shown. [PureTD successors](../puretd/boards.md) have switched turns. For cube offers record no double, double/take and double/pass before the final choice. Separate offers, redoubles and responses. Compare money per current cube or match chances in percentage points.[^rules][^register]
4. If moves agree but the ratings differ, compare [PR methods](../metrics/performance-rating.md) and counted decisions. For close alternatives, inspect [rollout uncertainty](../neondojo/rollouts.md). A [centered Jacoby offer](../metrics/centered-offers.md) without beavers calls for independent cubeful evidence with real cube histories.[^settings][^analysis][^register]

[Playbooks](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md#displayed-analysis) · `docs/reference/analysis.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md) · `experiments/suite/README.md`
[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored) · `docs/development/architecture.md`
[^engine]: NeonGammon · [Standalone evaluator behavior and filters](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/engine.md#lookahead-and-move-filters) · `docs/engine.md`
[^rules]: PureTD · [BoardState and legal plays](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/backgammon_engine.py#L312) · `backgammon_engine.py`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#pr-calculation) · `docs/reference/settings.md`
