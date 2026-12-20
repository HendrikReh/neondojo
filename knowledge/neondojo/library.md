---
type: Reference
title: "SQLite library and backups"
description: "Choose a library, upgrade a copy for schema 21 and distinguish a live copy from a backup restore."
tags: [neondojo, sqlite, storage, backup]
generated: { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
status: stable
stale_after: "2027-03-20T08:45:00Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/README.md"
    title: "NeonDojo overview and requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T12:34:36Z"
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/development/architecture.md#library-storage"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: store
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs#L717"
    title: "SQLite transaction and queue implementation"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:21:02Z"
  - id: backup
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#database-backup"
    title: "Backups, benchmarks and engine duels"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T19:07:15Z"
  - id: extras
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs#L129"
    title: "Backup, restore and benchmark entry points"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T08:49:56Z"
  - id: changes
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/CHANGELOG.md#L9-L20"
    title: "NeonDojo 2.12.0 and schema 21 compatibility"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:35:48Z"
  - id: choose
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/reference/library.md#choosing-a-library"
    title: "Library selection, copies and upgrades"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: selector
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/library/selector.rs#L22-L80"
    title: "Read-only inspection, lock owner and verified copies"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: consent
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/library/tests.rs#L1345-L1436"
    title: "Schema consent and copies of an active database"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: buildkey
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/app_context.rs#L435-L463"
    title: "Installed app detection and local build identity"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: resume
    resource: "https://github.com/HendrikReh/neondojo/blob/294ba3663b176192df086a04a325c5b38b870d3e/CHANGELOG.md#L25"
    title: "No resume of NeonGammon work saved by 2.12.0"
    author: "human:HendrikReh"
    last_modified: "2026-12-20T05:25:32Z"
  - id: schema
    resource: "https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/library/mod.rs#L62-L72"
    title: "Library schema steps through version 21"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
---

NeonDojo 2.12.0 uses **schema 21**. NeonDojo 2.11.0 cannot open a schema 21 library. To keep using the same original in 2.11.0, choose **Upgrade and Open Copy…** in 2.12.0. Further edits in the two files are independent.[^changes][^choose] NeonDojo 3.0.0 keeps schema 21 and opens a 2.12.0 library without an upgrade.[^schema] It cannot resume unfinished NeonGammon matches, analysis jobs, rollouts or engine duels saved by 2.12.0 or earlier. Finish them in 2.12.0 before upgrading, or start them again.[^resume]

# Which library opens?

The [installed app](../playbooks/macos-release.md) in `/Applications` or `~/Applications` opens the library saved in `bootstrap.json`. The default file is `~/Library/Application Support/NeonDojo/library.sqlite3`. A missing saved file raises an error. Use **File → Library File…** to inspect or switch libraries.[^dojo][^arch][^choose]

A local build normally starts at **Choose Library** with **Development library** selected. **Remember my choice for this build** saves a separate preference in `bootstrap-local.json`. The executable path, commit and modification time identify the build. A local choice leaves the installed app’s setting intact.[^arch][^choose][^buildkey]

An explicit `--main-library <path>` bypasses both preferences for one launch and permits an upgrade without a prompt. Use a disposable path for automated tests.[^dojo][^choose][^arch]

# How do I open an older library safely?

**Open Other…** lets you inspect a file before opening it. The selector checks its active database through a read-only transaction and shows the schema and lock owner. A newer schema needs a newer build. If another process holds the lock, quit that instance and choose **Refresh** to open the original.[^choose][^selector]

* **Upgrade and Open** saves a snapshot beside the original and upgrades it in place. The app checks the displayed source schema again under the lock before proceeding.[^changes][^arch][^consent]
* **Open a Copy…** creates a verified, independent file even while the source is open. It includes committed changes still in the SQLite write-ahead log. **Upgrade and Open Copy…** applies the upgrade to the new file. Pick an unused destination outside the source’s managed files.[^choose][^selector][^consent]

See [runtime startup](desktop.md#how-does-the-desktop-open-a-library) for the distinction between an interactive open and an automated one.

# When a change becomes visible

A single writer runs a closure inside `BEGIN IMMEDIATE`. Foreground edits may pass queued background work, including [imports](imports.md). The writer checks revisions in the transaction. Once a write begins it runs to completion. Readers see snapshots. Keep long engine calls outside the transaction.[^arch][^store]

# What a restore changes

**Extras → Database backup** exports a verified `.neondojo-sqlite` snapshot. Restore stages a compatible copy, clears derived browsing caches and rebuilds analysis revisions. It retains machine-specific paths and thread overrides. In-flight work from the snapshot is retired and automatic Anki sync needs fresh opt-in. **Switch to Previous Library** returns to the retained copy.[^backup][^extras]

[NeonDojo](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/README.md) · `README.md`
[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/development/architecture.md#library-storage) · `docs/development/architecture.md`
[^store]: NeonDojo · [SQLite transaction and queue implementation](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs#L717) · `backend/src/sqlite_store/mod.rs`
[^backup]: NeonDojo · [Backups, benchmarks and engine duels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#database-backup) · `docs/reference/extras.md`
[^extras]: NeonDojo · [Backup, restore and benchmark entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs#L129) · `backend/src/facade/extras.rs`
[^changes]: NeonDojo · [NeonDojo 2.12.0 and schema 21 compatibility](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/CHANGELOG.md#L9-L20) · `CHANGELOG.md`
[^choose]: NeonDojo · [Library selection, copies and upgrades](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/reference/library.md#choosing-a-library) · `docs/reference/library.md`
[^selector]: NeonDojo · [Read-only inspection, lock owner and verified copies](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/library/selector.rs#L22-L80) · `backend/src/library/selector.rs`
[^consent]: NeonDojo · [Schema consent and copies of an active database](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/library/tests.rs#L1345-L1436) · `backend/src/library/tests.rs`
[^buildkey]: NeonDojo · [Installed app detection and local build identity](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/app_context.rs#L435-L463) · `crates/neondojo-desktop/src/app_context.rs`
[^resume]: NeonDojo · [No resume of NeonGammon work saved by 2.12.0](https://github.com/HendrikReh/neondojo/blob/294ba3663b176192df086a04a325c5b38b870d3e/CHANGELOG.md#L25) · `CHANGELOG.md`
[^schema]: NeonDojo · [Library schema steps through version 21](https://github.com/HendrikReh/neondojo/blob/bf4abab74f3e84b3a717a29692d90963d3112769/backend/src/library/mod.rs#L62-L72) · `backend/src/library/mod.rs`
