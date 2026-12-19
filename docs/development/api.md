# Backend Facade and In-Process API

NeonDojo's native GPUI desktop app communicates with the Rust backend entirely in process through [`BackendFacade`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/mod.rs). There is no HTTP server or network socket in the shipped application.

For storage internals and crate boundaries, see [Architecture and data](architecture.md). For facade integration test commands, see [SQLite tests](testing.md#sqlite-tests).

---

## Runtime lifecycle

1. Start the backend on a local SQLite library file via `CoreRuntime::start(CoreConfig::on_library(path))` (locking `<library>.lock` for the lifetime of the process).
2. Obtain a cloneable `BackendFacade` handle from the runtime.
3. Call `CoreRuntime::shutdown()` on exit to pause/return running analysis jobs, stop background workers, close SQLite connections, and release the file lock.

Inside `crates/neondojo-desktop/`, `TokioBridge` drives `BackendFacade` futures on a Tokio runtime off the GPUI UI thread so blocking I/O and engine computations never stall rendering.

---

## Domain modules

`backend/src/facade/` organizes all operations into nine domain modules alongside core lifecycle/job methods in `mod.rs`:

| Module | Responsibility |
| --- | --- |
| [`mod.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/mod.rs) | `BackendFacade`, restore-coordination guard (`db_access_guard`), version/health, job status/cancellation, job event stream, and broadcast channel subscriptions |
| [`analysis.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/analysis.rs) | Match/game/position analysis, candidate comparisons, dice equity, rollouts, cube context/chances, move explanations, notes, and statistics |
| [`extras.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/extras.rs) | Engine benchmarks, engine duels, `.neondojo-sqlite` backup/restore, and previous-library switching |
| [`library.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/library.rs) | Match collections, match search/filters/sorting, duplicate detection, metadata edits, imports, bulk actions, and exports |
| [`library_jobs.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/library_jobs.rs) | Active library-wide analysis job snapshots (`LibraryJobScope`, `LibraryJobSnapshot`) for live list updates |
| [`play.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/play.rs) | Live play sessions (vs Bot, Two Humans, manual dice, take back), actions, feedback modes, hints, SGF export, and learning reviews |
| [`players.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/players.rs) | Player directory search, aliases, merges, unrated-match discovery, and virtual player profiles |
| [`positions.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/positions.rs) | Saved positions, saved searches, all-analyzed-decisions query, similar positions, and similar-position practice |
| [`settings.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/settings.rs) | Settings, configuration profiles, engine installation probes, and opening books |
| [`study.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/facade/study.rs) | Study overview, FSRS flashcards, decks, `.ndeck`/`.apkg`/`.colpkg` import & export, AnkiConnect sync, reports, AI assessments (`get_match_assessment`, `start_match_assessment`), and recurring mistakes |

AI provider credentials (`assessment-provider.json`) and the prompt library (`assessment-prompts.json`) are managed locally by the desktop client ([`provider.rs`](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/settings/provider.rs), [`prompts.rs`](https://github.com/HendrikReh/neondojo/blob/main/crates/neondojo-desktop/src/settings/prompts.rs)) and published into `AppState` (`set_desktop_assessment_provider`, `set_assessment_prompts`). Standalone benchmark evaluation via [`neonjudge_eval`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/bin/neonjudge_eval.rs) calls [`position_explainer.rs`](https://github.com/HendrikReh/neondojo/blob/main/backend/src/position_explainer.rs) directly without opening a SQLite library; see [AI Assessment Prompt Pipeline](ai-assessment-prompt-pipeline.md).

---

## Concurrency, errors, and push updates

- **Restore coordination:** Normal facade methods acquire a non-blocking shared guard (`db_access_guard()`); database restore acquires the exclusive guard once in-flight requests finish and rejects concurrent requests with `DomainError::restore_in_progress()`.
- **Typed errors:** Methods return `FacadeFuture<'_, T>` (`Result<T, DomainError>`). Revision mismatches return typed conflict errors so the UI can preserve drafts and prompt reload; localized user-facing messages are mapped through `crates/neondojo-i18n/` (`AppError`).
- **Real-time updates:**
  - `watch_job_events(job_id, after)` returns a `JobEventStream` for incremental analysis job progress.
  - `subscribe_benchmark_updates()`, `subscribe_engine_match_updates()`, `subscribe_assessment_updates()`, and `subscribe_anki_sync_updates()` return Tokio `broadcast::Receiver` channels triggered from `WriteTx::after_commit` so subscribers never observe uncommitted state.

---

## Retired HTTP service

The standalone HTTP/REST server and React web client were retired in 2.0.0. For historical context, see the [archived HTTP API reference](https://github.com/HendrikReh/neondojo/blob/01418171/docs/development/api.md) and its [OpenAPI schema](https://github.com/HendrikReh/neondojo/blob/01418171/docs/openapi.json).
