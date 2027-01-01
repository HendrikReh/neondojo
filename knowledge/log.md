# Bundle history

## 2026-12-31

### PureTD Control Room and local verification after 0.1.8

* Open a [local session](puretd/control-room.md#how-do-i-open-the-control-room) and check the [reservation for queued or resumed work](playbooks/experiments.md#before-launch).
* Choose a [verification profile](playbooks/verification.md#which-puretd-profile-should-i-run) and keep latency measurements separate from release checks.

### Source snapshots

* [NeonDojo at `c770f7f272fc`](https://github.com/HendrikReh/neondojo/tree/c770f7f272fcc3e946e141170d1378bd9f1de121)
* [NeonGammon at `e9584e0042d6`](https://github.com/HendrikReh/neongammon/tree/e9584e0042d6f3471ee863dcc72670d704395e9d)
* [PureTD at `10460673f504`](https://github.com/HendrikReh/puretd/tree/10460673f504932f99882f237d2fd5fe5b47e073)

## 2026-12-30

### Analysis after 3.1.2 and PureTD training tools after 0.1.8

* Follow the [match-wide mistake list](neondojo/analysis.md) to a [rollout](neondojo/rollouts.md), [deck](neondojo/study.md) or [library search](neondojo/positions.md).
* Distinguish [continuing a paused run](puretd/control-room.md) from starting with saved weights.
* Check [collected games](puretd/training.md), [frozen game partitions and coverage](puretd/game-partitions.md) and the [experiment plan](playbooks/experiments.md) before interpreting validation results.

### Source snapshots

* [NeonDojo at `c770f7f272fc`](https://github.com/HendrikReh/neondojo/tree/c770f7f272fcc3e946e141170d1378bd9f1de121)
* [NeonGammon at `e9584e0042d6`](https://github.com/HendrikReh/neongammon/tree/e9584e0042d6f3471ee863dcc72670d704395e9d)
* [PureTD at `d495f5059a79`](https://github.com/HendrikReh/puretd/tree/d495f5059a79676477e74afbd2b84a0797b90ab1)

## 2026-12-25

### Stage 13 in NeonDojo 3.1.2

* [NeonDojo 3.1.2 still uses NeonGammon 6.0.0](suite/stage-13.md). The release pins the same engine introduced in 3.0.0, before the standalone race correction.

### Assessment cancellation and standalone Stage 13 changes

* Check the [saved deck selection](neondojo/study.md) when switching libraries.
* Follow [report cancellation and evidence checks](neondojo/assessments.md) and compare the time limit for [checker explanations](neondojo/checker-explanations.md).
* Distinguish the [embedded model](suite/stage-13.md) from the [standalone extension](neongammon/analyzer.md). Check [free doubles and reply limits](neongammon/search.md), [Full Strength depths](neongammon/simulation.md) and [rollout branches](neongammon/rollouts.md).
* Separate the [held-out rollout comparison](metrics/stage-13-rollouts.md) from tuning on close decisions and the ungraded fresh matches.

### Source snapshots

* [NeonDojo at `3c4553c37d99`](https://github.com/HendrikReh/neondojo/tree/3c4553c37d9954e85e3d9f98d52088ac096d5fb4)
* [NeonGammon at `e9584e0042d6`](https://github.com/HendrikReh/neongammon/tree/e9584e0042d6f3471ee863dcc72670d704395e9d)
* [PureTD at `5e4d5014ba67`](https://github.com/HendrikReh/puretd/tree/5e4d5014ba672d94aabfea722fe0b217a409e03a)

## 2026-12-24

### NeonDojo 3.1.2 and subsequent source changes

* Follow a [cube decision](neondojo/analysis.md) back to its play and check the [saved Claude model](neondojo/assessments.md). The [cloud comparison](metrics/cloud-coaching.md) predates the new [prime descriptions](neondojo/checker-explanations.md).
* Compare the [PureTD 0.1.8 build pin](playbooks/desktop-setup.md), [saved profiles](puretd/interfaces.md), [standalone timings](puretd/search.md) and [Control Room version](puretd/control-room.md).
* Check the standalone NeonGammon [filter threads](neongammon/search.md), [GNUbg sessions](neongammon/simulation.md) and [historical Benchmark PR sample](metrics/benchmark-pr.md).

### Source snapshots

* [NeonDojo at `c2402ebcb697`](https://github.com/HendrikReh/neondojo/tree/c2402ebcb697be0745b69bad20118e1df94757c3)
* [NeonGammon at `bc24d76a84b6`](https://github.com/HendrikReh/neongammon/tree/bc24d76a84b6df038fc696065d7eb380cbd9002f)
* [PureTD at `5e4d5014ba67`](https://github.com/HendrikReh/puretd/tree/5e4d5014ba672d94aabfea722fe0b217a409e03a)

## 2026-12-23

### PureTD 0.1.7 and NeonGammon source checks

* Updated the [desktop build revision](playbooks/desktop-setup.md) and [Rust dependencies](puretd/interfaces.md) after NeonDojo adopted PureTD 0.1.7. The [money search measurements](puretd/search.md) cover the standalone engine.
* Clarified when a [Stage 13 analyzer](neongammon/analyzer.md) reuses loaded weights and which [rollout options](neongammon/rollouts.md) the source build rejects.

### Source snapshots

* [NeonDojo at `45fa59ea2502`](https://github.com/HendrikReh/neondojo/tree/45fa59ea25025ed939cdced158495aaee913fec5)
* [NeonGammon at `59bc5a4d763d`](https://github.com/HendrikReh/neongammon/tree/59bc5a4d763dfd50750c0198b12efb3596d06cf1)
* [PureTD at `4c85adf1c2d2`](https://github.com/HendrikReh/puretd/tree/4c85adf1c2d2372bdc2ccee3c6d1c62b4f4fc187)

## 2026-12-22

### Desktop review, standalone engines and shared experiments

* Traced [review filters](neondojo/analysis.md), [player selection](neondojo/positions.md), [saved rollouts](neondojo/rollouts.md), [live feedback](neondojo/play.md), [profile changes](neondojo/engines.md) and [interrupted dialogs](neondojo/desktop.md) in the NeonDojo checkout.
* Updated [assessment completion](neondojo/assessments.md), [checker repairs](neondojo/checker-explanations.md) and the model defaults source for [local coaching](metrics/local-coaching.md).
* Separated NeonGammon 6.0.0 from unreleased [extension changes](neongammon/analyzer.md), [batch validation](neongammon/boards.md), [rollout stopping](neongammon/rollouts.md) and [build checks](playbooks/verification.md).
* Compared [PureTD versions](puretd/interfaces.md), documented [money search measurements](puretd/search.md) and [sampling options](puretd/training.md), and linked the [Control Room](puretd/control-room.md) to the [reservation procedure](playbooks/experiments.md).

### Source snapshots

* [NeonDojo at `093b990636e0`](https://github.com/HendrikReh/neondojo/tree/093b990636e098c67d54d644abce13cc4f4594d0)
* [NeonGammon at `307aec2b29ef`](https://github.com/HendrikReh/neongammon/tree/307aec2b29ef056a1b3551c110504d0adc397e0c)
* [PureTD at `b598e0af084b`](https://github.com/HendrikReh/puretd/tree/b598e0af084bef9178af93cb4b7c61cefd6eb4c5)

## 2026-12-21

### AI provider selection and local coaching evidence

* Updated [AI assessments](neondojo/assessments.md) for cloud presets, environment priority and local defaults. Separated [thinking budgets](neondojo/checker-explanations.md#how-do-i-interpret-a-local-thinking-budget) from repair attempts.
* Added the [Gemma 4 comparison](metrics/local-coaching.md) with judge counts and response times. Eight runs reused the same 18 positions.

### Source snapshots

* [NeonDojo at `2d2b058a0fe8`](https://github.com/HendrikReh/neondojo/tree/2d2b058a0fe8c032476dd5e850c36b3486ddcad5)
* [NeonGammon at `e04a8e592582`](https://github.com/HendrikReh/neongammon/tree/e04a8e5925821bc34a56490b854765882d93bc37)
* [PureTD at `bc50acbf1210`](https://github.com/HendrikReh/puretd/tree/bc50acbf121095df46676dacaa8a6741d11d19ec)

## 2026-12-20

### AI explanations, match context and saved jobs

* Added [AI assessments](neondojo/assessments.md) and [checker explanations](neondojo/checker-explanations.md) with facts schema 1.2, prompt isolation and optional repair.
* Documented TachiAI’s Crawford checks in [decision context](neondojo/positions.md). Explained how to restart incompatible [analysis jobs](neondojo/analysis.md) and [local rollouts](neondojo/rollouts.md).
* Linked the [experiment protocol](playbooks/experiments.md) to the archived Stage 12.4 exclusions and documented shared compute capacity.

### Source snapshots

* [NeonDojo at `cd4502dcd8ce`](https://github.com/HendrikReh/neondojo/tree/cd4502dcd8ce2a966429008b596153c7f5e658a6)
* [NeonGammon at `e04a8e592582`](https://github.com/HendrikReh/neongammon/tree/e04a8e5925821bc34a56490b854765882d93bc37)
* [PureTD at `ba0708785eeb`](https://github.com/HendrikReh/puretd/tree/ba0708785eeb7c0bf6b3356be0d7b64a129c4a41)

### Review of the NeonDojo 3.0 refresh

* Checked the 2026-12-19 pages against their sources and marked them verified. Changes merged since then left [play](neondojo/play.md) claiming that older Full Strength sessions keep their depth. NeonDojo 3.0.0 cannot resume NeonGammon work saved by 2.12.0. The [library page](neondojo/library.md) now says so and notes that 3.0.0 keeps schema 21. [Timing evidence](metrics/checker-latency.md) describes the retired Stage 12 search in the past tense.

### Source snapshots

* [NeonDojo at `294ba3663b17`](https://github.com/HendrikReh/neondojo/tree/294ba3663b176192df086a04a325c5b38b870d3e)

## 2026-12-19

### NeonDojo 3.0 and NeonGammon 6.0

* Updated the [project map](suite/projects.md) and [depth conventions](suite/depth.md). Added [Stage 13](suite/stage-13.md) and separated the retired [Stage 12](suite/stage-12.md), [Snake study](suite/snake-study.md), [centered offers](metrics/centered-offers.md) and [timing evidence](metrics/checker-latency.md).
* Traced [desktop startup](neondojo/desktop.md) to [library selection and upgrades](neondojo/library.md). Documented [signed releases](playbooks/macos-release.md), [engine setup](playbooks/desktop-setup.md) and [local verification](playbooks/verification.md).
* Updated [engine profiles](neondojo/engines.md), [analysis](neondojo/analysis.md), [play](neondojo/play.md), [position rollouts](neondojo/rollouts.md) and [dice luck](metrics/dice-equity.md).
* Distinguished the standalone [analyzer](neongammon/analyzer.md), [board options](neongammon/boards.md), [routing](neongammon/routing.md), [search](neongammon/search.md), [bearoff table](neongammon/bearoff.md) and [training tests](neongammon/training.md). Covered [paired cube errors](neongammon/rollouts.md), [head-to-head play](neongammon/simulation.md) and the [PureTD policy](neongammon/puretd-policy.md).

### Contact 04 development decision

* Updated [Contact 04](suite/contact-04.md) with the three fits, validation and 30,000 development games. No candidate qualified. The independent games and checker test stayed sealed.

### Source snapshots

* [NeonDojo at `bf4abab74f3e`](https://github.com/HendrikReh/neondojo/tree/bf4abab74f3e84b3a717a29692d90963d3112769)
* [NeonGammon at `e04a8e592582`](https://github.com/HendrikReh/neongammon/tree/e04a8e5925821bc34a56490b854765882d93bc37)
* [PureTD at `b0dbae3a4942`](https://github.com/HendrikReh/puretd/tree/b0dbae3a4942e790027a64bab3c2a78a1f150f49)

## 2026-12-18

### Contact 04 paired review

* Added [Contact 04](suite/contact-04.md) with the three target rules, the two completed checks and the planned strength comparisons. Linked the [Contact 03 development results](suite/contact-03.md#why-did-contact-03-stop-after-training) to the new study.

### Source snapshots

* [NeonDojo at `bf5eae5c98a1`](https://github.com/HendrikReh/neondojo/tree/bf5eae5c98a197821cebb46c7e8c2c315c84819c)
* [NeonGammon at `7ffeac9c980c`](https://github.com/HendrikReh/neongammon/tree/7ffeac9c980c6970dabaf26dc79e05a0ef14a18c)
* [PureTD at `bd671491ac1f`](https://github.com/HendrikReh/puretd/tree/bd671491ac1f523a37fe382b68950778d7c9ae57)

### Separate citations for the contact studies

* Split [Contact 02](suite/contact-02.md) and [Contact 03](suite/contact-03.md) into individual references. [Contact 01](suite/contact-study.md) keeps its existing section links working. Each study keeps its own pinned evidence.

### Source snapshots

* [NeonDojo at `ad3fcda8da3f`](https://github.com/HendrikReh/neondojo/tree/ad3fcda8da3f58d8b269f9ff6946e0c7ffffd0bb)
* [NeonGammon at `7ffeac9c980c`](https://github.com/HendrikReh/neongammon/tree/7ffeac9c980c6970dabaf26dc79e05a0ef14a18c)
* [PureTD at `a9115ba09af6`](https://github.com/HendrikReh/puretd/tree/a9115ba09af6918447adff1185d37acc416e4394)

## 2026-12-17

### Contact 03 development games and replay

* Recorded the [completed training review and development games](suite/contact-study.md#why-did-contact-03-stop-after-training). Both candidates stopped before independent qualification. The [replay](suite/contact-study.md#what-did-the-contact-03-replay-show) used the original positions.

### Source snapshots

* [NeonDojo at `bdc741a2b1bb`](https://github.com/HendrikReh/neondojo/tree/bdc741a2b1bb2530376d8e8ab6cb120791492fd6)
* [NeonGammon at `7ffeac9c980c`](https://github.com/HendrikReh/neongammon/tree/7ffeac9c980c6970dabaf26dc79e05a0ef14a18c)
* [PureTD at `a9115ba09af6`](https://github.com/HendrikReh/puretd/tree/a9115ba09af6918447adff1185d37acc416e4394)

### Contact 02 results and Contact 03 proposal

* Explained [why Contact 02 stopped before training](suite/contact-study.md#why-did-contact-02-stop-before-training) and which games remain sealed. Separated the [proposed Contact 03 review budget](suite/contact-study.md#what-would-contact-03-test) from measured results.

### Source snapshots

* [NeonDojo at `bdc741a2b1bb`](https://github.com/HendrikReh/neondojo/tree/bdc741a2b1bb2530376d8e8ab6cb120791492fd6)
* [NeonGammon at `7ffeac9c980c`](https://github.com/HendrikReh/neongammon/tree/7ffeac9c980c6970dabaf26dc79e05a0ef14a18c)
* [PureTD at `135fa130a155`](https://github.com/HendrikReh/puretd/tree/135fa130a155e9061592db3f5ffa0477c79b988b)

### Contact 01 replay and proposed follow-up

* Separated the [retrospective estimates](suite/contact-study.md#what-did-the-replay-explain) from the original strength test and outlined the [Contact 02 proposal](suite/contact-study.md#what-would-contact-02-test). Both Contact 01 candidates remain stopped.

### Source snapshots

* [NeonDojo at `061a8bdc52cb`](https://github.com/HendrikReh/neondojo/tree/061a8bdc52cbf154bd165ff0ecdab87995d96d0a)
* [NeonGammon at `7ffeac9c980c`](https://github.com/HendrikReh/neongammon/tree/7ffeac9c980c6970dabaf26dc79e05a0ef14a18c)
* [PureTD at `158157dfb637`](https://github.com/HendrikReh/puretd/tree/158157dfb637cc7973896cdf093ec061312f0761)

### Contact evaluation and merge checks

* Recorded the [completed contact comparison](suite/contact-study.md#why-did-both-candidates-stop). Neither candidate passed Tier 1. Keep the opened games and paired dice streams out of future tests.
* Distinguished the [required GitHub status](playbooks/verification.md#which-check-allows-a-merge) for every NeonDojo PR from the extra audits for changes to this bundle.

### Source snapshots

* [NeonDojo at `3d2c7df7d374`](https://github.com/HendrikReh/neondojo/tree/3d2c7df7d374414dbc0aa4d923ff4ecd9fdd4c1f)
* [NeonGammon at `035d21271484`](https://github.com/HendrikReh/neongammon/tree/035d21271484aad9671b963e66f719da7d104229)
* [PureTD at `05cd428d4d99`](https://github.com/HendrikReh/puretd/tree/05cd428d4d990c77c8a12b5491a8971deacb568d)

### Earlier development results and verification

* Explained [common decisions and linked XG depth](metrics/performance-rating.md) and separated [one-ply cash recommendations](metrics/centered-offers.md) from whole-game scores.
* Added the [four-ply checker timings](metrics/checker-latency.md) and [shared contact study](suite/contact-study.md). Stage 11R remains the default.
* Documented the [knowledge check before merging](playbooks/verification.md). The [routing](neongammon/routing.md) and [Stage 12](suite/stage-12.md) examples received a new automated source review.
* Checked the five new or revised concepts against their cited sources. PureTD’s [paired development results](https://github.com/HendrikReh/puretd/blob/a7d86421b72f76f419de16957a492f9874b31010/experiments/suite/suite-contact-01.md#development-results) cover 12,888 validation decisions. The parent scored 0.869271 checker PR, broad 0.830347 and targeted 0.826978. Both candidates still need independent evaluation.

### Source snapshots

* [NeonDojo at `3b8520a0193f`](https://github.com/HendrikReh/neondojo/tree/3b8520a0193f3498838a4a1d75ba00535b47d694)
* [NeonGammon at `19cefc71c67e`](https://github.com/HendrikReh/neongammon/tree/19cefc71c67e13eb03c92b5090fb312b75bb5301)
* [PureTD at `a7d86421b72f`](https://github.com/HendrikReh/puretd/tree/a7d86421b72f76f419de16957a492f9874b31010)

## 2026-12-16

* Clarified why [Snake counts a checker on the bar as trapped](neongammon/routing.md) while [Stage 12 counts only points 19–24 toward the home-board minimum](suite/stage-12.md).
* Corrected the [training reference](neongammon/training.md) to distinguish exact comparisons from the `1e-6` absolute tolerance for selected extended inputs. An automated review checked all 40 concepts against their cited Git revisions.
* Recorded the author and commit time of the last change to each source file at the pinned revision. Review metrics, playbooks, suite guidance, engine selection, routing, specialist training and model exports in 30 days. Review the remaining references in 90 days.
* Clarified [which engine runs](suite/projects.md), how [Snake qualifies with empty bars](neongammon/routing.md) and when [Stage 12 keeps the specialist](suite/stage-12.md) during search.
* Added [shared match comparisons](metrics/performance-rating.md) and explained why decision counts can differ across profiles.
* Updated [centered offers](metrics/centered-offers.md), [checker scores](metrics/checker-benchmark.md) and [Snake controls](suite/snake-study.md) with the latest reported evidence. These results leave Stage 11R as the default.

### Source snapshots

* [NeonDojo at `a9b4f5e585ba`](https://github.com/HendrikReh/neondojo/tree/a9b4f5e585ba20a4d65ac96eae685a88ce1acaf7)
* [NeonGammon at `0e18f8ef7f44`](https://github.com/HendrikReh/neongammon/tree/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa)
* [PureTD at `1db3fa51024c`](https://github.com/HendrikReh/puretd/tree/1db3fa51024ca3779494efc676791c65869d8f3a)

### Initial bundle and review

* Clarified the [centered offer sample sizes](metrics/centered-offers.md) and added the [local app bundle check](playbooks/desktop-setup.md).
* Created the [NeonGammonSuite knowledge base](index.md) in OKF 0.3 with 40 concepts from the three local repositories.
* Recorded source revisions for the handbooks, implementation, tests and experiment register. The bundle contains no engine weights, private match files or raw experiment banks.

### Initial source snapshots

* [NeonDojo at `ee9be65df568`](https://github.com/HendrikReh/neondojo/tree/ee9be65df568b823659fb485a807a6eed611dc33)
* [NeonGammon at `0e18f8ef7f44`](https://github.com/HendrikReh/neongammon/tree/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa)
* [PureTD at `c4da1fd12aad`](https://github.com/HendrikReh/puretd/tree/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9)

The research snapshot of PureTD is distinct from [NeonDojo’s build pin](playbooks/desktop-setup.md). The [standalone engine](neongammon/analyzer.md) and its pinned release wheel also have separate revisions.
