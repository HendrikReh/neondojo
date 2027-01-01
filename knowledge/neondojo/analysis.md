---
type: Reference
title: "Displayed analysis and missing results"
description: "Find mistakes across a match, read the selected decision and distinguish missing evaluations from zero loss."
tags: [neondojo, analysis, comparison, coverage]
generated: { by: "codex/gpt-6", at: "2026-12-30T17:07:53Z" }
status: stable
stale_after: "2027-04-01T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/reference/analysis.md"
    title: "Analysis workspace, saved results, decision review and rollouts"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
  - id: long
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/tests/native/neongammon.rs#L92-L111"
    title: "Analysis beyond 25-away"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: filter
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428"
    title: "Requested depth and checker candidates"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: saved
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/CHANGELOG.md#L22-L25"
    title: "NeonGammon work saved by earlier releases"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:25:32Z"
  - id: job
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/jobs.rs#L26-L45"
    title: "Recognizing an unsupported NeonGammon profile in a job failure"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: failure
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/jobs_tests.rs#L259-L312"
    title: "Queued 5.0.0 analysis failure and error handling"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: translation
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/i18n.rs"
    title: "Translation of the saved job error and English and German tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: libraryview
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/library/table.rs#L490-L502"
    title: "Library job error display"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: batchview
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/positions/batch.rs#L149-L161"
    title: "Batch position error display"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: switch
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L6223-L6257"
    title: "Move history immediately after switching analysis"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:21:06Z"
  - id: release
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/CHANGELOG.md#L7-L46"
    title: "Analysis changes since the NeonDojo 3.1.2 release"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:41Z"
  - id: navigation
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L7195-L7330"
    title: "Checker candidates after a double or a skipped double"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: review312
    resource: "https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/docs/reference/analysis.md#L33-L39"
    title: "Match order in NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T22:37:50Z"
  - id: mistakes
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/mistakes.rs#L259-L432"
    title: "Opening choice, coverage, sorting and navigation"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: views
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L8380-L8665"
    title: "Decision consistency, detail views and testing yourself"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: board
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L9233-L9450"
    title: "Board previews and stepping through mistakes"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
---

The source checkout after NeonDojo 3.1.2 combines the Checker and Cube tabs in **Review**. **Match → Displayed analysis…** selects the saved result for this match. The choice persists and controls Review, Statistics, move colors and new [flashcards](study.md).[^release][^analysis] **Automatic** prefers a complete current whole-match result, then meaningful imported evidence, then a completed scoped or partial analysis. Time and identity break ties. Selecting an entry explicitly preserves its gaps.[^analysis][^catalog]

# Which positions can the engine score?

[Stage 13](../suite/stage-13.md) uses an analytic match equity table beyond 25-away. GNUbg also supports longer matches. For PureTD, select individual games within the 25-away limit.[^analysis][^long]

At 1-ply NeonGammon scores every legal play. At 2–4 ply it searches the filter survivors and any forced or played board at full depth. NeonDojo removes shallower rows. Hints and live feedback request all legal plays at the chosen depth.[^behavior][^filter]

# Why did my saved job fail after the upgrade?

A job queued with NeonGammon 5.0.0 retains that version even when the [library](library.md) opens in NeonDojo 3.0. The worker marks the job failed when the saved profile is unsupported. Start a new analysis with the installed engine. The same restriction applies to unfinished [position rollouts](rollouts.md).[^saved][^job][^failure]

The library and batch position views translate this specific error into English or German. Other saved errors retain their own text. Check the actual message before assuming an upgrade caused a failure.[^translation][^libraryview][^batchview]

# How do I find a missing decision?

In 3.1.2, **Review errors** followed match order.[^review312] In the later source checkout, a single list replaces it and the Loss timeline. A match opens at its costliest known mistake unless you follow a link or resume a saved position. If there are no known mistakes it opens at the first play.[^release][^analysis][^mistakes]

* Choose **By cost** or **In order** and check the player selection. **E** and **Shift+E** move through the list and wrap at either end. A count in **Statistics** narrows the list. Click the resulting label to remove that restriction.[^analysis][^mistakes]
* **Partial** means that some decisions or games lack evaluations. Loading, a failed read and an unanalyzed match each have a separate message. **All moves of game N** shows a dash for an unevaluated checker play and `0.000` for zero loss.[^analysis][^release]
* A missed double and a checker mistake on the same turn can share a move number. For a correctly skipped double, use **Cube decision before this roll** from the checker play. **Back to the checker move** returns to the preceding play for a double or the same turn for a skipped double.[^analysis][^navigation]

# How do I read the selected decision?

**Review** shows the better action, the cost of the played action and the outcome chances. The board and answer change together. Use **1** for the position, **2** for the played move and **3** for the best move when available. The next decision remembers Position or Played. Best applies only to the current decision.[^analysis][^views][^board]

**All N moves** opens the candidate table. **Engine data** contains the evaluation, **Compare moves**, **Dice equity** and **Game rolls** for a checker play. **Escape** returns from the detail view. **Match → Test yourself** hides the answer and never submits a [study rating](study.md).[^analysis][^views]

Switching the displayed analysis refreshes the move list. **Cancel** keeps completed games. The bin beside a saved result under **Match → Displayed analysis…** permanently deletes that analysis and preserves the match and source file.[^switch][^analysis]

# Read a disagreement

1. Confirm the [occurrence](positions.md), question, rules, source and [actual depth](../suite/depth.md). **Compare moves** aligns final boards, so notation differences can still describe the same move.[^analysis]
2. Check units. Equivalent Money Game (EMG) normalizes a single win to +1 at the current cube. Match Winning Chance (MWC) measures the chance of winning the match. A change from 55% to 54% costs one percentage point.[^analysis]
3. Distinguish a forced pass with zero loss from an unevaluated decision. For example, a recorded dead-cube double and response can leave a PureTD analysis partial and its [performance rating](../metrics/performance-rating.md) blank.[^analysis]

Use a separate [position rollout](rollouts.md) to investigate close choices while retaining the original evaluation.[^catalog][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis workspace, saved results, decision review and rollouts](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L221) · `backend/src/facade/analysis.rs`
[^long]: NeonDojo · [Analysis beyond 25-away](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/tests/native/neongammon.rs#L92-L111) · `backend/tests/native/neongammon.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^filter]: NeonDojo · [Requested depth and checker candidates](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L317-L428) · `backend/src/engines/native.rs`
[^saved]: NeonDojo · [NeonGammon work saved by earlier releases](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/CHANGELOG.md#L22-L25) · `CHANGELOG.md`
[^job]: NeonDojo · [Recognizing an unsupported NeonGammon profile in a job failure](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/jobs.rs#L26-L45) · `backend/src/jobs.rs`
[^failure]: NeonDojo · [Queued 5.0.0 analysis failure and error handling](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/jobs_tests.rs#L259-L312) · `backend/src/jobs_tests.rs`
[^translation]: NeonDojo · [Translation of the saved job error and English and German tests](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/i18n.rs) · `crates/neondojo-desktop/src/i18n.rs`
[^libraryview]: NeonDojo · [Library job error display](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/library/table.rs#L490-L502) · `crates/neondojo-desktop/src/workspaces/library/table.rs`
[^batchview]: NeonDojo · [Batch position error display](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/positions/batch.rs#L149-L161) · `crates/neondojo-desktop/src/workspaces/positions/batch.rs`
[^switch]: NeonDojo · [Move history immediately after switching analysis](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L6223-L6257) · `crates/neondojo-desktop/src/workspaces/analysis/tests.rs`
[^release]: NeonDojo · [Analysis changes since the NeonDojo 3.1.2 release](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/CHANGELOG.md#L7-L46) · `CHANGELOG.md`
[^navigation]: NeonDojo · [Checker candidates after a double or a skipped double](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L7195-L7330) · `crates/neondojo-desktop/src/workspaces/analysis/tests.rs`
[^review312]: NeonDojo · [Match order in NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/dbd294e1f67b2824cd31723263998be8137053f0/docs/reference/analysis.md#L33-L39) · `docs/reference/analysis.md`
[^mistakes]: NeonDojo · [Opening choice, coverage, sorting and navigation](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/mistakes.rs#L259-L432) · `crates/neondojo-desktop/src/workspaces/analysis/mistakes.rs`
[^views]: NeonDojo · [Decision consistency, detail views and testing yourself](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L8380-L8665) · `crates/neondojo-desktop/src/workspaces/analysis/tests.rs`
[^board]: NeonDojo · [Board previews and stepping through mistakes](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L9233-L9450) · `crates/neondojo-desktop/src/workspaces/analysis/tests.rs`
