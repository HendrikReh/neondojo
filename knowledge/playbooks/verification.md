---
type: Playbook
title: "Choose local verification by project"
description: "Choose local tests for each project and distinguish the read-only knowledge audit from NeonDojo’s required GitHub status."
tags: [suite, testing, neondojo, neongammon, puretd]
generated: { by: "codex/gpt-6", at: "2026-12-17T11:26:42Z" }
status: stable
stale_after: "2027-01-16T12:42:02Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:42:02Z" }
sources:
  - id: methods
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/testing.md#local-verification"
    title: "Local verification and asset-dependent tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T05:22:50Z"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/releasing.md"
    title: "Standalone verification and packaging"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: tdtests
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/docs/testing-guide.md"
    title: "PureTD verification matrix"
    author: "human:HendrikReh"
    last_modified: "2026-12-09T16:28:45Z"
  - id: verify
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/tools/verify_local.sh"
    title: "NeonDojo verification modes"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T21:27:02Z"
  - id: ngverify
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/scripts/verify_local.sh"
    title: "NeonGammon verification script"
    author: "human:HendrikReh"
    last_modified: "2026-12-02T22:37:51Z"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/README.md"
    title: "NeonGammon standalone interfaces"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: manifest
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/Cargo.toml"
    title: "PureTD Rust workspace"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T14:34:46Z"
  - id: pybind
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md"
    title: "Optional puretd_rs Python harness"
    author: "human:HendrikReh"
    last_modified: "2026-12-07T11:03:10Z"
  - id: native
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/neongammon-native.md#reproduce-the-stage-12-comparison"
    title: "Native NeonGammon integration and experiments"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:38:48Z"
  - id: register
    resource: "https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release"
    title: "NeonGammonSuite experiment register"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T14:20:03Z"
  - id: knowledge
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/testing.md#knowledge-changes"
    title: "Required reviews for knowledge changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T08:23:54Z"
  - id: audit
    resource: "https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/tools/check_knowledge.sh#L1-L28"
    title: "Resolve a commit and check its knowledge tree"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T08:23:54Z"
  - id: merge
    resource: "https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/merge_local_pr.sh#L31-L83"
    title: "Branch checks, conditional audits and GitHub status updates"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T09:36:09Z"
  - id: status
    resource: "https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/docs/development/testing.md#required-github-status"
    title: "Required GitHub status for every update to main"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T09:36:09Z"
  - id: rules
    resource: "https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/github/knowledge-ruleset.json"
    title: "Required status and up-to-date branch policy for main"
    author: "human:HendrikReh"
    last_modified: "2026-12-17T09:36:09Z"
---

Run each command from its own repository root on the target Mac. Identify the revision, local changes and [assets](desktop-setup.md) first. A clean checkout of committed code can omit the change under investigation.[^methods][^release][^tdtests]

# Choose the check

* **NeonDojo** — `tools/verify_local.sh --in-place` covers the current checkout. The default script uses committed HEAD. Use temporary libraries for persistence checks and `--neongammon` for native reference comparisons.[^verify][^methods]
* **NeonGammon** — `scripts/verify_local.sh --in-place` checks local edits. For extension changes, rebuild and replace the old module with a fresh file to avoid a stale macOS signature. The deterministic suite excludes external data, GNUbg, PureTD and MLX cases. Select them separately when affected.[^ngverify][^release][^gammon]
* **PureTD** — `.venv/bin/pytest` runs the default Python tier. `cargo test --release --manifest-path rust/Cargo.toml` checks the core Rust workspace. Test the optional [Python harness](../puretd/interfaces.md) separately in its own environment.[^tdtests][^manifest][^pybind]

For [Stage 12](../suite/stage-12.md), set both engine asset paths and follow the dedicated engine and ignored facade scenarios. Verify that the asset-dependent cases ran. Stage 11R fixture parity and [strength qualification](../metrics/playing-strength.md) answer different questions.[^native][^register]

For performance checks, see the [four-ply timing protocol](../metrics/checker-latency.md). For training data checks, see the [contact study’s split and label requirements](../suite/contact-study.md).

# Check a knowledge change

From NeonDojo, run `tools/check_knowledge.sh HEAD` after committing. Pass another commit to check that revision. The script audits its `knowledge/` tree using the local BundleWalker environment and sync helper. It leaves the live preview and review records untouched. Staged edits are outside this check.[^audit][^knowledge]

The local merge script runs the audit before the build and again before its final branch checks when a PR changes the bundle. If a review is missing or expired, check the page against each pinned source, preserve previous verification events and record the findings for the exact revision. Rerun the audit after any correction.[^merge][^knowledge]

# Which check allows a merge?

Every PR into NeonDojo’s `main` must be up to date and pass the `neondojo/knowledge` commit status, even when it leaves `knowledge/` untouched. The standalone audit cannot publish that status. GitHub Actions is disabled for this workflow.[^status][^rules][^audit]

For an authorized merge, run `tools/merge_local_pr.sh <number>` on the verification Mac. It posts `pending` on the PR head, runs local verification and checks that both branches still point to the tested commits. It posts `success` just before pushing the fast-forward to `main`. If verification or the push fails, the script attempts to post `failure`. Check the status on that commit and fix the cause before retrying.[^merge][^status]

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
[^knowledge]: NeonDojo · [Required reviews for knowledge changes](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/testing.md#knowledge-changes) · `docs/development/testing.md`
[^audit]: NeonDojo · [Resolve a commit and check its knowledge tree](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/tools/check_knowledge.sh#L1-L28) · `tools/check_knowledge.sh`
[^merge]: NeonDojo · [Branch checks, conditional audits and GitHub status updates](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/merge_local_pr.sh#L31-L83) · `tools/merge_local_pr.sh`
[^status]: NeonDojo · [Required GitHub status for every update to main](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/docs/development/testing.md#required-github-status) · `docs/development/testing.md`
[^rules]: NeonDojo · [Required status and up-to-date branch policy for main](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/github/knowledge-ruleset.json) · `tools/github/knowledge-ruleset.json`
