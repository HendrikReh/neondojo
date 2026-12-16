---
type: Reference
title: "Native flashcards and FSRS"
description: "Separate a card’s identity, answer evaluation, rating and shared review schedule."
tags: [neondojo, study, fsrs, flashcards]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: study
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#native-card-review-and-fsrs-scheduling"
    title: "Study, practice, packages and scheduling"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:55:30Z"
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md"
    title: "Analysis scope, source selection and evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: cards
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/study.rs#L411"
    title: "Study, review and package operations"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:38:17Z"
  - id: scheduler
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/scheduler.rs"
    title: "Native scheduler and review replay"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T12:54:44Z"
---

A native card represents a [board with full context](positions.md) and a question type. A checker question and a cube question can therefore differ on the same board. Multiple decks can contain one card with a single history and schedule. Removing a deck leaves its cards and history available.[^study]

# From a move to the next review

1. In **Candidate moves**, adding to a deck saves the original decision even while another play is in preview. An existing card keeps its history.[^analysis]
2. **Enter** checks the answer. `submit_fsrs_attempt` records an attempt. A legal answer below the Error threshold is playable. Revealing the saved solution can show a different move from the live grader.[^cards][^study]
3. A rating of **Again**, **Hard**, **Good** or **Easy** updates scheduling. Native FSRS targets 90% retention. `grade_with_undo` can return a receipt for the most recent eligible rating. Undo restores the previous schedule with a new revision and retains the checked answer.[^cards][^scheduler][^study]

Extra practice leaves the schedule untouched. [Imported Anki cards](anki.md) can have a home-deck preset with different scheduling rules.[^study]

[NeonDojo](index.md) · [All topics](../index.md)

[^study]: NeonDojo · [Study, practice, packages and scheduling](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/study.md#native-card-review-and-fsrs-scheduling) · `docs/reference/study.md`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^cards]: NeonDojo · [Study, review and package operations](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/study.rs#L411) · `backend/src/facade/study.rs`
[^scheduler]: NeonDojo · [Native scheduler and review replay](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/learning/scheduler.rs) · `backend/src/learning/scheduler.rs`
