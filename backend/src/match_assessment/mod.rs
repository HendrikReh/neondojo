//! Assessments own their queue because the source is a saved report, not a library match.
mod evidence;
mod prompts;
mod protocol;
mod provider;
mod sqlite;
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

pub use crate::curl::is_loopback_url;

use crate::domain_error::{DomainError, DomainResult};
use crate::{api::AppState, configuration::ConfigurationLocale, play::PlaySession};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// Bumped to v2 with deterministic player-relative canonical_facts and the
// immutable BASE_SYSTEM_PROMPT grounding layer.
const PROMPT_VERSION: i32 = 2;
/// A running job's lease outlasts the provider request, so a slow but valid
/// report is still saved and only a stopped worker's job is marked interrupted.
const LEASE_SECONDS: i32 = 660;
const _: () = assert!(LEASE_SECONDS as u64 > provider::REQUEST_DEADLINE_SECONDS + 30);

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
            _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {},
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
    let completed = outcome.is_ok();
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
    state.notify_assessment_update(if completed && matches!(saved, Ok(true)) {
        AssessmentUpdate::Saved(job.report_id)
    } else {
        AssessmentUpdate::JobChanged(job.report_id)
    });
    saved?;
    Ok(true)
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
    evidence::validate(&output, &input)
        .then_some(output)
        .ok_or("invalid_report")
}
