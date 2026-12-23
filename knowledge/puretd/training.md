---
type: Reference
title: "Self-play targets and collection"
description: "Identify targeted Prob5 samples and distinguish training targets across PureTD trainers."
tags: [puretd, training, td, mlx]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: training
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md"
    title: "PureTD model families and training"
    author: "human:HendrikReh"
    last_modified: "2026-12-10T20:11:13Z"
  - id: collect
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/puretd/training/threaded_collect.py#L193"
    title: "CPU collection and worker selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: batchtrain
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L284"
    title: "Batch trainer flags and constraints"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:26:03Z"
  - id: ptrain
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023"
    title: "Prob5 trainer and resume state"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T15:44:07Z"
  - id: gates
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md"
    title: "Three evaluation tiers and deployment checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-09T16:28:45Z"
  - id: mining
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/rust/puretd-search/examples/label_bank.rs#L340-L342"
    title: "Targeted Prob5 sampling options"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:54:22Z"
  - id: v17
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26"
    title: "PureTD 0.1.7 release changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T15:00:14Z"
---

The self-play loop collects positions and targets, updates a network on shuffled samples and uses the updated model for later rounds. On Apple Silicon the threaded collector can overlap CPU work with MLX training. The appropriate worker count depends on model size. [Model families](models.md) determine what each target represents.[^training][^collect]

# Which target changed?

`train_batch.py` covers double match point, cubeless money and cubeful money. `train_prob5.py` trains the separate five-output network. The default sampled backup follows one roll. `--oneply` computes the probability-weighted expectation over all 21 roll pairs for the checker target.[^training][^batchtrain][^ptrain]

Cube targets remain at native 0-ply unless explicitly configured. `--cube-plies 1` requires `--oneply` and cubeful money. The supported collector reuses dice expansion to compute cube decisions and targets. This flag alone says nothing about a deployed engine’s [analysis depth](../suite/depth.md).[^batchtrain][^training]

Use [run recovery](control-room.md) to identify resumable state and [strength evidence](../metrics/playing-strength.md) to judge a candidate.[^training][^gates]

# How does the label bank select difficult positions?

PureTD 0.1.7 adds targeted Prob5 sampling to `label_bank`. Use `--trapped-contact` for blockades after 12 plies with two close choices to roll out, `--extreme-contact` for a gap of at least 140 pips stratified by side and bar, or `--pre-bearoff` for deficits of 170–199 and 200 or more pips. These options define sampling pools. Check the [study record](../suite/contact-study.md) for the actual training and evaluation decisions.[^mining][^v17]

[PureTD](index.md) · [All topics](../index.md)

[^training]: PureTD · [PureTD model families and training](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md) · `docs/training-guide.md`
[^collect]: PureTD · [CPU collection and worker selection](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/puretd/training/threaded_collect.py#L193) · `puretd/training/threaded_collect.py`
[^batchtrain]: PureTD · [Batch trainer flags and constraints](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L284) · `train_batch.py`
[^ptrain]: PureTD · [Prob5 trainer and resume state](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023) · `train_prob5.py`
[^gates]: PureTD · [Three evaluation tiers and deployment checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md) · `docs/evaluation-and-gates.md`
[^mining]: PureTD · [Targeted Prob5 sampling options](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/rust/puretd-search/examples/label_bank.rs#L340-L342) · `rust/puretd-search/examples/label_bank.rs`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
