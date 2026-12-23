---
type: Reference
title: "Board identity and decision occurrences"
description: "Identify a decision, check the player filter and interpret the Crawford flag in TachiAI."
tags: [neondojo, gnubg, positions, identity]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: library
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#similar-positions"
    title: "Match library, positions and player profiles"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: schema
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/library/schema_v1.sql"
    title: "Base library schema and indexes"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T17:02:15Z"
  - id: study
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#flashcards-and-anki"
    title: "Study, practice, packages and scheduling"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:55:30Z"
  - id: tachiai
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/engines/tachiai.rs#L285-L308"
    title: "Match ID decoding and cube state"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:49:20Z"
  - id: cases
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/engines/tachiai.rs#L1310-L1355"
    title: "Valid, impossible and premature Crawford flags"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:49:20Z"
  - id: decision
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/positions/decision_search.rs#L3548-L3610"
    title: "Profile changes and explicit player selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:21:06Z"
  - id: mistakes
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/study/tests.rs#L1691-L1750"
    title: "Study mistakes and player selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T13:52:51Z"
  - id: filters
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/position_browser.rs"
    title: "Saved filters and validation by scope"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T13:52:51Z"
  - id: browser
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/docs/reference/library.md#L150-L182"
    title: "Positions workspace and profile defaults"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:15:11Z"
---

The same board can occur with different dice, scores or cube owners. A 14-character GNUbg **Position ID** encodes the 80-bit checker arrangement. The 72-bit **Match ID** supplies context including score, dice, cube and rules. Both IDs together can still occur more than once.[^arch][^library]

# Schema

| Lookup | Use |
| --- | --- |
| `position_id` | Find the arrangement using the board index.[^schema][^arch] |
| `PositionID:MatchID` | Narrow the search to matching board and context.[^library] |
| Library match, game and move order | Return to the recorded decision and its played move. The library match key and GNUbg Match ID serve different purposes.[^schema][^arch] |

**Similar positions → Search by ID** also accepts a target absent from the library. It can rank boards by checker-pip displacement from the player-on-roll view without saving the target. For a [study card](study.md), keep the full context and question type.[^library][^study]

# When does TachiAI keep the Crawford flag?

TachiAI honors a set Crawford flag only if someone is one point away and the cube is centered at one. In a seven-point match at 6–4 the flag survives with that cube for either side on roll. A cube above one or an owned cube, even at one, makes the same score post-Crawford. At 4–4 a stray flag leaves the game pre-Crawford.[^tachiai][^cases]

# Whose decisions am I searching?

In **Positions → All analyzed decisions**, the player filter follows **My player profile** until you select a player or explicitly choose all players. The mistakes view in Study also follows the profile until a manual choice. Check this selection before interpreting an empty search. The library, decision and position browsers validate saved filters within their own scopes.[^browser][^decision][^mistakes][^filters]

[NeonDojo](index.md) · [All topics](../index.md)

[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored) · `docs/development/architecture.md`
[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#similar-positions) · `docs/reference/library.md`
[^schema]: NeonDojo · [Base library schema and indexes](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/library/schema_v1.sql) · `backend/src/library/schema_v1.sql`
[^study]: NeonDojo · [Study, practice, packages and scheduling](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#flashcards-and-anki) · `docs/reference/study.md`
[^tachiai]: NeonDojo · [Match ID decoding and cube state](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/engines/tachiai.rs#L285-L308) · `backend/src/engines/tachiai.rs`
[^cases]: NeonDojo · [Valid, impossible and premature Crawford flags](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/engines/tachiai.rs#L1310-L1355) · `backend/src/engines/tachiai.rs`
[^decision]: NeonDojo · [Profile changes and explicit player selection](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/positions/decision_search.rs#L3548-L3610) · `crates/neondojo-desktop/src/workspaces/positions/decision_search.rs`
[^mistakes]: NeonDojo · [Study mistakes and player selection](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/study/tests.rs#L1691-L1750) · `crates/neondojo-desktop/src/workspaces/study/tests.rs`
[^filters]: NeonDojo · [Saved filters and validation by scope](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/position_browser.rs) · `backend/src/position_browser.rs`
[^browser]: NeonDojo · [Positions workspace and profile defaults](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/docs/reference/library.md#L150-L182) · `docs/reference/library.md`
