---
type: Reference
title: "From GPUI to the backend"
description: "Follow library startup, in-process calls and interrupted dialogs through the native desktop."
tags: [neondojo, gpui, rust, api]
generated: { by: "codex/gpt-6", at: "2026-12-22T17:08:48Z" }
status: stable
stale_after: "2027-03-23T15:09:41Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
  - { by: "claude/opus-5.5", at: "2026-12-20T08:45:00Z" }
  - { by: "codex/gpt-6", at: "2026-12-23T15:09:41Z" }
sources:
  - id: api
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/api.md#runtime-lifecycle"
    title: "In-process API and runtime lifecycle"
    author: "human:HendrikReh"
    last_modified: "2026-12-10T17:28:32Z"
  - id: bridge
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neondojo-desktop/src/tokio_bridge.rs"
    title: "GPUI and Tokio bridge"
    author: "human:HendrikReh"
    last_modified: "2026-12-08T10:44:49Z"
  - id: facade
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/facade/mod.rs"
    title: "Backend domains, subscriptions and access during restore"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T10:56:43Z"
  - id: store
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs"
    title: "SQLite transaction and queue implementation"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:21:02Z"
  - id: startup
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/app_context.rs#L166-L190"
    title: "Core configuration for interactive and automated opens"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: storage
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/runtime.rs#L99-L112"
    title: "Runtime dispatch for library open modes"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: picker
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/library_file.rs#L552-L645"
    title: "Copy and open the selection with the approved version"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: bootstrap
    resource: "https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/development/architecture.md#library-storage"
    title: "Library startup, migration consent and missing files"
    author: "human:HendrikReh"
    last_modified: "2026-12-18T11:34:43Z"
  - id: modal
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/ui/modal_task.rs"
    title: "Dialog locks, interrupted tasks and revision conflicts"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T14:21:45Z"
  - id: errors
    resource: "https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/domain_error.rs"
    title: "Typed errors at the in-process boundary"
    author: "human:HendrikReh"
    last_modified: "2026-12-22T10:56:43Z"
---

NeonDojo’s native macOS client calls Rust in process. `TokioBridge` drives asynchronous work away from the GPUI thread. On exit, runtime shutdown returns or pauses jobs, closes connections and releases the file lock.[^api][^bridge]

# How does the desktop open a library?

The desktop resolves the [library selection](library.md#which-library-opens) before starting the core runtime. A saved interactive path uses `CoreConfig::on_current_library`. The runtime opens it with `Library::open_selected(path, None)`, which grants no upgrade consent. The selector passes the displayed source version when the user explicitly approves an upgrade.[^startup][^storage][^picker]

A first launch or explicit `--main-library` path may create a missing library through `CoreConfig::on_library`. For an existing file, the explicit command-line path uses `on_existing_library` and allows automatic migration. A saved interactive path cannot silently replace a missing file.[^startup][^storage][^bootstrap]

# Trace a request

Start with the matching `BackendFacade` domain. For example, [playing](play.md) uses `play.rs`, [analysis](analysis.md) uses `analysis.rs` and [review](study.md) uses `study.rs`. The facade returns typed errors so a revision conflict can leave an unsaved edit intact.[^api]

For a long job, follow `watch_job_events(job_id, after)`. Benchmarks, duels, assessments and Anki sync expose broadcast subscriptions. The write transaction can defer notifications until commit. A restore takes exclusive access and concurrent requests can receive a restore-in-progress error.[^facade][^store][^api]

# Why did the dialog unlock?

The desktop distinguishes a backend error from an interruption of the asynchronous task. A conflict or missing record can call for a reload. An interrupted call releases the dialog lock and reports the interruption without treating it as a revision conflict.[^modal][^errors]

[NeonDojo](index.md) · [All topics](../index.md)

[^api]: NeonDojo · [In-process API and runtime lifecycle](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/api.md#runtime-lifecycle) · `docs/development/api.md`
[^bridge]: NeonDojo · [GPUI and Tokio bridge](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neondojo-desktop/src/tokio_bridge.rs) · `crates/neondojo-desktop/src/tokio_bridge.rs`
[^facade]: NeonDojo · [Backend domains, subscriptions and access during restore](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/facade/mod.rs) · `backend/src/facade/mod.rs`
[^store]: NeonDojo · [SQLite transaction and queue implementation](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs) · `backend/src/sqlite_store/mod.rs`
[^startup]: NeonDojo · [Core configuration for interactive and automated opens](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/app_context.rs#L166-L190) · `crates/neondojo-desktop/src/app_context.rs`
[^storage]: NeonDojo · [Runtime dispatch for library open modes](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/backend/src/runtime.rs#L99-L112) · `backend/src/runtime.rs`
[^picker]: NeonDojo · [Copy and open the selection with the approved version](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/crates/neondojo-desktop/src/library_file.rs#L552-L645) · `crates/neondojo-desktop/src/library_file.rs`
[^bootstrap]: NeonDojo · [Library startup, migration consent and missing files](https://github.com/HendrikReh/neondojo/blob/86baa831eacb0cfdfab047ba40475c1e90fdf82e/docs/development/architecture.md#library-storage) · `docs/development/architecture.md`
[^modal]: NeonDojo · [Dialog locks, interrupted tasks and revision conflicts](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/crates/neondojo-desktop/src/ui/modal_task.rs) · `crates/neondojo-desktop/src/ui/modal_task.rs`
[^errors]: NeonDojo · [Typed errors at the in-process boundary](https://github.com/HendrikReh/neondojo/blob/093b990636e098c67d54d644abce13cc4f4594d0/backend/src/domain_error.rs) · `backend/src/domain_error.rs`
