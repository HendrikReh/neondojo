---
type: Playbook
title: "Choose local verification by project"
description: "Match a change to the suite that exercises the affected implementation and identify checks that need assets."
tags: [suite, testing, neondojo, neongammon, puretd]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
sources:
  - id: methods
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/testing.md#local-verification"
    title: "Local verification and asset-dependent tests"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/releasing.md"
    title: "Standalone verification and packaging"
  - id: tdtests
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/testing-guide.md"
    title: "PureTD verification matrix"
  - id: verify
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/verify_local.sh"
    title: "NeonDojo verification modes"
  - id: ngverify
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/scripts/verify_local.sh"
    title: "NeonGammon verification script"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
  - id: manifest
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/Cargo.toml"
    title: "PureTD Rust workspace"
  - id: pybind
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md"
    title: "Optional puretd_rs Python harness"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison"
    title: "Native NeonGammon integration and experiments"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release"
    title: "NeonGammonSuite experiment register"
---

Run each command from its own repository root on the target Mac. Identify the revision, local changes and [assets](desktop-setup.md) first. A clean checkout of committed code can omit the change under investigation.[^methods][^release][^tdtests]

# Choose the check

* **NeonDojo** — `tools/verify_local.sh --in-place` covers the current checkout. The default script uses committed HEAD. Use temporary libraries for persistence checks and `--neongammon` for native reference comparisons.[^verify][^methods]
* **NeonGammon** — `scripts/verify_local.sh --in-place` checks local edits. For extension changes, rebuild and replace the old module with a fresh file to avoid a stale macOS signature. The deterministic suite excludes external data, GNUbg, PureTD and MLX cases. Select them separately when affected.[^ngverify][^release][^gammon]
* **PureTD** — `.venv/bin/pytest` runs the default Python tier. `cargo test --release --manifest-path rust/Cargo.toml` checks the core Rust workspace. Test the optional [Python harness](../puretd/interfaces.md) separately in its own environment.[^tdtests][^manifest][^pybind]

For [Stage 12](../suite/stage-12.md), set both engine asset paths and follow the dedicated engine and ignored facade scenarios. Verify that the asset-dependent cases ran. Stage 11R fixture parity and [strength qualification](../metrics/playing-strength.md) answer different questions.[^native][^register]

[Playbooks](index.md) · [All topics](../index.md)

[^methods]: NeonDojo · [Local verification and asset-dependent tests](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/testing.md#local-verification) · `docs/development/testing.md`
[^release]: NeonGammon · [Standalone verification and packaging](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/releasing.md) · `docs/releasing.md`
[^tdtests]: PureTD · [PureTD verification matrix](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/testing-guide.md) · `docs/testing-guide.md`
[^verify]: NeonDojo · [NeonDojo verification modes](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/verify_local.sh) · `tools/verify_local.sh`
[^ngverify]: NeonGammon · [NeonGammon verification script](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/scripts/verify_local.sh) · `scripts/verify_local.sh`
[^gammon]: NeonGammon · [NeonGammon standalone interfaces](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md) · `README.md`
[^manifest]: PureTD · [PureTD Rust workspace](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/Cargo.toml) · `rust/Cargo.toml`
[^pybind]: PureTD · [Optional puretd_rs Python harness](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md) · `rust/puretd-py/README.md`
[^native]: NeonDojo · [Native NeonGammon integration and experiments](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison) · `docs/neongammon-native.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release) · `experiments/suite/README.md`
