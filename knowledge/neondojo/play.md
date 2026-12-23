---
type: Reference
title: "Live feedback and rating eligibility"
description: "Check PureTD feedback depth, Stage 13 opponent choices and rating eligibility."
tags: [neondojo, playing, coach, tutor, ratings]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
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
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: presets
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#five-point-preset-pr-benchmark"
    title: "Stage 13 five-point calibration"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: resume
    resource: "https://github.com/HendrikReh/neondojo/blob/294ba3663b176192df086a04a325c5b38b870d3e/CHANGELOG.md#L25"
    title: "No resume of NeonGammon work saved by 2.12.0"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:25:32Z"
  - id: feedback
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/puretd.rs"
    title: "Screened analysis and full-depth live feedback in money and match play"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T13:12:35Z"
---

A play session tracks actions, hints, feedback settings and history. Feedback analysis depth is independent of the opponent’s playing strength. **Coach** is the initial default and uses the configured Error threshold. **Tutor** can interrupt a decision, offer a retry and preserve the original choice.[^play][^sessions]

# How does NeonGammon choose a move?

**2-ply + Top-2 (10 mEq)** rescores the leading two checker plays at 3-ply in contact when their gap is at most 0.010 equity. Races, wider gaps and cube decisions stay at 2-ply. Choose this option separately from difficulty presets.[^behavior]

Beginner, Casual and Intermediate sample 1-ply alternatives. New Full Strength games use 3-ply checker and 2-ply cube decisions.[^behavior] NeonDojo 3.0.0 cannot resume unfinished NeonGammon matches saved by 2.12.0 or earlier. Finish them in 2.12.0 before upgrading, or start them again.[^resume]

Across 240 simulated five-point matches with Stage 13 at 3-ply as reference, estimated PR and 95% bootstrap intervals were 25.80 (23.45–28.12) for Beginner, 15.90 (14.46–17.29) for Casual, 7.57 (6.66–8.57) for Intermediate and 0.26 (0.04–0.62) for Full Strength. These estimates apply to that match length.[^presets]

# Why can live feedback differ from a saved analysis?

For PureTD 3-ply checker feedback, NeonDojo evaluates every legal play at the requested depth in both money and match play. This includes the human move even when screening would discard it. Ordinary analysis can screen candidates first. Check each move’s actual depth before comparing losses.[^feedback]

# Follow a match into the player profile

**Training** shows detailed numbers. **Competition** conceals live assistance and analysis. A bot match contributes to ratings only when completed in unassisted Competition. Returning to Competition after using a learning aid leaves that match ineligible. A learning review can still show the first attempts on positions actually reached.[^play][^library]

The human side has platform `neondojo`. A real profile groups aliases by platform and name. A virtual profile groups member profiles. When investigating a missing [performance rating](../metrics/performance-rating.md), check the rated sides in `player_match_sides` as well as [analysis coverage](analysis.md). A visible recording alone establishes neither condition.[^scope][^library][^analysis]

[NeonDojo](index.md) · [All topics](../index.md)

[^play]: NeonDojo · [Playing modes and feedback](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/playing.md#playing-feedback-modes) · `docs/reference/playing.md`
[^sessions]: NeonDojo · [Live session actions and history](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/play.rs#L84) · `backend/src/facade/play.rs`
[^library]: NeonDojo · [Match library, positions and player profiles](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/library.md#player-database) · `docs/reference/library.md`
[^scope]: NeonDojo · [Rated sides and profile membership](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/player_scope/sqlite.rs) · `backend/src/player_scope/sqlite.rs`
[^analysis]: NeonDojo · [Analysis scope, source selection and evidence](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^presets]: NeonDojo · [Stage 13 five-point calibration](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#five-point-preset-pr-benchmark) · `docs/neongammon-native.md`
[^resume]: NeonDojo · [No resume of NeonGammon work saved by 2.12.0](https://github.com/HendrikReh/neondojo/blob/294ba3663b176192df086a04a325c5b38b870d3e/CHANGELOG.md#L25) · `CHANGELOG.md`
[^feedback]: NeonDojo · [Screened analysis and full-depth live feedback in money and match play](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/puretd.rs) · `backend/src/engines/puretd.rs`
