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
| Where did the Checker and Cube tabs go? | [Review and board previews](neondojo/analysis.md#how-do-i-read-the-selected-decision) → [Position rollouts](neondojo/rollouts.md#choose-the-question) |
| What does Undo remove after I save a mistake? | [Adding decisions to decks](neondojo/study.md#how-do-i-save-a-mistake) |
| How can I search for the position on the board? | [Exact Position ID search](neondojo/positions.md#how-do-i-find-this-board-in-the-library) |
| How do I reopen the dashboard after a restart? | [Local Control Room session](puretd/control-room.md#how-do-i-open-the-control-room) |
| Which PureTD tests need a reservation? | [Five verification profiles](playbooks/verification.md#which-puretd-profile-should-i-run) → [Reserve the Mac](playbooks/experiments.md#before-launch) |
| How do I continue a paused self-play run? | [Recovery file and saved schedule](puretd/control-room.md#after-an-interruption) |
| Does the validation bank exclude protected games? | [Collected games](puretd/training.md#can-i-use-a-collected-bank-for-validation) → [Frozen partitions](puretd/game-partitions.md) → [Experiment plan](playbooks/experiments.md#what-must-be-frozen-before-labeling) |
| Why did my deck switch to All flashcards? | [Saved deck and library identity](neondojo/study.md#why-did-the-deck-selection-change) |
| Can I cancel an AI report or retry a failed prompt? | [Report controls and time limits](neondojo/assessments.md#how-do-i-cancel-or-retry-an-assessment) |
| Which NeonGammon version does NeonDojo 3.1.2 use? | [Stage 13 and the pinned engine](suite/stage-13.md) |
| Why do two Stage 13 builds show different gammon chances? | [Race probabilities](suite/stage-13.md#why-can-race-probabilities-differ-between-builds) → [Matching extension](neongammon/analyzer.md#which-extension-should-i-load) |
| When is doubling free in match play? | [Score, cube and playing on](neongammon/search.md#when-is-a-double-free) |
| Did the new Stage 13 rollout beat 0.2 PR in matches? | [Held-out scores and unfinished test](metrics/stage-13-rollouts.md) → [Candidate filters and trial lengths](neongammon/rollouts.md#which-stage-13-moves-get-a-rollout) |
| When does an AI explanation call a checker trapped? | [Prime length and opposing points](neondojo/checker-explanations.md#when-is-a-checker-trapped) → [Cloud benchmark limitations](metrics/cloud-coaching.md) |
| Why does a cube decision return to an earlier play? | [Returning from a cube decision](neondojo/analysis.md#how-do-i-find-a-missing-decision) |
| Did the benchmark count decisions after a win? | [Archived sample and generator fixes](metrics/benchmark-pr.md) → [Search filters](neongammon/search.md) |
| Why is a move missing from review? | [Mistakes and missing evaluations](neondojo/analysis.md#how-do-i-find-a-missing-decision) → [Player selection](neondojo/positions.md#whose-decisions-am-i-searching) |
| Why does a source build require a newer extension? | [Extension ABI](neongammon/analyzer.md#which-extension-should-i-load) → [Rollout stopping](neongammon/rollouts.md#when-does-the-next-batch-run) |
| Does the desktop include the faster PureTD money search? | [Embedded version](puretd/interfaces.md#which-version-am-i-running) → [Measurement](puretd/search.md) |
| Does starting a dashboard run reserve the Mac? | [Control Room](puretd/control-room.md#what-does-the-dashboard-check) → [Reservation procedure](playbooks/experiments.md) |
| Can I install 3.0.0 on my Mac and keep my old library? | [Signed app](playbooks/macos-release.md) → [Library selection](neondojo/library.md#which-library-opens) → [Upgrade a copy](neondojo/library.md#how-do-i-open-an-older-library-safely) |
| Why does a local build open a different database? | [Startup paths](neondojo/desktop.md#how-does-the-desktop-open-a-library) → [Saved choices](neondojo/library.md#which-library-opens) |
| Why did an older NeonGammon job fail? | [Saved profile](neondojo/analysis.md#why-did-my-saved-job-fail-after-the-upgrade) → [Local rollout](neondojo/rollouts.md#can-i-resume-an-older-rollout) |
| What evidence goes into an AI report? | [Match assessments](neondojo/assessments.md) → [Desktop presets and environment defaults](neondojo/assessments.md#which-provider-receives-a-request) |
| What changed when Gemma 4 had more time to think? | [Judge decisions and latency](metrics/local-coaching.md) → [Thinking budget](neondojo/checker-explanations.md#how-do-i-interpret-a-local-thinking-budget) |
| Can the checker explainer see the best move? | [Prompt modes](neondojo/checker-explanations.md#can-the-model-see-the-best-move) → [Factual checks and repairs](neondojo/checker-explanations.md#what-happens-when-a-check-fails) |
| When does TachiAI clear a Crawford flag? | [Score and cube state](neondojo/positions.md#when-does-tachiai-keep-the-crawford-flag) |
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
| Which games can train the contact model? | [Contact 01 splits](suite/contact-study.md#which-games-can-each-stage-use) → [Experiment protocol](playbooks/experiments.md) → [Earlier exclusions](playbooks/experiments.md#where-are-the-earlier-exclusions) |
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
