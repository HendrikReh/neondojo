---
type: Reference
title: "Training dashboard and resumable state"
description: "Open a local session, confirm a heavy job’s reservation and recover a paused training run."
tags: [puretd, dashboard, training, resume]
generated: { by: "codex/gpt-6", at: "2026-12-31T17:01:57Z" }
status: stable
stale_after: "2027-04-01T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: dashboard
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/dashboard.md"
    title: "Control Room access, job files and shared Mac reservations"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: launch
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/training_dashboard.py"
    title: "Loopback launcher and private browser link"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:09:07Z"
  - id: runner
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L468-L562"
    title: "Training commands and recovery settings"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register and Mac reservation procedure"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: training
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md#L152-L172"
    title: "Saving, continuing and reproducing a self-play run"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: ptrain
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/train_prob5.py#L2022-L2090"
    title: "Prob5 model, optimizer and progress in the recovery file"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: batchtrain
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/train_batch.py#L680-L728"
    title: "Batch interruption and recovery file cleanup"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: v17
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26"
    title: "PureTD 0.1.7 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
  - id: server
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/server.py#L260-L275"
    title: "Health, system and reservation endpoints"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: v18
    resource: "https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/CHANGELOG.md#L9-L12"
    title: "PureTD 0.1.8 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T21:22:51Z"
  - id: registry
    resource: "https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tools/dashboard/registry.py#L1893-L2040"
    title: "About fields, Git metadata and system response"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T14:31:06Z"
  - id: abouttest
    resource: "https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tests/test_training_dashboard.py#L110-L145"
    title: "About metadata in Git checkouts and bare folders"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T14:31:06Z"
  - id: restore
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/puretd/training/resume.py#L50-L165"
    title: "Saved arguments, round progress and destination checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:00:02Z"
  - id: checks
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_training_dashboard.py#L2014-L2100"
    title: "Saved architecture, conflicting hidden sizes and DMP mode"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:00:02Z"
  - id: session
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/session.py#L18-L77"
    title: "Session credentials and public health endpoint"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:09:07Z"
  - id: paths
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/paths.py#L7-L44"
    title: "Input and output locations and link checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:09:07Z"
  - id: heavy
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L47-L63"
    title: "CPU and GPU intensive job types"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: requirements
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L883-L897"
    title: "Automatic evaluation and reservation requirement"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: display
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/static/app.js#L231-L379"
    title: "Owner confirmation, displayed digest and submitted reservation"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: guard
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_queue.py#L44-L82"
    title: "Active reservation, plan file and lock through process creation"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: gate
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1469-L1496"
    title: "Reservation check at worker launch"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: errors
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1037-L1051"
    title: "HTTP reservation failure codes"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: handoff
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_training_dashboard.py#L1907-L2055"
    title: "Heavy starts, plan changes and queue handoff"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: probe
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_fit.py#L90-L110"
    title: "Dashboard activity and external process checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:09:07Z"
  - id: resume
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1946-L1990"
    title: "Fresh reservation on resume"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
---

The local Grandmaster Control Room shows active work, run history, model lineage and evaluation gates. In the PureTD source checkout after 0.1.8, the browser session controls access to the dashboard. Heavy jobs also require a [suite reservation](../playbooks/experiments.md).[^dashboard][^register][^gate]

# How do I open the Control Room?

Run `.venv/bin/python tools/training_dashboard.py --open` from PureTD. Without `--open`, use the private link printed in an interactive terminal. Keep it out of logs and screenshots. After a restart, open the new link once. A bookmark alone cannot start a fresh session.[^launch][^dashboard][^session]

For dashboard jobs, read checkpoints from `best_models/`, `models/` or `working_models/`. Save new checkpoints and position banks under `working_models/` and BGNV exports under `local-exports/`. Keep recovery files beside their outputs. The dashboard rejects symbolic links. Resume older runs stored elsewhere from the command line.[^paths][^dashboard]

# Which checkout does the dashboard describe?

PureTD 0.1.8 added **About PureTD** in the sidebar. Use **Copy details** to record the version and build information. The `about` field of `/api/system` gets the version from the Rust workspace and the commit from local Git history. Without that history the commit can be blank. Compare it with the [desktop build revision](interfaces.md#which-version-am-i-running) before attributing results to the embedded engine.[^v18][^dashboard][^registry][^abouttest]

# What does the dashboard check?

PureTD 0.1.7 groups work under **Overview**, **Runs**, **Models**, **Roadmap**, **New run** and **System**. Read an evaluation from model A’s perspective. Positive favors A. Check the 95% interval, dice luck (`|pair_z| < 3`) and overlong games.[^dashboard][^v17]

**New run** checks the inputs and settings before confirmation. Training, distillation, collecting or labeling positions, model comparisons and jobs with automatic checkpoint evaluation require a reservation. You can still estimate settings or pause a worker while the queue is unavailable.[^dashboard][^heavy][^requirements]

Check **Overview** or **Summary** for the owner, suite run ID and first 12 characters of the plan digest. Enter the owner when prompted. Keep the original plan in place. The dashboard checks it again at launch, including when a job leaves the queue.[^dashboard][^display][^gate][^guard]

An API client supplies `reservation` with exactly `run_id`, `owner` and the full `plan_sha256`. Use the suite run ID here. Each dashboard job has its own ID. For reservation failures, HTTP 409 means the reservation is missing or mismatched, or the plan changed. HTTP 503 means the queue or plan could not be verified. Check the original plan and the current reservation before retrying.[^dashboard][^guard][^errors][^handoff]

For a read-only activity check, `GET /api/health` exposes `ok`, `version` and `busy` without a login. The [experiment workflow](../playbooks/experiments.md#before-launch) also checks for work outside the dashboard.[^session][^server][^probe]

# After an interruption

For self-play in the PureTD source checkout after 0.1.8, use `--save` and let **Save and pause** or **Ctrl+C** finish the round. Wait for the interruption message. The trainer writes a regular [weights checkpoint](exports.md) and a separate recovery file such as `run.pt.resume.pt`. The latter retains the model, optimizer and schedule. The default 15-minute autosave check happens at round boundaries, so a long round can delay it.[^training][^ptrain][^batchtrain]

Use the original [trainer](training.md) with `--resume-state` and that file. With the same save destination, `--auto-resume` starts a fresh run if it finds no recovery file. When resuming a heavy job in the dashboard, confirm the active reservation again. The dashboard discards the saved reservation for that restart.[^training][^runner][^resume][^register]

The saved episode budget, round size, objective, optimizer and learning-rate schedule govern the restart. Conflicting explicit options fail before collection. For a new schedule use `--resume` with the weights checkpoint and a new output path. For a legacy recovery file, repeat missing nondefault settings. Ambiguous progress can prevent recovery.[^training][^restore][^checks]

Continuation finishes the remaining episodes, including a short final round. The trainer removes the recovery file after saving the completed model. Version 1 omits self-play random streams, replay history and online weight averaging state, so final weights can differ from an uninterrupted run.[^training][^batchtrain]

[PureTD](index.md) · [All topics](../index.md)

[^dashboard]: PureTD · [Control Room access, job files and shared Mac reservations](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/dashboard.md) · `docs/dashboard.md`
[^launch]: PureTD · [Loopback launcher and private browser link](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/training_dashboard.py) · `tools/training_dashboard.py`
[^runner]: PureTD · [Training commands and recovery settings](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L468-L562) · `tools/dashboard/runner.py`
[^register]: PureTD · [NeonGammonSuite experiment register and Mac reservation procedure](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/experiments/suite/README.md) · `experiments/suite/README.md`
[^training]: PureTD · [Saving, continuing and reproducing a self-play run](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md#L152-L172) · `docs/training-guide.md`
[^ptrain]: PureTD · [Prob5 model, optimizer and progress in the recovery file](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/train_prob5.py#L2022-L2090) · `train_prob5.py`
[^batchtrain]: PureTD · [Batch interruption and recovery file cleanup](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/train_batch.py#L680-L728) · `train_batch.py`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
[^server]: PureTD · [Health, system and reservation endpoints](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/server.py#L260-L275) · `tools/dashboard/server.py`
[^v18]: PureTD · [PureTD 0.1.8 release changes](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/CHANGELOG.md#L9-L12) · `CHANGELOG.md`
[^registry]: PureTD · [About fields, Git metadata and system response](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tools/dashboard/registry.py#L1893-L2040) · `tools/dashboard/registry.py`
[^abouttest]: PureTD · [About metadata in Git checkouts and bare folders](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tests/test_training_dashboard.py#L110-L145) · `tests/test_training_dashboard.py`
[^restore]: PureTD · [Saved arguments, round progress and destination checks](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/puretd/training/resume.py#L50-L165) · `puretd/training/resume.py`
[^checks]: PureTD · [Saved architecture, conflicting hidden sizes and DMP mode](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_training_dashboard.py#L2014-L2100) · `tests/test_training_dashboard.py`
[^session]: PureTD · [Session credentials and public health endpoint](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/session.py#L18-L77) · `tools/dashboard/session.py`
[^paths]: PureTD · [Input and output locations and link checks](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/paths.py#L7-L44) · `tools/dashboard/paths.py`
[^heavy]: PureTD · [CPU and GPU intensive job types](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L47-L63) · `tools/dashboard/runner.py`
[^requirements]: PureTD · [Automatic evaluation and reservation requirement](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L883-L897) · `tools/dashboard/runner.py`
[^display]: PureTD · [Owner confirmation, displayed digest and submitted reservation](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/static/app.js#L231-L379) · `tools/dashboard/static/app.js`
[^guard]: PureTD · [Active reservation, plan file and lock through process creation](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_queue.py#L44-L82) · `tools/suite_queue.py`
[^gate]: PureTD · [Reservation check at worker launch](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1469-L1496) · `tools/dashboard/runner.py`
[^errors]: PureTD · [HTTP reservation failure codes](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1037-L1051) · `tools/dashboard/runner.py`
[^handoff]: PureTD · [Heavy starts, plan changes and queue handoff](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_training_dashboard.py#L1907-L2055) · `tests/test_training_dashboard.py`
[^probe]: PureTD · [Dashboard activity and external process checks](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_fit.py#L90-L110) · `tools/suite_fit.py`
[^resume]: PureTD · [Fresh reservation on resume](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1946-L1990) · `tools/dashboard/runner.py`
