---
type: Reference
title: "Anki packages and review exchange"
description: "Distinguish imported card content, optional learning history and subsequent review synchronization."
tags: [neondojo, study, anki, import]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:40:10Z"
  - id: study
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#review-cards-and-export-to-anki"
    title: "Study, practice, packages and scheduling"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:55:30Z"
  - id: cards
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/study.rs#L678"
    title: "Study, review and package operations"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:38:17Z"
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
  - id: sync
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/anki/review_sync.rs"
    title: "Anki review exchange"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T17:26:27Z"
  - id: scheduler
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/scheduler.rs"
    title: "Native scheduler and review replay"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T12:54:44Z"
---

NeonDojo supports native `.ndeck` files and Anki `.apkg` and `.colpkg` packages. **Import deck package with learning progress** opts into the original review log and scheduling. An imported home deck can carry FSRS or SM-2 settings and its own day boundary.[^dojo][^study][^cards]

# Trace a discrepancy

For differences in appearance, inspect the source note fields, model, template, tags and media. Package preparation builds faces before the [library](library.md) transaction. Conflict resolution determines whether an existing face can be reused. Cards, memberships, media and schedules publish together.[^arch]

For differences in due dates, **Sync Anki reviews** exchanges missing rated reviews by decision identity, even after a move in Anki. Until NeonDojo rates a card locally, the scheduler replays Anki reviews in time order. After the first local rating the apps maintain separate due dates. Compare review events first, then the [native schedule](study.md).[^study][^sync][^scheduler]

[NeonDojo](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md) · `README.md`
[^study]: NeonDojo · [Study, practice, packages and scheduling](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#review-cards-and-export-to-anki) · `docs/reference/study.md`
[^cards]: NeonDojo · [Study, review and package operations](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/study.rs#L678) · `backend/src/facade/study.rs`
[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#how-matches-and-positions-are-stored) · `docs/development/architecture.md`
[^sync]: NeonDojo · [Anki review exchange](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/anki/review_sync.rs) · `backend/src/learning/anki/review_sync.rs`
[^scheduler]: NeonDojo · [Native scheduler and review replay](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/scheduler.rs) · `backend/src/learning/scheduler.rs`
