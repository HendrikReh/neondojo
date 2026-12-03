# HTTP / OpenAPI decoupling plan

**Status:** Deferred follow-up (non-breaking in Wave 2 / #440)  
**Context:** The GPUI macOS desktop app is the sole maintained UI and calls `BackendFacade` directly in-process. The backend still exposes the `:8787` Axum REST server, SSE streams, and `utoipa` OpenAPI contract (`docs/openapi.json`), which remain exercised by the backend integration suite and local CLI/automation workflows.

## Current state after #440

- Removed browser/Tauri-only transport remnants (`TAURI_ORIGINS`, `CorsLayer`, `tools/rebuild_demo.py`, and retired web-client fallback assertions).
- Replaced PostgreSQL `LISTEN`/`NOTIFY` (`PgListener`) with in-process `tokio::sync::broadcast` and `watch` channels, aligning `watch_job_events` and `subscribe_database_restores` with the four other in-process live streams.
- Kept the `:8787` Axum router (`api::router`), `local_origin::guard`, OpenAPI generation (`docs/openapi.json`), and all HTTP integration tests intact.

## Staged decoupling path

1. **Cargo feature gate (`http-api`):** Move Axum route handlers, `tower-http`, `local_origin`, and `utoipa` schema derives behind an opt-in `http-api` feature enabled by default for the `neondojo` server binary and integration tests, while `neondojo-desktop` compiles `neondojo` with `default-features = false`.
2. **Facade-direct integration coverage:** Migrate domain integration tests that only test business logic from `axum::Router::oneshot` to `BackendFacade`, keeping HTTP-specific tests (`local_origin`, `api_errors`, SSE wire format, OpenAPI contract) gated under `http-api`.
3. **Standalone binary decision:** Once no local scripts or external integrations depend on `:8787`, decide whether to retain `neondojo` as an optional headless API daemon or retire the Axum/OpenAPI layer entirely.
