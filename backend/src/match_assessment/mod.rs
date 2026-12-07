//! Assessments own their queue because the source is a saved report, not a library match.
mod evidence;
mod openai;
mod sqlite;
pub use openai::{
    AssessmentProvider, DEFAULT_MODEL, DEFAULT_REASONING_EFFORT, OPENAI_BASE_URL, ReasoningEffort,
};

#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ErrorBody;
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
use crate::{
    api::{ApiResult, AppState},
    configuration::ConfigurationLocale,
    play::PlaySession,
};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::types::Json as DbJson;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

const PROMPT_VERSION: i32 = 1;
/// A running job's lease outlasts the provider request, so a slow but valid
/// report is still saved and only a stopped worker's job is marked interrupted.
const LEASE_SECONDS: i32 = 660;
const _: () = assert!(LEASE_SECONDS as u64 > openai::REQUEST_DEADLINE_SECONDS + 30);

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub summary: String,
    pub next_match_focus: String,
    pub topics: Vec<Topic>,
    pub key_decisions: Vec<KeyDecision>,
    pub training: Vec<Training>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub topic: TopicName,
    pub observation: String,
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TopicName {
    Cube,
    Checker,
    Opening,
    BearOff,
    Hit,
    Backgame,
    Race,
    Prime,
    Contact,
    Anchor,
}
impl TopicName {
    const ALL: [Self; 10] = [
        Self::Cube,
        Self::Checker,
        Self::Opening,
        Self::BearOff,
        Self::Hit,
        Self::Backgame,
        Self::Race,
        Self::Prime,
        Self::Contact,
        Self::Anchor,
    ];
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct KeyDecision {
    pub evidence_ref: String,
    pub explanation: String,
    pub next_question: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub focus: String,
    pub exercise: String,
    pub success_criterion: String,
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Ready,
    MissingAnalysis,
    Unsupported,
    NotConfigured,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssessmentStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Provider,
    InvalidReport,
    Interrupted,
    SourceUnavailable,
    NotConfigured,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct AssessmentState {
    pub availability: Availability,
    pub abbreviated_match: bool,
    pub job: Option<AssessmentJob>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct AssessmentJob {
    pub status: AssessmentStatus,
    pub model: String,
    /// The OpenAI effort recorded when the job was queued; none for compatible providers.
    pub reasoning_effort: Option<ReasoningEffort>,
    pub error: Option<Failure>,
    pub result: Option<Assessment>,
}

#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
struct JobRow {
    status: String,
    model: String,
    reasoning_effort: Option<ReasoningEffort>,
    error_code: Option<String>,
    #[cfg_attr(any(test, feature = "postgres-reference"), sqlx(json(nullable)))]
    result: Option<Assessment>,
}

impl From<JobRow> for AssessmentJob {
    fn from(row: JobRow) -> Self {
        Self {
            status: match row.status.as_str() {
                "queued" => AssessmentStatus::Queued,
                "running" => AssessmentStatus::Running,
                "completed" => AssessmentStatus::Completed,
                _ => AssessmentStatus::Failed,
            },
            model: row.model,
            reasoning_effort: row.reasoning_effort,
            error: row.error_code.as_deref().map(|code| match code {
                "invalid_report" => Failure::InvalidReport,
                "interrupted" => Failure::Interrupted,
                "source_unavailable" => Failure::SourceUnavailable,
                "not_configured" => Failure::NotConfigured,
                _ => Failure::Provider,
            }),
            result: row.result,
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
struct AssessmentQuery {
    language: ConfigurationLocale,
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(deny_unknown_fields)]
struct StartAssessment {
    report_version: i64,
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/study/reports/{id}/assessment",
        get(get_assessment).post(start_assessment),
    )
}

fn availability(provider: &AssessmentProvider, session: &PlaySession) -> Availability {
    if session.match_length <= 0 {
        Availability::Unsupported
    } else if !session.review.as_ref().is_some_and(|review| {
        review.games.iter().any(|game| {
            game.decisions.iter().any(|decision| {
                decision.player == session.human_player
                    && crate::match_analysis::evaluated_equities(decision).is_some()
            })
        })
    }) {
        Availability::MissingAnalysis
    } else if !provider.configured() {
        Availability::NotConfigured
    } else {
        Availability::Ready
    }
}

pub(crate) async fn get_assessment_service(
    state: &AppState,
    id: Uuid,
    language: ConfigurationLocale,
) -> Result<AssessmentState, DomainError> {
    let (session, _) = crate::study::report_checkpoint(state, id).await?;
    let language = crate::configuration::validation::enum_string(&language);
    Ok(load(state, id, &session, &language).await?)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get, path="/api/study/reports/{id}/assessment",
    params(("id"=Uuid, Path), AssessmentQuery),
    responses((status=200,body=AssessmentState),(status=404,body=ErrorBody),(status=422,body=ErrorBody)), tag="Study")]
async fn get_assessment(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<AssessmentQuery>,
) -> ApiResult<Json<AssessmentState>> {
    Ok(Json(
        get_assessment_service(&state, id, query.language).await?,
    ))
}

pub(crate) async fn start_assessment_service(
    state: &AppState,
    id: Uuid,
    language: ConfigurationLocale,
    report_version: i64,
) -> Result<AssessmentState, DomainError> {
    let (session, _) = crate::study::report_checkpoint(state, id).await?;
    if session.version != report_version {
        return Err(DomainError::conflict("Learning report version changed"));
    }
    let language = crate::configuration::validation::enum_string(&language);
    let existing = load(state, id, &session, &language).await?;
    if existing
        .job
        .as_ref()
        .is_some_and(|job| !matches!(job.status, AssessmentStatus::Failed))
    {
        return Ok(existing);
    }
    match existing.availability {
        Availability::Unsupported => {
            return Err(DomainError::invalid("Assessment requires a point match"));
        }
        Availability::MissingAnalysis => {
            return Err(DomainError::invalid(
                "No evaluated decisions in the learning review",
            ));
        }
        Availability::NotConfigured => {
            return Err(DomainError::unavailable("AI provider is not configured"));
        }
        Availability::Ready => {}
    }
    let provider = state.assessment_provider();
    if !provider.configured() {
        return Err(DomainError::unavailable("AI provider is not configured"));
    }
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::queue(
                library,
                sqlite::Request {
                    report_id: id,
                    report_version: session.version,
                    language: language.clone(),
                    model: provider.model().to_owned(),
                    base_url: provider.base_url().to_owned(),
                    reasoning_effort: provider.reasoning_effort(),
                },
            )
            .await?;
            state.assessment_wake.notify_one();
            state.notify_assessment_update(id);
            Ok(load(state, id, &session, &language).await?)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            sqlx::query(
                "INSERT INTO match_assessments
            (id,report_id,report_version,language,prompt_version,model,provider_base_url,
             reasoning_effort,status)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'queued')
         ON CONFLICT (report_id,report_version,language,prompt_version) DO UPDATE
            SET status='queued',error_code=NULL,model=EXCLUDED.model,
                provider_base_url=EXCLUDED.provider_base_url,
                reasoning_effort=EXCLUDED.reasoning_effort,created_at=now()
         WHERE match_assessments.status='failed'",
            )
            .bind(Uuid::new_v4())
            .bind(id)
            .bind(session.version)
            .bind(&language)
            .bind(PROMPT_VERSION)
            .bind(provider.model())
            .bind(provider.base_url())
            .bind(provider.reasoning_effort())
            .execute(pool)
            .await
            .map_err(anyhow::Error::from)?;
            state.assessment_wake.notify_one();
            state.notify_assessment_update(id);
            Ok(load(state, id, &session, &language).await?)
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post, path="/api/study/reports/{id}/assessment",
    params(("id"=Uuid, Path), AssessmentQuery),
    request_body=StartAssessment,
    responses((status=200,body=AssessmentState),(status=404,body=ErrorBody),
        (status=409,body=ErrorBody),(status=422,body=ErrorBody),(status=503,body=ErrorBody)), tag="Study")]
async fn start_assessment(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<AssessmentQuery>,
    Json(request): Json<StartAssessment>,
) -> ApiResult<Json<AssessmentState>> {
    Ok(Json(
        start_assessment_service(&state, id, query.language, request.report_version).await?,
    ))
}

async fn load(
    state: &AppState,
    id: Uuid,
    session: &PlaySession,
    language: &str,
) -> ApiResult<AssessmentState> {
    let job = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::job(library, id, session, language).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => sqlx::query_as::<_, JobRow>(
            "SELECT status,model,reasoning_effort,error_code,result FROM match_assessments
             WHERE report_id=$1 AND report_version=$2 AND language=$3 AND prompt_version=$4",
        )
        .bind(id)
        .bind(session.version)
        .bind(language)
        .bind(PROMPT_VERSION)
        .fetch_optional(pool)
        .await
        .map_err(anyhow::Error::from)?
        .map(Into::into),
    };
    Ok(AssessmentState {
        availability: availability(&state.assessment_provider(), session),
        abbreviated_match: session.match_forfeited,
        job,
    })
}

#[cfg_attr(any(test, feature = "postgres-reference"), derive(sqlx::FromRow))]
struct Claimed {
    id: Uuid,
    report_id: Uuid,
    report_version: i64,
    language: String,
    model: String,
    provider_base_url: String,
    reasoning_effort: Option<ReasoningEffort>,
}

pub async fn worker(state: AppState) {
    while !state.shutdown.is_cancelled() {
        let result = tokio::select! {
            _ = state.shutdown.cancelled() => break,
            result = async {
                let Some(_access) = state.backup.try_background(crate::database_backup::BackgroundWork::AiAssessment) else { return Ok(false) };
                run_one(&state).await
            } => result,
        };
        match result {
            Ok(true) => continue,
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "Assessment worker database error"),
        }
        tokio::select! {
            _ = state.shutdown.cancelled() => break,
            _ = state.assessment_wake.notified() => {},
            _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {},
        }
    }
}

pub(crate) async fn run_one(state: &AppState) -> anyhow::Result<bool> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => run_one_on_library(state, library).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            // An expired request may already have been billed. Retry only on explicit user action.
            sqlx::query(
                "UPDATE match_assessments SET status='failed',error_code='interrupted',
             lease_token=NULL,lease_until=NULL WHERE status='running' AND lease_until<=now()",
            )
            .execute(pool)
            .await?;
            let token = Uuid::new_v4();
            let job = sqlx::query_as::<_, Claimed>(
                "UPDATE match_assessments SET status='running',lease_token=$1,
             lease_until=now()+make_interval(secs=>$2) WHERE id=(
             SELECT id FROM match_assessments WHERE status='queued'
             ORDER BY created_at,id LIMIT 1 FOR UPDATE SKIP LOCKED)
         RETURNING id,report_id,report_version,language,model,provider_base_url,
             reasoning_effort",
            )
            .bind(token)
            .bind(LEASE_SECONDS)
            .fetch_optional(pool)
            .await?;
            let Some(job) = job else { return Ok(false) };
            state.notify_assessment_update(job.report_id);
            let provider = state.assessment_provider();
            let source = if !provider.configured() || provider.base_url() != job.provider_base_url {
                Source::Failed("not_configured")
            } else {
                load_source(pool, &job).await
            };
            let outcome = match source {
                Source::Ready(session, sgf) => execute(&provider, &job, *session, sgf).await,
                Source::Failed(code) => Err(code),
                Source::Retry(error) => {
                    // Nothing was sent to the provider yet, so the job can wait in the
                    // queue. Returning `false` lets the worker pause before its next claim.
                    tracing::warn!(job = %job.id, %error, "Requeuing AI assessment after a database error");
                    requeue(pool, job.id, token).await?;
                    state.notify_assessment_update(job.report_id);
                    return Ok(false);
                }
            };
            let saved = match outcome {
                Ok(output) => {
                    let saved = save(pool, job.id, token, "completed", Some(&output), None).await;
                    if !matches!(saved, Ok(true)) {
                        // Logs never carry response text, so only the job is named.
                        tracing::error!(job = %job.id, "Could not save the AI assessment result");
                    }
                    saved
                }
                Err(code) => save(pool, job.id, token, "failed", None, Some(code)).await,
            };
            state.notify_assessment_update(job.report_id);
            saved?;
            Ok(true)
        }
    }
}

/// [`run_one`] on a library. Its reads and writes have no transient errors
/// to wait out: a failed read of the report fails the job, a failed write
/// ends the attempt with its error.
async fn run_one_on_library(
    state: &AppState,
    library: &crate::sqlite_store::Store,
) -> anyhow::Result<bool> {
    let token = Uuid::new_v4();
    let Some(job) = sqlite::claim(library, token).await? else {
        return Ok(false);
    };
    state.notify_assessment_update(job.report_id);
    let provider = state.assessment_provider();
    let outcome = if !provider.configured() || provider.base_url() != job.provider_base_url {
        Err("not_configured")
    } else {
        match crate::study::sqlite_report_checkpoint(library, job.report_id).await {
            Ok(Some((session, _))) if session.version != job.report_version => {
                Err("source_unavailable")
            }
            Ok(Some((session, sgf))) => execute(&provider, &job, session, sgf).await,
            Ok(None) => Err("source_unavailable"),
            Err(error) => {
                tracing::error!(job = %job.id, %error, "Could not load the report for an AI assessment");
                Err("source_unavailable")
            }
        }
    };
    let saved = match outcome {
        Ok(output) => {
            let saved =
                sqlite::save(library, job.id, token, "completed", Some(&output), None).await;
            if !matches!(saved, Ok(true)) {
                // Logs never carry response text, so only the job is named.
                tracing::error!(job = %job.id, "Could not save the AI assessment result");
            }
            saved
        }
        Err(code) => sqlite::save(library, job.id, token, "failed", None, Some(code)).await,
    };
    state.notify_assessment_update(job.report_id);
    saved?;
    Ok(true)
}

#[cfg(any(test, feature = "postgres-reference"))]
enum Source {
    Ready(Box<PlaySession>, String),
    Failed(&'static str),
    Retry(sqlx::Error),
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Loads the report a claimed job assesses. A busy pool or a dropped
/// connection is [`Source::Retry`]; other database errors and a missing or
/// changed report fail the job.
async fn load_source(pool: &sqlx::PgPool, job: &Claimed) -> Source {
    match crate::study::load_report_checkpoint(pool, job.report_id).await {
        Ok(Some((session, _))) if session.version != job.report_version => {
            Source::Failed("source_unavailable")
        }
        Ok(Some((session, sgf))) => Source::Ready(Box::new(session), sgf),
        Ok(None) => Source::Failed("source_unavailable"),
        Err(error) if crate::jobs::transient(&error) => Source::Retry(error),
        Err(error) => {
            tracing::error!(job = %job.id, %error, "Could not load the report for an AI assessment");
            Source::Failed("source_unavailable")
        }
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Returns a claimed job to the queue. The token fences out a stale worker.
async fn requeue(pool: &sqlx::PgPool, id: Uuid, token: Uuid) -> sqlx::Result<bool> {
    let updated = sqlx::query(
        "UPDATE match_assessments SET status='queued',lease_token=NULL,lease_until=NULL
         WHERE id=$1 AND lease_token=$2 AND status='running'",
    )
    .bind(id)
    .bind(token)
    .execute(pool)
    .await?;
    Ok(updated.rows_affected() == 1)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// How long the final write keeps retrying a busy pool or dropped connection.
const SAVE_RETRY_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

#[cfg(any(test, feature = "postgres-reference"))]
/// Records the outcome of a claimed job, retrying transient database errors
/// for up to [`SAVE_RETRY_LIMIT`]. Returns `false` if the claim was lost.
///
/// The write is fenced by the claim's token, not by `lease_until`: expiry
/// handling and a new claim both replace the token, so a result that arrives
/// after the lease ran out is still saved until another worker acts on the job.
async fn save(
    pool: &sqlx::PgPool,
    id: Uuid,
    token: Uuid,
    status: &str,
    result: Option<&Assessment>,
    error: Option<&str>,
) -> sqlx::Result<bool> {
    let started = std::time::Instant::now();
    let mut delay = std::time::Duration::from_millis(250);
    loop {
        let written = sqlx::query(
            "UPDATE match_assessments SET status=$3,result=$4,error_code=$5,
                 lease_token=NULL,lease_until=NULL
             WHERE id=$1 AND lease_token=$2 AND status='running'",
        )
        .bind(id)
        .bind(token)
        .bind(status)
        .bind(result.map(DbJson))
        .bind(error)
        .execute(pool)
        .await;
        match written {
            Ok(done) => return Ok(done.rows_affected() == 1),
            Err(error)
                if crate::jobs::transient(&error)
                    && started.elapsed() + delay < SAVE_RETRY_LIMIT =>
            {
                tracing::warn!(job = %id, %error, "Retrying the AI assessment write");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(std::time::Duration::from_secs(10));
            }
            Err(error) => return Err(error),
        }
    }
}

async fn execute(
    provider: &AssessmentProvider,
    job: &Claimed,
    session: PlaySession,
    sgf: String,
) -> Result<Assessment, &'static str> {
    let language = job.language.clone();
    let input = tokio::task::spawn_blocking(move || evidence::build(&session, &sgf, &language))
        .await
        .map_err(|_| "source_unavailable")?
        .map_err(|_| "source_unavailable")?;
    let output = provider
        .generate(&job.model, job.reasoning_effort, &input)
        .await?;
    evidence::validate(&output, &input)
        .then_some(output)
        .ok_or("invalid_report")
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(get_assessment, start_assessment),
    components(schemas(
        AssessmentState,
        AssessmentJob,
        Availability,
        AssessmentStatus,
        Failure,
        ReasoningEffort,
        Assessment,
        Topic,
        TopicName,
        KeyDecision,
        Training,
        StartAssessment
    ))
)]
pub(crate) struct AssessmentDoc;

#[cfg(test)]
mod tests;
