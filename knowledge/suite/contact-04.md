---
type: Reference
title: "Contact 04 passed its pre-training checks"
description: "See how Guarded changed the training targets, why both loss checks passed and which playing-strength tests remain pending."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-18T07:41:12Z" }
status: stable
stale_after: "2027-01-17T07:44:27Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-18T07:44:27Z" }
sources:
  - id: plan04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.md"
    title: "Contact 04 design, training plan and qualification rules"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: protocol04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.json"
    title: "Fixed review, targets and game thresholds"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:21:08Z"
  - id: run04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-run-04.md"
    title: "Fresh splits, paired review and frozen inputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: results04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-results-04.json"
    title: "Recorded counts, log losses and paired intervals"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: targets04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_targets.py#L19-L117"
    title: "Target margins, log loss and game-clustered intervals"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: blocks04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_review.py#L76-L90"
    title: "Separation of scoring and training inputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: tests04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tests/test_suite04.py#L68-L130"
    title: "Reversals, ties, clustered uncertainty and block isolation"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: register04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/README.md#L14-L22"
    title: "Suite decision and sealed checker tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
  - id: archive04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/README.md#L200-L201"
    title: "Contact 04 exclusions for future studies"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T05:51:33Z"
---

PureTD’s **Contact 04 passed both checks before training**. Guarded predicted a second set of paired continuations more accurately than Softened and Broad. PureTD froze the training targets for all three variants. At this snapshot no candidate had trained or played a development or qualification game. Playing strength remains unknown. The original 5L-Wide Prob5 parent, routing and Stage 11R default remain in use.[^run04][^register04]

# What changed after Contact 03?

The [Contact 03 replay](contact-03.md#what-did-the-contact-03-replay-show) prompted a question. When paired play favors the parent’s move over the teacher’s, does lowering or reversing the teacher’s preference help more than simply halving its margin? Contact 04 uses fresh games. It retires the 15% allocation to confirmed moves. Every training decision has ranking weight 1. Only the division of the existing target probability between the teacher’s move and the parent’s move can change. All other moves and the five probability labels stay unchanged.[^plan04][^protocol04][^tests04]

# Which decisions went into the review?

PureTD generated 12,288 games. The split retained 65,536 training decisions and 8,192 validation decisions. The **58,571 checker decisions** from 3,072 Stage 11R test games remain sealed. The audit found no retained overlap with protected positions or between partitions. Older games without archived boards limit historical coverage.[^run04][^results04]

GNUbg at native 2-ply graded 1,566,204 training and validation plays. On **5,929 training decisions** from 3,983 games, the teacher preferred its move by at least 5 mEq over the parent’s pick. All fit below the 6,144 cap. The sample covered contact slots 1–15 because slot 16 had no eligible decision.[^run04][^results04]

For each decision the parent played both sides at native 0-ply ([NeonGammon 1-ply](depth.md)) without cube, search or bearoff lookup. Each pair used the same dice for both alternatives. The 64 pairs per decision yielded **379,456 pairs** or 758,912 continuations. A frozen 4L reference corrected for dice luck.[^run04][^results04]

# How do the three targets differ?

Let `g` be the teacher’s margin in mover mEq. Blocks A and B measure the mean luck-adjusted gain of the teacher’s move over the parent’s move in paired play. **Only A** (trials 0–31) can affect a training target. **B** (trials 32–63) is reserved for scoring the predictions. It stays outside the optimizer.[^protocol04][^blocks04][^tests04]

Each rule converts its margin `d` into the teacher’s share of the pair with `sigmoid(d / 20)`. The comparison measures binary cross-entropy against `sigmoid(B / 20)`. Lower mean log loss is better.[^targets04][^run04]

| Target | Margin in mEq | Mean log loss in nats |
| --- | --- | ---: |
| Broad | `g` | 0.734529 |
| Softened | `g / 2` | 0.685147 |
| Guarded | `(g + min(0, A)) / 2` | 0.665512 |

When A is nonnegative, Guarded equals Softened. When A is negative, Guarded reduces the margin further and can reverse the preference. A favored the parent on 2,440 decisions. Guarded reversed the teacher’s preference on 1,113.[^targets04][^results04]

# Why could training proceed?

Training required a **strictly negative upper 95% bound** for each paired loss difference. A tie at zero fails. Each mean covers 5,929 decisions. The intervals use ±1.96 standard errors clustered over all 8,192 training games, including those with no selected decisions.[^protocol04][^targets04][^tests04]

| Paired comparison | Mean difference in nats | 95% interval |
| --- | ---: | ---: |
| Guarded minus Softened | −0.019634 | −0.022666 to −0.016603 |
| Guarded minus Broad | −0.069017 | −0.075279 to −0.062755 |

Both upper bounds fell below zero. This permits three matched fits. These are losses on training comparisons. No whole-game gain in mEq/game has been measured.[^run04][^results04]

# What remains untested?

The plan calls for four epochs per variant and fixes the checkpoint at epoch four. Each candidate would then play the parent on 5,000 common dice streams with seats swapped. Development requires complete games, an absolute luck z-score below 3, a mean gain of at least +1.5 adjusted mEq/game and a positive upper 95% bound. If nobody passes, the study stops.[^plan04][^protocol04]

A development pass and a second recorded freeze are prerequisites for fresh Tier 1 qualification and the independent checker controls. Qualification would use 5,000 new pairs per candidate. To claim a benefit from the guard, Guarded must pass both stages and the lower 95% bound for Guarded minus Softened must be positive on the fresh pairs. No qualification, checker evaluation or candidate-game replay has taken place.[^plan04][^protocol04][^run04][^register04]

For [future studies](../playbooks/experiments.md), protect all 10,358,717 raw identities and 23,264,227 board-roll records in both orientations, including every legal successor.[^archive04][^results04]

[Across the suite](index.md) · [All topics](../index.md)

[^plan04]: PureTD · [Contact 04 design, training plan and qualification rules](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.md) · `experiments/suite/suite-contact-04.md`
[^protocol04]: PureTD · [Fixed review, targets and game thresholds](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.json) · `experiments/suite/suite-contact-04.json`
[^run04]: PureTD · [Fresh splits, paired review and frozen inputs](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-run-04.md) · `experiments/suite/suite-contact-run-04.md`
[^results04]: PureTD · [Recorded counts, log losses and paired intervals](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-results-04.json) · `experiments/suite/suite-contact-results-04.json`
[^targets04]: PureTD · [Target margins, log loss and game-clustered intervals](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_targets.py#L19-L117) · `tools/suite04_targets.py`
[^blocks04]: PureTD · [Separation of scoring and training inputs](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_review.py#L76-L90) · `tools/suite04_review.py`
[^tests04]: PureTD · [Reversals, ties, clustered uncertainty and block isolation](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tests/test_suite04.py#L68-L130) · `tests/test_suite04.py`
[^register04]: PureTD · [Suite decision and sealed checker tests](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/README.md#L14-L22) · `experiments/suite/README.md`
[^archive04]: PureTD · [Contact 04 exclusions for future studies](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/README.md#L200-L201) · `experiments/suite/README.md`
