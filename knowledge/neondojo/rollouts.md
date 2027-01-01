---
type: Reference
title: "Saved and local position rollouts"
description: "Start a rollout from Review, reopen saved trials and interpret uncertainty for a single decision."
tags: [neondojo, rollouts, checker, cube]
generated: { by: "codex/gpt-6", at: "2026-12-30T17:07:53Z" }
status: stable
stale_after: "2027-04-01T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: analysis
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/reference/analysis.md"
    title: "Analysis workspace, saved results, decision review and rollouts"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: catalog
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135"
    title: "Analysis catalog, import and rollout entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T08:01:09Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: limits
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json"
    title: "Trial counts and limits"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: worker
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/position_rollouts/worker.rs"
    title: "Rollout execution and uncertainty"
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
  - id: translation
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/i18n.rs"
    title: "Translation of the saved job error and English and German tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: view
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/analysis/rollouts/local.rs#L920-L937"
    title: "Local rollout job failure display"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T08:44:07Z"
  - id: guide
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/user-guide/analysis.md#L305-L323"
    title: "Starting and reopening checker and cube rollouts"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
  - id: badge
    resource: "https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/candidates.rs#L539-L568"
    title: "Checker rollout button and saved count"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T13:15:19Z"
---

A local rollout records extra evidence for one decision. [Displayed analysis](analysis.md), match PR and card grading remain independent. An imported XG **Rollout details** record comes from the original match file and retains its own settings, units and perspective.[^analysis][^catalog]

# Choose the question

In the source checkout after 3.1.2, start from **Review**. For a checker play open **All N moves** or **Engine data → Compare moves**. For a cube question select the cube decision and open **Engine data**.[^analysis][^guide]

| Question | Action and initial settings |
| --- | --- |
| Which checker play is better? | **Roll out selected moves** accepts two distinct legal plays, including omitted alternatives. The default is 1,296 full games per play at 2-ply.[^analysis] |
| Should the player double? | **Roll out cube decision** starts from a legal offer. The default is 360 trials with five half-moves of truncation and 1-ply play.[^analysis] |

For [Stage 13](../suite/stage-13.md) the limits are 20,736 checker trials per line and 1,296 cube trials. Neither rollout needs a bearoff database.[^behavior][^limits]

Check the money rules first. A MAT file with unspecified beaver rules can prevent a run. In checker comparisons, an approximate 95% interval spanning zero yields **Too close to call**. NeonDojo combines independent standard errors for [NeonGammon](../neongammon/rollouts.md) and uses paired trial differences for [PureTD](../puretd/rollouts.md).[^analysis][^worker]

# Where are the saved trials?

Use the **Rollout** badge or **Saved rollouts** at the same decision to return to a local run. **Rollout (N)** on the checker table shows the saved count. For an imported XG record choose **Rollout details** beside the move or cube decision.[^analysis][^guide][^badge]

# Can I resume an older rollout?

Finish a NeonGammon rollout saved by NeonDojo 2.12.0 in that version before upgrading, or start a new one in 3.0. The saved job requires NeonGammon 5.0.0. The local rollout view translates the [unsupported profile message](analysis.md#why-did-my-saved-job-fail-after-the-upgrade) when the worker reports that failure.[^saved][^job][^translation][^view]

[NeonDojo](index.md) · [All topics](../index.md)

[^analysis]: NeonDojo · [Analysis workspace, saved results, decision review and rollouts](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/reference/analysis.md) · `docs/reference/analysis.md`
[^catalog]: NeonDojo · [Analysis catalog, import and rollout entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/analysis.rs#L135) · `backend/src/facade/analysis.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^limits]: NeonDojo · [Trial counts and limits](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json) · `shared/configuration-options.json`
[^worker]: NeonDojo · [Rollout execution and uncertainty](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/position_rollouts/worker.rs) · `backend/src/position_rollouts/worker.rs`
[^saved]: NeonDojo · [NeonGammon work saved by earlier releases](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/CHANGELOG.md#L22-L25) · `CHANGELOG.md`
[^job]: NeonDojo · [Recognizing an unsupported NeonGammon profile in a job failure](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/backend/src/jobs.rs#L26-L45) · `backend/src/jobs.rs`
[^translation]: NeonDojo · [Translation of the saved job error and English and German tests](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/i18n.rs) · `crates/neondojo-desktop/src/i18n.rs`
[^view]: NeonDojo · [Local rollout job failure display](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/crates/neondojo-desktop/src/workspaces/analysis/rollouts/local.rs#L920-L937) · `crates/neondojo-desktop/src/workspaces/analysis/rollouts/local.rs`
[^guide]: NeonDojo · [Starting and reopening checker and cube rollouts](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/docs/user-guide/analysis.md#L305-L323) · `docs/user-guide/analysis.md`
[^badge]: NeonDojo · [Checker rollout button and saved count](https://github.com/HendrikReh/neondojo/blob/c770f7f272fcc3e946e141170d1378bd9f1de121/crates/neondojo-desktop/src/workspaces/analysis/candidates.rs#L539-L568) · `crates/neondojo-desktop/src/workspaces/analysis/candidates.rs`
