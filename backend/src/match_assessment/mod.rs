//! Assessments own their queue because the source is a saved report, not a library match.
mod evidence;
mod prompts;
mod protocol;
mod provider;
mod sqlite;
mod trial;
pub use prompts::{
    AssessmentPrompt, AssessmentPrompts, BASE_SYSTEM_PROMPT, BASE_SYSTEM_PROMPT_VERSION,
    compose_system_prompt,
};
pub use protocol::{GenerationTelemetry, ProviderKind, TextCompletion};
pub use provider::{
    ANTHROPIC_BASE_URL, AssessmentProvider, DEFAULT_ANTHROPIC_MODEL,
    DEFAULT_ANTHROPIC_REASONING_EFFORT, DEFAULT_MODEL, DEFAULT_OPENAI_MODEL,
    DEFAULT_REASONING_EFFORT, OMLX_BASE_URL, OPENAI_BASE_URL, ReasoningEffort,
};
pub use trial::{Trial, TrialMatch, check_reply, run_trial, trial_input};

pub use crate::curl::is_loopback_url;

use crate::domain_error::{DomainError, DomainResult};
use crate::{api::AppState, configuration::ConfigurationLocale, play::PlaySession};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use uuid::Uuid;

// Bumped to v2 with deterministic player-relative canonical_facts and the
// immutable BASE_SYSTEM_PROMPT grounding layer.
const PROMPT_VERSION: i32 = 2;
/// How long a job counts as running without a sign of life from its worker.
/// The worker renews the lease while the provider works, for hours if a local
/// model needs them, so only a stopped worker's job is marked interrupted.
const LEASE_SECONDS: i32 = 60;
const RENEW_INTERVAL: Duration = Duration::from_secs(10);
const _: () = assert!(RENEW_INTERVAL.as_secs() * 3 <= LEASE_SECONDS as u64);

#[derive(Debug, Serialize, Deserialize)]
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
#[serde(deny_unknown_fields)]
pub struct Topic {
    pub topic: TopicName,
    pub observation: String,
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[serde(deny_unknown_fields)]
pub struct KeyDecision {
    pub evidence_ref: String,
    pub explanation: String,
    pub next_question: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Training {
    pub focus: String,
    pub exercise: String,
    pub success_criterion: String,
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Ready,
    MissingAnalysis,
    Unsupported,
    NotConfigured,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssessmentStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    Provider,
    InvalidReport,
    Interrupted,
    Cancelled,
    SourceUnavailable,
    NotConfigured,
}

impl AssessmentStatus {
    pub fn can_retry(&self) -> bool {
        matches!(self, Self::Failed)
    }
}

/// Only a committed result can put a report in the Assessed archive filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssessmentUpdate {
    SettingsChanged,
    JobChanged(Uuid),
    Saved(Uuid),
}

#[derive(Debug, Serialize)]
pub struct AssessmentState {
    pub availability: Availability,
    pub abbreviated_match: bool,
    pub prompts: Vec<AssessmentChoice>,
    pub jobs: Vec<AssessmentJob>,
}

/// The picker only needs names. Resolve the instructions on the backend at submission.
#[derive(Debug, Serialize)]
pub struct AssessmentChoice {
    pub id: Uuid,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Serialize)]
pub struct AssessmentJob {
    /// Jobs from libraries predating prompt selection use the nil ID and no name.
    pub prompt_id: Uuid,
    pub prompt_name: Option<String>,
    pub status: AssessmentStatus,
    pub model: String,
    /// The OpenAI effort recorded when the job was queued; none for compatible providers.
    pub reasoning_effort: Option<ReasoningEffort>,
    pub error: Option<Failure>,
    pub result: Option<Assessment>,
}

struct JobRow {
    prompt_id: Uuid,
    prompt_name: Option<String>,
    status: String,
    model: String,
    reasoning_effort: Option<ReasoningEffort>,
    error_code: Option<String>,
    result: Option<Assessment>,
}

impl From<JobRow> for AssessmentJob {
    fn from(row: JobRow) -> Self {
        Self {
            prompt_id: row.prompt_id,
            prompt_name: row.prompt_name,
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
                "cancelled" => Failure::Cancelled,
                "source_unavailable" => Failure::SourceUnavailable,
                "not_configured" => Failure::NotConfigured,
                _ => Failure::Provider,
            }),
            result: row.result,
        }
    }
}

fn availability(configured: bool, session: &PlaySession) -> Availability {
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
    } else if !configured {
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
    load(state, id, &session, &language).await
}

pub(crate) async fn start_assessment_service(
    state: &AppState,
    id: Uuid,
    language: ConfigurationLocale,
    report_version: i64,
    prompt_id: Uuid,
) -> Result<AssessmentState, DomainError> {
    let (session, _) = crate::study::report_checkpoint(state, id).await?;
    if session.version != report_version {
        return Err(DomainError::conflict("Learning report version changed"));
    }
    let language = crate::configuration::validation::enum_string(&language);
    let existing = load(state, id, &session, &language).await?;
    if existing
        .jobs
        .iter()
        .any(|job| job.prompt_id == prompt_id && !job.status.can_retry())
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
            return Err(DomainError::unavailable(
                "AI provider or assessment prompt is not configured",
            ));
        }
        Availability::Ready => {}
    }
    let prompts = state.assessment_prompts();
    let prompt = prompts
        .as_deref()
        .and_then(|library| library.entries.iter().find(|prompt| prompt.id == prompt_id))
        .ok_or_else(|| DomainError::conflict("Assessment prompt is no longer available"))?;
    let provider = state.assessment_provider();
    if !provider.configured() {
        return Err(DomainError::unavailable("AI provider is not configured"));
    }
    {
        sqlite::queue(
            state.library(),
            sqlite::Request {
                report_id: id,
                report_version: session.version,
                language: language.clone(),
                prompt: prompt.clone(),
                model: provider.model().to_owned(),
                base_url: provider.base_url().to_owned(),
                reasoning_effort: provider.reasoning_effort(),
            },
        )
        .await?;
        state.assessment_wake.notify_one();
        state.notify_assessment_update(AssessmentUpdate::JobChanged(id));
        load(state, id, &session, &language).await
    }
}

/// Cancel the queued or running job of a prompt. The worker drops its request
/// at once. A job that finished first keeps its result.
pub(crate) async fn cancel_assessment_service(
    state: &AppState,
    id: Uuid,
    language: ConfigurationLocale,
    report_version: i64,
    prompt_id: Uuid,
) -> Result<AssessmentState, DomainError> {
    let locale = crate::configuration::validation::enum_string(&language);
    if sqlite::cancel(state.library(), id, report_version, locale, prompt_id).await? {
        state.assessment_cancel.notify_one();
        state.notify_assessment_update(AssessmentUpdate::JobChanged(id));
    }
    get_assessment_service(state, id, language).await
}

async fn load(
    state: &AppState,
    id: Uuid,
    session: &PlaySession,
    language: &str,
) -> DomainResult<AssessmentState> {
    let jobs = sqlite::jobs(state.library(), id, session.version, language).await?;
    let mut prompts = Vec::new();
    if let Some(library) = state.assessment_prompts() {
        for (index, entry) in library.entries.iter().enumerate() {
            prompts.push(AssessmentChoice {
                id: entry.id,
                name: entry.name.trim().to_owned(),
                is_default: index == library.selected,
            });
        }
        prompts.sort_by_key(|choice| !choice.is_default);
    }
    Ok(AssessmentState {
        availability: availability(
            state.assessment_provider().configured() && !prompts.is_empty(),
            session,
        ),
        abbreviated_match: session.match_forfeited,
        prompts,
        jobs,
    })
}

struct Claimed {
    id: Uuid,
    report_id: Uuid,
    report_version: i64,
    language: String,
    model: String,
    provider_base_url: String,
    prompt: String,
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
            _ = tokio::time::sleep(Duration::from_secs(2)) => {},
        }
    }
}

pub(crate) async fn run_one(state: &AppState) -> anyhow::Result<bool> {
    run_one_on_library(state, state.library()).await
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
    state.notify_assessment_update(AssessmentUpdate::JobChanged(job.report_id));
    // Losing the claim drops the request, which stops curl and with it a local
    // model's work.
    let outcome = tokio::select! {
        outcome = assess(state, library, &job) => outcome,
        () = claim_lost(state, library, job.id, token) => {
            tracing::info!(job = %job.id, "Stopped a cancelled AI assessment");
            return Ok(true);
        }
    };
    let completed = outcome.is_ok();
    let saved = match outcome {
        Ok(output) => {
            let saved =
                sqlite::save(library, job.id, token, "completed", Some(&output), None).await;
            // Logs never carry response text, so only the job is named.
            match &saved {
                Ok(true) => {}
                Ok(false) => {
                    tracing::info!(job = %job.id, "Dropped the result of a cancelled AI assessment");
                }
                Err(_) => {
                    tracing::error!(job = %job.id, "Could not save the AI assessment result");
                }
            }
            saved
        }
        Err(code) => sqlite::save(library, job.id, token, "failed", None, Some(code)).await,
    };
    state.notify_assessment_update(if completed && matches!(saved, Ok(true)) {
        AssessmentUpdate::Saved(job.report_id)
    } else {
        AssessmentUpdate::JobChanged(job.report_id)
    });
    saved?;
    Ok(true)
}

/// Renew the claim on a running job until it is gone, which means the job was
/// cancelled. A failed renewal is tried again: no other process can take the
/// job, because this one holds the library's lock.
async fn claim_lost(state: &AppState, library: &crate::sqlite_store::Store, id: Uuid, token: Uuid) {
    loop {
        match sqlite::renew(library, id, token).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::warn!(job = %id, %error, "Could not renew the lease of an AI assessment");
            }
        }
        tokio::select! {
            () = state.assessment_cancel.notified() => {}
            () = tokio::time::sleep(RENEW_INTERVAL) => {}
        }
    }
}

async fn assess(
    state: &AppState,
    library: &crate::sqlite_store::Store,
    job: &Claimed,
) -> Result<Assessment, &'static str> {
    let provider = state.assessment_provider();
    if !provider.configured() || provider.base_url() != job.provider_base_url {
        return Err("not_configured");
    }
    match crate::study::sqlite_report_checkpoint(library, job.report_id).await {
        Ok(Some((session, _))) if session.version != job.report_version => {
            Err("source_unavailable")
        }
        Ok(Some((session, sgf))) => execute(&provider, job, session, sgf).await,
        Ok(None) => Err("source_unavailable"),
        Err(error) => {
            tracing::error!(job = %job.id, %error, "Could not load the report for an AI assessment");
            Err("source_unavailable")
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
    let full_prompt = compose_system_prompt(&job.prompt);
    let output = provider
        .generate(&job.model, job.reasoning_effort, &full_prompt, &input)
        .await?;
    evidence::accept(output, &input).ok_or("invalid_report")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        configuration::ConfigurationLocale::En,
        library::test_support::{MISSING_GNUBG, OnLibrary},
        match_analysis::decision,
        sqlite_store::codec::{Id, Json},
    };
    use serde_json::json;
    use tokio::{io::AsyncReadExt, net::TcpListener, time::timeout};

    const PATIENCE: Duration = Duration::from_secs(20);

    pub(super) const FINISHED_SGF: &str = "(;GM[6]MI[length:7][game:0][ws:0][bs:0];W[31hefe])";

    /// A finished match of one analyzed opening move, played as in [`FINISHED_SGF`].
    pub(super) fn finished_match(report: Uuid) -> serde_json::Value {
        let mut opening = decision(0, "checker", "8/5 6/5", "8/5 6/5", Some((0.1, 0.1)));
        opening.decision_no = 1;
        opening.checker_no = Some(1);
        opening.dice = Some([3, 1]);
        crate::play::test_session_json(
            report,
            json!({
                "human_player":0, "match_length":7, "phase":"match_over", "scores":[7,0],
                "game_no":1, "winner":0,
                "history":[{"player":0,"dice":[3,1],"notation":"8/5 6/5"}],
                "review":{"analysis_plies":1,"assisted":false,"first_attempt_loss":0.0,
                    "final_choice_loss":0.0,"first_attempt_count":1,"retry_count":0,
                    "first_attempt_rating_decisions":0,"first_attempt_rating_method":"test",
                    "first_attempt_rating_profile":"test","independent_first_attempt_count":1,
                    "assisted_first_attempt_count":0,
                    "games":[{"engine":"test","game_no":1,"decisions":[opening]}]}
            }),
        )
    }

    #[tokio::test]
    async fn cancelling_drops_the_request_of_a_running_job() {
        // A local model that takes the request and never answers.
        let model = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/v1", model.local_addr().unwrap());
        let library = OnLibrary::open(MISSING_GNUBG, |state| {
            state.set_desktop_assessment_provider(AssessmentProvider::from_settings(
                &url,
                "local",
                ReasoningEffort::Low,
                String::new(),
            ));
            state
        })
        .await;
        let report = Uuid::new_v4();
        let session = finished_match(report);
        library
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO play_sessions (id, gnubg_path, native_id, created_at, updated_at, state, sgf)
                     VALUES (?1, '/missing/gnubg', 'fixture', 0, 1, ?2, ?3)",
                    rusqlite::params![
                        Id(report),
                        Json(&session),
                        FINISHED_SGF
                    ],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let facade = &library.facade;
        let state = facade.state().clone();
        let prompt = state.assessment_prompts().unwrap().entries[0].id;
        facade
            .start_match_assessment(report, En, 1, prompt)
            .await
            .unwrap();
        let worker = tokio::spawn(async move { run_one(&state).await });
        let (mut request, _) = timeout(PATIENCE, model.accept()).await.unwrap().unwrap();

        let cancelled = facade
            .cancel_match_assessment(report, En, 1, prompt)
            .await
            .unwrap();
        assert!(matches!(cancelled.jobs[0].status, AssessmentStatus::Failed));
        assert!(matches!(cancelled.jobs[0].error, Some(Failure::Cancelled)));
        // Well before the next regular renewal, the worker is free again and
        // curl has hung up, so the model can stop too.
        assert!(
            timeout(RENEW_INTERVAL / 2, worker)
                .await
                .unwrap()
                .unwrap()
                .unwrap()
        );
        let hung_up = async {
            let mut received = [0; 4096];
            while request
                .read(&mut received)
                .await
                .is_ok_and(|bytes| bytes > 0)
            {}
        };
        timeout(PATIENCE, hung_up).await.unwrap();

        let again = facade
            .start_match_assessment(report, En, 1, prompt)
            .await
            .unwrap();
        assert!(matches!(again.jobs[0].status, AssessmentStatus::Queued));
        library.close().await;
    }
}
