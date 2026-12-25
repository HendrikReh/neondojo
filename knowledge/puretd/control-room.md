---
type: Reference
title: "Training dashboard and resumable state"
description: "Identify the dashboard checkout, read evaluation intervals, check the Mac reservation and recover optimizer state."
tags: [puretd, dashboard, training, resume]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-03-25T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: dashboard
    resource: "https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/docs/dashboard.md"
    title: "Control Room pages, evaluation checks and reservation display"
    author: "human:HendrikReh"
    last_modified: "2026-12-23T14:31:06Z"
  - id: launch
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/training_dashboard.py"
    title: "Dashboard launcher"
    author: "human:HendrikReh"
    last_modified: "2026-12-06T14:00:45Z"
  - id: runner
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/dashboard/runner.py#L395"
    title: "Job manager and resume options"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T19:05:03Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: training
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md"
    title: "PureTD model families and training"
    author: "human:HendrikReh"
    last_modified: "2026-12-10T20:11:13Z"
  - id: ptrain
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023"
    title: "Prob5 trainer and resume state"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: batchtrain
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L442"
    title: "Batch trainer flags and constraints"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: v17
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26"
    title: "PureTD 0.1.7 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
  - id: server
    resource: "https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tools/dashboard/server.py"
    title: "Dashboard estimate and reservation endpoints"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T12:36:47Z"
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
---

The local Grandmaster Control Room shows active work, run history, model lineage and evaluation gates. Its launcher is `tools/training_dashboard.py`. The dashboard’s job manager constructs trainer commands and streams events. The [suite reservation](../playbooks/experiments.md) coordinates heavy work across repositories separately.[^dashboard][^launch][^runner][^register]

# Which checkout does the dashboard describe?

PureTD 0.1.8 added **About PureTD** in the sidebar. Use **Copy details** to record the version and build information. The `about` field of `/api/system` gets the version from the Rust workspace and the commit from local Git history. Without that history the commit can be blank. Compare it with the [desktop build revision](interfaces.md#which-version-am-i-running) before attributing results to the embedded engine.[^v18][^dashboard][^registry][^abouttest]

# What does the dashboard check?

PureTD 0.1.7 groups work under **Overview**, **Runs**, **Models**, **Roadmap**, **New run** and **System**. Read an evaluation from model A’s perspective. Positive favors A. Check the 95% interval, dice luck (`|pair_z| < 3`) and overlong games.[^dashboard][^v17]

**New run** checks input files and settings before confirmation. **Overview** and the summary show the reservation owner and run ID from `/api/reservation`. A heavy launch or resume repeats the warning. The dashboard can still start a job while someone else holds the Mac. Use the [suite queue](../playbooks/experiments.md) to reserve and release it.[^dashboard][^server][^register]

# After an interruption

Look for the regular `.pt` checkpoint beside its `.resume.pt` sidecar. For example, `foo.pt.resume.pt` can retain model weights, Adam moments and step, episode counts and learning-rate progress. An ordinary [exportable checkpoint](exports.md) alone lacks that continuation state.[^training][^ptrain]

The [trainer](training.md) supports `--auto-resume` with the same save path or `--resume-state` for an explicit sidecar. The dashboard exposes resume controls. Check the recorded owner and worker status before resuming shared work. A reservation can survive an interruption even after workers have exited.[^batchtrain][^runner][^register]

[PureTD](index.md) · [All topics](../index.md)

[^dashboard]: PureTD · [Control Room pages, evaluation checks and reservation display](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/docs/dashboard.md) · `docs/dashboard.md`
[^launch]: PureTD · [Dashboard launcher](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/training_dashboard.py) · `tools/training_dashboard.py`
[^runner]: PureTD · [Job manager and resume options](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/dashboard/runner.py#L395) · `tools/dashboard/runner.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac) · `experiments/suite/README.md`
[^training]: PureTD · [PureTD model families and training](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md) · `docs/training-guide.md`
[^ptrain]: PureTD · [Prob5 trainer and resume state](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023) · `train_prob5.py`
[^batchtrain]: PureTD · [Batch trainer flags and constraints](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L442) · `train_batch.py`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
[^server]: PureTD · [Dashboard estimate and reservation endpoints](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tools/dashboard/server.py) · `tools/dashboard/server.py`
[^v18]: PureTD · [PureTD 0.1.8 release changes](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/CHANGELOG.md#L9-L12) · `CHANGELOG.md`
[^registry]: PureTD · [About fields, Git metadata and system response](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tools/dashboard/registry.py#L1893-L2040) · `tools/dashboard/registry.py`
[^abouttest]: PureTD · [About metadata in Git checkouts and bare folders](https://github.com/HendrikReh/puretd/blob/5e4d5014ba672d94aabfea722fe0b217a409e03a/tests/test_training_dashboard.py#L110-L145) · `tests/test_training_dashboard.py`
