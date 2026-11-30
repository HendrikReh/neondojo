//! Targeted fixed-trial comparisons. Only completed engine calls become checkpoints.
mod source;
mod worker;

use crate::{
    api::{ApiResult, AppState, ErrorBody},
    domain_error::DomainError,
    engines::SageEngine,
    json_errors::{Json, Query},
    model::Job,
};
use axum::{Router, extract::State, http::StatusCode, routing::get};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;
pub(crate) use worker::execute;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RolloutSubject {
    Checker,
    Cube,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct RolloutSettings {
    pub default_trials: i32,
    pub max_trials: i32,
    pub truncation_plies: Option<i32>,
    pub decision_plies: i32,
    pub bearoff_db: bool,
}

impl RolloutSubject {
    pub fn settings(self) -> RolloutSettings {
        #[derive(Deserialize)]
        struct Settings {
            checker: RolloutSettings,
            cube: RolloutSettings,
        }
        static SETTINGS: std::sync::LazyLock<Settings> = std::sync::LazyLock::new(|| {
            serde_json::from_value(crate::configuration::OPTIONS["position_rollouts"].clone())
                .expect("valid embedded position rollout settings")
        });
        match self {
            Self::Checker => SETTINGS.checker,
            Self::Cube => SETTINGS.cube,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, IntoParams, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RolloutTargetQuery {
    pub position_id: Option<Uuid>,
    pub move_id: Option<Uuid>,
    /// History subject. A position defaults to checker, a source move to its pre-roll cube.
    pub subject: Option<RolloutSubject>,
}

#[derive(Debug, Clone, Deserialize, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateRolloutRequest {
    pub position_id: Option<Uuid>,
    pub move_id: Option<Uuid>,
    pub subject: RolloutSubject,
    pub boards: Vec<Vec<i32>>,
    /// Per endpoint. Checker comparisons accept up to 20,736 trials, cube rollouts up to 1,296.
    #[schema(minimum = 36, maximum = 20736)]
    pub trials: i32,
    /// Null plays through the end of each trial game.
    #[schema(minimum = 1, maximum = 24)]
    pub truncation_plies: Option<i32>,
    pub seed: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RolloutChoice {
    pub notation: String,
    pub board: Vec<i32>,
    pub played: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RolloutTargetView {
    pub choices: Vec<RolloutChoice>,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RolloutLine {
    pub label: String,
    pub board: Option<Vec<i32>>,
    pub trials: i32,
    pub equity: f64,
    pub standard_error: Option<f64>,
    /// [win, win gammon, win backgammon, lose, lose gammon, lose backgammon].
    pub probabilities: Option<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LocalRolloutResult {
    pub subject: RolloutSubject,
    pub occurrence_id: Uuid,
    pub match_uuid: Uuid,
    pub source_revision: i64,
    pub game_no: i32,
    pub source_action: String,
    pub gnubg_match_id: String,
    pub evaluation_match_id: String,
    pub before_board: Vec<i32>,
    pub choices: Vec<RolloutChoice>,
    /// Absolute colour whose equity is displayed. 0 White, 1 Black.
    pub player: i32,
    pub responder: bool,
    pub trials: i32,
    pub truncation_plies: Option<i32>,
    pub seed: u32,
    pub stream_seeds: Vec<u32>,
    pub checker_plies: i32,
    pub cube_plies: i32,
    pub bearoff_db: bool,
    pub cube_enabled: bool,
    pub beaver: bool,
    pub max_cube_value: i32,
    pub equity_unit: String,
    pub lines: Vec<RolloutLine>,
    /// Cubeless pre-roll probabilities supplied by the cube simulation.
    pub pre_roll_probabilities: Option<Vec<f64>>,
    pub gap: Option<f64>,
    /// Approximate 95% normal interval for independent checker streams.
    pub gap_interval: Option<[f64; 2]>,
}

pub(crate) async fn target(
    state: &AppState,
    query: RolloutTargetQuery,
) -> Result<RolloutTargetView, DomainError> {
    let mut tx = state.pool.begin().await.map_err(anyhow::Error::from)?;
    let source = source::resolve(&mut tx, query).await?;
    let subject = query.subject.unwrap_or(if query.position_id.is_some() {
        RolloutSubject::Checker
    } else {
        RolloutSubject::Cube
    });
    let jobs = sqlx::query_as(
        "SELECT * FROM jobs WHERE kind='rollout' AND match_uuid=$1
        AND result->>'occurrence_id'=$2 AND result->'subject'=$3
        ORDER BY created_at DESC,id DESC LIMIT 50",
    )
    .bind(source.match_uuid)
    .bind(source.occurrence_id.to_string())
    .bind(sqlx::types::Json(subject))
    .fetch_all(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(RolloutTargetView {
        choices: tokio::task::spawn_blocking(move || source.choices())
            .await
            .map_err(anyhow::Error::from)?
            .map_err(invalid)?,
        jobs,
    })
}

fn invalid(e: anyhow::Error) -> DomainError {
    DomainError::invalid(format!("{e:#}"))
}

pub(crate) async fn submit(
    state: &AppState,
    request: CreateRolloutRequest,
) -> Result<Job, DomainError> {
    let max_trials = request.subject.settings().max_trials;
    if !(36..=max_trials).contains(&request.trials)
        || request
            .truncation_plies
            .is_some_and(|n| !(1..=24).contains(&n))
    {
        return Err(DomainError::invalid(format!(
            "Choose 36–{max_trials} trials per line and 1–24 half-moves, or a full game"
        )));
    }
    let query = RolloutTargetQuery {
        position_id: request.position_id,
        move_id: request.move_id,
        subject: Some(request.subject),
    };
    let mut tx = state.pool.begin().await.map_err(anyhow::Error::from)?;
    let source = source::resolve(&mut tx, query).await?;
    let (beaver, max_cube_value) = source.rules(&mut tx).await?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    let result =
        tokio::task::spawn_blocking(move || source.prepare(request, beaver, max_cube_value))
            .await
            .map_err(anyhow::Error::from)?
            .map_err(invalid)?;
    let (_, mut snapshot) =
        crate::settings::snapshot_for_analysis(state, Some(result.checker_plies), Some("bgsage"))
            .await
            .map_err(invalid)?;
    let sage = snapshot.open_sage.as_mut().ok_or_else(|| {
        DomainError::invalid("Verify the NeonGammon 4.0.0 installation in Settings")
    })?;
    let min_threads =
        u32::try_from(crate::engines::EngineId::NeonGammon.min_threads()).unwrap_or(2);
    sage.threads = crate::engine::cpu::HostCpuBudget::host()
        .await
        .clamp_background_threads(sage.threads, min_threads);
    let installed = crate::settings::open_sage::load(&state.pool)
        .await?
        .snapshot;
    let verified = cached_rollout_capabilities(installed.as_ref(), sage);
    let capabilities = match verified {
        Some(known) => known,
        None => SageEngine::rollout_capabilities(sage)
            .await
            .map_err(invalid)?,
    };
    if !match result.subject {
        RolloutSubject::Checker => capabilities.checker,
        RolloutSubject::Cube => capabilities.cube,
    } {
        return Err(DomainError::invalid(
            "This rollout failed the installation probe. Verify the locked NeonGammon 4.0.0 installation in Settings",
        ));
    }
    sage.rollouts = Some(capabilities);
    let fingerprint = rollout_dedup_fingerprint(&result, &snapshot)?;
    let mut tx = state.pool.begin().await.map_err(anyhow::Error::from)?;
    // Engine verification runs outside the parent lock. Retake FOR SHARE on the
    // match and verify the target occurrence still exists so append-only live
    // play turns (which advance source_revision without mutating prior turns)
    // keep earlier occurrences rollout-eligible.
    let match_exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM matches WHERE id=$1 FOR SHARE")
            .bind(result.match_uuid)
            .fetch_optional(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
    if match_exists.is_none()
        || !source::occurrence_exists(&mut tx, query, result.match_uuid).await?
    {
        return Err(DomainError::conflict(
            "The source match changed during rollout submission",
        ));
    }
    crate::play::require_review_available_on(&mut *tx, result.match_uuid).await?;
    let job = loop {
        if let Some(job) = sqlx::query_as::<_,Job>("INSERT INTO jobs(id,match_uuid,source_revision,kind,plies,status,engine_config,engine_snapshot,result) VALUES ($1,$2,$3,'rollout',$4,'queued',$5,$6,$7) ON CONFLICT(engine_config) WHERE kind='rollout' AND status IN ('queued','running') DO NOTHING RETURNING *")
            .bind(Uuid::new_v4()).bind(result.match_uuid).bind(result.source_revision).bind(result.checker_plies)
            .bind(&fingerprint).bind(sqlx::types::Json(&snapshot)).bind(sqlx::types::Json(&result))
            .fetch_optional(&mut *tx).await.map_err(anyhow::Error::from)? {
            sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'queued',$2)")
                .bind(job.id).bind(serde_json::json!({"status":"queued","progress":0})).execute(&mut *tx).await.map_err(anyhow::Error::from)?;
            break job;
        }
        if let Some(job) = sqlx::query_as("SELECT * FROM jobs WHERE kind='rollout' AND engine_config=$1 AND status IN ('queued','running')")
            .bind(&fingerprint).fetch_optional(&mut *tx).await.map_err(anyhow::Error::from)? { break job; }
    };
    tx.commit().await.map_err(anyhow::Error::from)?;
    state.wake.notify_one();
    Ok(job)
}

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/rollouts", get(read_target).post(create))
}

#[utoipa::path(get,path="/api/rollouts",params(RolloutTargetQuery),responses((status=200,body=RolloutTargetView),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Analysis")]
async fn read_target(
    State(state): State<AppState>,
    Query(query): Query<RolloutTargetQuery>,
) -> ApiResult<Json<RolloutTargetView>> {
    Ok(Json(target(&state, query).await?))
}

#[utoipa::path(post,path="/api/rollouts",operation_id="create_rollout",request_body=CreateRolloutRequest,responses((status=202,body=Job),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)),tag="Analysis")]
async fn create(
    State(state): State<AppState>,
    Json(request): Json<CreateRolloutRequest>,
) -> ApiResult<(StatusCode, Json<Job>)> {
    Ok((StatusCode::ACCEPTED, Json(submit(&state, request).await?)))
}

#[derive(OpenApi)]
#[openapi(
    paths(read_target, create),
    components(schemas(
        CreateRolloutRequest,
        RolloutTargetQuery,
        RolloutTargetView,
        RolloutChoice,
        RolloutSubject,
        LocalRolloutResult,
        RolloutLine
    ))
)]
pub struct RolloutDoc;

fn cached_rollout_capabilities(
    installed: Option<&crate::engines::SageSnapshot>,
    sage: &crate::engines::SageSnapshot,
) -> Option<crate::engines::RolloutCapabilities> {
    installed
        .filter(|s| {
            s.package_version == sage.package_version
                && s.artifact_fingerprint == sage.artifact_fingerprint
        })
        .and_then(|s| s.rollouts)
}

fn rollout_dedup_fingerprint(
    result: &LocalRolloutResult,
    snapshot: &crate::settings::EngineSnapshot,
) -> Result<String, DomainError> {
    let mut canonical = result.clone();
    canonical.source_revision = 0;
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(&canonical, snapshot)).map_err(anyhow::Error::from)?)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::{RolloutCapabilities, SageSnapshot};

    fn sample_snapshot(
        version: &str,
        fingerprint: &str,
        threads: u32,
        rollouts: Option<RolloutCapabilities>,
    ) -> SageSnapshot {
        SageSnapshot {
            python: "/usr/bin/python3".into(),
            package_version: version.into(),
            artifact_fingerprint: fingerprint.into(),
            threads,
            plies: 2,
            adapter_version: 1,
            one_ply_verified: true,
            rollouts,
            cubeless: false,
        }
    }

    #[tokio::test]
    async fn cached_rollout_capabilities_ignores_thread_count_and_checks_identity() {
        let caps = RolloutCapabilities {
            checker: true,
            cube: true,
        };
        let fp = "a".repeat(64);
        let installed = sample_snapshot("4.0.0", &fp, 4, Some(caps));

        // Different thread count with same (package_version, artifact_fingerprint) hits cache.
        let non_default_threads = sample_snapshot("4.0.0", &fp, 7, None);
        assert_eq!(
            cached_rollout_capabilities(Some(&installed), &non_default_threads),
            Some(caps)
        );

        // Different package_version misses cache.
        let other_version = sample_snapshot("4.1.0", &fp, 4, None);
        assert_eq!(
            cached_rollout_capabilities(Some(&installed), &other_version),
            None
        );

        // Different artifact_fingerprint misses cache.
        let other_fp = sample_snapshot("4.0.0", &"b".repeat(64), 4, None);
        assert_eq!(
            cached_rollout_capabilities(Some(&installed), &other_fp),
            None
        );

        // Missing installation misses cache.
        assert_eq!(
            cached_rollout_capabilities(None, &non_default_threads),
            None
        );
    }

    #[test]
    fn rollout_dedup_fingerprint_excludes_source_revision() {
        let snapshot = crate::settings::EngineSnapshot {
            engine_id: "bgsage".into(),
            gnubg_path: "gnubg".into(),
            engine_version: Some("4.0.0".into()),
            gnubg_threads: None,
            gnubg_move_filter: None,
            open_sage: Some(sample_snapshot("4.0.0", &"a".repeat(64), 4, None)),
        };
        let mut a = LocalRolloutResult {
            subject: RolloutSubject::Cube,
            occurrence_id: Uuid::nil(),
            match_uuid: Uuid::nil(),
            source_revision: 1,
            game_no: 1,
            source_action: "double".into(),
            gnubg_match_id: "cIgAAAAAAAAA".into(),
            evaluation_match_id: "cIgAAAAAAAAA".into(),
            before_board: vec![0; 26],
            choices: Vec::new(),
            player: 0,
            responder: false,
            trials: 1296,
            truncation_plies: None,
            seed: 42,
            stream_seeds: vec![42],
            checker_plies: 1,
            cube_plies: 1,
            bearoff_db: true,
            cube_enabled: true,
            beaver: false,
            max_cube_value: 64,
            equity_unit: "emg".into(),
            lines: Vec::new(),
            pre_roll_probabilities: None,
            gap: None,
            gap_interval: None,
        };
        let mut b = a.clone();
        b.source_revision = 99;
        assert_eq!(
            rollout_dedup_fingerprint(&a, &snapshot).unwrap(),
            rollout_dedup_fingerprint(&b, &snapshot).unwrap(),
            "live-play source_revision increments must not bypass rollout deduplication"
        );
        a.trials = 2592;
        assert_ne!(
            rollout_dedup_fingerprint(&a, &snapshot).unwrap(),
            rollout_dedup_fingerprint(&b, &snapshot).unwrap()
        );
    }
}
