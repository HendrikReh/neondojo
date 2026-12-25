---
type: Reference
title: "Native flashcards and FSRS"
description: "Recover a deck selection after switching libraries and distinguish checking an answer from scheduling a review."
tags: [neondojo, study, fsrs, flashcards]
generated: { by: "codex/gpt-6", at: "2026-12-25T17:05:46Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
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
  - id: switch
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/reference/study.md#find-and-preview-cards"
    title: "Deck selection after switching libraries"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:53:15Z"
  - id: loading
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/crates/neondojo-desktop/src/workspaces/study/loading.rs#L305-L402"
    title: "Restoring a deck after a successful list request"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:53:15Z"
  - id: decks
    resource: "https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/crates/neondojo-desktop/src/workspaces/study/tests.rs#L77-L131"
    title: "Matching deck names in two libraries and special filters"
    author: "human:HendrikReh"
    last_modified: "2026-12-25T16:53:15Z"
---

A native card represents a [board with full context](positions.md) and a question type. A checker question and a cube question can therefore differ on the same board. Multiple decks can contain one card with a single history and schedule. Removing a deck leaves its cards and history available.[^study]

# Why did the deck selection change?

In the source checkout after 3.1.2, **Flashcards & Anki** checks the saved deck ID against the open [library](library.md). If the loaded deck list lacks that ID, the browser selects **All flashcards** and saves the new selection. A deck with the same name in another library has a different identity.[^switch][^loading][^decks]

**Without a deck** remains a valid filter across libraries. If the deck list fails to load, the workspace reports the error and keeps the previous list. A failed request does not establish that a deck is missing.[^decks][^loading]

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
[^switch]: NeonDojo · [Deck selection after switching libraries](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/docs/reference/study.md#find-and-preview-cards) · `docs/reference/study.md`
[^loading]: NeonDojo · [Restoring a deck after a successful list request](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/crates/neondojo-desktop/src/workspaces/study/loading.rs#L305-L402) · `crates/neondojo-desktop/src/workspaces/study/loading.rs`
[^decks]: NeonDojo · [Matching deck names in two libraries and special filters](https://github.com/HendrikReh/neondojo/blob/3c4553c37d9954e85e3d9f98d52088ac096d5fb4/crates/neondojo-desktop/src/workspaces/study/tests.rs#L77-L131) · `crates/neondojo-desktop/src/workspaces/study/tests.rs`
