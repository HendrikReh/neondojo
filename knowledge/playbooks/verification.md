---
type: Playbook
title: "Choose local verification by project"
description: "Choose local checks and PureTD profiles, then distinguish a knowledge audit from GitHub status."
tags: [suite, testing, neondojo, neongammon, puretd]
generated: { by: "codex/gpt-6", at: "2026-12-31T17:01:57Z" }
status: stable
stale_after: "2027-01-31T17:08:29Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T09:34:09Z" }
  - { by: "codex/gpt-6", at: "2026-12-17T12:42:02Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
  - { by: "codex/gpt-6", at: "2027-01-01T17:08:29Z" }
sources:
  - id: methods
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/development/testing.md#local-verification"
    title: "Local verification workflow"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: release
    resource: "https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/releasing.md"
    title: "Standalone verification and packaging"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T12:06:31Z"
  - id: tdtests
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/testing-guide.md"
    title: "PureTD profiles, prerequisites and reporting"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:41:45Z"
  - id: verify
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/verify_local.sh"
    title: "Clean staging, engine and release checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: ngverify
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/scripts/verify_local.sh"
    title: "Standalone test selection"
    author: "human:HendrikReh"
    last_modified: "2026-12-02T22:37:51Z"
  - id: gammon
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/README.md"
    title: "Building the native extension"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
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
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#tests-with-the-assets"
    title: "Stage 13 integration checks"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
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
  - id: abi
    resource: "https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43"
    title: "Extension ABI for v6.0.0"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T10:34:56Z"
  - id: abi5
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/python/neongammon/_native.py#L10-L14"
    title: "Required extension ABI in the source checkout"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T06:56:38Z"
  - id: next
    resource: "https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/CHANGELOG.md#L20-L77"
    title: "Unreleased Stage 13 and Stage 11R changes"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:15:16Z"
  - id: profiles
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/verify_local.py"
    title: "Profile selection, reservations, required tests and JSON reports"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:41:45Z"
  - id: profiletests
    resource: "https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_verify_local.py"
    title: "Dry runs, reservation checks, failure handling and locking"
    author: "human:HendrikReh"
    last_modified: "2026-12-30T09:41:45Z"
---

Run each command from its own repository root on the target Mac. Identify the revision, local changes and [assets](desktop-setup.md) first. A clean checkout of committed code can omit the change under investigation.[^methods][^release][^tdtests]

# Choose the check

* **NeonDojo** — `tools/verify_local.sh --in-place` covers the current checkout. The default script uses committed HEAD. Use temporary libraries for persistence checks and `--neongammon` for asset-backed Stage 13 checks.[^verify][^methods]
* **NeonGammon** — `scripts/verify_local.sh --in-place` checks local edits. The released 6.0.0 wheel uses ABI 4. The unreleased [source checkout](../neongammon/analyzer.md#which-extension-should-i-load) requires ABI 5.[^abi][^abi5][^next] For extension changes, rebuild and replace the old module with a fresh file to avoid a stale macOS signature. The deterministic suite excludes external data, GNUbg, PureTD and MLX cases. Select them separately when affected.[^ngverify][^release][^gammon]
* **PureTD** — In the source checkout after 0.1.8, use the profiles below. For individual checks, `.venv/bin/pytest` runs the default Python tier and `cargo test --release --manifest-path rust/Cargo.toml` checks the core Rust workspace. Test the optional [Python harness](../puretd/interfaces.md) separately in its own environment.[^tdtests][^manifest][^pybind]

For [Stage 13](../suite/stage-13.md), run `tools/verify_local.sh --in-place --neongammon` on M2 or later. Check that the engine tests and ignored facade cases actually ran with verified assets, including long matches and rollouts. These tests cover integration. [Strength qualification](../metrics/playing-strength.md) requires its own evidence.[^native][^verify][^register]

The [four-ply timing protocol](../metrics/checker-latency.md) measured the retired Stage 12 experiment. For training data checks, see the [contact study’s split and label requirements](../suite/contact-study.md).

# Which PureTD profile should I run?

Use native arm64 Python on Apple Silicon. From the PureTD root, run `.venv/bin/python tools/verify_local.py` for `quick` or append a profile name. Add `--dry-run` to inspect the commands without checking the reservation, executing tests or writing a report.[^tdtests][^profiles][^profiletests]

| Profile | Scope | Shared Mac |
| --- | --- | --- |
| `quick` | Runner, game modes, checkpoint protection, game partitions and bank splits | No live reservation |
| `standard` | Quick checks plus model, trainer, split, queue, audit and Markdown tests | No live reservation |
| `integration` | Native builds and a wider Python selection including slow tests, collectors and Control Room | Reserve first |
| `performance` | Serial Rust 2-ply latency tests and a fixed-pool benchmark | Separate idle reservation |
| `release` | Integration, formatting, Rust tests, production cube parity and strict handbook build | Reserve first, measure latency separately |

The profiles check local behavior. A successful benchmark means it ran. Compare timings under matching conditions before drawing conclusions. A release check leaves publication to a separate step.[^tdtests][^profiles]

For reserved profiles, follow the [experiment procedure](experiments.md#before-launch) and pass `--run-id` and `--owner`. The runner checks the reservation and plan digest before every step. Only one reserved verifier can run at a time across worktrees. After the workers stop, review the result and finish the reservation yourself.[^tdtests][^profiles][^profiletests]

Use `--report` with a new JSON path in an existing directory. The runner stops at the first failed step. An empty pytest selection or a skipped required test fails the profile. Keep the log and retry with a fresh report after fixing the cause.[^tdtests][^profiles][^profiletests]

# Check a knowledge change

From NeonDojo, run `tools/check_knowledge.sh HEAD` after committing. Pass another commit to check that revision. The script audits its `knowledge/` tree using the local BundleWalker environment and sync helper. It leaves the live preview and review records untouched. Staged edits are outside this check.[^audit][^knowledge]

The local merge script runs the audit before the build and again before its final branch checks when a PR changes the bundle. If a review is missing or expired, check the page against each pinned source, preserve previous verification events and record the findings for the exact revision. Rerun the audit after any correction.[^merge][^knowledge]

# Which check allows a merge?

Every PR into NeonDojo’s `main` must be up to date and pass the `neondojo/knowledge` commit status, even when it leaves `knowledge/` untouched. The standalone audit cannot publish that status. GitHub Actions is disabled for this workflow.[^status][^rules][^audit]

For an authorized merge, run `tools/merge_local_pr.sh <number>` on the verification Mac. It posts `pending` on the PR head, runs local verification and checks that both branches still point to the tested commits. It posts `success` just before pushing the fast-forward to `main`. If verification or the push fails, the script attempts to post `failure`. Check the status on that commit and fix the cause before retrying.[^merge][^status]

[Playbooks](index.md) · [All topics](../index.md)

[^methods]: NeonDojo · [Local verification workflow](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/development/testing.md#local-verification) · `docs/development/testing.md`
[^release]: NeonGammon · [Standalone verification and packaging](https://github.com/HendrikReh/neongammon/blob/0e18f8ef7f44460bc0d9dc53a281b6fa27f0d6fa/docs/releasing.md) · `docs/releasing.md`
[^tdtests]: PureTD · [PureTD profiles, prerequisites and reporting](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/docs/testing-guide.md) · `docs/testing-guide.md`
[^verify]: NeonDojo · [Clean staging, engine and release checks](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/verify_local.sh) · `tools/verify_local.sh`
[^ngverify]: NeonGammon · [Standalone test selection](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/scripts/verify_local.sh) · `scripts/verify_local.sh`
[^gammon]: NeonGammon · [Building the native extension](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/README.md) · `README.md`
[^manifest]: PureTD · [PureTD Rust workspace](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/Cargo.toml) · `rust/Cargo.toml`
[^pybind]: PureTD · [Optional puretd_rs Python harness](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/rust/puretd-py/README.md) · `rust/puretd-py/README.md`
[^native]: NeonDojo · [Stage 13 integration checks](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/neongammon-native.md#tests-with-the-assets) · `docs/neongammon-native.md`
[^register]: PureTD · [NeonGammonSuite experiment register](https://github.com/HendrikReh/puretd/blob/c4da1fd12aad2108bbf1ed3f656dfff0c8f077e9/experiments/suite/README.md#evaluation-and-release) · `experiments/suite/README.md`
[^knowledge]: NeonDojo · [Required reviews for knowledge changes](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/docs/development/testing.md#knowledge-changes) · `docs/development/testing.md`
[^audit]: NeonDojo · [Resolve a commit and check its knowledge tree](https://github.com/HendrikReh/neondojo/blob/3b8520a0193f3498838a4a1d75ba00535b47d694/tools/check_knowledge.sh#L1-L28) · `tools/check_knowledge.sh`
[^merge]: NeonDojo · [Branch checks, conditional audits and GitHub status updates](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/merge_local_pr.sh#L31-L83) · `tools/merge_local_pr.sh`
[^status]: NeonDojo · [Required GitHub status for every update to main](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/docs/development/testing.md#required-github-status) · `docs/development/testing.md`
[^rules]: NeonDojo · [Required status and up-to-date branch policy for main](https://github.com/HendrikReh/neondojo/blob/d687e00c38e85c12fef87d105f018dfe137c40b2/tools/github/knowledge-ruleset.json) · `tools/github/knowledge-ruleset.json`
[^abi]: NeonGammon · [Extension ABI for v6.0.0](https://github.com/HendrikReh/neongammon/blob/e04a8e5925821bc34a56490b854765882d93bc37/CHANGELOG.md#L24-L43) · `CHANGELOG.md`
[^abi5]: NeonGammon · [Required extension ABI in the source checkout](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/python/neongammon/_native.py#L10-L14) · `python/neongammon/_native.py`
[^next]: NeonGammon · [Unreleased Stage 13 and Stage 11R changes](https://github.com/HendrikReh/neongammon/blob/307aec2b29ef056a1b3551c110504d0adc397e0c/CHANGELOG.md#L20-L77) · `CHANGELOG.md`
[^profiles]: PureTD · [Profile selection, reservations, required tests and JSON reports](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tools/verify_local.py) · `tools/verify_local.py`
[^profiletests]: PureTD · [Dry runs, reservation checks, failure handling and locking](https://github.com/HendrikReh/puretd/blob/10460673f504932f99882f237d2fd5fe5b47e073/tests/test_verify_local.py) · `tests/test_verify_local.py`
