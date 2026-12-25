---
type: Reference
title: "Displayed analysis and missing results"
description: "Find filtered decisions, return from a cube decision and identify incompatible saved jobs."
tags: [neondojo, analysis, comparison, coverage]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/analysis.md"
    title: "Review filters, candidates, saved results and recovery"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T22:37:50Z"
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
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42"
    title: "Release history and pending changes after NeonDojo 3.1.2"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T10:12:10Z"
  - id: navigation
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L6910-L7283"
    title: "Move list selection, Cube scope and checker candidates on return"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T22:37:50Z"
---

**Displayed analysis** is a persistent per-match selection. It controls Checker, Cube, Statistics, history colors and new [flashcards](study.md). **Automatic** prefers a complete current whole-match result, then meaningful imported evidence, then a completed scoped or partial analysis. Time and identity break ties. Selecting an entry explicitly preserves its gaps.[^analysis][^catalog]

# Which positions can the engine score?

[Stage 13](../suite/stage-13.md) uses an analytic match equity table beyond 25-away. GNUbg also supports longer matches. For PureTD, select individual games within the 25-away limit.[^analysis][^long]

At 1-ply NeonGammon scores every legal play. At 2–4 ply it searches the filter survivors and any forced or played board at full depth. NeonDojo removes shallower rows. Hints and live feedback request all legal plays at the chosen depth.[^behavior][^filter]

# Why did my saved job fail after the upgrade?

A job queued with NeonGammon 5.0.0 retains that version even when the [library](library.md) opens in NeonDojo 3.0. The worker marks the job failed when the saved profile is unsupported. Start a new analysis with the installed engine. The same restriction applies to unfinished [position rollouts](rollouts.md).[^saved][^job][^failure]

The library and batch position views translate this specific error into English or German. Other saved errors retain their own text. Check the actual message before assuming an upgrade caused a failure.[^translation][^libraryview][^batchview]

# How do I find a missing decision?

**Review errors** follows checker and cube errors in match order. A missed double and the checker play that follows have separate entries. Check the grade and player in move history. The **Loss timeline** shares the grade filter and has its own **Both**, **White** or **Black** selection. In **Cube**, turn off **Inaccuracies** to include choices better than **Questionable**.[^analysis]

The move list scrolls to the selected play. A missed double has no separate row, so look for its checker play. Opening a cube decision from **Review errors** limits the **Cube** list to that game. The one-game filter follows you to the next game. **All games in this analysis** stays selected if you choose it.[^analysis][^navigation]

After reopening a cube decision, **Back to the checker move** returns to the associated play. For a double that means the preceding play. For a skipped double it means the play on that turn. The **Checker** tab loads the candidates for that position.[^navigation][^release]

Switching the displayed analysis refreshes the move list. **Cancel** keeps completed games. **Displayed analysis → Delete analysis** permanently removes the saved result and leaves the match and source file intact.[^switch][^analysis]

# Read a disagreement

1. Confirm the [occurrence](positions.md), question, rules, source and [actual depth](../suite/depth.md). **Compare moves** aligns final boards, so notation differences can still describe the same move.[^analysis]
2. Check units. Equivalent Money Game (EMG) normalizes a single win to +1 at the current cube. Match Winning Chance (MWC) measures the chance of winning the match. A change from 55% to 54% costs one percentage point.[^analysis]
3. Distinguish a forced pass with zero loss from an unevaluated decision. For example, a recorded dead-cube double and response can leave a PureTD analysis partial and its [performance rating](../metrics/performance-rating.md) blank.[^analysis]

Use a separate [position rollout](rollouts.md) to investigate close choices while retaining the original evaluation.[^catalog][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Review filters, candidates, saved results and recovery](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/analysis.md) · `docs/reference/analysis.md`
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
[^release]: NeonDojo · [Release history and pending changes after NeonDojo 3.1.2](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/CHANGELOG.md#L7-L42) · `CHANGELOG.md`
[^navigation]: NeonDojo · [Move list selection, Cube scope and checker candidates on return](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/crates/neondojo-desktop/src/workspaces/analysis/tests.rs#L6910-L7283) · `crates/neondojo-desktop/src/workspaces/analysis/tests.rs`
