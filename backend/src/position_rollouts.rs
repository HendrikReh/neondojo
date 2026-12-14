//! Targeted fixed-trial comparisons. Only completed engine calls become checkpoints.
mod source;
pub(crate) mod sqlite;
mod worker;

use crate::{api::AppState, domain_error::DomainError, engines::EngineId, model::Job};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
pub(crate) use worker::execute;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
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

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RolloutTargetQuery {
    pub position_id: Option<Uuid>,
    pub move_id: Option<Uuid>,
    /// History subject. A position defaults to checker, a source move to its pre-roll cube.
    pub subject: Option<RolloutSubject>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CreateRolloutRequest {
    pub position_id: Option<Uuid>,
    pub move_id: Option<Uuid>,
    pub subject: RolloutSubject,
    pub boards: Vec<Vec<i32>>,
    /// Simulation decision depth. Checker rollouts accept 1 or 2 (default 2), cube rollouts only 1.
    pub decision_plies: Option<i32>,
    /// Per endpoint. Checker comparisons accept up to 20,736 trials, cube rollouts up to 1,296.
    pub trials: i32,
    /// Null plays through the end of each trial game.
    pub truncation_plies: Option<i32>,
    pub seed: u32,
    /// The engine that rolls out: `neongammon` (NeonGammon, the default), `tachiai` or `puretd`.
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
            None => Ok(EngineId::NeonGammonNative),
            Some(Some(
                engine @ (EngineId::NeonGammonNative | EngineId::TachiAi | EngineId::PureTd),
            )) => Ok(engine),
            Some(_) => anyhow::bail!("Rollouts run on NeonGammon, TachiAI or PureTD"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutChoice {
    pub notation: String,
    pub board: Vec<i32>,
    pub played: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutTargetView {
    pub choices: Vec<RolloutChoice>,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutLine {
    pub label: String,
    pub board: Option<Vec<i32>>,
    pub trials: i32,
    pub equity: f64,
    pub standard_error: Option<f64>,
    /// [win, win gammon, win backgammon, lose, lose gammon, lose backgammon].
    pub probabilities: Option<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// plays on independent dice; TachiAI (BGBlitz) and PureTD on the same.
    pub stream_seeds: Vec<u32>,
    pub checker_plies: i32,
    pub cube_plies: i32,
    pub bearoff_db: bool,
    /// The trials are played with the cube.
    pub cube_enabled: bool,
    pub beaver: bool,
    pub max_cube_value: i32,
    /// Each roll's luck is taken out of the result (TachiAI's cubeless rollouts and PureTD).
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

/// Latest saved comparison for a badge, independent of the displayed analysis.
#[derive(Debug)]
pub struct GapSummary {
    pub lines: [String; 2],
    pub engine: String,
    pub unit: String,
    pub gap: f64,
    pub interval: Option<[f64; 2]>,
}

#[derive(Default, Debug)]
pub struct RolloutSummary {
    pub count: usize,
    pub latest: Option<GapSummary>,
}

impl RolloutTargetQuery {
    fn resolved_subject(self) -> RolloutSubject {
        self.subject.unwrap_or(if self.position_id.is_some() {
            RolloutSubject::Checker
        } else {
            RolloutSubject::Cube
        })
    }
}

pub(crate) async fn summary(
    state: &AppState,
    query: RolloutTargetQuery,
) -> Result<RolloutSummary, DomainError> {
    sqlite::summary(state.library(), query, query.resolved_subject()).await
}

pub(crate) async fn target(
    state: &AppState,
    query: RolloutTargetQuery,
) -> Result<RolloutTargetView, DomainError> {
    let subject = query.resolved_subject();
    let (source, jobs) = sqlite::target(state.library(), query, subject).await?;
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
    let (source, (beaver, max_cube_value)) =
        { sqlite::source_with_rules(state.library(), query).await? };
    let result =
        tokio::task::spawn_blocking(move || source.prepare(request, beaver, max_cube_value))
            .await
            .map_err(anyhow::Error::from)?
            .map_err(invalid)?;
    // The probe of TachiAI's and PureTD's snapshots loads their weights and
    // evaluates a position; PureTD rollouts use all physical cores.
    let (_, mut snapshot) = crate::settings::snapshot_for_analysis(
        state,
        Some(result.checker_plies),
        Some(engine.id()),
    )
    .await
    .map_err(invalid)?;
    if engine.is_neongammon() {
        verify_neongammon_rollouts(&mut snapshot).await?;
    } else if let Some(puretd) = snapshot.puretd.as_mut() {
        puretd.threads = crate::engines::PureTdEngine::rollout_threads();
    }
    let job = { sqlite::enqueue(state.library(), query, result, snapshot).await? };
    state.notify_job_status(job.id);
    state.wake.notify_one();
    Ok(job)
}

/// Clamps the NeonGammon profile to the background budget and ensures it uses
/// the pinned assets required for rollouts.
async fn verify_neongammon_rollouts(
    snapshot: &mut crate::settings::EngineSnapshot,
) -> Result<(), DomainError> {
    let neongammon = snapshot
        .neongammon
        .as_mut()
        .ok_or_else(|| DomainError::invalid("NeonGammon is not available"))?;
    let min_threads = u32::try_from(EngineId::NeonGammonNative.min_threads()).unwrap_or(2);
    neongammon.threads = crate::engine::cpu::HostCpuBudget::host()
        .await
        .clamp_background_threads(neongammon.threads, min_threads);
    if !neongammon.supports_rollouts() {
        return Err(DomainError::invalid(
            "Rollouts need the pinned NeonGammon assets",
        ));
    }
    Ok(())
}

pub(crate) fn rollout_fingerprint(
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
    use crate::{
        domain_error::ErrorKind,
        engines::NeonGammonSnapshot,
        library::test_support::{MISSING_GNUBG, OnLibrary},
        sqlite_store::codec::{Id, Json, Micros},
    };
    use rusqlite::params;
    use serde_json::json;

    fn fixture(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn request(query: RolloutTargetQuery, boards: Vec<Vec<i32>>) -> CreateRolloutRequest {
        CreateRolloutRequest {
            position_id: query.position_id,
            move_id: query.move_id,
            subject: query.subject.unwrap(),
            boards,
            decision_plies: Some(1),
            trials: 36,
            truncation_plies: Some(2),
            seed: 7,
            engine: None,
            cubeful: None,
        }
    }

    #[tokio::test]
    async fn sqlite_rollouts_deduplicate_revisions_and_fence_checkpoints() -> anyhow::Result<()> {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let facade = &library.facade;
        let store = library.store();
        let match_id = facade
            .import_match_path(&fixture("xg-rollout.xg"), None)
            .await?
            .r#match
            .id;
        let position_id = facade
            .get_move_catalog(match_id, 1)
            .await?
            .items
            .into_iter()
            .find_map(|mv| mv.position_uuid)
            .unwrap();
        let query = RolloutTargetQuery {
            position_id: Some(position_id),
            move_id: None,
            subject: Some(RolloutSubject::Checker),
        };
        let target = facade.rollout_target(query).await?;
        assert!(target.jobs.is_empty());
        assert!(target.choices.len() >= 2);
        let boards = target.choices[..2]
            .iter()
            .map(|choice| choice.board.clone())
            .collect();
        let (source, (beaver, max_cube)) = sqlite::source_with_rules(store, query).await?;
        let result = source.prepare(request(query, boards), beaver, max_cube)?;
        // Test the durable enqueue path with a pinned snapshot, without running a rollout.
        let (_, snapshot) = rollout_request_fixture();
        let enqueue = || sqlite::enqueue(store, query, result.clone(), snapshot.clone());
        let (first, second) = tokio::join!(enqueue(), enqueue());
        let first = first?;
        assert_eq!(first.id, second?.id);

        let older_id = Uuid::new_v4();
        let earlier_revision = result.source_revision + 7;
        let earlier_key = rollout_fingerprint(&result, &snapshot, earlier_revision)?;
        let mut earlier = result.clone();
        earlier.source_revision = earlier_revision;
        let saved_result = earlier.clone();
        let saved_snapshot = snapshot.clone();
        let token = Uuid::new_v4();
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO jobs (id, match_uuid, source_revision, kind, plies, status,
                    engine_config, engine_snapshot, result, created_at, updated_at, lease_token,
                    lease_until, progress)
                 VALUES (?1, ?2, ?3, 'rollout', 1, 'running', ?4, ?5, ?6, ?7, ?7, ?8, ?9, 20)",
                    params![
                        Id(older_id),
                        Id(match_id),
                        earlier_revision,
                        earlier_key,
                        Json(&saved_snapshot),
                        Json(&saved_result),
                        Micros(tx.now() - chrono::Duration::hours(1)),
                        Id(token),
                        Micros(tx.now() + chrono::Duration::hours(1))
                    ],
                )?;
                Ok(())
            })
            .await?;

        let (a, b) = tokio::join!(enqueue(), enqueue());
        let a = a?;
        assert_eq!((a.id, b?.id), (older_id, older_id));
        assert_eq!(a.progress, 20);
        assert_eq!(facade.rollout_summary(query).await?.count, 0);
        let wrong = sqlite::checkpoint(store, older_id, Uuid::new_v4(), json!({}), 40)
            .await
            .unwrap_err();
        assert_eq!(wrong.to_string(), "Job lease was lost");
        let checkpoint = serde_json::to_value(&earlier)?;
        sqlite::checkpoint(store, older_id, token, checkpoint.clone(), 50).await?;
        assert_eq!(facade.get_job(older_id).await?.progress, 50);

        let cancelled = facade.cancel_job(older_id).await?;
        assert_eq!(cancelled.status, "failed");
        let late = sqlite::checkpoint(store, older_id, token, json!({}), 75)
            .await
            .unwrap_err();
        assert_eq!(late.to_string(), "Job lease was lost");
        let saved = facade.get_job(older_id).await?;
        assert_eq!(saved.result, Some(checkpoint));
        assert_eq!(saved.progress, 50);
        assert_eq!(enqueue().await?.id, first.id);

        let finished_id = first.id;
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    r#"UPDATE jobs SET status='completed', progress=100,
                result=json_set(result, '$.lines',json('[{"label":"A"},{"label":"B"}]'),
                    '$.gap',0.012,'$.gap_interval',json('[-0.001,0.025]'))
                WHERE id=?1"#,
                    [Id(finished_id)],
                )?;
                Ok(())
            })
            .await?;
        let summary = facade.rollout_summary(query).await?;
        assert_eq!(summary.count, 1);
        assert_eq!(summary.latest.unwrap().interval, Some([-0.001, 0.025]));

        // A competition started while the client was preparing a submission.
        store
            .write(move |tx| -> anyhow::Result<()> {
                let session_id = Uuid::new_v4();
                let live = crate::play::test_session_json(
                    session_id,
                    json!({"phase":"checker_turn", "play_mode":"competition", "match_length":5,
                       "library_match_id":match_id}),
                );
                tx.execute(
                    "INSERT INTO play_sessions
                 (id, gnubg_path, native_id, created_at, updated_at, library_match_id, state, sgf)
                 VALUES (?1, '/missing/gnubg', 'test', 0, 0, ?2, ?3, '')",
                    params![Id(session_id), Id(match_id), Json(&live)],
                )?;
                Ok(())
            })
            .await?;
        assert_eq!(
            facade.rollout_summary(query).await.unwrap_err().kind,
            ErrorKind::UnprocessableEntity
        );
        let blocked = enqueue().await.unwrap_err();
        assert_eq!(blocked.kind, ErrorKind::UnprocessableEntity);
        assert!(blocked.body.error.contains("competition"));
        assert_eq!(
            facade.rollout_target(query).await.unwrap_err().kind,
            ErrorKind::UnprocessableEntity
        );
        library.close().await;
        Ok(())
    }

    #[tokio::test]
    async fn sqlite_rollouts_refuse_a_dead_cube_before_loading_the_engine() -> anyhow::Result<()> {
        use crate::backgammon::ids::{Field, MatchId};

        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let facade = &library.facade;
        let match_id = facade
            .import_match_path(&fixture("analysis-game1.sgf"), None)
            .await?
            .r#match
            .id;
        let played = facade
            .get_move_catalog(match_id, 1)
            .await?
            .items
            .into_iter()
            .filter(|mv| mv.kind == "checker")
            .nth(1)
            .unwrap();
        assert_ne!(played.board, crate::backgammon::initial_board());
        let mut context = MatchId::decode(&played.gnubg_match_id).unwrap();
        for (field, value) in [
            (Field::CUBE_OWNER, played.player),
            (Field::CUBE_LOG2, 1),
            (Field::LENGTH, 5),
            (Field::SCORE_0, 0),
            (Field::SCORE_1, 0),
            (Field::CRAWFORD, 0),
        ] {
            context.set(field, value);
        }
        assert!(context.can_double(played.player));
        context.set(
            if played.player == 0 {
                Field::SCORE_0
            } else {
                Field::SCORE_1
            },
            3,
        );
        assert!(!context.can_double(played.player));

        let move_id = played.id;
        library
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "UPDATE match_moves SET gnubg_match_id = ?2 WHERE id = ?1",
                    params![Id(move_id), context.encode()],
                )?;
                Ok(())
            })
            .await?;
        let query = RolloutTargetQuery {
            position_id: None,
            move_id: Some(move_id),
            subject: Some(RolloutSubject::Cube),
        };
        let target = facade.rollout_target(query).await?;
        assert!(target.jobs.is_empty());
        assert_eq!(facade.rollout_summary(query).await?.count, 0);
        let refused = facade
            .create_rollout(request(query, Vec::new()))
            .await
            .unwrap_err();
        assert_eq!(refused.kind, ErrorKind::UnprocessableEntity);
        assert_eq!(
            refused.body.error,
            "Doubling is unavailable at this decision"
        );
        assert!(facade.rollout_target(query).await?.jobs.is_empty());
        library.close().await;
        Ok(())
    }

    fn rollout_request_fixture() -> (LocalRolloutResult, crate::settings::EngineSnapshot) {
        let snapshot = crate::settings::EngineSnapshot {
            engine_id: "neongammon".into(),
            gnubg_path: "gnubg".into(),
            engine_version: Some("4.1.0".into()),
            gnubg_threads: None,
            gnubg_move_filter: None,
            neongammon: Some(NeonGammonSnapshot::native(2, 4)),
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
}
