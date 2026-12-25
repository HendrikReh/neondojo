---
type: Playbook
title: "Set up the two embedded engines"
description: "Check the NeonGammon 6.0.0 and PureTD 0.1.8 build pins, Apple CPU support and required assets."
tags: [neondojo, neongammon, puretd, setup, assets]
generated: { by: "codex/gpt-6", at: "2026-12-24T17:13:11Z" }
status: stable
stale_after: "2027-01-24T18:32:33Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2026-12-25T18:32:33Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/README.md"
    title: "System requirements and local desktop build"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L3-L27"
    title: "NeonGammon 6.0.0 in NeonDojo"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: build
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/Cargo.toml"
    title: "PureTD path dependencies"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: engine-build
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs"
    title: "Source resolution and C++ build"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: pin
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/revision"
    title: "PureTD build revision"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: wheel
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/wheel-macos-arm64.sha256"
    title: "Wheel manifest"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: ngassets
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L32-L104"
    title: "Asset lookup and model checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: digests
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/assets.sha256"
    title: "PureTD asset manifest"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: settings
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/settings.md#puretd"
    title: "Engine settings, profiles and conventions"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T08:18:39Z"
  - id: bundle-check
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/check_release_bundle.sh"
    title: "Packaged engine checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: cpu
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/src/cpu.rs"
    title: "Apple CPU feature guard"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: setup
    resource: "https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L29-L79"
    title: "Verified model, checkout layout and packaging"
    author: "human:HendrikReh"
    last_modified: "2026-12-24T04:14:46Z"
  - id: ngpin
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/revision"
    title: "NeonGammon pin"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: extract
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/extract_assets.py"
    title: "Verified asset extraction"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: packaging
    resource: "https://github.com/HendrikReh/neondojo/blob/45fa59ea25025ed939cdced158495aaee913fec5/tools/package_macos_app.sh#L145-L179"
    title: "PureTD directory selection, license fallback and missing files"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
---

Build the current NeonDojo checkout on Apple Silicon M2 or later with macOS 14+, Rust and Xcode with Metal. The app checks `hw.optional.arm.FEAT_I8MM` before using the Stage 13 kernels. On M1 use the [2.12.0 release](macos-release.md).[^dojo][^native][^cpu]

# Steps

1. Compare the sibling checkouts with the two recorded revisions. The C++17 build uses NeonGammon `912ddcd09910e435c551923c7634f79216aeca1e` via `NEONDOJO_NEONGAMMON_SRC`, `../neongammon` or `../bgsage`. The backend expects `../puretd/rust` at PureTD 0.1.8 (`7157690a32a85ef6dcb91f6effd110651057e179`). Keep the [research checkout](experiments.md) separate when it has moved ahead.[^setup][^engine-build][^ngpin][^pin][^build]
2. Follow the verified wheel extraction procedure for NeonGammon 6.0.0. Use the cp312 arm64 wheel with `tools/neongammon/extract_assets.py` and the matching SHA-256 manifest. The only required NeonGammon model is `models/sl_s13_cubeful.dcfn`.[^setup][^wheel][^extract]
3. Point `NEONDOJO_NEONGAMMON_ASSETS` at the directory containing `models/`, or use the bundled `NeonDojo.app/Contents/Resources/neongammon`. Only debug builds and tests can fall back to `local-data/neongammon-6.0.0/assets`. [Stage 13](../suite/stage-13.md) needs no bearoff database. For packaging, set `NEONDOJO_PURETD_HOME` to a directory containing PureTD’s [two BGNV files and table](../puretd/exports.md) plus its `LICENSE`. A directory named `local-exports` may also use its parent directory’s `LICENSE`.[^ngassets][^setup][^settings][^digests][^packaging]
4. Run `tools/build_local_desktop.sh --locked` and then `tools/check_release_bundle.sh target/local-desktop/NeonDojo.app`. If the packager finds no PureTD directory, the local app can build without PureTD. An incomplete directory stops packaging.[^packaging] Release verification requires both engines. Check **About NeonDojo** for NeonGammon status and version 6.0.0. The footer shows **NeonGammon** once the CPU, digest and opening checks pass. A failed check leaves the selected engine unavailable.[^bundle-check][^dojo][^setup][^native]

[Playbooks](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [System requirements and local desktop build](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/README.md) · `README.md`
[^native]: NeonDojo · [NeonGammon 6.0.0 in NeonDojo](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L3-L27) · `docs/neongammon-native.md`
[^build]: NeonDojo · [PureTD path dependencies](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/backend/Cargo.toml) · `backend/Cargo.toml`
[^engine-build]: NeonDojo · [Source resolution and C++ build](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/build.rs) · `crates/neongammon-engine/build.rs`
[^pin]: NeonDojo · [PureTD build revision](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/revision) · `tools/puretd/revision`
[^wheel]: NeonDojo · [Wheel manifest](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/wheel-macos-arm64.sha256) · `tools/neongammon/wheel-macos-arm64.sha256`
[^ngassets]: NeonDojo · [Asset lookup and model checks](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/engines/native.rs#L32-L104) · `backend/src/engines/native.rs`
[^digests]: NeonDojo · [PureTD asset manifest](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/tools/puretd/assets.sha256) · `tools/puretd/assets.sha256`
[^settings]: NeonDojo · [Engine settings, profiles and conventions](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/reference/settings.md#puretd) · `docs/reference/settings.md`
[^bundle-check]: NeonDojo · [Packaged engine checks](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/check_release_bundle.sh) · `tools/check_release_bundle.sh`
[^cpu]: NeonDojo · [Apple CPU feature guard](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/crates/neongammon-engine/src/cpu.rs) · `crates/neongammon-engine/src/cpu.rs`
[^setup]: NeonDojo · [Verified model, checkout layout and packaging](https://github.com/HendrikReh/neondojo/blob/c2402ebcb697be0745b69bad20118e1df94757c3/docs/neongammon-native.md#L29-L79) · `docs/neongammon-native.md`
[^ngpin]: NeonDojo · [NeonGammon pin](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/revision) · `tools/neongammon/revision`
[^extract]: NeonDojo · [Verified asset extraction](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/neongammon/extract_assets.py) · `tools/neongammon/extract_assets.py`
[^packaging]: NeonDojo · [PureTD directory selection, license fallback and missing files](https://github.com/HendrikReh/neondojo/blob/45fa59ea25025ed939cdced158495aaee913fec5/tools/package_macos_app.sh#L145-L179) · `tools/package_macos_app.sh`
