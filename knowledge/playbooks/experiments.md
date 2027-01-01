---
type: Playbook
title: "Coordinate a suite experiment"
description: "Reserve the shared Mac, check queued launches and freeze whole games before labeling."
tags: [suite, puretd, neongammon, neondojo, training, experiments]
generated: { by: "codex/gpt-6", at: "2026-12-31T17:01:57Z" }
status: stable
stale_after: "2027-01-31T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/experiments/suite/README.md"
    title: "NeonGammonSuite experiment register and Mac reservation procedure"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: queue
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_queue.py"
    title: "Reservation commands and atomic launch check"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: capacity
    resource: "https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/AGENTS.md#L68-L76"
    title: "Suite reservations and shared NeonJudge capacity"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T22:19:31Z"
  - id: history
    resource: "https://github.com/HendrikReh/puretd/blob/ba0708785eeb7c0bf6b3356be0d7b64a129c4a41/experiments/suite/README.md#L209-L215"
    title: "Historical exclusions and archived NeonDojo tooling"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:21:05Z"
  - id: archive
    resource: "https://github.com/HendrikReh/neondojo/blob/3ac2c3c6c7455d2fb930cb409215c8b2ce8539f0/tools/neongammon/stage124_prepare.py#L51-L84"
    title: "Stage 12.4 inherited identities and archive digests"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T05:33:40Z"
  - id: reservation
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/dashboard.md#reserve-the-shared-mac"
    title: "Heavy launches, chains, resumes and automatic evaluations"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: partitions
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/README.md#L5-L9"
    title: "Game partition requirement before label generation"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: contract
    resource: "https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/game-partitions-v1.md"
    title: "Whole-game assignments and exclusion order"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:21:29Z"
  - id: gate
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1469-L1496"
    title: "Reservation check at worker launch"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: handoff
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_training_dashboard.py#L1907-L2055"
    title: "Heavy starts, plan changes and queue handoff"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: chain
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1577-L1629"
    title: "One preflight check for the entire chain"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
  - id: automatic
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L2159-L2200"
    title: "Parent reservation passed to automatic evaluation"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T18:43:56Z"
---

Use the current PureTD `experiments/suite/README.md` to choose work. The [desktop build pin](desktop-setup.md) can predate the queue tool. Its SQLite reservation is shared across worktrees under one Mac account. The tool records ownership and evidence. Workers run separately.[^register][^queue]

# Before launch

1. Set `SUITE_PURETD` to the current PureTD checkout. Run `python3 "$SUITE_PURETD/tools/suite_queue.py" status`. Check prior reports, [Control Room](../puretd/control-room.md), XG and running processes for work outside the queue.[^queue][^register]
2. Record one owner and run ID, a budget and stopping rule, baselines, hashes, seeds, referee, depths, units and frozen splits. Separate whole games. Exclude protected roots and every legal successor in both orientations. Reserve private cases for regression. Freeze policy and exports before opening the final test.[^register]
3. Use `reserve` with the run ID, `--owner` and `--plan` before starting a heavy job. Only one runs at a time. Reserve latency separately on an idle Mac.[^queue][^register]

Include heavy NeonJudge evaluations when checking for competing work. They share the Mac’s local oMLX and GPU capacity.[^capacity]

In the PureTD checkout after 0.1.8, the [Control Room](../puretd/control-room.md#what-does-the-dashboard-check) checks the active owner, suite run ID and plan digest before starting each heavy worker. The queue stays locked through process creation. You still run `reserve` and `finish` yourself. Keep the plan unchanged and available until all workers have stopped.[^reservation][^queue][^gate]

For a chain with any heavy step, submit one reservation for the whole chain. The dashboard checks it before the first step, even if that step is light. Automatic evaluations inherit the parent’s reservation. A queued job keeps its original reservation if the parent resumes under a new one. If the check fails at launch, dependent steps are cancelled. Resubmit them under the correct reservation.[^reservation][^chain][^handoff][^automatic]

# What must be frozen before labeling?

The updated PureTD register calls for a [version 1 game manifest](../puretd/game-partitions.md). Assign whole games and related trajectories before generating any labels. Record the canonical manifest digest in the run plan and keep the historical catalogue and raw identities, including discarded turns. A bank without game identities supports diagnostics only.[^partitions][^contract]

# Where are the earlier exclusions?

For games and specialists through Stage 12.3, the register points to NeonDojo **v2.12.0** for the Stage 12.4 preparation script. Its reservation step checks earlier inputs, adds archived boards and their move results to the blocked identities, then records the count and digest of `reserved/blocked.bin` in `reserved/history.json`. Check the inherited exclusions before adding games.[^history][^archive]

# Report the result

Absolute raw [checker PR](../metrics/checker-benchmark.md) is half the mean loss in mEq with every legal choice graded. For paired differences use common dice, count agreements as zero and disclose missing pairs. Report 95% intervals by game or independent specialist root.[^register]

After workers stop, use `finish` with the same run ID and owner, a report and `stop`, `continue` or `propose` as the decision. Include interrupted and negative runs. Record reviewed outcomes in the register. A passing [screen](../metrics/playing-strength.md) advances evaluation only.[^queue][^register]

[Playbooks](index.md) · [All topics](../index.md)

[^register]: PureTD · [NeonGammonSuite experiment register and Mac reservation procedure](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/experiments/suite/README.md) · `experiments/suite/README.md`
[^queue]: PureTD · [Reservation commands and atomic launch check](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/suite_queue.py) · `tools/suite_queue.py`
[^capacity]: NeonDojo · [Suite reservations and shared NeonJudge capacity](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/AGENTS.md#L68-L76) · `AGENTS.md`
[^history]: PureTD · [Historical exclusions and archived NeonDojo tooling](https://github.com/HendrikReh/puretd/blob/ba0708785eeb7c0bf6b3356be0d7b64a129c4a41/experiments/suite/README.md#L209-L215) · `experiments/suite/README.md`
[^archive]: NeonDojo · [Stage 12.4 inherited identities and archive digests](https://github.com/HendrikReh/neondojo/blob/3ac2c3c6c7455d2fb930cb409215c8b2ce8539f0/tools/neongammon/stage124_prepare.py#L51-L84) · `tools/neongammon/stage124_prepare.py`
[^reservation]: PureTD · [Heavy launches, chains, resumes and automatic evaluations](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/dashboard.md#reserve-the-shared-mac) · `docs/dashboard.md`
[^partitions]: PureTD · [Game partition requirement before label generation](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/README.md#L5-L9) · `experiments/suite/README.md`
[^contract]: PureTD · [Whole-game assignments and exclusion order](https://github.com/HendrikReh/puretd/blob/d495f5059a79676477e74afbd2b84a0797b90ab1/experiments/suite/game-partitions-v1.md) · `experiments/suite/game-partitions-v1.md`
[^gate]: PureTD · [Reservation check at worker launch](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1469-L1496) · `tools/dashboard/runner.py`
[^handoff]: PureTD · [Heavy starts, plan changes and queue handoff](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_training_dashboard.py#L1907-L2055) · `tests/test_training_dashboard.py`
[^chain]: PureTD · [One preflight check for the entire chain](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L1577-L1629) · `tools/dashboard/runner.py`
[^automatic]: PureTD · [Parent reservation passed to automatic evaluation](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/dashboard/runner.py#L2159-L2200) · `tools/dashboard/runner.py`
