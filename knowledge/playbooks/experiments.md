---
type: Playbook
title: "Coordinate a suite experiment"
description: "Reserve the shared Mac, interpret dashboard warnings and trace historical exclusions."
tags: [suite, puretd, neongammon, neondojo, training, experiments]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-01-22T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: queue
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/suite_queue.py#L79"
    title: "Shared Mac reservation commands"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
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
    resource: "https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/docs/dashboard.md#L86-L96"
    title: "New run checks and shared Mac warnings"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T12:36:47Z"
---

Use the current PureTD `experiments/suite/README.md` to choose work. The [desktop build pin](desktop-setup.md) can predate the queue tool. Its SQLite reservation is shared across worktrees under one Mac account. The tool records ownership and evidence. Workers run separately.[^register][^queue]

# Before launch

1. Set `SUITE_PURETD` to the current PureTD checkout. Run `python3 "$SUITE_PURETD/tools/suite_queue.py" status`. Check prior reports, [Control Room](../puretd/control-room.md), XG and running processes for work outside the queue.[^queue][^register]
2. Record one owner and run ID, a budget and stopping rule, baselines, hashes, seeds, referee, depths, units and frozen splits. Separate whole games. Exclude protected roots and every legal successor in both orientations. Reserve private cases for regression. Freeze policy and exports before opening the final test.[^register]
3. Use `reserve` with the run ID, `--owner` and `--plan` before starting a heavy job. Only one runs at a time. Reserve latency separately on an idle Mac.[^queue][^register]

Include heavy NeonJudge evaluations when checking for competing work. They share the Mac’s local oMLX and GPU capacity.[^capacity]

The [Control Room](../puretd/control-room.md#what-does-the-dashboard-check) displays the owner and run ID on Overview, in the New run summary and during confirmation of a heavy start or resume. This warning is advisory. Use the queue to obtain the reservation before starting and to release it after workers stop.[^reservation][^queue]

# Where are the earlier exclusions?

For games and specialists through Stage 12.3, the register points to NeonDojo **v2.12.0** for the Stage 12.4 preparation script. Its reservation step checks earlier inputs, adds archived boards and their move results to the blocked identities, then records the count and digest of `reserved/blocked.bin` in `reserved/history.json`. Check the inherited exclusions before adding games.[^history][^archive]

# Report the result

Absolute raw [checker PR](../metrics/checker-benchmark.md) is half the mean loss in mEq with every legal choice graded. For paired differences use common dice, count agreements as zero and disclose missing pairs. Report 95% intervals by game or independent specialist root.[^register]

After workers stop, use `finish` with the same run ID and owner, a report and `stop`, `continue` or `propose` as the decision. Include interrupted and negative runs. Record reviewed outcomes in the register. A passing [screen](../metrics/playing-strength.md) advances evaluation only.[^queue][^register]

[Playbooks](index.md) · [All topics](../index.md)

[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac) · `experiments/suite/README.md`
[^queue]: PureTD · [Shared Mac reservation commands](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/suite_queue.py#L79) · `tools/suite_queue.py`
[^capacity]: NeonDojo · [Suite reservations and shared NeonJudge capacity](https://github.com/HendrikReh/neondojo/blob/cd4502dcd8ce2a966429008b596153c7f5e658a6/AGENTS.md#L68-L76) · `AGENTS.md`
[^history]: PureTD · [Historical exclusions and archived NeonDojo tooling](https://github.com/HendrikReh/puretd/blob/ba0708785eeb7c0bf6b3356be0d7b64a129c4a41/experiments/suite/README.md#L209-L215) · `experiments/suite/README.md`
[^archive]: NeonDojo · [Stage 12.4 inherited identities and archive digests](https://github.com/HendrikReh/neondojo/blob/3ac2c3c6c7455d2fb930cb409215c8b2ce8539f0/tools/neongammon/stage124_prepare.py#L51-L84) · `tools/neongammon/stage124_prepare.py`
[^reservation]: PureTD · [New run checks and shared Mac warnings](https://github.com/HendrikReh/puretd/blob/b598e0af084bef9178af93cb4b7c61cefd6eb4c5/docs/dashboard.md#L86-L96) · `docs/dashboard.md`
