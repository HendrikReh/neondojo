//! Targeted fixed-trial comparisons. Only completed engine calls become checkpoints.
mod source;
mod worker;

use crate::{
    api::{ApiResult, AppState, ErrorBody},
    domain_error::DomainError,
    engines::{EngineId, SageEngine},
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
    /// Simulation decision depth. Checker rollouts accept 1 or 2 (default 2), cube rollouts only 1.
    #[schema(minimum = 1, maximum = 2)]
    pub decision_plies: Option<i32>,
    /// Per endpoint. Checker comparisons accept up to 20,736 trials, cube rollouts up to 1,296.
    #[schema(minimum = 36, maximum = 20736)]
    pub trials: i32,
    /// Null plays through the end of each trial game.
    #[schema(minimum = 1, maximum = 24)]
    pub truncation_plies: Option<i32>,
    pub seed: u32,
    /// The engine that rolls out: `bgsage` (NeonGammon, the default) or `tachiai`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    /// TachiAI checker rollouts only. True plays the trials with the cube,
    /// which BGBlitz does without variance reduction. Otherwise the trials
    /// are cubeless (at the match score) with variance reduction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cubeful: Option<bool>,
}

impl CreateRolloutRequest {
    fn engine(&self) -> anyhow::Result<EngineId> {
        match self.engine.as_deref().map(EngineId::parse) {
            None => Ok(EngineId::NeonGammon),
            Some(Some(
                engine @ (EngineId::NeonGammon | EngineId::NeonGammonNative | EngineId::TachiAi),
            )) => Ok(engine),
            Some(_) => anyhow::bail!("Rollouts run on NeonGammon or TachiAI"),
        }
    }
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
    /// The dice seed of each line. NeonGammon rolls out the two checker
    /// plays on independent dice; TachiAI, as BGBlitz, on the same.
    pub stream_seeds: Vec<u32>,
    pub checker_plies: i32,
    pub cube_plies: i32,
    pub bearoff_db: bool,
    /// The trials are played with the cube.
    pub cube_enabled: bool,
    pub beaver: bool,
    pub max_cube_value: i32,
    /// Each roll's luck is taken out of the result (TachiAI's cubeless rollouts).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub variance_reduction: bool,
    pub equity_unit: String,
    pub lines: Vec<RolloutLine>,
    /// Cubeless pre-roll probabilities supplied by the cube simulation.
    pub pre_roll_probabilities: Option<Vec<f64>>,
    pub gap: Option<f64>,
    /// Approximate 95% normal interval of the checker gap: from the lines'
    /// own errors for independently seeded plays, from the plays' difference
    /// trial by trial for plays rolled out on the same dice.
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
    let engine = request.engine().map_err(invalid)?;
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
    // A NeonGammon rollout runs on the runtime the analysis engine names,
    // the wheel unless the native engine is selected. The probe of TachiAI's
    // snapshot loads the weights and evaluates a position; its rollouts need
    // nothing else.
    let engine = match engine {
        EngineId::NeonGammon
            if crate::settings::load(state).await?.analysis_engine
                == EngineId::NeonGammonNative.id() =>
        {
            EngineId::NeonGammonNative
        }
        engine => engine,
    };
    let (_, mut snapshot) = crate::settings::snapshot_for_analysis(
        state,
        Some(result.checker_plies),
        Some(engine.id()),
    )
    .await
    .map_err(invalid)?;
    if engine.is_neongammon() {
        verify_sage_rollouts(state, &mut snapshot, result.subject).await?;
    }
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
    let job = enqueue_rollout(&mut tx, &result, &snapshot).await?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    state.notify_job_status(job.id);
    state.wake.notify_one();
    Ok(job)
}

/// Clamps the NeonGammon profile to the background budget and records that
/// its installation rolls out `subject`.
async fn verify_sage_rollouts(
    state: &AppState,
    snapshot: &mut crate::settings::EngineSnapshot,
    subject: RolloutSubject,
) -> Result<(), DomainError> {
    let sage = snapshot
        .open_sage
        .as_mut()
        .ok_or_else(|| DomainError::invalid("Verify the NeonGammon installation in Settings"))?;
    let min_threads = u32::try_from(EngineId::NeonGammon.min_threads()).unwrap_or(2);
    sage.threads = crate::engine::cpu::HostCpuBudget::host()
        .await
        .clamp_background_threads(sage.threads, min_threads);
    let verified = if sage.native {
        // The native profile carries its capabilities.
        sage.rollouts
    } else {
        let installed = crate::settings::open_sage::load(state).await?.snapshot;
        cached_rollout_capabilities(installed.as_ref(), sage)
    };
    let capabilities = match verified {
        Some(known) => known,
        None => SageEngine::rollout_capabilities(sage)
            .await
            .map_err(invalid)?,
    };
    if !match subject {
        RolloutSubject::Checker => capabilities.checker,
        RolloutSubject::Cube => capabilities.cube,
    } {
        return Err(DomainError::invalid(
            "This rollout failed the installation probe. Verify the locked NeonGammon installation in Settings",
        ));
    }
    sage.rollouts = Some(capabilities);
    Ok(())
}

async fn enqueue_rollout(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    result: &LocalRolloutResult,
    snapshot: &crate::settings::EngineSnapshot,
) -> anyhow::Result<Job> {
    // Pre-upgrade jobs hashed the submission using the match revision at that time.
    // Rebuild their keys from the incoming request, since running jobs can already
    // contain checkpoint output in jobs.result. Keep their snapshots and leases intact.
    let revisions: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT source_revision FROM jobs
         WHERE kind='rollout' AND status IN ('queued','running') AND match_uuid=$1
         AND result->>'occurrence_id'=$2 AND source_revision<>0",
    )
    .bind(result.match_uuid)
    .bind(result.occurrence_id.to_string())
    .fetch_all(&mut **tx)
    .await?;
    let canonical_key = rollout_fingerprint(result, snapshot, 0)?;
    let mut keys = vec![canonical_key.clone()];
    for revision in revisions {
        keys.push(rollout_fingerprint(result, snapshot, revision)?);
    }
    loop {
        if let Some(job) = sqlx::query_as(
            "SELECT * FROM jobs WHERE kind='rollout' AND status IN ('queued','running')
             AND engine_config=ANY($1) ORDER BY created_at,id LIMIT 1",
        )
        .bind(&keys)
        .fetch_optional(&mut **tx)
        .await?
        {
            return Ok(job);
        }
        let inserted = sqlx::query_as::<_, Job>(
            "INSERT INTO jobs(id,match_uuid,source_revision,kind,plies,status,engine_config,engine_snapshot,result)
             VALUES ($1,$2,$3,'rollout',$4,'queued',$5,$6,$7)
             ON CONFLICT(engine_config) WHERE kind='rollout' AND status IN ('queued','running')
             DO NOTHING RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(result.match_uuid)
        .bind(result.source_revision)
        .bind(result.checker_plies)
        .bind(&canonical_key)
        .bind(sqlx::types::Json(snapshot))
        .bind(sqlx::types::Json(result))
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(job) = inserted {
            sqlx::query("INSERT INTO job_events(job_id,event,data) VALUES($1,'queued',$2)")
                .bind(job.id)
                .bind(serde_json::json!({"status":"queued","progress":0}))
                .execute(&mut **tx)
                .await?;
            return Ok(job);
        }
    }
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

fn rollout_fingerprint(
    result: &LocalRolloutResult,
    snapshot: &crate::settings::EngineSnapshot,
    source_revision: i64,
) -> anyhow::Result<String> {
    let mut canonical = result.clone();
    canonical.source_revision = source_revision;
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(&canonical, snapshot))?)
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
            native: false,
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

    fn rollout_request_fixture() -> (LocalRolloutResult, crate::settings::EngineSnapshot) {
        let snapshot = crate::settings::EngineSnapshot {
            engine_id: "bgsage".into(),
            gnubg_path: "gnubg".into(),
            engine_version: Some("4.0.0".into()),
            gnubg_threads: None,
            gnubg_move_filter: None,
            open_sage: Some(sample_snapshot("4.0.0", &"a".repeat(64), 4, None)),
            tachiai: None,
            puretd: None,
        };
        let result = LocalRolloutResult {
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
            variance_reduction: false,
            equity_unit: "emg".into(),
            lines: Vec::new(),
            pre_roll_probabilities: None,
            gap: None,
            gap_interval: None,
        };
        (result, snapshot)
    }

    #[test]
    fn rollout_dedup_fingerprint_excludes_source_revision() {
        let (mut a, snapshot) = rollout_request_fixture();
        let mut b = a.clone();
        b.source_revision = 99;
        assert_eq!(
            rollout_fingerprint(&a, &snapshot, 0).unwrap(),
            rollout_fingerprint(&b, &snapshot, 0).unwrap(),
            "live-play source_revision increments must not bypass rollout deduplication"
        );
        a.trials = 2592;
        assert_ne!(
            rollout_fingerprint(&a, &snapshot, 0).unwrap(),
            rollout_fingerprint(&b, &snapshot, 0).unwrap()
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn resubmission_reuses_legacy_rollouts_and_preserves_checkpoints(pool: sqlx::PgPool) {
        let (mut request, snapshot) = rollout_request_fixture();
        let sgf = "(;GM[6]FF[4]PW[A]PB[B]MI[length:5][ws:0][bs:0];W[31hefe])";
        let saved = crate::store::import_match(
            &pool,
            "rollout.sgf",
            "sgf",
            sgf.as_bytes(),
            sgf,
            &crate::import::parse_sgf(sgf).unwrap(),
        )
        .await
        .unwrap();
        request.match_uuid = saved.r#match.id;
        request.occurrence_id = Uuid::new_v4();
        request.source_revision = 7;
        // The old submitter hashed its original typed request before any checkpoint.
        let old_key = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(&request, &snapshot)).unwrap())
        );
        let old_id = Uuid::new_v4();
        sqlx::query("INSERT INTO jobs(id,kind,match_uuid,source_revision,plies,status,engine_config,engine_snapshot,result)
                     VALUES ($1,'rollout',$2,$3,1,'queued',$4,$5,$6)")
            .bind(old_id).bind(request.match_uuid).bind(request.source_revision).bind(&old_key)
            .bind(sqlx::types::Json(&snapshot)).bind(sqlx::types::Json(&request)).execute(&pool).await.unwrap();
        request.source_revision = 9;
        let submit = |request: LocalRolloutResult| {
            let pool = &pool;
            let snapshot = &snapshot;
            async move {
                let mut tx = pool.begin().await.unwrap();
                let job = enqueue_rollout(&mut tx, &request, snapshot).await.unwrap();
                tx.commit().await.unwrap();
                job
            }
        };
        assert_eq!(submit(request.clone()).await.id, old_id);
        sqlx::query("UPDATE jobs SET status='running',progress=50,result=jsonb_set(result,'{lines}',$2) WHERE id=$1")
            .bind(old_id).bind(serde_json::json!([{"label":"first checkpoint"}])).execute(&pool).await.unwrap();
        let (a, b) = tokio::join!(submit(request.clone()), submit(request.clone()));
        assert_eq!((a.id, b.id), (old_id, old_id));
        assert_eq!(a.progress, 50);
        assert_eq!(a.result.unwrap()["lines"][0]["label"], "first checkpoint");
        let event_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM job_events WHERE job_id=$1")
                .bind(old_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(event_count, 0);
        let mut other = request.clone();
        other.seed += 1;
        assert_ne!(submit(other).await.id, old_id);
        sqlx::query("UPDATE jobs SET status='completed' WHERE id=$1")
            .bind(old_id)
            .execute(&pool)
            .await
            .unwrap();
        let (a, b) = tokio::join!(submit(request.clone()), submit(request));
        assert_ne!(a.id, old_id);
        assert_eq!(a.id, b.id);
    }
}
