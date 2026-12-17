---
type: Playbook
title: "Coordinate a suite experiment"
description: "Use the shared register, reserve the Mac and keep training, evaluation and adoption decisions separate."
tags: [suite, puretd, neongammon, neondojo, training, experiments]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
---

Use the current PureTD `experiments/suite/README.md` to choose work. The [desktop build pin](desktop-setup.md) can predate the queue tool. Its SQLite reservation is shared across worktrees under one Mac account. The tool records ownership and evidence. Workers run separately.[^register][^queue]

# Before launch

1. Set `SUITE_PURETD` to the current PureTD checkout. Run `python3 "$SUITE_PURETD/tools/suite_queue.py" status`. Check prior reports, [Control Room](../puretd/control-room.md), XG and running processes for work outside the queue.[^queue][^register]
2. Record one owner and run ID, a budget and stopping rule, baselines, hashes, seeds, referee, depths, units and frozen splits. Separate whole games. Exclude protected roots and every legal successor in both orientations. Reserve private cases for regression. Freeze policy and exports before opening the final test.[^register]
3. Use `reserve` with the run ID, `--owner` and `--plan` before starting a heavy job. Only one runs at a time. Reserve latency separately on an idle Mac.[^queue][^register]

# Report the result

Absolute raw [checker PR](../metrics/checker-benchmark.md) is half the mean loss in mEq with every legal choice graded. For paired differences use common dice, count agreements as zero and disclose missing pairs. Report 95% intervals by game or independent specialist root.[^register]

After workers stop, use `finish` with the same run ID and owner, a report and `stop`, `continue` or `propose` as the decision. Include interrupted and negative runs. Record reviewed outcomes in the register. A passing [screen](../metrics/playing-strength.md) advances evaluation only.[^queue][^register]

[Playbooks](index.md) · [All topics](../index.md)

[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac) · `experiments/suite/README.md`
[^queue]: PureTD · [Shared Mac reservation commands](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/tools/suite_queue.py#L79) · `tools/suite_queue.py`
