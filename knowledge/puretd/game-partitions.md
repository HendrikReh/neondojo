---
type: Reference
title: "Frozen game partitions and training coverage"
description: "Freeze game membership, exclude overlapping decisions and check what a distillation result can support."
tags: [puretd, training, validation, distillation]
generated: { by: "codex/gpt-6", at: "2026-12-30T17:07:53Z" }
status: stable
stale_after: "2027-04-01T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: contract
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/game-partitions-v1.md"
    title: "Version 1 grouping, identity and exclusion rules"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: freeze
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/suite_games.py#L10-L121"
    title: "Complete successors, partition order and development access"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: cases
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_suite_games.py#L30-L90"
    title: "Interchange fixture, forced passes and discarded roots"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: guide
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md#L195-L222"
    title: "Preparing a development bank and verifying coverage"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: banks
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L134-L256"
    title: "Derived rows, warm starts and frozen validation selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: distill
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/distill.py#L490-L535"
    title: "Preflight checks and matching resume evidence"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: audit
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L70-L122"
    title: "Coverage minima and counting rules"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: candidate
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L146-L161"
    title: "Candidate evidence, input digests and metrics"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: tests
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_bank_split.py#L49-L119"
    title: "Invalid bank reconstruction and recovery tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
---

In the PureTD source checkout after 0.1.8, `suite-games-v1` records which turns can contribute to training or validation. Freeze membership before labeling. A verified split establishes where the rows came from. Teacher provenance and the completeness of earlier exclusions require separate checks.[^contract][^guide]

# Which decisions survive?

1. In the [experiment plan](../playbooks/experiments.md), assign each source game, trajectory and related group to one partition. Keep derived examples with their parent turn. `tools.suite_games.freeze` checks those assignments and processes test, validation and training in that order.[^contract][^freeze]
2. Compare each root and every legal successor in both orientations. A forced pass has the root as its sole successor. An overlap with the historical catalogue or an earlier partition excludes the whole choice. Historical exclusions take precedence. Even discarded turns protect their raw identities against later partitions.[^contract][^freeze][^cases]
3. Record the canonical SHA-256 of the manifest in the run plan. Use `development_rows` only for retained training or validation turns. Test labels and grades stay outside the manifest.[^contract][^freeze]

# How do I check a position bank?

Supply the manifest, its independently recorded digest and the protected board IDs to both bank preparation and distillation. Keep the teacher mode and derivation kind consistent. Supply every expected row exactly once across all files. A positive validation fraction uses the frozen membership. Zero omits validation rows entirely.[^guide][^banks][^tests]

An exact distillation restart requires matching inputs and split evidence. A weights-only `--resume` needs the same verified manifest to retain verified status. An unverified warm start can provide diagnostics only. For self-play recovery see [Control Room](control-room.md#after-an-interruption).[^guide][^banks][^distill]

# What does the coverage check establish?

Freeze the thresholds before inspecting outcomes. A full plan requires positive minima for races, bearoffs, contact, bar positions and forced passes. Money models also need gammon and backgammon potential. Cubeful money adds centered and owned cubes and both Jacoby settings. Only positive-weight training rows contribute. Forced passes and Jacoby states count once per contributing parent turn.[^guide][^audit]

Recheck the checkpoint with `python -m tools.training_audit` using the original coverage plan and independent bank and split digests. The check requires a verified split, validation rows, finite validation loss and mean absolute error, and the original thresholds. A narrow plan supports only its stated scope. [Playing strength](../metrics/playing-strength.md) requires separate evaluation.[^candidate][^guide]

[PureTD](index.md) · [All topics](../index.md)

[^contract]: PureTD · [Version 1 grouping, identity and exclusion rules](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/game-partitions-v1.md) · `experiments/suite/game-partitions-v1.md`
[^freeze]: PureTD · [Complete successors, partition order and development access](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/suite_games.py#L10-L121) · `tools/suite_games.py`
[^cases]: PureTD · [Interchange fixture, forced passes and discarded roots](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_suite_games.py#L30-L90) · `tests/test_suite_games.py`
[^guide]: PureTD · [Preparing a development bank and verifying coverage](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/docs/training-guide.md#L195-L222) · `docs/training-guide.md`
[^banks]: PureTD · [Derived rows, warm starts and frozen validation selection](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/bank_split.py#L134-L256) · `tools/bank_split.py`
[^distill]: PureTD · [Preflight checks and matching resume evidence](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/distill.py#L490-L535) · `tools/distill.py`
[^audit]: PureTD · [Coverage minima and counting rules](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L70-L122) · `tools/training_audit.py`
[^candidate]: PureTD · [Candidate evidence, input digests and metrics](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tools/training_audit.py#L146-L161) · `tools/training_audit.py`
[^tests]: PureTD · [Invalid bank reconstruction and recovery tests](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/tests/test_bank_split.py#L49-L119) · `tests/test_bank_split.py`
