---
type: Reference
title: "Self-play targets and collection"
description: "Distinguish sampled training, exact dice expectations and cube-phase targets in the PureTD trainers."
tags: [puretd, training, td, mlx]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
---

The self-play loop collects positions and targets, updates a network on shuffled samples and uses the updated model for later rounds. On Apple Silicon the threaded collector can overlap CPU work with MLX training. The appropriate worker count depends on model size. [Model families](models.md) determine what each target represents.[^training][^collect]

# Which target changed?

`train_batch.py` covers double match point, cubeless money and cubeful money. `train_prob5.py` trains the separate five-output network. The default sampled backup follows one roll. `--oneply` computes the probability-weighted expectation over all 21 roll pairs for the checker target.[^training][^batchtrain][^ptrain]

Cube targets remain at native 0-ply unless explicitly configured. `--cube-plies 1` requires `--oneply` and cubeful money. The supported collector reuses dice expansion to compute cube decisions and targets. This flag alone says nothing about a deployed engine’s [analysis depth](../suite/depth.md).[^batchtrain][^training]

Use [run recovery](control-room.md) to identify resumable state and [strength evidence](../metrics/playing-strength.md) to judge a candidate.[^training][^gates]

[PureTD](index.md) · [All topics](../index.md)

[^training]: PureTD · [PureTD model families and training](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/training-guide.md) · `docs/training-guide.md`
[^collect]: PureTD · [CPU collection and worker selection](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/puretd/training/threaded_collect.py#L193) · `puretd/training/threaded_collect.py`
[^batchtrain]: PureTD · [Batch trainer flags and constraints](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L284) · `train_batch.py`
[^ptrain]: PureTD · [Prob5 trainer and resume state](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023) · `train_prob5.py`
[^gates]: PureTD · [Three evaluation tiers and deployment checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md) · `docs/evaluation-and-gates.md`
