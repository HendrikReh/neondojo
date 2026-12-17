---
type: Reference
title: "From GPUI to the backend"
description: "Follow a desktop action through TokioBridge, BackendFacade and the library runtime."
tags: [neondojo, gpui, rust, api]
generated: { by: "codex/gpt-6", at: "2026-12-16T15:59:23Z" }
status: stable
stale_after: "2027-03-16T22:00:50Z"
verified:
  - { by: "codex/gpt-6", at: "2026-12-16T22:00:50Z" }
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
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/mod.rs#L56"
    title: "BackendFacade access and event streams"
    author: "human:HendrikReh"
    last_modified: "2026-12-14T20:55:30Z"
  - id: store
    resource: "https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs"
    title: "SQLite transaction and queue implementation"
    author: "human:HendrikReh"
    last_modified: "2026-12-13T15:21:02Z"
---

NeonDojo’s native macOS client calls Rust in process. `CoreRuntime::start(CoreConfig::on_library(path))` opens a [local library](library.md). `TokioBridge` drives asynchronous work away from the GPUI thread. On exit, runtime shutdown returns or pauses jobs, closes connections and releases the file lock.[^api][^bridge]

# Trace a request

Start with the matching `BackendFacade` domain. For example, [playing](play.md) uses `play.rs`, [analysis](analysis.md) uses `analysis.rs` and [review](study.md) uses `study.rs`. The facade returns typed errors so a revision conflict can leave an unsaved edit intact.[^api]

For a long job, follow `watch_job_events(job_id, after)`. Benchmarks, duels, assessments and Anki sync expose broadcast subscriptions. The write transaction can defer notifications until commit. A restore takes exclusive access and concurrent requests can receive a restore-in-progress error.[^facade][^store][^api]

[NeonDojo](index.md) · [All topics](../index.md)

[^api]: NeonDojo · [In-process API and runtime lifecycle](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/docs/development/api.md#runtime-lifecycle) · `docs/development/api.md`
[^bridge]: NeonDojo · [GPUI and Tokio bridge](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/crates/neondojo-desktop/src/tokio_bridge.rs) · `crates/neondojo-desktop/src/tokio_bridge.rs`
[^facade]: NeonDojo · [BackendFacade access and event streams](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/facade/mod.rs#L56) · `backend/src/facade/mod.rs`
[^store]: NeonDojo · [SQLite transaction and queue implementation](https://github.com/HendrikReh/neondojo/blob/ee9be65df568b823659fb485a807a6eed611dc33/backend/src/sqlite_store/mod.rs) · `backend/src/sqlite_store/mod.rs`
