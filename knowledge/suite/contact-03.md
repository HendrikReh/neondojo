---
type: Reference
title: "Contact 03 stopped after training"
description: "Compare PureTD’s Contact 03 training weights, development scores and replay with the requirements for independent qualification."
tags: [suite, puretd, neondojo, neongammon, contact]
generated: { by: "codex/gpt-6", at: "2026-12-18T07:46:57Z" }
status: stable
stale_after: "2027-01-17T07:47:55Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-18T06:40:59Z" }
  - { by: "codex/gpt-6", at: "2026-12-18T07:47:55Z" }
sources:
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

PureTD trained both Contact 03 candidates. Neither reached the required gain of **+1.5 luck-adjusted mEq/game** against the original 5L-Wide Prob5 parent in development. PureTD stopped before independent qualification and kept the checker test sealed.[^fit03][^games03]

# What would Contact 03 test?

PureTD kept the [Contact 02](contact-02.md) weight limit of 9.6 units and the minimum of 1,024 confirmations. It rebuilt the exclusions for fresh games and planned to review every eligible training choice up to **6,144**. The budget assumed **5,760** choices.[^proposal03][^run03]

At the Contact 02 rate, the budget predicted about 1,121 confirmations from 5,760 reviews (approximate 95% prediction interval 1,030–1,212). That estimate assumed similar games and variation within games. Only the actual number confirmed determined whether training could start.[^proposal03][^estimate03][^budget03]

# How did Contact 03 qualify for training?

PureTD compared the GNUbg native 2-ply teacher’s move with the parent’s move in 64 paired trials per choice using the same dice for both alternatives. Confirmation required a luck-adjusted mean gain of at least 5 mEq and strictly more than twice the paired standard error.[^proposal03][^run03]

All **5,931** eligible training choices went through review (379,584 paired trials). **1,141 qualified**. The broad candidate used uniform weights. The targeted candidate divided 15% of 65,536 ranking units among the confirmed choices, about **8.616 units each**. Both trained on the same 65,536 decisions and used the prespecified fourth epoch.[^run03][^fit03]

# Why did Contact 03 stop after training?

On 8,192 validation decisions graded by the GNUbg native 2-ply teacher, targeted minus broad was +0.02686 [checker PR](../metrics/checker-benchmark.md) (95% interval +0.00650 to +0.04839). Lower PR is better. These validation scores did not select the checkpoints.[^fit03]

Each candidate played the parent on the same 5,000 dice streams, swapping seats once per stream. The 20,000 cubeless money games used raw native 0-ply (NeonGammon 1-ply) without search, bearoff lookup or specialists. Positive values favor the first model. The intervals use the 5,000 paired means.[^games03]

| Development comparison | Luck-adjusted mEq/game | 95% interval |
| --- | ---: | ---: |
| Broad minus parent | −0.473 | −1.291 to +0.345 |
| Targeted minus parent | −1.069 | −1.855 to −0.284 |
| Targeted minus broad | −0.596 | −1.281 to +0.089 |

To advance, a candidate needed complete games, an absolute luck z-score below 3, a mean gain of at least **+1.5 adjusted mEq/game** against the parent and a positive upper 95% bound. Both candidates passed the game and luck checks. Both means fell short, and even the upper bounds were below +1.5. The interval for targeted minus broad includes zero.[^proposal03][^games03]

Neither candidate advanced to independent Tier 1 games. PureTD kept all **58,528 checker test decisions** sealed and retained the original parent, routing and Stage 11R default.[^games03][^qualification03]

# What did the Contact 03 replay show?

Most of the loss on the original dice came from ordinary contact. Eight additional paired streams for each of 5,387 distinct changes gave 43,096 paired continuations. Across the original 5,000 pairs, the estimated contributions per original game were −0.203 adjusted mEq for broad (95% interval −0.543 to +0.137) and +0.013 for targeted (−0.310 to +0.335). Both intervals include zero. These continuations revisit the original positions and cannot establish strength on fresh games.[^diagnosis03]

Reserve the Contact 03 raw positions, review continuations, development dice streams and diagnostic records for future exclusion checks. Include both orientations and every legal successor.[^run03][^archive03][^diagnosis03]

[Next study, Contact 04](contact-04.md) · [Across the suite](index.md) · [All topics](../index.md)

[^proposal03]: PureTD · [Proposed fresh games, review budget and stopping rule](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-03.md) · `experiments/suite/suite-contact-03.md`
[^estimate03]: PureTD · [Contact 03 estimates at 64 trials per choice](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/experiments/suite/suite-contact-sizing-03.json#L74-L93) · `experiments/suite/suite-contact-sizing-03.json`
[^budget03]: PureTD · [Review target and prediction bounds from Contact 02 game totals](https://github.com/HendrikReh/puretd/blob/135fa130a155e9061592db3f5ffa0477c79b988b/tools/suite_contact_budget.py#L140-L182) · `tools/suite_contact_budget.py`
[^run03]: PureTD · [Contact 03 splits, paired review and training weights](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-run-03.md) · `experiments/suite/suite-contact-run-03.md`
[^fit03]: PureTD · [Fourth-epoch exports and validation against the teacher](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-fit-03.md) · `experiments/suite/suite-contact-fit-03.md`
[^games03]: PureTD · [Development games against the parent and the decision to stop](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-games-03.md) · `experiments/suite/suite-contact-games-03.md`
[^qualification03]: PureTD · [Prerequisites for independent Tier 1 games](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/tools/suite02_play.py#L179-L188) · `tools/suite02_play.py`
[^diagnosis03]: PureTD · [Contact 03 replay and additional paired continuations](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/suite-contact-diagnosis-03.md) · `experiments/suite/suite-contact-diagnosis-03.md`
[^archive03]: PureTD · [Contact 03 records reserved for future exclusions](https://github.com/HendrikReh/puretd/blob/a9115ba09af6918447adff1185d37acc416e4394/experiments/suite/README.md#L198-L201) · `experiments/suite/README.md`
