---
type: Playbook
title: "Set up the two embedded engines"
description: "Check the build pin, wheel data and PureTD exports when a desktop engine cannot initialize."
tags: [neondojo, neongammon, puretd, setup, assets]
generated: { by: "codex/gpt-6", at: "2026-12-16T16:43:13Z" }
status: stable
stale_after: "2027-01-15T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:40:10Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#developer-setup"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: build
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/Cargo.toml#L23"
    title: "Backend dependency pins"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: engine-build
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/Cargo.toml#L10"
    title: "Native NeonGammon dependency pins"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision"
    title: "PureTD build revision"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: wheel
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/wheel-macos-arm64.sha256"
    title: "NeonGammon wheel manifest"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T10:01:04Z"
  - id: ngassets
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/native.rs#L145"
    title: "NeonGammon asset resolution"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
  - id: digests
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/assets.sha256"
    title: "PureTD asset manifest"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#puretd"
    title: "Engine settings, profiles and conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:02:25Z"
  - id: bundle-check
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/check_release_bundle.sh"
    title: "Packaged engine file checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T10:01:04Z"
  - id: launch12
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/Stage12.command"
    title: "Disposable Stage 12 launcher"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T08:08:54Z"
  - id: profile
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs"
    title: "NeonGammon snapshots and fingerprint checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T15:52:53Z"
---

Use this checklist for a source build on Apple Silicon macOS. The build needs Rust, Xcode with Metal and the sibling PureTD crates. Local packaging can finish even when it cannot find one or both sets of engine assets.[^dojo][^native][^bundle-check]

# Steps

1. From the NeonDojo root compare `git -C ../puretd rev-parse HEAD` with `tools/puretd/revision`. The backend and engine resolve `../puretd/rust` from that root. The recorded build revision is `1ee867cde9af5d30f75632e0949490af08ed47b3`. Keep the current [research checkout](experiments.md) available separately.[^build][^engine-build][^pin][^register]
2. Follow the verified wheel extraction instructions for NeonGammon 5.0.0. The expected layout under `NEONDOJO_NEONGAMMON_ASSETS` contains `models/` and `data/bearoff_1sided.db`. The runtime checks the override first, then bundled resources. The checkout fallback is for debug builds and tests. Compare the wheel against its own manifest.[^wheel][^native][^ngassets]
3. Point `NEONDOJO_PURETD_HOME` at the [two BGNV files and table](../puretd/exports.md). Check the package license and file digests. Build with `tools/build_local_desktop.sh --locked`, then run `tools/check_release_bundle.sh target/local-desktop/NeonDojo.app` to check both sets of files before launching Stage 12. Inspect the active version in **About NeonDojo**.[^digests][^settings][^dojo][^bundle-check]
4. For [Stage 12](../suite/stage-12.md), `tools/neongammon/Stage12.command` uses a disposable preview under `target/stage12/preview`. The launcher clears both asset overrides and uses the built app’s resources. Launch normally to return to Stage 11R. Check a failing profile’s version and fingerprint before retrying.[^launch12][^native][^profile]

[Playbooks](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md) · `README.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#developer-setup) · `docs/neongammon-native.md`
[^build]: NeonDojo · [Backend dependency pins](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/Cargo.toml#L23) · `backend/Cargo.toml`
[^engine-build]: NeonDojo · [Native NeonGammon dependency pins](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neongammon-engine/Cargo.toml#L10) · `crates/neongammon-engine/Cargo.toml`
[^pin]: NeonDojo · [PureTD build revision](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/revision) · `tools/puretd/revision`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#reserve-the-mac) · `experiments/suite/README.md`
[^wheel]: NeonDojo · [NeonGammon wheel manifest](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/wheel-macos-arm64.sha256) · `tools/neongammon/wheel-macos-arm64.sha256`
[^ngassets]: NeonDojo · [NeonGammon asset resolution](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/native.rs#L145) · `backend/src/engines/native.rs`
[^digests]: NeonDojo · [PureTD asset manifest](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/puretd/assets.sha256) · `tools/puretd/assets.sha256`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/settings.md#puretd) · `docs/reference/settings.md`
[^bundle-check]: NeonDojo · [Packaged engine file checks](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/check_release_bundle.sh) · `tools/check_release_bundle.sh`
[^launch12]: NeonDojo · [Disposable Stage 12 launcher](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/neongammon/Stage12.command) · `tools/neongammon/Stage12.command`
[^profile]: NeonDojo · [NeonGammon snapshots and fingerprint checks](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/engines/neongammon.rs) · `backend/src/engines/neongammon.rs`
