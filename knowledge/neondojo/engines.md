---
type: Reference
title: "Engine profiles and local measurements"
description: "Separate the engine selected for analysis, live play, a timing benchmark or a paired duel."
tags: [neondojo, engines, configuration, benchmarks]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
  - id: provider
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/provider.rs#L90"
    title: "Engine identifiers and capabilities"
  - id: config
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/shared/configuration-options.json"
    title: "Shared engine and configuration options"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md"
    title: "Engine settings, profiles and conventions"
  - id: backup
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#engine-benchmark"
    title: "Backups, benchmarks and engine duels"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#use-in-neondojo"
    title: "Native NeonGammon integration and experiments"
  - id: extras
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs"
    title: "Backup, restore and benchmark entry points"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs"
    title: "NeonGammon snapshots and fingerprint checks"
---

NeonGammon is the built-in default. PureTD runs as a separate embedded engine. GNUbg and TachiAI require local installations. **Settings → Analysis** and **Settings → Playing** set independent defaults for future work. Engine capabilities and thread choices depend on the operation.[^dojo][^provider][^config][^settings]

# Choose the evidence

* **Extras → Benchmark** measures analysis or turn latency under its own protocol. The NeonGammon reference uses four analysis threads and two play threads. Compare like settings and [effective depths](../suite/depth.md).[^backup][^native]
* **Extras → Engine duels** plays point matches or cubeless money games. The default paired setup swaps sides using the same per-game dice sequences. Independent mode draws fresh sequences. Keep both legs together when reporting a pair.[^backup][^extras]
* **About NeonDojo** identifies the active model. The saved version and asset fingerprint matter when reopening an experiment. A mismatched fingerprint can block a saved job. Follow the [asset checklist](../playbooks/desktop-setup.md) for missing data.[^profile][^native]

[NeonDojo](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md) · `README.md`
[^provider]: NeonDojo · [Engine identifiers and capabilities](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/provider.rs#L90) · `backend/src/engines/provider.rs`
[^config]: NeonDojo · [Shared engine and configuration options](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/shared/configuration-options.json) · `shared/configuration-options.json`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md) · `docs/reference/settings.md`
[^backup]: NeonDojo · [Backups, benchmarks and engine duels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#engine-benchmark) · `docs/reference/extras.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#use-in-neondojo) · `docs/neongammon-native.md`
[^extras]: NeonDojo · [Backup, restore and benchmark entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs) · `backend/src/facade/extras.rs`
[^profile]: NeonDojo · [NeonGammon snapshots and fingerprint checks](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs) · `backend/src/engines/neongammon.rs`
