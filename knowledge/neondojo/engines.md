---
type: Reference
title: "Engine profiles and local measurements"
description: "Choose an engine and check which profile settings a running analysis or live match keeps."
tags: [neondojo, engines, configuration, benchmarks]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:10:31Z" }
status: stable
stale_after: "2027-01-22T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T07:52:40Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L31"
    title: "NeonDojo 3.0.0 release and system requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: provider
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/provider.rs#L90"
    title: "Engine identifiers and capabilities"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T05:22:50Z"
  - id: config
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json"
    title: "Engine settings and choices"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/settings.md"
    title: "Defaults for analysis and play"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: backup
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#engine-benchmark"
    title: "Backups, benchmarks and engine duels"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:07:15Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27"
    title: "NeonGammon 6.0.0 in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: extras
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs"
    title: "Backup, restore and benchmark entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T08:49:56Z"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/neongammon.rs"
    title: "Version and model fingerprint"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: behavior
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior"
    title: "Stage 13 behavior in the desktop app"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: manage
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/docs/reference/settings.md#L151-L157"
    title: "Switching, saving and deleting profiles"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T13:10:50Z"
  - id: cache
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/asset_cache.rs"
    title: "Per-key loading and retry tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-21T21:33:24Z"
  - id: tdcache
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/puretd.rs#L212"
    title: "PureTD engine cache"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T13:12:35Z"
  - id: taicache
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/tachiai.rs#L149"
    title: "TachiAI evaluator cache"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T09:35:07Z"
---

NeonGammon 6.0.0 uses [Stage 13](../suite/stage-13.md) for all built-in NeonGammon profiles and is the default on a fresh install.[^native] PureTD runs as a separate embedded engine. GNUbg requires a local installation. **Settings → Analysis** and **Settings → Playing** set independent defaults for future work. Engine capabilities and thread choices depend on the operation.[^dojo][^provider][^config][^settings]

# Choose the evidence

* **Extras → Benchmark** measures analysis or turn latency under its own protocol. The NeonGammon reference uses four analysis threads and two play threads. Compare like settings and [effective depths](../suite/depth.md).[^backup][^native]
* **Extras → Engine duels** plays point matches or cubeless money games. The default paired setup swaps sides using the same per-game dice sequences. Independent mode draws fresh sequences. In cubeless money duels Stage 13 caps the cube at one and disables Jacoby and beavers.[^behavior] Keep both legs together when reporting a pair.[^backup][^extras]
* **About NeonDojo** identifies the active model. The saved version and asset fingerprint matter when reopening an experiment. A mismatched fingerprint can block a saved job. Follow the [asset checklist](../playbooks/desktop-setup.md) for missing data.[^profile][^native]

# Which changes affect a running match?

In **Settings → Profiles**, **Save in profile** updates the selected profile and **Save as new profile** creates another. **Reset all changes** restores the active profile’s saved values. Only inactive profiles can be deleted. Running analyses and live matches keep the settings they captured at startup.[^manage]

PureTD and TachiAI reuse loaded engines by cache key. The first caller loads under a lock for that key. Other keys can load independently. A failed load leaves the slot empty so the next request can retry.[^cache][^tdcache][^taicache]

[NeonDojo](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo 3.0.0 release and system requirements](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L31) · `README.md`
[^provider]: NeonDojo · [Engine identifiers and capabilities](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/provider.rs#L90) · `backend/src/engines/provider.rs`
[^config]: NeonDojo · [Engine settings and choices](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/shared/configuration-options.json) · `shared/configuration-options.json`
[^settings]: NeonDojo · [Defaults for analysis and play](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/reference/settings.md) · `docs/reference/settings.md`
[^backup]: NeonDojo · [Backups, benchmarks and engine duels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#engine-benchmark) · `docs/reference/extras.md`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
[^extras]: NeonDojo · [Backup, restore and benchmark entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs) · `backend/src/facade/extras.rs`
[^profile]: NeonDojo · [Version and model fingerprint](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/neongammon.rs) · `backend/src/engines/neongammon.rs`
[^behavior]: NeonDojo · [Stage 13 behavior in the desktop app](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#engine-behavior) · `docs/neongammon-native.md`
[^manage]: NeonDojo · [Switching, saving and deleting profiles](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/docs/reference/settings.md#L151-L157) · `docs/reference/settings.md`
[^cache]: NeonDojo · [Per-key loading and retry tests](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/asset_cache.rs) · `backend/src/engines/asset_cache.rs`
[^tdcache]: NeonDojo · [PureTD engine cache](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/puretd.rs#L212) · `backend/src/engines/puretd.rs`
[^taicache]: NeonDojo · [TachiAI evaluator cache](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/engines/tachiai.rs#L149) · `backend/src/engines/tachiai.rs`
