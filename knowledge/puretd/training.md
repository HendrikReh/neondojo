---
type: Reference
title: "Self-play targets and collection"
description: "Distinguish self-play targets, targeted Prob5 samples and the evidence available from collected games."
tags: [puretd, training, td, mlx]
generated: { by: "codex/gpt-6", at: "2026-12-30T17:07:53Z" }
status: stable
stale_after: "2027-04-01T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: training
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md"
    title: "Self-play training, checkpoints and position collection"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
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
  - id: collectors
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L15-L23"
    title: "Game offsets and shared trajectory IDs"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: groups
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L220-L256"
    title: "Frozen, grouped and legacy validation membership"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: positions
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/collect_positions.py#L518-L529"
    title: "Position bank game index"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: siblings
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/collect_siblings.py#L372-L385"
    title: "Sibling bank game index"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: paired
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/suite_fit_train.py#L70-L81"
    title: "Paired training input checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: targets
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L15-L47"
    title: "Nested probabilities, mover perspective and effective weights"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
---

The self-play loop collects positions and targets, updates a network on shuffled samples and uses the updated model for later rounds. On Apple Silicon the threaded collector can overlap CPU work with MLX training. The appropriate worker count depends on model size. [Model families](models.md) determine what each target represents.[^training][^collect]

# Which target changed?

`train_batch.py` covers double match point, cubeless money and cubeful money. `train_prob5.py` trains the separate five-output network. The default sampled backup follows one roll. `--oneply` computes the probability-weighted expectation over all 21 roll pairs for the checker target.[^training][^batchtrain][^ptrain]

Cube targets remain at native 0-ply unless explicitly configured. `--cube-plies 1` requires `--oneply` and cubeful money. The supported collector reuses dice expansion to compute cube decisions and targets. This flag alone says nothing about a deployed engine’s [analysis depth](../suite/depth.md).[^batchtrain][^training]

Use [run recovery](control-room.md) to identify resumable state and [strength evidence](../metrics/playing-strength.md) to judge a candidate.[^training][^gates]

# Can I use a collected bank for validation?

In the PureTD source checkout after 0.1.8, the position and sibling collectors record game boundaries, including empty intervals for discarded games. Identical encoded trajectories share an ID across files. The native position collector now schedules one game per task, so an older seed can produce different games.[^training][^positions][^siblings][^collectors]

For indexed banks, the development split groups games across files and removes training rows whose board appears in validation in either orientation, regardless of cube context. This cannot exclude unseen legal alternatives. Legacy banks without game identities yield diagnostics only and cannot be mixed with indexed banks. Use [frozen game partitions](game-partitions.md) for independent split evidence.[^training][^groups]

The paired suite trainer checks finite encodings, nested Prob5 probabilities, agreement with mover equity and weights for each arm before fitting. These checks describe the updated trainer. For past Contact outcomes use the individual [study records](../suite/contact-study.md).[^paired][^targets]

# How does the label bank select difficult positions?

PureTD 0.1.7 adds targeted Prob5 sampling to `label_bank`. Use `--trapped-contact` for blockades after 12 plies with two close choices to roll out, `--extreme-contact` for a gap of at least 140 pips stratified by side and bar, or `--pre-bearoff` for deficits of 170–199 and 200 or more pips. These options define sampling pools. Check the [study record](../suite/contact-study.md) for the actual training and evaluation decisions.[^mining][^v17]

[PureTD](index.md) · [All topics](../index.md)

[^training]: PureTD · [Self-play training, checkpoints and position collection](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md) · `docs/training-guide.md`
[^collect]: PureTD · [CPU collection and worker selection](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/puretd/training/threaded_collect.py#L193) · `puretd/training/threaded_collect.py`
[^batchtrain]: PureTD · [Batch trainer flags and constraints](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_batch.py#L284) · `train_batch.py`
[^ptrain]: PureTD · [Prob5 trainer and resume state](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/train_prob5.py#L2023) · `train_prob5.py`
[^gates]: PureTD · [Three evaluation tiers and deployment checks](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/evaluation-and-gates.md) · `docs/evaluation-and-gates.md`
[^mining]: PureTD · [Targeted Prob5 sampling options](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/rust/puretd-search/examples/label_bank.rs#L340-L342) · `rust/puretd-search/examples/label_bank.rs`
[^v17]: PureTD · [PureTD 0.1.7 release changes](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/CHANGELOG.md#L9-L26) · `CHANGELOG.md`
[^collectors]: PureTD · [Game offsets and shared trajectory IDs](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L15-L23) · `tools/bank_split.py`
[^groups]: PureTD · [Frozen, grouped and legacy validation membership](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L220-L256) · `tools/bank_split.py`
[^positions]: PureTD · [Position bank game index](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/collect_positions.py#L518-L529) · `tools/collect_positions.py`
[^siblings]: PureTD · [Sibling bank game index](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/collect_siblings.py#L372-L385) · `tools/collect_siblings.py`
[^paired]: PureTD · [Paired training input checks](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/suite_fit_train.py#L70-L81) · `tools/suite_fit_train.py`
[^targets]: PureTD · [Nested probabilities, mover perspective and effective weights](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L15-L47) · `tools/training_audit.py`
