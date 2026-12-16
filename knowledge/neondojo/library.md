---
type: Reference
title: "SQLite library and backups"
description: "Locate the active library and understand how edits, background work and portable restores interact."
tags: [neondojo, sqlite, storage, backup]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
sources:
  - id: dojo
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md"
    title: "NeonDojo overview and requirements"
    author: "human:HendrikReh"
    last_modified: "2026-12-16T15:40:10Z"
  - id: arch
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#library-storage"
    title: "Desktop architecture and library storage"
    author: "human:HendrikReh"
    last_modified: "2026-12-15T16:02:36Z"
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
---

The default file is `~/Library/Application Support/NeonDojo/library.sqlite3`. **File → Library File…** saves the selection. `--main-library <path>` overrides it for one launch. The running process holds a sibling lock file. An unavailable saved path raises an error.[^dojo][^arch]

# When a change becomes visible

A single writer runs a closure inside `BEGIN IMMEDIATE`. Foreground edits may pass queued background work, including [imports](imports.md). The writer checks revisions in the transaction. Once a write begins it runs to completion. Readers see snapshots. Keep long engine calls outside the transaction.[^arch][^store]

# What a restore changes

**Extras → Database backup** exports a verified `.neondojo-sqlite` snapshot. Restore stages a compatible copy, clears derived browsing caches and rebuilds analysis revisions. It retains machine-specific paths and thread overrides. In-flight work from the snapshot is retired and automatic Anki sync needs fresh opt-in. **Switch to Previous Library** returns to the retained copy.[^backup][^extras]

[NeonDojo](index.md) · [All topics](../index.md)

[^dojo]: NeonDojo · [NeonDojo overview and requirements](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/README.md) · `README.md`
[^arch]: NeonDojo · [Desktop architecture and library storage](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/architecture.md#library-storage) · `docs/development/architecture.md`
[^store]: NeonDojo · [SQLite transaction and queue implementation](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs#L717) · `backend/src/sqlite_store/mod.rs`
[^backup]: NeonDojo · [Backups, benchmarks and engine duels](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/reference/extras.md#database-backup) · `docs/reference/extras.md`
[^extras]: NeonDojo · [Backup, restore and benchmark entry points](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/extras.rs#L129) · `backend/src/facade/extras.rs`
