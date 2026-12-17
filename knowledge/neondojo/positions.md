---
type: Reference
title: "Board identity and decision occurrences"
description: "Choose between a GNUbg Position ID, a Match ID and a specific occurrence in a recording."
tags: [neondojo, gnubg, positions, identity]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
---

The same board can occur with different dice, scores or cube owners. A 14-character GNUbg **Position ID** encodes the 80-bit checker arrangement. The 72-bit **Match ID** supplies context including score, dice, cube and rules. Both IDs together can still occur more than once.[^arch][^library]

# Schema

| Lookup | Use |
| --- | --- |
| `position_id` | Find the arrangement using the board index.[^schema][^arch] |
| `PositionID:MatchID` | Narrow the search to matching board and context.[^library] |
| Library match, game and move order | Return to the recorded decision and its played move. The library match key and GNUbg Match ID serve different purposes.[^schema][^arch] |

**Similar positions → Search by ID** also accepts a target absent from the library. It can rank boards by checker-pip displacement from the player-on-roll view without saving the target. For a [study card](study.md), keep the full context and question type.[^library][^study]

[NeonDojo](index.md) · [All topics](../index.md)

[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored) · `docs/development/architecture.md`
[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#similar-positions) · `docs/reference/library.md`
[^schema]: NeonDojo · [Base library schema and indexes](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/library/schema_v1.sql) · `backend/src/library/schema_v1.sql`
[^study]: NeonDojo · [Study, practice, packages and scheduling](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#flashcards-and-anki) · `docs/reference/study.md`
