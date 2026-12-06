//! Checked practice answers by day and mistake group.
use super::{MistakeKind, kind, source::SourceDecision};
use crate::json_errors::Json;
use crate::{
    api::{ApiResult, AppState},
    game_plan::GamePlan,
    practice::evaluation::PracticeEvaluation,
};
use axum::extract::State;
use chrono::NaiveDate;
use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;

pub(super) const MAX_ROWS: i64 = 500;

pub(super) fn kind_name(kind: MistakeKind) -> &'static str {
    match kind {
        MistakeKind::Checker => "checker",
        MistakeKind::MissedDouble => "missed_double",
        MistakeKind::PrematureDouble => "premature_double",
        MistakeKind::WrongTake => "wrong_take",
        MistakeKind::WrongPass => "wrong_pass",
        MistakeKind::UnclassifiedCube => "unclassified_cube",
    }
}

/// The columns of one checked answer.
pub(super) struct Attempt {
    pub(super) player: String,
    pub(super) game_plan: &'static str,
    pub(super) mistake_kind: &'static str,
    pub(super) verdict: &'static str,
    pub(super) equity_loss: f64,
}

impl Attempt {
    pub(super) fn of(row: &SourceDecision, verdict: &'static str, loss: f64) -> Self {
        Self {
            player: usize::try_from(row.decision.player)
                .ok()
                .and_then(|index| row.question.players.get(index))
                .map(|name| name.trim())
                .unwrap_or_default()
                .to_owned(),
            game_plan: crate::position_game_plans::label(row.plan),
            mistake_kind: kind_name(kind(&row.decision)),
            verdict,
            equity_loss: loss.max(0.0),
        }
    }
}

/// Keep one row per checked answer. Reveals are not attempts.
pub(super) async fn record(
    state: &AppState,
    row: &SourceDecision,
    evaluation: &PracticeEvaluation,
) -> ApiResult<()> {
    if let Some(library) = state.library() {
        return super::sqlite::record_attempt(library, row, evaluation).await;
    }
    let (verdict, loss) = evaluation.outcome();
    let attempt = Attempt::of(row, verdict, loss);
    sqlx::query(
        "INSERT INTO mistake_practice_attempts(player,game_plan,mistake_kind,verdict,equity_loss)
         VALUES($1,$2,$3,$4,$5)",
    )
    .bind(attempt.player)
    .bind(attempt.game_plan)
    .bind(attempt.mistake_kind)
    .bind(attempt.verdict)
    .bind(attempt.equity_loss)
    .execute(&state.pool)
    .await
    .map_err(anyhow::Error::from)?;
    Ok(())
}

#[derive(Serialize, FromRow, ToSchema)]
pub struct MistakePracticeDay {
    /// Day in the database server's time zone; on a library, in UTC.
    pub day: NaiveDate,
    pub player: String,
    #[schema(value_type = GamePlan)]
    pub game_plan: String,
    #[schema(value_type = MistakeKind)]
    pub mistake_kind: String,
    pub attempts: i64,
    /// Answers that matched the best decision.
    pub best: i64,
    pub average_equity_loss: f64,
}

#[derive(Serialize, ToSchema)]
pub struct MistakePracticeHistory {
    /// Newest day first; at most 500 day-and-group rows.
    pub items: Vec<MistakePracticeDay>,
}

pub(crate) async fn list_history_service(
    s: &AppState,
) -> Result<MistakePracticeHistory, crate::domain_error::DomainError> {
    if let Some(library) = s.library() {
        return Ok(super::sqlite::history(library).await?);
    }
    let items = sqlx::query_as(
        "SELECT attempted_at::date AS day,player,game_plan,mistake_kind,
                count(*) AS attempts,
                count(*) FILTER (WHERE verdict='best') AS best,
                avg(equity_loss)::double precision AS average_equity_loss
         FROM mistake_practice_attempts
         GROUP BY 1,2,3,4
         ORDER BY 1 DESC,2,3,4 LIMIT $1",
    )
    .bind(MAX_ROWS)
    .fetch_all(&s.pool)
    .await
    .map_err(anyhow::Error::from)?;
    Ok(MistakePracticeHistory { items })
}

#[utoipa::path(get, path = "/api/study/mistakes/history", operation_id = "list_mistake_practice_history",
    responses((status = 200, body = MistakePracticeHistory)), tag = "Study")]
pub(super) async fn list(State(s): State<AppState>) -> ApiResult<Json<MistakePracticeHistory>> {
    Ok(Json(list_history_service(&s).await?))
}
