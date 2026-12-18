---
type: Reference
title: "Contact 02 stopped before training"
description: "See why PureTD needed more confirmed choices to keep each Contact 02 training weight within the limit."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-18T06:39:18Z" }
status: stable
stale_after: "2027-01-17T06:40:59Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-18T06:40:59Z" }
sources:
  - id: pilot
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-02.md"
    title: "Contact 02 protocol and decision to stop"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:02:06Z"
  - id: run02
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-run-02.md"
    title: "Contact 02 split audit, development results and weight limit"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:02:06Z"
  - id: counts02
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-results-02.json"
    title: "Counts for labeling, paired review and the decision before fitting"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:02:06Z"
  - id: rule02
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite02_review.py#L73-L93"
    title: "Paired confirmation test and ranking weights"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:02:06Z"
  - id: protect02
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/README.md#L188-L189"
    title: "Contact 02 source games and continuation records to exclude"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:32:07Z"
---

PureTD stopped Contact 02 before training either candidate. The paired review confirmed **797 choices** against a minimum of **1,024**. The proposed weight per confirmed choice exceeded the limit.[^run02][^pilot]

# What would Contact 02 test?

After the [Contact 01 replay](contact-study.md#what-did-the-replay-explain), PureTD planned a four-epoch comparison on the same training decisions. The broad candidate would weight every decision equally. The targeted candidate would assign 15% of the total ranking weight to choices confirmed by paired play with the parent.[^pilot]

# Why did Contact 02 stop before training?

GNUbg at native 2-ply graded 1,565,743 legal plays across 65,536 training and 8,192 validation decisions. Of 5,979 training choices where the teacher preferred another move by at least 5 mEq, PureTD selected 4,096 by a fixed hash order. For each choice, the original Prob5 parent played both sides at native 0-ply (NeonGammon 1-ply) over 64 paired trials with common dice, without cube or bearoff lookup. After luck correction, the teacher’s move had to gain at least 5 mEq on average and strictly more than twice the paired standard error.[^run02][^rule02][^counts02]

Only **797 of 4,096** choices qualified. The targeted candidate would have divided 15% of 65,536 ranking units (9,830.4 units) among those choices. That would give each one **12.33 units**, above the **9.6** limit. Dividing 9,830.4 by 9.6 gives the minimum of 1,024 confirmations.[^run02][^counts02][^pilot]

# Which tests ran?

The paired review determined eligibility for training. Neither candidate trained. PureTD ran neither the planned 5,000 development dice pairs per candidate against the parent nor the separate independent qualification games. Contact 02 produced no playing-strength estimate. All **60,436 checker decisions** from the 3,072 test games remain sealed.[^run02][^pilot]

For [future splits](../playbooks/experiments.md), exclude all 12,288 Contact 02 source games and 15,949,937 subsequent board-roll records from the paired review. Protect both orientations and every legal successor.[^run02][^protect02]

Next study · [Contact 03](contact-03.md)

[Across the suite](index.md) · [All topics](../index.md)

[^pilot]: PureTD · [Contact 02 protocol and decision to stop](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-02.md) · `experiments/suite/suite-contact-02.md`
[^run02]: PureTD · [Contact 02 split audit, development results and weight limit](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-run-02.md) · `experiments/suite/suite-contact-run-02.md`
[^counts02]: PureTD · [Counts for labeling, paired review and the decision before fitting](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-results-02.json) · `experiments/suite/suite-contact-results-02.json`
[^rule02]: PureTD · [Paired confirmation test and ranking weights](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite02_review.py#L73-L93) · `tools/suite02_review.py`
[^protect02]: PureTD · [Contact 02 source games and continuation records to exclude](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/README.md#L188-L189) · `experiments/suite/README.md`
