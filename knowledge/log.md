# Bundle history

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
