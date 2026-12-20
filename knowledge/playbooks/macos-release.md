---
type: Playbook
title: "Install and verify a NeonDojo Mac release"
description: "Choose the right release for M1 or M2 and later, verify the ZIP and distinguish release signing from a local build."
tags: [neondojo, macos, release, signing]
generated: { by: "codex/gpt-6", at: "2026-12-19T17:39:22Z" }
status: stable
stale_after: "2027-01-19T08:45:00Z"
verified:
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: download
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L32"
    title: "NeonDojo 3.0.0 requirements and quick start"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: upgrade
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/README.md#library-storage"
    title: "Preserving the original library during an upgrade"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T12:34:36Z"
  - id: release
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/development/testing.md#release-packaging-and-publication"
    title: "Signing, packaging and publication"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: verify
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/verify_local.sh"
    title: "Release verification and archive creation"
    author: "human:HendrikReh"
    last_modified: "2026-12-19T13:55:02Z"
  - id: sign
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/tools/macos_release.py"
    title: "Signing, notarization and verification of the delivered app"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T12:09:58Z"
  - id: signchecks
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/tools/test_macos_release.py#L42-L96"
    title: "Signing configuration, acceptance and rejection tests"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T12:09:58Z"
---

NeonDojo 3.0.0 requires macOS 14 or later and Apple Silicon M2 or newer. On M1 stay on NeonDojo 2.12.0 because [Stage 13](../suite/stage-13.md) requires i8mm. The published app is signed with Developer ID and notarized by Apple. The ZIP includes NeonGammon and PureTD for local play and analysis.[^download]

# Install the published app

1. Follow the [quick start](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#quick-start) to get the app ZIP and `SHA256SUMS` from the same release. Run `shasum -a 256` with the downloaded ZIP path and compare the result with that archive’s entry in the manifest.[^download][^release]
2. Unzip the app and move **NeonDojo.app** to **Applications** before opening it. On a fresh installation keep **Standard** selected and choose **Continue**.[^download]
3. If an earlier installation still needs your database, review the [library upgrade choices](../neondojo/library.md#how-do-i-open-an-older-library-safely) before continuing. Opening an upgraded copy preserves the original.[^upgrade]

# What does the release check verify?

Ordinary [local builds](desktop-setup.md) use ad hoc signing. For a release, run `tools/verify_local.sh --release` on a configured signing Mac. This command submits the app to Apple. It requires the team configuration, a matching Developer ID Application identity and a notary profile in Keychain.[^release][^sign]

After the engine checks the release script signs with hardened runtime and a timestamp, submits a temporary archive, waits for acceptance and staples the ticket to the app. It repacks and extracts the final ZIP, validates the signature and ticket and asks Gatekeeper to assess the extracted copy. Rejection or failed assessment stops publication of the archive. The script writes the handbook ZIP separately and generates checksums for both archives.[^verify][^sign][^signchecks]

The [ordinary PR check](verification.md#which-check-allows-a-merge) and release packaging have separate purposes.[^release]

[Playbooks](index.md) · [All topics](../index.md)

[^download]: NeonDojo · [NeonDojo 3.0.0 requirements and quick start](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/README.md#L5-L32) · `README.md`
[^upgrade]: NeonDojo · [Preserving the original library during an upgrade](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/README.md#library-storage) · `README.md`
[^release]: NeonDojo · [Signing, packaging and publication](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/docs/development/testing.md#release-packaging-and-publication) · `docs/development/testing.md`
[^verify]: NeonDojo · [Release verification and archive creation](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/tools/verify_local.sh) · `tools/verify_local.sh`
[^sign]: NeonDojo · [Signing, notarization and verification of the delivered app](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/tools/macos_release.py) · `tools/macos_release.py`
[^signchecks]: NeonDojo · [Signing configuration, acceptance and rejection tests](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/tools/test_macos_release.py#L42-L96) · `tools/test_macos_release.py`
