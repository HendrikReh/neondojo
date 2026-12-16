---
type: Reference
title: "Training dashboard and resumable state"
description: "Distinguish the model file from the optimizer state needed to resume a PureTD run."
tags: [puretd, dashboard, training, resume]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: dashboard
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/dashboard.md"
    title: "Grandmaster Control Room guide"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T19:05:03Z"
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
---

The local Grandmaster Control Room shows active work, run history, model lineage and evaluation gates. Its launcher is `tools/training_dashboard.py`. The dashboard’s job manager constructs trainer commands and streams events. The [suite reservation](../playbooks/experiments.md) coordinates heavy work across repositories separately.[^dashboard][^launch][^runner][^register]

# After an interruption

Look for the regular `.pt` checkpoint beside its `.resume.pt` sidecar. For example, `foo.pt.resume.pt` can retain model weights, Adam moments and step, episode counts and learning-rate progress. An ordinary [exportable checkpoint](exports.md) alone lacks that continuation state.[^training][^ptrain]

The [trainer](training.md) supports `--auto-resume` with the same save path or `--resume-state` for an explicit sidecar. The dashboard exposes resume controls. Check the recorded owner and worker status before resuming shared work. A reservation can survive an interruption even after workers have exited.[^batchtrain][^runner][^register]

[PureTD](index.md) · [All topics](../index.md)

[^dashboard]: PureTD · [Grandmaster Control Room guide](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/dashboard.md) · `docs/dashboard.md`
[^launch]: PureTD · [Dashboard launcher](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/training_dashboard.py) · `tools/training_dashboard.py`
[^runner]: PureTD · [Job manager and resume options](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/dashboard/runner.py#L395) · `tools/dashboard/runner.py`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac) · `experiments/suite/README.md`
[^training]: PureTD · [PureTD model families and training](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md) · `docs/training-guide.md`
[^ptrain]: PureTD · [Prob5 trainer and resume state](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023) · `train_prob5.py`
[^batchtrain]: PureTD · [Batch trainer flags and constraints](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L442) · `train_batch.py`
