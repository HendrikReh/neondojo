//! Checker marks use the same selected, validated decisions as review and statistics.
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::{ApiResult, ErrorBody};
use crate::domain_error::DomainError;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::json_errors::{Json, Path, Query};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::review_decisions::{load_all_review_on, require_cataloged_on};
use crate::{
    api::AppState,
    engine::Analysis,
    match_analysis::Decision,
    model::{MoveSeverity, Position},
};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::{Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

mod sqlite;

#[derive(Debug, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
pub struct MoveAssessmentQuery {
    pub game_no: i32,
    pub analysis_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssessmentSource {
    Native,
    Imported,
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct MoveAssessment {
    pub position_id: Uuid,
    pub severity: MoveSeverity,
    pub equity_loss: f64,
    pub best_move: Option<String>,
    pub source: AssessmentSource,
    pub engine: String,
    pub depth: Option<String>,
    pub depth_plies: Option<i32>,
    pub job_id: Option<Uuid>,
}
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(ToSchema))]
pub struct GameMoveAssessments {
    pub match_id: Uuid,
    pub game_no: i32,
    pub analysis_id: Option<String>,
    pub items: Vec<MoveAssessment>,
}
#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new().route("/api/matches/{id}/move-assessments", get(assessments))
}
pub(crate) async fn load_move_assessments(
    state: &AppState,
    id: Uuid,
    query: MoveAssessmentQuery,
) -> Result<GameMoveAssessments, DomainError> {
    if query.game_no <= 0 {
        return Err(DomainError::invalid("game_no must be positive"));
    }
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::move_assessments(library, id, query).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
            require_cataloged_on(state, &mut tx, id).await?;
            let selected = crate::analysis_catalog::resolve_selection_on(
                &mut tx,
                id,
                query.analysis_id.as_deref(),
            )
            .await?;
            let analysis_id = selected.as_ref().map(|s| s.id());
            let mut items = Vec::new();
            if let Some(ref key) = analysis_id {
                let rows = load_all_review_on(
                    &mut tx,
                    id,
                    key,
                    Some(query.game_no),
                    Some("checker".into()),
                )
                .await?;
                items = checker_marks(rows);
            } else {
                // Still validate nonexistent games for an empty catalog.
                let exists: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM match_games WHERE match_uuid=$1 AND game_no=$2)",
                )
                .bind(id)
                .bind(query.game_no)
                .fetch_one(&mut *tx)
                .await
                .map_err(anyhow::Error::from)?;
                if !exists {
                    return Err(DomainError::missing());
                }
            }
            tx.commit().await.map_err(anyhow::Error::from)?;
            Ok(GameMoveAssessments {
                match_id: id,
                game_no: query.game_no,
                analysis_id,
                items,
            })
        }
    }
}

/// The marks of the evaluated and forced checker plays among `rows`.
fn checker_marks(rows: Vec<crate::review_decisions::ReviewDecision>) -> Vec<MoveAssessment> {
    rows.into_iter()
        .filter_map(|r| {
            if !matches!(
                r.decision.evaluation_status.as_str(),
                "evaluated" | "forced"
            ) {
                return None;
            }
            Some(MoveAssessment {
                position_id: r.position_uuid?,
                severity: serde_json::from_value(Value::String(r.decision.severity)).ok()?,
                equity_loss: r.decision.equity_loss,
                best_move: Some(r.decision.best),
                source: r.source,
                engine: r.engine,
                depth: r.depth,
                depth_plies: r.depth_plies,
                job_id: r.job_id,
            })
        })
        .collect()
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/matches/{id}/move-assessments",params(("id"=Uuid,Path),MoveAssessmentQuery),responses((status=200,body=GameMoveAssessments),(status=404,body=ErrorBody),(status=422,body=ErrorBody),(status=503,body=ErrorBody)),tag="Match analysis")]
async fn assessments(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<MoveAssessmentQuery>,
) -> ApiResult<Json<GameMoveAssessments>> {
    Ok(Json(load_move_assessments(&state, id, query).await?))
}

pub(crate) fn rounded_loss(played: f64, best: f64) -> Option<f64> {
    let loss = crate::match_analysis::rounded_equity_difference(played, best);
    (played.is_finite() && best.is_finite() && loss.is_finite() && loss >= 0.0).then_some(loss)
}

pub(crate) fn native_checker_loss(
    position: &Position,
    data: &Value,
    equity_loss: f64,
) -> Option<f64> {
    if data["kind"] != "checker"
        || data["player"].as_i64()? != i64::from(position.player)
        || data["best"].as_str()?.trim().is_empty()
        || data["played"].as_str()?.trim().is_empty()
        || !equity_loss.is_finite()
        || equity_loss < 0.0
    {
        return None;
    }
    let actual = after_play(position, &position.notation)?;
    if after_play(position, data["played"].as_str()?)? != actual {
        return None;
    }
    after_play(position, data["best"].as_str()?)?;
    let stored = data["equity_loss"].as_f64()?;
    if !stored.is_finite() || (stored - equity_loss).abs() > 1e-9 {
        return None;
    }
    let loss = match data["evaluation_status"].as_str()? {
        "forced" if stored == 0.0 && after_play(position, "Cannot move").is_some() => 0.0,
        "evaluated" => rounded_loss(
            data["played_equity"].as_f64()?,
            data["best_equity"].as_f64()?,
        )?,
        _ => return None,
    };
    ((loss - stored).abs() <= 1e-9).then_some(loss)
}

/// A stored single-position candidate list can grade the played move only when
/// that exact legal final board is included. Missing candidates stay unassessed.
pub(crate) fn hint_decision(position: &Position, analysis: &Analysis) -> Option<Decision> {
    if analysis.engine.trim().is_empty() || analysis.candidates.len() > 256 {
        return None;
    }
    let best = analysis.candidates.iter().find(|c| c.rank == 1)?;
    let actual = after_play(position, &position.notation)?;
    after_play(position, &best.notation)?;
    let played = analysis
        .candidates
        .iter()
        .find(|c| after_play(position, &c.notation) == Some(actual))?;
    rounded_loss(played.equity, best.equity)?;
    let forced = after_play(position, "Cannot move").is_some();
    let mut decision = crate::match_analysis::decision(
        position.player,
        "checker",
        &played.notation,
        &best.notation,
        (!forced).then_some((played.equity, best.equity)),
    );
    decision.decision_no = position.ply;
    decision.checker_no = Some(position.ply);
    decision.dice = position.dice.as_slice().try_into().ok();
    Some(decision)
}

/// Resolve reordered, grouped and combined checker notation to the same legal
/// final board. Mere absence of the played move in a top-N hint stays unknown.
pub(crate) fn after_play(position: &Position, notation: &str) -> Option<[i32; 26]> {
    after_checker_play(
        position.board.as_slice().try_into().ok()?,
        position.player,
        position.dice.as_slice().try_into().ok()?,
        notation,
    )
}

pub(crate) fn after_checker_play(
    mut board: [i32; 26],
    player: i32,
    dice: [i32; 2],
    notation: &str,
) -> Option<[i32; 26]> {
    let runs = crate::backgammon::notation::parse_steps(notation)?;
    crate::backgammon::expand_joined_play(&mut board, player, dice, &runs).ok()?;
    Some(board)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(
    paths(assessments),
    components(schemas(GameMoveAssessments, MoveAssessment, AssessmentSource))
)]
pub struct MoveAssessmentsDoc;
