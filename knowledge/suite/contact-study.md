---
type: Reference
title: "Shared contact games and training weights"
description: "Trace the training splits and see why neither Prob5 candidate passed the first playing-strength test."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-17T12:46:20Z" }
status: stable
stale_after: "2027-01-16T12:52:43Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:42:02Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:52:43Z" }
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
    resource: "https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/README.md#L14-L15"
    title: "Contact study decision and restrictions on reusing test games"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T11:08:19Z"
  - id: development
    resource: "https://github.com/HendrikReh/puretd/blob/a7d86421b72f76f419de16957a492f9874b31010/experiments/suite/README.md#L22-L32"
    title: "Training labels and checkpoint selection on validation games"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T09:29:12Z"
  - id: evaluation
    resource: "https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/suite-contact-evaluation-01.md"
    title: "Held-out checker results and direct games against the parent"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T11:08:19Z"
  - id: screen
    resource: "https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/tools/suite_eval_stats.py#L102-L146"
    title: "Paired game intervals and the Tier 1 decision"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T11:08:19Z"
  - id: exclusions
    resource: "https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/README.md#L131"
    title: "Exclusion of comparison positions and paired dice streams"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T11:08:19Z"
  - id: diagnosis
    resource: "https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/suite-contact-diagnosis-01.md"
    title: "Replay of Contact 01 and paired continuations with the parent"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T12:42:04Z"
  - id: catalogue
    resource: "https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/README.md#L183-L184"
    title: "Contact games and streams reserved for exclusion checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T12:42:04Z"
  - id: pilot
    resource: "https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/suite-contact-02.md"
    title: "Proposed weighting and strength screens for Contact 02"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T12:42:04Z"
---

PureTD’s `suite-contact-01` study tested whether giving confirmed mistakes more weight improves raw [Prob5](../puretd/models.md) checker play. Both candidates started from the same parent and trained on the same examples. Neither showed enough improvement in direct games to advance past Tier 1. PureTD kept the original 5L-Wide parent. Routing and the Stage 11R default stayed unchanged.[^plan][^evaluation]

# Which games can each stage use?

NeonDojo generated 7,808 complete Stage 11R self-play games at raw 1-ply without cube or bearoff lookup. Only ordinary contact positions with at least two legal plays qualify. Check each root and all legal successors in both orientations. Reserve the entire raw test set before filtering validation, then both raw sets before filtering training.[^audit][^exclusion]

| Split | Games | Retained decisions | Use |
| --- | ---: | ---: | --- |
| Training | 4,096 | 79,505 | Fit both arms |
| Validation | 640 | 12,888 | Select checkpoints |
| Test | 3,072 | 59,105 | Opened after PureTD froze the evaluation settings and exports[^evaluation] |

The split counts include two training decisions with only terminal plays. Excluding them from optimization leaves **79,503** training decisions. The validation denominator stays at 12,888.[^splits][^plan][^development]

# What changes between the two arms?

GNUbg at native 2-ply grades nonterminal alternatives. In slots 8, 13 and 1, review at most 512 training decisions per slot with parent loss of at least 5 mEq and less than 80 mEq. Paired Stage 11R rollouts must favor the teacher move by at least 5 mEq on average and by more than twice the standard error.[^plan][^weights]

The broad arm weights every decision equally. The targeted arm doubles the relative ranking weight of confirmed errors, then rescales the total to 79,503. Before either fit, check the [queue decision](../playbooks/experiments.md), report and manifest digests, and at least one confirmation per target slot. A stopped label run supplies no fit input.[^weights][^labels][^plan][^development]

# Why did both candidates stop?

GNUbg, the training teacher, graded all 59,105 test decisions at native 2-ply. The two candidates chose different moves only 72 times. The [checker PR](../metrics/checker-benchmark.md) difference (targeted minus broad) was +0.00024 (95% interval −0.00237 to +0.00290). The independent TachiAI check at BGBlitz 2-ply on 8,192 of those decisions gave +0.00637 PR (95% interval −0.00294 to +0.01709). Both intervals include zero, so neither referee established an advantage for targeted weighting.[^evaluation]

Each candidate played the same parent over 5,000 dice pairs (10,000 cubeless games per candidate). Positive values favor the candidate. Both luck-adjusted estimates fell short of the [playing-strength screen](../metrics/playing-strength.md) of +1.5 mEq/game, even at the upper end of their 95% intervals.[^evaluation][^screen]

| Candidate | Adjusted mEq/game | 95% interval |
| --- | ---: | ---: |
| Broad | −0.372 | −1.234 to +0.490 |
| Targeted | −0.202 | −1.067 to +0.663 |

Exclude the opened test games, positions and successors from training and model selection. Keep the paired dice streams on the exclusion list too. A new experiment needs a new hypothesis and a fresh independent test.[^register][^evaluation][^exclusions]

# What did the replay explain?

PureTD revisited the original games. At each move where a candidate disagreed with the parent, the parent played both sides from each resulting position. Eight additional paired dice streams per change yielded 35,296 paired continuations across 4,412 distinct comparisons. The estimates still used the original 5,000 pairs as their denominator.[^diagnosis]

Gains on some moves largely canceled losses on others. The adjusted contribution was −0.038 mEq/game for broad (95% interval −0.407 to +0.331) and −0.055 for targeted (−0.425 to +0.314). These retrospective estimates leave both Tier 1 decisions unchanged. Reserve all 7,808 source games and their successors, along with the original and repeated dice streams, for exclusion checks. Check both board orientations and every legal successor.[^diagnosis][^catalogue]

# What would Contact 02 test?

PureTD proposed a fresh comparison of uniform weights against a scheme that assigns 15% of the total ranking weight to training decisions confirmed by paired play with the parent. Both arms would use the same examples and finish at epoch four. If neither clears the development screen of 5,000 new dice pairs per arm against the parent, the fresh checker test stays sealed. A passing arm would still need a separate qualification run.[^pilot]

[Across the suite](index.md) · [All topics](../index.md)

[^audit]: NeonDojo · [Audited positions, exclusions and roles](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/suite-contact-games.md) · `docs/development/suite-contact-games.md`
[^splits]: PureTD · [Frozen game and decision counts](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-splits-01.json) · `experiments/suite/suite-contact-splits-01.json`
[^exclusion]: PureTD · [Whole-game partitions and excluded positions](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_splits.py#L150-L235) · `tools/suite_splits.py`
[^plan]: PureTD · [Broad and targeted contact protocol](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/experiments/suite/suite-contact-01.md) · `experiments/suite/suite-contact-01.md`
[^weights]: PureTD · [Error confirmation and ranking weights](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_contact.py#L73-L137) · `tools/suite_contact.py`
[^labels]: PureTD · [Development labels and completion record](https://github.com/HendrikReh/puretd/blob/66c70732c3c8963b81c7216c84e49cd4642c3885/tools/suite_labels.py#L298-L391) · `tools/suite_labels.py`
[^register]: PureTD · [Contact study decision and restrictions on reusing test games](https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/README.md#L14-L15) · `experiments/suite/README.md`
[^development]: PureTD · [Training labels and checkpoint selection on validation games](https://github.com/HendrikReh/puretd/blob/a7d86421b72f76f419de16957a492f9874b31010/experiments/suite/README.md#L22-L32) · `experiments/suite/README.md`
[^evaluation]: PureTD · [Held-out checker results and direct games against the parent](https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/suite-contact-evaluation-01.md) · `experiments/suite/suite-contact-evaluation-01.md`
[^screen]: PureTD · [Paired game intervals and the Tier 1 decision](https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/tools/suite_eval_stats.py#L102-L146) · `tools/suite_eval_stats.py`
[^exclusions]: PureTD · [Exclusion of comparison positions and paired dice streams](https://github.com/HendrikReh/puretd/blob/05cd428d4d990c77c8a12b5491a8971deacb568d/experiments/suite/README.md#L131) · `experiments/suite/README.md`
[^diagnosis]: PureTD · [Replay of Contact 01 and paired continuations with the parent](https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/suite-contact-diagnosis-01.md) · `experiments/suite/suite-contact-diagnosis-01.md`
[^catalogue]: PureTD · [Contact games and streams reserved for exclusion checks](https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/README.md#L183-L184) · `experiments/suite/README.md`
[^pilot]: PureTD · [Proposed weighting and strength screens for Contact 02](https://github.com/HendrikReh/puretd/blob/158157dfb637cc7973896cdf093ec061312f0761/experiments/suite/suite-contact-02.md) · `experiments/suite/suite-contact-02.md`
