---
type: Reference
title: "Shared contact games and training weights"
description: "Trace the frozen contact games, training weights and safeguards for comparing two Prob5 training runs."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-17T08:45:04Z" }
status: stable
stale_after: "2027-01-16T09:34:09Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
sources:
  - id: audit
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/suite-contact-games.md"
    title: "Audited positions, exclusions and roles"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:53:40Z"
  - id: splits
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-splits-01.json"
    title: "Frozen game and decision counts"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:53:42Z"
  - id: exclusion
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_splits.py#L150-L235"
    title: "Whole-game partitions and excluded positions"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T06:53:42Z"
  - id: plan
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-01.md"
    title: "Broad and targeted contact protocol"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: weights
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_contact.py#L73-L137"
    title: "Error confirmation and ranking weights"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:31:46Z"
  - id: labels
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_labels.py#L298-L391"
    title: "Development labels and completion record"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#L14-L15"
    title: "Shared contact study and label run status"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T07:49:24Z"
  - id: development
    resource: "https://github.com/HendrikReh/puretd/blob/a7d86421b72f76f419de16957a492f9874b31010/experiments/suite/README.md#L22-L32"
    title: "Completed labels and both development fits pending independent evaluation"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T09:29:12Z"
---

PureTD’s `suite-contact-01` study asks whether giving confirmed mistakes more weight improves raw [Prob5](../puretd/models.md) checker play. Both arms start from the same parent and use the same examples. The parent stays as a control. The register records the start of labeling. The data audit alone gives no [playing strength](../metrics/playing-strength.md) estimate.[^plan][^register][^audit]

# Which games can each stage use?

NeonDojo generated 7,808 complete Stage 11R self-play games at raw 1-ply without cube or bearoff lookup. Only ordinary contact positions with at least two legal plays qualify. Check each root and all legal successors in both orientations. Reserve the entire raw test set before filtering validation, then both raw sets before filtering training.[^audit][^exclusion]

| Split | Games | Retained decisions | Use |
| --- | ---: | ---: | --- |
| Training | 4,096 | 79,505 | Fit both arms |
| Validation | 640 | 12,888 | Select checkpoints |
| Test | 3,072 | 59,105 | Keep sealed until policy and exports are frozen |

The split counts include two training decisions with only terminal plays. Excluding them from optimization leaves **79,503** training decisions. The validation denominator stays at 12,888.[^splits][^plan][^development]

# What changes between the two arms?

GNUbg at native 2-ply grades nonterminal alternatives. In slots 8, 13 and 1, review at most 512 training decisions per slot with parent loss of at least 5 mEq and less than 80 mEq. Paired Stage 11R rollouts must favor the teacher move by at least 5 mEq on average and by more than twice the standard error.[^plan][^weights]

The broad arm weights every decision equally. The targeted arm doubles the relative ranking weight of confirmed errors, then rescales the total to 79,503. Before either fit, check the [queue decision](../playbooks/experiments.md), report and manifest digests, and at least one confirmation per target slot. A stopped label run supplies no fit input.[^weights][^labels][^plan][^development]

[Across the suite](index.md) · [All topics](../index.md)

[^audit]: NeonDojo · [Audited positions, exclusions and roles](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/suite-contact-games.md) · `docs/development/suite-contact-games.md`
[^splits]: PureTD · [Frozen game and decision counts](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-splits-01.json) · `experiments/suite/suite-contact-splits-01.json`
[^exclusion]: PureTD · [Whole-game partitions and excluded positions](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_splits.py#L150-L235) · `tools/suite_splits.py`
[^plan]: PureTD · [Broad and targeted contact protocol](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-01.md) · `experiments/suite/suite-contact-01.md`
[^weights]: PureTD · [Error confirmation and ranking weights](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_contact.py#L73-L137) · `tools/suite_contact.py`
[^labels]: PureTD · [Development labels and completion record](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_labels.py#L298-L391) · `tools/suite_labels.py`
[^register]: PureTD · [Shared contact study and label run status](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/README.md#L14-L15) · `experiments/suite/README.md`
[^development]: PureTD · [Completed labels and both development fits pending independent evaluation](https://github.com/HendrikReh/puretd/blob/a7d86421b72f76f419de16957a492f9874b31010/experiments/suite/README.md#L22-L32) · `experiments/suite/README.md`
