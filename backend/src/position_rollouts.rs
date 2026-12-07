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

pub(crate) async fn target(
    state: &AppState,
    query: RolloutTargetQuery,
) -> Result<RolloutTargetView, DomainError> {
    let subject = query.subject.unwrap_or(if query.position_id.is_some() {
        RolloutSubject::Checker
    } else {
        RolloutSubject::Cube
    });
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
    let (source, (beaver, max_cube_value)) = {
            sqlite::source_with_rules(state.library(), query).await?
        };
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
    let job = {
            sqlite::enqueue(state.library(), query, result, snapshot).await?
        };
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
    use crate::engines::NeonGammonSnapshot;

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
