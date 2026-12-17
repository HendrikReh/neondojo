---
type: Reference
title: "Shared contact games and training weights"
description: "Compare the Contact 01 strength test, the Contact 02 weight limit and the Contact 03 development games."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-17T20:05:44Z" }
status: stable
stale_after: "2027-01-16T20:07:26Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:42:02Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:52:43Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T20:07:26Z" }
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
  - id: proposal03
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-03.md"
    title: "Proposed fresh games, review budget and stopping rule"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:32:07Z"
  - id: estimate03
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-sizing-03.json#L74-L93"
    title: "Contact 03 estimates at 64 trials per choice"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:32:07Z"
  - id: budget03
    resource: "https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite_contact_budget.py#L140-L182"
    title: "Review target and prediction bounds from Contact 02 game totals"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T15:32:07Z"
  - id: run03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-run-03.md"
    title: "Contact 03 splits, paired review and training weights"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:02:50Z"
  - id: fit03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-fit-03.md"
    title: "Fourth-epoch exports and validation against the teacher"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:02:50Z"
  - id: games03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-games-03.md"
    title: "Development games against the parent and the decision to stop"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:21:08Z"
  - id: qualification03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/tools/suite02_play.py#L179-L188"
    title: "Prerequisites for independent Tier 1 games"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T18:53:32Z"
  - id: diagnosis03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-diagnosis-03.md"
    title: "Contact 03 replay and additional paired continuations"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:21:08Z"
  - id: archive03
    resource: "https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/README.md#L198-L201"
    title: "Contact 03 records reserved for future exclusions"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:21:08Z"
---

PureTD’s `suite-contact-01` study tested whether giving confirmed mistakes more weight improves raw [Prob5](../puretd/models.md) checker play. Both candidates started from the same parent and trained on the same examples. Neither showed enough improvement in direct games to advance past Tier 1. PureTD kept the original 5L-Wide parent. Routing and the Stage 11R default stayed unchanged.[^plan][^evaluation]

**Contact 02 stopped before training.** Too few choices qualified for extra weight. Contact 03 met the weight limit and trained both candidates, but neither cleared the development games against the parent. Both studies’ checker tests remain sealed.[^run02][^run03][^games03]

# Which games can each stage use?

For Contact 01, NeonDojo generated 7,808 complete Stage 11R self-play games at raw 1-ply without cube or bearoff lookup. Only ordinary contact positions with at least two legal plays qualify. Check each root and all legal successors in both orientations. Reserve the entire raw test set before filtering validation, then both raw sets before filtering training.[^audit][^exclusion]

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

PureTD planned to compare uniform weights with assigning 15% of the total ranking weight to training choices confirmed by paired play with the parent. Both arms would train on the same decisions for four epochs. A development screen of 5,000 new dice pairs per arm would precede a separate qualification run.[^pilot]

# Why did Contact 02 stop before training?

GNUbg at native 2-ply graded 1,565,743 legal plays across 65,536 training and 8,192 validation decisions. Of 5,979 training choices where the teacher preferred another move by at least 5 mEq, PureTD selected 4,096 by a fixed hash order. For each choice, the original Prob5 parent played both sides at native 0-ply (NeonGammon 1-ply) over 64 paired trials with common dice, without cube or bearoff lookup. After luck correction, the teacher’s move had to gain at least 5 mEq on average and strictly more than twice the paired standard error.[^run02][^rule02][^counts02]

Only **797 of 4,096** choices qualified. Allocating 15% of 65,536 ranking units to them would require 12.33 units each. The 9.6 limit required at least **1,024** confirmations. Neither arm trained, so the experiment yielded no playing-strength estimate. All 60,436 checker decisions from the 3,072 test games remain sealed.[^run02][^counts02][^pilot]

For [future splits](../playbooks/experiments.md), exclude all 12,288 Contact 02 source games and 15,949,937 subsequent board-roll records from the paired review. Protect both orientations and every legal successor. Rebuild exclusions for the new games before labeling.[^run02][^protect02][^proposal03]

# What would Contact 03 test?

The original plan kept the same weight limit, 1,024-confirmation minimum and 64 paired trials per choice. PureTD planned to review every eligible choice from fresh training games up to **6,144**. The budget assumed **5,760** choices. A smaller sample could still qualify with 1,024 confirmations.[^proposal03]

At the Contact 02 rate, the budget predicted about 1,121 confirmations from 5,760 reviews (approximate 95% prediction interval 1,030–1,212). That estimate assumed similar games and variation within games. Only the actual number confirmed determined whether training could start.[^proposal03][^estimate03][^budget03]

# Why did Contact 03 stop after training?

PureTD reviewed all 5,931 eligible training choices across 379,584 paired trials. **1,141 choices qualified**. Each received about 8.616 ranking units in the targeted arm, below the 9.6 limit. Both arms trained on the same 65,536 decisions and used the prespecified fourth epoch.[^run03][^fit03]

On 8,192 validation decisions graded by the GNUbg native 2-ply teacher, targeted minus broad was +0.02686 [checker PR](../metrics/checker-benchmark.md) (95% interval +0.00650 to +0.04839). Lower PR is better. These validation scores did not select the checkpoints.[^fit03]

Each candidate played the parent on the same 5,000 dice streams, swapping seats once per stream. The 20,000 cubeless money games used raw native 0-ply (NeonGammon 1-ply) without search, bearoff lookup or specialists. Positive values favor the first model. The intervals use the 5,000 paired means.[^games03]

| Development comparison | Luck-adjusted mEq/game | 95% interval |
| --- | ---: | ---: |
| Broad minus parent | −0.473 | −1.291 to +0.345 |
| Targeted minus parent | −1.069 | −1.855 to −0.284 |
| Targeted minus broad | −0.596 | −1.281 to +0.089 |

Both upper bounds against the parent fell short of **+1.5 mEq/game**. The difference between strategies spans zero. Neither candidate advanced to independent Tier 1 games. The 58,528 checker test decisions remain sealed. PureTD kept the original parent, routing and Stage 11R default.[^games03][^qualification03]

# What did the Contact 03 replay show?

Most of the loss on the original dice came from ordinary contact. Eight additional paired streams for each of 5,387 distinct changes gave 43,096 paired continuations. Across the original 5,000 pairs, the estimated contributions per original game were −0.203 adjusted mEq for broad (95% interval −0.543 to +0.137) and +0.013 for targeted (−0.310 to +0.335). Both intervals include zero. These continuations revisit the original positions and cannot establish strength on fresh games.[^diagnosis03]

Reserve the Contact 03 raw positions, review continuations, development dice streams and diagnostic records for future exclusion checks. Include both orientations and every legal successor.[^run03][^archive03][^diagnosis03]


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
[^pilot]: PureTD · [Contact 02 protocol and decision to stop](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-02.md) · `experiments/suite/suite-contact-02.md`
[^run02]: PureTD · [Contact 02 split audit, development results and weight limit](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-run-02.md) · `experiments/suite/suite-contact-run-02.md`
[^counts02]: PureTD · [Counts for labeling, paired review and the decision before fitting](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-results-02.json) · `experiments/suite/suite-contact-results-02.json`
[^rule02]: PureTD · [Paired confirmation test and ranking weights](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite02_review.py#L73-L93) · `tools/suite02_review.py`
[^protect02]: PureTD · [Contact 02 source games and continuation records to exclude](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/README.md#L188-L189) · `experiments/suite/README.md`
[^proposal03]: PureTD · [Proposed fresh games, review budget and stopping rule](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-03.md) · `experiments/suite/suite-contact-03.md`
[^estimate03]: PureTD · [Contact 03 estimates at 64 trials per choice](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-sizing-03.json#L74-L93) · `experiments/suite/suite-contact-sizing-03.json`
[^budget03]: PureTD · [Review target and prediction bounds from Contact 02 game totals](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite_contact_budget.py#L140-L182) · `tools/suite_contact_budget.py`
[^run03]: PureTD · [Contact 03 splits, paired review and training weights](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-run-03.md) · `experiments/suite/suite-contact-run-03.md`
[^fit03]: PureTD · [Fourth-epoch exports and validation against the teacher](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-fit-03.md) · `experiments/suite/suite-contact-fit-03.md`
[^games03]: PureTD · [Development games against the parent and the decision to stop](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-games-03.md) · `experiments/suite/suite-contact-games-03.md`
[^qualification03]: PureTD · [Prerequisites for independent Tier 1 games](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/tools/suite02_play.py#L179-L188) · `tools/suite02_play.py`
[^diagnosis03]: PureTD · [Contact 03 replay and additional paired continuations](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-diagnosis-03.md) · `experiments/suite/suite-contact-diagnosis-03.md`
[^archive03]: PureTD · [Contact 03 records reserved for future exclusions](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/README.md#L198-L201) · `experiments/suite/README.md`
