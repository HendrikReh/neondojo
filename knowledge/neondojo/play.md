---
type: Reference
title: "Live feedback and rating eligibility"
description: "Explain why a finished bot game can appear in the library while contributing no player rating."
tags: [neondojo, playing, coach, tutor, ratings]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: play
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/playing.md#playing-feedback-modes"
    title: "Playing modes and feedback"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:07:15Z"
  - id: sessions
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/play.rs#L84"
    title: "Live session actions and history"
    author: "human:HendrikReh"
    last_modified: "2026-12-03T11:20:38Z"
  - id: library
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#player-database"
    title: "Match library, positions and player profiles"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: scope
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/player_scope/sqlite.rs"
    title: "Rated sides and profile membership"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T17:26:27Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
---

A play session tracks actions, hints, feedback settings and history. Feedback analysis depth is independent of the opponent’s playing strength. **Coach** is the initial default and uses the configured Error threshold. **Tutor** can interrupt a decision, offer a retry and preserve the original choice.[^play][^sessions]

# Follow a match into the player profile

**Training** shows detailed numbers. **Competition** conceals live assistance and analysis. A bot match contributes to ratings only when completed in unassisted Competition. Returning to Competition after using a learning aid leaves that match ineligible. A learning review can still show the first attempts on positions actually reached.[^play][^library]

The human side has platform `neondojo`. A real profile groups aliases by platform and name. A virtual profile groups member profiles. When investigating a missing [performance rating](../metrics/performance-rating.md), check the rated sides in `player_match_sides` as well as [analysis coverage](analysis.md). A visible recording alone establishes neither condition.[^scope][^library][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^play]: NeonDojo · [Playing modes and feedback](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/playing.md#playing-feedback-modes) · `docs/reference/playing.md`
[^sessions]: NeonDojo · [Live session actions and history](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/play.rs#L84) · `backend/src/facade/play.rs`
[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#player-database) · `docs/reference/library.md`
[^scope]: NeonDojo · [Rated sides and profile membership](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/player_scope/sqlite.rs) · `backend/src/player_scope/sqlite.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
