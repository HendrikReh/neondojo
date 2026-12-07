use super::AnalysisCatalogEntry;
use crate::domain_error::DomainError;
use crate::{
    api::{AppState, MatchAnalysisEngine},
    engine::Analysis,
    imported_analysis::ImportedAnalysisRecord,
    match_analysis::Decision,
    model::{Job, Position},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeCheckerEquityKind {
    Cubeful,
    Cubeless,
    NormalizedCubeful,
}

impl NativeCheckerEquityKind {
    fn from_rules(saved: Option<bool>, source: Option<bool>, cubeful: Self) -> Option<Self> {
        // The source rule alone cannot identify how an old cube-disabled game was evaluated.
        match saved.or(source.filter(|enabled| *enabled)) {
            Some(true) => Some(cubeful),
            Some(false) => Some(Self::Cubeless),
            None => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cubeful => "cubeful",
            Self::Cubeless => "cubeless",
            Self::NormalizedCubeful => "normalized_cubeful",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct PositionResultQuery {
    /// Explicit identity; omission resolves the match's persisted or automatic selection.
    pub analysis_id: Option<String>,
}
#[derive(Serialize)]
pub struct SelectedPositionAnalysis {
    pub analysis_id: String,
    pub position_id: Uuid,
    pub engine: String,
    pub depth: Option<String>,
    /// Applied unit of native checker candidates, absent for imports or unverified legacy jobs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub native_checker_equity_kind: Option<NativeCheckerEquityKind>,
    /// Original imported candidates, cube values, units and perspective.
    pub records: Vec<ImportedAnalysisRecord>,
    /// Native match/game decision with best, played, and alternatives when recorded.
    pub decision: Option<Decision>,
    /// Original candidates from a saved individual-position calculation.
    pub analysis: Option<Analysis>,
}

pub(crate) async fn load_position_result(
    state: &AppState,
    id: Uuid,
    analysis_id: Option<&str>,
) -> Result<Option<SelectedPositionAnalysis>, DomainError> {
    {
            super::sqlite::position_result(state, id, analysis_id.map(str::to_owned)).await
        }
}

impl SelectedPositionAnalysis {
    /// The result of `position` under the catalog entry `entry`, still without values.
    pub(super) fn of(key: String, position: Uuid, entry: AnalysisCatalogEntry) -> Self {
        Self {
            analysis_id: key,
            position_id: position,
            engine: entry.engine,
            depth: entry.depth,
            native_checker_equity_kind: None,
            records: vec![],
            decision: None,
            analysis: None,
        }
    }

    /// The depth with the unit the native checker candidates were evaluated in.
    pub(super) fn with_unit(mut self) -> Self {
        if let (Some(depth), Some(unit)) = (&mut self.depth, self.native_checker_equity_kind) {
            depth.push_str(match unit {
                NativeCheckerEquityKind::Cubeless => " cubeless",
                NativeCheckerEquityKind::Cubeful | NativeCheckerEquityKind::NormalizedCubeful => {
                    " cubeful"
                }
            });
        }
        self
    }
}

/// The candidates a completed position analysis `job` saved for `position`,
/// with their unit; `None` when the job analysed another position or saved
/// no candidates.
pub(super) fn position_job_analysis(
    job: Job,
    position: &Position,
) -> Option<(Analysis, Option<NativeCheckerEquityKind>)> {
    if job.position_uuid != Some(position.id) {
        return None;
    }
    let analysis = serde_json::from_value::<Analysis>(job.result?)
        .ok()
        .filter(|a| !a.candidates.is_empty())?;
    // Historical NeonGammon results record the applied mode in their engine identity.
    let engine_rule = || {
        let snapshot = job.engine_snapshot.neongammon.as_ref()?;
        let normalized = analysis
            .engine
            .strip_prefix("NeonGammon (native) ")
            .map(|rest| format!("NeonGammon {rest}"));
        let engine = normalized.as_deref().unwrap_or(&analysis.engine);
        [("cubeful", true), ("cubeless", false)]
            .into_iter()
            .find_map(|(mode, enabled)| (engine == snapshot.describe(mode)).then_some(enabled))
    };
    let unit = NativeCheckerEquityKind::from_rules(
        analysis.cube_enabled.or_else(engine_rule),
        position.cube_enabled,
        NativeCheckerEquityKind::Cubeful,
    );
    Some((analysis, unit))
}

/// The saved checker decision `data` with its loss `loss` of `position`,
/// under the cube rule its game checkpoint recorded, with its unit; `None`
/// when the decision has no usable loss or does not parse.
pub(super) fn game_decision(
    position: &Position,
    data: Value,
    loss: f64,
    checkpoint_rule: Option<bool>,
) -> Option<(Decision, Option<NativeCheckerEquityKind>)> {
    crate::move_assessments::native_checker_loss(position, &data, loss)?;
    let decision = serde_json::from_value(data).ok()?;
    let unit = NativeCheckerEquityKind::from_rules(
        checkpoint_rule,
        position.cube_enabled,
        NativeCheckerEquityKind::NormalizedCubeful,
    );
    Some((decision, unit))
}


#[derive(Debug, Default, Deserialize)]
pub struct PositionJobsQuery {
    /// Calculation monitoring only; saved analysis selection never uses this filter.
    pub engine_id: Option<MatchAnalysisEngine>,
}

pub(crate) async fn list_position_jobs(
    state: &AppState,
    id: Uuid,
    engine_id: Option<MatchAnalysisEngine>,
) -> Result<Vec<Job>, DomainError> {
    {
            super::sqlite::position_jobs(state, id, engine_id).await
        }
}


pub(crate) async fn remove_position_job(
    state: &AppState,
    id: Uuid,
    job_id: Uuid,
) -> Result<(), DomainError> {
    {
            super::sqlite::remove_position_job(state, id, job_id).await
        }
}

