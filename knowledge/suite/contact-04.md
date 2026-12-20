---
type: Reference
title: "Contact 04 stopped after development"
description: "Compare the three training targets, validation scores and 30,000 development games to see why no candidate qualified."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-18T07:44:27Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: plan04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-04.md"
    title: "Contact 04 design, training plan and qualification rules"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: protocol04
    resource: "https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.json"
    title: "Fixed review, targets and game thresholds"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T19:21:08Z"
  - id: run04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-run-04.md"
    title: "Fresh splits, paired review and frozen inputs"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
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
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L14-L26"
    title: "Development stop, sealed tests and next investigation"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: archive04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L204-L206"
    title: "Contact 04 exclusions for future studies"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: diagnose04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L151"
    title: "Next diagnostic question for the archived games"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: fit04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-fit-04.md"
    title: "Matched fits and fourth-epoch validation"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: fitrecord04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-fit-04.json"
    title: "Frozen exports, validation picks and paired checker PR"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:18:36Z"
  - id: games04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-games-04.md"
    title: "Development games, score audit and decision to stop"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: scores04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-games-04.json"
    title: "Recorded scores, adjusted intervals and qualification outcome"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: audit04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/tools/suite_audit_games_04.py#L16-L47"
    title: "Reconstruction of paired means and uncertainty"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:28:45Z"
  - id: gate04
    resource: "https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/tools/suite04_play.py#L80-L144"
    title: "Development passers and independent qualification requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T08:18:36Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27"
    title: "NeonGammon 6.0.0 in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

**PureTD stopped Contact 04 after training and 30,000 development games.** Guarded predicted paired continuations better than Softened and Broad before training. All three candidates then missed the required gain of **+1.5 luck-adjusted mEq/game** against the original 5L-Wide Prob5 parent. The independent games and checker test stayed sealed. The study left the parent, routing and then-current Stage 11R default unchanged.[^register04][^games04] NeonDojo adopted [Stage 13](stage-13.md) in a separate release.[^native]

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

Both upper bounds fell below zero. This allowed training. The lower loss measured how well the targets predicted paired continuations. Playing strength required a separate comparison against the parent.[^run04][^results04][^plan04]

# What did the three fits show?

Broad, Softened and Guarded started from the same parent with its first three hidden layers frozen. Each saw the same 65,536 decisions in the same order over four epochs, for 1,024 optimizer updates per candidate. PureTD froze epoch four as planned and reproduced every validation pick from the exports. Block B stayed outside training.[^fit04][^fitrecord04]

On 8,192 validation decisions, [checker PR](../metrics/checker-benchmark.md) against the GNUbg native 2-ply training teacher was 0.80622 for the parent, 0.79193 for Broad, 0.78900 for Softened and 0.79117 for Guarded. Lower is better. All three paired changes from the parent had 95% intervals spanning zero. Guarded and Softened differed on just 15 picks. Guarded minus Softened was +0.00217 PR (95% interval −0.00469 to +0.01022). The intervals use 10,000 paired bootstrap draws over 1,024 whole validation games. These scores did not select the checkpoints.[^fit04][^fitrecord04]

# Why did Contact 04 stop in development?

Each candidate played the parent on the same 5,000 dice streams, swapping seats once per stream. All 30,000 cubeless money games finished at native 0-ply without search, bearoff lookup or specialists. A frozen 4L reference corrected for luck. All three absolute luck z-scores were below 3.[^games04][^scores04]

Positive values favor the first model. Each 95% interval uses ±1.96 standard errors over 5,000 seat-pair means. The candidate contrasts subtract the two results against the common parent within each pair.[^games04][^audit04]

| Development comparison | Luck-adjusted mEq/game | 95% interval |
| --- | ---: | ---: |
| Broad minus parent | +0.150 | −0.693 to +0.993 |
| Softened minus parent | +0.106 | −0.728 to +0.940 |
| Guarded minus parent | +0.156 | −0.662 to +0.975 |
| Guarded minus Softened | +0.050 | −0.246 to +0.346 |
| Guarded minus Broad | +0.006 | −0.339 to +0.351 |
| Softened minus Broad | −0.044 | −0.247 to +0.159 |

To advance, a candidate needed complete games, an absolute luck z-score below 3, a positive upper 95% bound and a mean gain of at least +1.5 adjusted mEq/game against the parent. **All three failed the mean requirement.** Even their upper bounds were below +1.0. All six intervals include zero. The primary Guarded minus Softened result allows small gains or losses. The study used one training seed and one opponent.[^plan04][^protocol04][^games04][^scores04]

# What remains untested?

No candidate earned the second qualification receipt. The 5,000 fresh Tier 1 pairs per candidate and all **58,571 checker test decisions** stayed sealed. A claim that the guard helps would require Guarded to pass both stages and a positive lower 95% bound for Guarded minus Softened on the fresh pairs.[^gate04][^plan04][^games04]

The score audit reconstructed the estimates from archived pairs. The register calls for a separate diagnosis of where Guarded and Softened diverged during play.[^diagnose04] Before generating another training bank, replay both seats of all three candidates for exclusions. Reserve the development streams against reuse in evaluation.[^audit04][^games04][^register04][^archive04]

For [future studies](../playbooks/experiments.md), protect all 10,358,717 raw identities and 23,264,227 board-roll records in both orientations, including every legal successor.[^archive04][^results04]

[Across the suite](index.md) · [All topics](../index.md)

[^plan04]: PureTD · [Contact 04 design, training plan and qualification rules](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-04.md) · `experiments/suite/suite-contact-04.md`
[^protocol04]: PureTD · [Fixed review, targets and game thresholds](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-04.json) · `experiments/suite/suite-contact-04.json`
[^run04]: PureTD · [Fresh splits, paired review and frozen inputs](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-run-04.md) · `experiments/suite/suite-contact-run-04.md`
[^results04]: PureTD · [Recorded counts, log losses and paired intervals](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/experiments/suite/suite-contact-results-04.json) · `experiments/suite/suite-contact-results-04.json`
[^targets04]: PureTD · [Target margins, log loss and game-clustered intervals](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_targets.py#L19-L117) · `tools/suite04_targets.py`
[^blocks04]: PureTD · [Separation of scoring and training inputs](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tools/suite04_review.py#L76-L90) · `tools/suite04_review.py`
[^tests04]: PureTD · [Reversals, ties, clustered uncertainty and block isolation](https://github.com/HendrikReh/puretd/blob/bd671491ac1f523a37fe382b68950778d7c9ae57/tests/test_suite04.py#L68-L130) · `tests/test_suite04.py`
[^register04]: PureTD · [Development stop, sealed tests and next investigation](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L14-L26) · `experiments/suite/README.md`
[^archive04]: PureTD · [Contact 04 exclusions for future studies](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L204-L206) · `experiments/suite/README.md`
[^diagnose04]: PureTD · [Next diagnostic question for the archived games](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/README.md#L151) · `experiments/suite/README.md`
[^fit04]: PureTD · [Matched fits and fourth-epoch validation](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-fit-04.md) · `experiments/suite/suite-contact-fit-04.md`
[^fitrecord04]: PureTD · [Frozen exports, validation picks and paired checker PR](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-fit-04.json) · `experiments/suite/suite-contact-fit-04.json`
[^games04]: PureTD · [Development games, score audit and decision to stop](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-games-04.md) · `experiments/suite/suite-contact-games-04.md`
[^scores04]: PureTD · [Recorded scores, adjusted intervals and qualification outcome](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/experiments/suite/suite-contact-games-04.json) · `experiments/suite/suite-contact-games-04.json`
[^audit04]: PureTD · [Reconstruction of paired means and uncertainty](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/tools/suite_audit_games_04.py#L16-L47) · `tools/suite_audit_games_04.py`
[^gate04]: PureTD · [Development passers and independent qualification requirements](https://github.com/HendrikReh/puretd/blob/bae42a7975ac5d6a8b23854f97a666efda3901e4/tools/suite04_play.py#L80-L144) · `tools/suite04_play.py`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
