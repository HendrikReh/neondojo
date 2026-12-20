---
okf_version: "0.3"
title: "NeonGammonSuite knowledge base"
description: "Use this bundle to trace NeonDojo, NeonGammon and PureTD behavior from a recorded decision to the engine, model and evidence behind it."
license: "/LICENSE"
---

# NeonGammonSuite knowledge base

Start with the [project map](suite/projects.md) or go straight to a question.

| Question | Follow the evidence |
| --- | --- |
| Can I install 3.0.0 on my Mac and keep my old library? | [Signed app](playbooks/macos-release.md) → [Library selection](neondojo/library.md#which-library-opens) → [Upgrade a copy](neondojo/library.md#how-do-i-open-an-older-library-safely) |
| Why does a local build open a different database? | [Startup paths](neondojo/desktop.md#how-does-the-desktop-open-a-library) → [Saved choices](neondojo/library.md#which-library-opens) |
| Why is my match missing a rating? | [Analysis coverage](neondojo/analysis.md) → [Eligible sides](neondojo/play.md) → [PR denominator](metrics/performance-rating.md) |
| How do I compare profiles on the same matches? | [Engine profiles](neondojo/engines.md) → [Common decisions and linked XG results](metrics/performance-rating.md) |
| Why do two engines disagree on a move? | [Decision context](neondojo/positions.md) → [Ply conversion](suite/depth.md) → [Investigation steps](playbooks/disagreement.md) |
| Which player does this board represent? | [NeonGammon board](neongammon/boards.md) → [PureTD successor](puretd/boards.md) → [Prob5 output](puretd/models.md) |
| Which evaluator is running? | [Stage 13](suite/stage-13.md) → [Standalone models](neongammon/analyzer.md) → [Python hybrid](neongammon/puretd-policy.md) |
| How do I compare two players with the same luck reference? | [Head-to-head simulation](neongammon/simulation.md#compare-two-policies) → [Stored dice luck](metrics/dice-equity.md) |
| What does the cube gap error measure? | [Paired cube trials](neongammon/rollouts.md#how-uncertain-is-the-cube-gap) → [Desktop checker trials](neondojo/rollouts.md) |
| When did the retired Stage 12 profile use Snake? | [Prime, home board and bar](neongammon/routing.md) → [Contact search](suite/stage-12.md) → [Stage 12.6 experiment](suite/snake-study.md) |
| What happened to my review date? | [Native cards](neondojo/study.md) → [Anki review exchange](neondojo/anki.md) |
| Did Stage 12.6 change the app? | [Snake selection](suite/snake-study.md) → [Centered offers](metrics/centered-offers.md) → [Desktop profile](suite/stage-12.md) |
| How long did Stage 12 four-ply analysis take? | [Search depth](suite/depth.md) → [Checker latency](metrics/checker-latency.md) |
| Which games can train the contact model? | [Contact 01 splits](suite/contact-study.md#which-games-can-each-stage-use) → [Experiment protocol](playbooks/experiments.md) |
| Why did both Contact 01 candidates stop? | [Held-out results](suite/contact-study.md#why-did-both-candidates-stop) → [Playing strength](metrics/playing-strength.md) |
| Why did Contact 02 stop before training? | [Review results and weight limit](suite/contact-02.md#why-did-contact-02-stop-before-training) → [Contact 03 budget](suite/contact-03.md#what-would-contact-03-test) |
| Why did Contact 03 stop after training? | [Development games](suite/contact-03.md#why-did-contact-03-stop-after-training) → [Replay](suite/contact-03.md#what-did-the-contact-03-replay-show) |
| Why did Contact 04 stop despite lower prediction loss? | [Training targets](suite/contact-04.md#how-do-the-three-targets-differ) → [Paired loss checks](suite/contact-04.md#why-could-training-proceed) → [Validation](suite/contact-04.md#what-did-the-three-fits-show) → [Development games](suite/contact-04.md#why-did-contact-04-stop-in-development) → [Sealed tests](suite/contact-04.md#what-remains-untested) |
| Does a result support adoption? | [Checker evidence](metrics/checker-benchmark.md) → [Strength gates](metrics/playing-strength.md) → [Suite protocol](playbooks/experiments.md) |

## Browse by topic

* [Across the suite](suite/index.md) - Find the responsible project, translate depth labels and compare Stage 13 with historical experiments.
* [NeonDojo](neondojo/index.md) - Follow a match from import through analysis, play and spaced review in the native Mac app.
* [NeonGammon](neongammon/index.md) - Use the standalone API and trace board conversion, routing, search, rollouts and simulation.
* [PureTD](puretd/index.md) - Connect self-play training and model exports to the C, Rust and Python interfaces.
* [Metrics and evidence](metrics/index.md) - Check units, denominators, uncertainty and the limits of historical measurements.
* [Playbooks](playbooks/index.md) - Set up the engines, investigate a disagreement, verify changes or coordinate an experiment.

## Sources and review

The [verification guide](playbooks/verification.md) covers the read-only bundle audit and the [required GitHub status](playbooks/verification.md#which-check-allows-a-merge). The [history](log.md) records all three source revisions for each update. Each footnote links to a file at the cited commit. Opening private sources requires repository access. Use the paths in the footnotes to locate the same files in a local checkout.

Check each concept’s `generated`, `verified`, `status` and `stale_after` fields. A review covers the current text only if it is at least as recent as the generation time. The recorded Codex reviews are automated source checks. OKF validation checks the bundle structure. Historical measurements are sourced reports, with no executable attestations.
