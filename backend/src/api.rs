#[cfg(any(test, feature = "postgres-reference"))]
mod reference_router;
#[cfg(any(test, feature = "postgres-reference"))]
pub use reference_router::router;

mod analysis;
mod jobs;
mod matches;
#[cfg(any(test, feature = "postgres-reference"))]
mod openapi;

pub use analysis::{
    MatchAnalysisEngine, MatchAnalysisQuery, MatchAnalysisRequest, MoveAnalysisQuery,
};
pub(crate) use analysis::{
    get_latest_match_analysis, get_match_analysis_jobs, list_move_analyses, submit_match_analysis,
};
pub use jobs::{JobRequest, JobStatusBatch, PositionJobKind};
pub(crate) use jobs::{
    cancel_job_by_id, get_job_by_id, get_job_status_batch, job_in, submit_position_job,
    watch_job_events_checked,
};
pub use matches::{GameScope, ImportQuery, PositionQuery};
pub(crate) use matches::{
    get_match_by_id, get_match_dice, get_match_games, get_match_import_warnings,
    get_match_source_sgf, get_position_by_id, import_match_from_path, list_positions,
};
#[cfg(any(test, feature = "postgres-reference"))]
pub use openapi::{ApiDoc, BaseApiDoc};

use crate::json_errors::Json;
use crate::{
    configuration::ConfigurationIssue, engine::Engine, match_assessment::AssessmentProvider,
};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::extract::State;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgPool;
use std::{sync::Arc, time::Duration};
use tokio::sync::{Notify, Semaphore, broadcast};
use tokio_util::{sync::CancellationToken, task::TaskTracker};
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Clone)]
pub(crate) enum OwnedStorage {
    Library(crate::library::Library),
    #[cfg(any(test, feature = "postgres-reference"))]
    Postgres(PgPool),
}

#[derive(Clone, Copy)]
pub(crate) enum StorageRef<'a> {
    Library(&'a crate::sqlite_store::Store),
    #[cfg(any(test, feature = "postgres-reference"))]
    Postgres(&'a PgPool),
}

#[derive(Clone)]
pub struct AppState {
    pub(crate) storage: OwnedStorage,
    pub engine: Engine,
    pub wake: Arc<Notify>,
    pub(crate) browse_wake: Arc<Notify>,
    pub(crate) browse_dirty: Arc<crate::browse_indexes::DirtyBrowseQueue>,
    pub(crate) assessment_wake: Arc<Notify>,
    pub(crate) duel_wake: Arc<Notify>,
    job_notifications: Arc<crate::job_events::JobNotifications>,
    pub(crate) benchmark_updates: broadcast::Sender<Uuid>,
    pub(crate) engine_match_updates: broadcast::Sender<Uuid>,
    pub(crate) assessment_updates: broadcast::Sender<Option<Uuid>>,
    pub(crate) anki_sync_updates: broadcast::Sender<Option<Uuid>>,
    pub shutdown: CancellationToken,
    pub(crate) background_tasks: TaskTracker,
    pub(crate) imports: Arc<Semaphore>,
    /// Serialize on-demand evaluations without holding a database lock.
    pub(crate) practice_evaluation: Arc<tokio::sync::Mutex<()>>,
    pub(crate) play_warmup: Arc<Semaphore>,
    pub(crate) opening_books: Arc<crate::opening_book::LookupCache>,
    pub(crate) xg_rollouts: Arc<crate::imported_analysis::rollout::RolloutCache>,
    pub(crate) backup: Arc<crate::database_backup::Access>,
    pub(crate) anki_limits: crate::learning::OperationLimits,
    pub(crate) anki_connection: Arc<crate::learning::AnkiConnection>,
    pub(crate) anki_connect_key: Option<String>,
    pub(crate) anki_python: Option<std::ffi::OsString>,
    /// How often a running analysis job renews its lease.
    pub(crate) job_heartbeat: Duration,
    pub(crate) running_jobs: Arc<crate::jobs::RunningJobs>,
    environment_provider: Arc<AssessmentProvider>,
    desktop_provider: Arc<std::sync::RwLock<Option<Arc<AssessmentProvider>>>>,
    #[cfg(any(test, feature = "postgres-reference"))]
    pub(crate) review_hit_queue: Arc<crate::review_decisions::HitRefreshQueue>,
    /// Tests of what a configuration write stores skip the engine and book checks.
    #[cfg(test)]
    pub(crate) resources_assumed: bool,
}

impl AppState {
    #[cfg(any(test, feature = "postgres-reference"))]
    pub fn new(pool: PgPool, engine: Engine) -> Self {
        Self::new_with_openai(pool, engine, AssessmentProvider::from_env(&[]))
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    pub(crate) fn new_with_openai(
        pool: PgPool,
        engine: Engine,
        openai: AssessmentProvider,
    ) -> Self {
        Self::with_storage(OwnedStorage::Postgres(pool), engine, openai, None, None)
    }

    fn with_storage(
        storage: OwnedStorage,
        engine: Engine,
        openai: AssessmentProvider,
        anki_connect_key: Option<String>,
        anki_python: Option<std::ffi::OsString>,
    ) -> Self {
        Self {
            storage,
            engine,
            wake: Arc::new(Notify::new()),
            browse_wake: Arc::default(),
            browse_dirty: Arc::default(),
            assessment_wake: Arc::new(Notify::new()),
            duel_wake: Arc::new(Notify::new()),
            job_notifications: Arc::default(),
            benchmark_updates: broadcast::channel(128).0,
            engine_match_updates: broadcast::channel(128).0,
            assessment_updates: broadcast::channel(128).0,
            anki_sync_updates: broadcast::channel(128).0,
            shutdown: CancellationToken::new(),
            background_tasks: TaskTracker::new(),
            imports: Arc::new(Semaphore::new(2)),
            practice_evaluation: Arc::default(),
            play_warmup: Arc::new(Semaphore::new(1)),
            opening_books: Arc::default(),
            xg_rollouts: Arc::default(),
            backup: Arc::default(),
            anki_limits: Default::default(),
            anki_connection: Arc::default(),
            anki_connect_key: anki_connect_key.filter(|key| !key.trim().is_empty()),
            anki_python: anki_python.filter(|path| !path.is_empty()),
            job_heartbeat: crate::jobs::DEFAULT_HEARTBEAT,
            running_jobs: Arc::default(),
            environment_provider: Arc::new(openai),
            desktop_provider: Default::default(),
            #[cfg(any(test, feature = "postgres-reference"))]
            review_hit_queue: Arc::default(),
            #[cfg(test)]
            resources_assumed: false,
        }
    }

    /// A state on a SQLite library that this process owns.
    pub async fn on_library(
        library: crate::library::Library,
        engine: Engine,
        openai: AssessmentProvider,
        anki_connect_key: Option<String>,
        anki_python: Option<std::ffi::OsString>,
    ) -> anyhow::Result<Self> {
        crate::configuration::sqlite::ensure_rows(library.store(), engine.binary()).await?;
        Ok(Self::with_storage(
            OwnedStorage::Library(library),
            engine,
            openai,
            anki_connect_key,
            anki_python,
        ))
    }

    pub(crate) fn storage(&self) -> StorageRef<'_> {
        match &self.storage {
            OwnedStorage::Library(library) => StorageRef::Library(library.store()),
            #[cfg(any(test, feature = "postgres-reference"))]
            OwnedStorage::Postgres(pool) => StorageRef::Postgres(pool),
        }
    }

    pub(crate) fn library(&self) -> Option<&crate::sqlite_store::Store> {
        self.library_handle().map(crate::library::Library::store)
    }

    pub(crate) fn library_handle(&self) -> Option<&crate::library::Library> {
        match &self.storage {
            OwnedStorage::Library(library) => Some(library),
            #[cfg(any(test, feature = "postgres-reference"))]
            OwnedStorage::Postgres(_) => None,
        }
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    pub(crate) fn reference_pool(&self) -> &PgPool {
        match &self.storage {
            OwnedStorage::Postgres(pool) => pool,
            OwnedStorage::Library(_) => panic!("PostgreSQL reference operation called on SQLite"),
        }
    }

    pub(crate) async fn close_library(&self) -> anyhow::Result<()> {
        match self.library_handle() {
            Some(library) => library.close().await,
            None => Ok(()),
        }
    }

    pub fn set_desktop_assessment_provider(&self, provider: Option<AssessmentProvider>) {
        *self
            .desktop_provider
            .write()
            .unwrap_or_else(|e| e.into_inner()) = provider.map(Arc::new);
        let _ = self.assessment_updates.send(None);
    }

    pub fn desktop_assessment_provider(&self) -> Option<Arc<AssessmentProvider>> {
        self.desktop_provider
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn assessment_model(&self) -> String {
        self.assessment_provider().model().to_owned()
    }

    pub fn assessment_reasoning_effort(&self) -> crate::match_assessment::ReasoningEffort {
        self.assessment_provider().configured_reasoning_effort()
    }

    pub(crate) fn assessment_provider(&self) -> Arc<AssessmentProvider> {
        self.desktop_assessment_provider()
            .unwrap_or_else(|| self.environment_provider.clone())
    }

    pub(crate) fn subscribe_job_updates(
        &self,
    ) -> broadcast::Receiver<Option<crate::job_events::JobNotification>> {
        self.job_notifications.subscribe()
    }

    pub fn subscribe_database_restores(&self) -> tokio::sync::watch::Receiver<()> {
        self.job_notifications.subscribe_restores()
    }

    pub fn notify_job_status(&self, job_id: Uuid) {
        self.job_notifications
            .notify(job_id, crate::job_events::JobEventKind::Status);
    }

    pub fn notify_job_progress(&self, job_id: Uuid) {
        self.job_notifications
            .notify(job_id, crate::job_events::JobEventKind::Progress);
    }

    pub fn notify_job_events_recheck(&self) {
        self.job_notifications.notify_recheck();
    }

    pub(crate) fn notify_database_restored(&self) {
        self.job_notifications.notify_restored();
    }

    pub(crate) fn wake_browse_match(&self, match_id: Uuid) {
        self.browse_dirty.mark_match(match_id);
        self.browse_wake.notify_one();
    }

    pub(crate) fn wake_browse_matches(&self, match_ids: impl IntoIterator<Item = Uuid>) {
        self.browse_dirty.mark_matches(match_ids);
        self.browse_wake.notify_one();
    }

    pub(crate) fn wake_browse_saved_positions(&self) {
        self.browse_dirty.mark_saved_positions();
        self.browse_wake.notify_one();
    }

    pub(crate) fn wake_browse_full(&self) {
        self.browse_dirty.request_full_reconcile();
        self.browse_wake.notify_one();
    }

    pub fn subscribe_benchmark_updates(&self) -> broadcast::Receiver<Uuid> {
        self.benchmark_updates.subscribe()
    }

    pub fn subscribe_engine_match_updates(&self) -> broadcast::Receiver<Uuid> {
        self.engine_match_updates.subscribe()
    }

    pub fn subscribe_assessment_updates(&self) -> broadcast::Receiver<Option<Uuid>> {
        self.assessment_updates.subscribe()
    }

    pub fn subscribe_anki_sync_updates(&self) -> broadcast::Receiver<Option<Uuid>> {
        self.anki_sync_updates.subscribe()
    }

    pub(crate) fn notify_benchmark_update(&self, id: Uuid) {
        let _ = self.benchmark_updates.send(id);
    }

    pub(crate) fn notify_engine_match_update(&self, id: Uuid) {
        let _ = self.engine_match_updates.send(id);
    }

    pub(crate) fn notify_assessment_update(&self, report_id: Uuid) {
        let _ = self.assessment_updates.send(Some(report_id));
    }

    pub(crate) fn notify_anki_sync_update(&self, deck_id: Option<Uuid>) {
        let _ = self.anki_sync_updates.send(deck_id);
    }

    /// Sets how often running analysis jobs renew their lease. Each renewal
    /// extends the lease by [`crate::jobs::LEASE`], so the interval must stay
    /// at most half of it; at least one renewal then fits into every lease.
    ///
    /// # Panics
    ///
    /// Panics when the interval is zero or longer than half the lease.
    pub fn with_job_heartbeat(mut self, interval: Duration) -> Self {
        assert!(
            !interval.is_zero() && interval <= crate::jobs::LEASE / 2,
            "job heartbeat must be positive and at most half the {:?} lease",
            crate::jobs::LEASE
        );
        self.job_heartbeat = interval;
        self
    }

    /// Uses this OpenAI key instead of the one in the environment. An
    /// implausible key, such as an empty one, leaves AI assessments
    /// unconfigured. Only the assessment worker calls the provider.
    pub fn with_openai_key(mut self, key: &str) -> Self {
        self.environment_provider =
            Arc::new(crate::match_assessment::AssessmentProvider::with_key(key));
        self
    }

    /// Sets how long a database restore waits for background work it cannot
    /// stop (`preflight`) and then for running requests and stopped analysis
    /// jobs to release the database (`drain`). Call it before sharing the state.
    #[cfg(test)]
    pub(crate) fn assuming_resources(mut self) -> Self {
        self.resources_assumed = true;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_restore_waits(mut self, preflight: Duration, drain: Duration) -> Self {
        self.backup = Arc::new(crate::database_backup::Access::with_waits(preflight, drain));
        self
    }
}

/// The body of every API error.
#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct ErrorBody {
    pub error: String,
    /// A stable identifier of the problem, where the endpoint defines one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(nullable = false))]
    pub code: Option<String>,
    /// The configuration values that caused the error.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(any(test, feature = "postgres-reference"), schema(nullable = false))]
    pub issues: Option<Vec<ConfigurationIssue>>,
}
impl<T: Into<String>> From<T> for ErrorBody {
    fn from(error: T) -> Self {
        Self {
            error: error.into(),
            code: None,
            issues: None,
        }
    }
}
#[derive(Debug)]
pub struct ApiError(pub(crate) StatusCode, pub(crate) ErrorBody);
impl ApiError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, message.into().into())
    }
    #[cfg(any(test, feature = "postgres-reference"))]
    /// The same error as HTTP 422, for a path that documents that status.
    pub(crate) fn into_invalid(self) -> Self {
        Self(StatusCode::UNPROCESSABLE_ENTITY, self.1)
    }
    pub(crate) fn missing() -> Self {
        Self(StatusCode::NOT_FOUND, "Not found".into())
    }
}
/// The answer to a call that needs PostgreSQL while the pool is closed: on a
/// SQLite library, for an area that has not moved to it yet, or during the
/// shutdown of either store. The error conversions that use it cannot tell
/// the two apart, so the text names both.
pub(crate) const STORE_CLOSED: &str = "The PostgreSQL store is closed: the app is shutting down, \
     or this operation has not moved to the SQLite library yet.";

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn store_closed(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<sqlx::Error>(),
            Some(sqlx::Error::PoolClosed)
        )
    })
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        #[cfg(any(test, feature = "postgres-reference"))]
        if store_closed(&error) {
            return Self(StatusCode::SERVICE_UNAVAILABLE, STORE_CLOSED.into());
        }
        tracing::error!(error=?error, "Request failed");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Internal server error; see backend log".into(),
        )
    }
}
impl From<rusqlite::Error> for ApiError {
    fn from(error: rusqlite::Error) -> Self {
        anyhow::Error::from(error).into()
    }
}
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}
pub(crate) type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct VersionInfo {
    /// NeonDojo release version, for example `1.1.0`.
    pub release: &'static str,
    /// Full build commit ID, or an empty string when it is unavailable.
    pub commit: &'static str,
}

pub fn version_info() -> VersionInfo {
    VersionInfo {
        release: env!("CARGO_PKG_VERSION"),
        commit: env!("NEONDOJO_GIT_COMMIT"),
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/version", responses((status=200, body=VersionInfo)), tag="System")]
async fn version() -> Json<VersionInfo> {
    Json(version_info())
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct Health {
    pub status: String,
    pub database: bool,
    pub gnubg: Option<String>,
}

pub async fn check_health(state: &AppState) -> (bool, Health) {
    let database = match state.storage() {
        crate::api::StorageRef::Library(library) => library
            .read(|db| Ok::<i64, anyhow::Error>(db.query_row("SELECT 1", [], |row| row.get(0))?))
            .await
            .is_ok(),
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query("SELECT 1").execute(pool).await.is_ok()
        }
    };
    let gnubg = match crate::settings::load(state).await {
        Ok(settings) => {
            match crate::benchmarks::running_engine_version_in(state, &settings.gnubg_path).await {
                Ok(Some(version)) => Some(version),
                Ok(None) => settings.gnubg().health_version().await.ok(),
                Err(_) => None,
            }
        }
        Err(_) => None,
    };
    let ready = database && gnubg.is_some();
    (
        ready,
        Health {
            status: if ready { "ok" } else { "degraded" }.into(),
            database,
            gnubg,
        },
    )
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/health", responses((status=200, body=Health), (status=503, body=Health)), tag="System")]
async fn health(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    let (ready, body) = check_health(&state).await;
    (
        if ready {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        Json(body),
    )
}

#[cfg(test)]
mod tests {
    use super::ApiDoc;
    use std::collections::HashMap;
    #[cfg(any(test, feature = "postgres-reference"))]
    use utoipa::OpenApi;

    #[test]
    fn openapi_operation_ids_are_present_and_unique() {
        let doc = ApiDoc::openapi();
        let mut seen: HashMap<String, String> = HashMap::new();
        let mut duplicates = Vec::new();
        let mut missing = Vec::new();

        for (path, item) in &doc.paths.paths {
            for (method, operation) in [
                ("GET", &item.get),
                ("POST", &item.post),
                ("PUT", &item.put),
                ("DELETE", &item.delete),
                ("PATCH", &item.patch),
                ("OPTIONS", &item.options),
                ("HEAD", &item.head),
                ("TRACE", &item.trace),
            ] {
                let Some(operation) = operation else {
                    continue;
                };
                let endpoint = format!("{method} {path}");
                match operation.operation_id.as_deref() {
                    Some(id) if !id.is_empty() => {
                        if let Some(previous) = seen.insert(id.to_owned(), endpoint.clone()) {
                            duplicates.push(format!("{id}: {previous} vs {endpoint}"));
                        }
                    }
                    _ => missing.push(endpoint),
                }
            }
        }

        assert!(
            missing.is_empty(),
            "OpenAPI endpoints missing operationId: {missing:?}"
        );
        assert!(
            duplicates.is_empty(),
            "Duplicate OpenAPI operationIds: {duplicates:?}"
        );
    }
}
