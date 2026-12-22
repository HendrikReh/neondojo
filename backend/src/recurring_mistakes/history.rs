//! Checked practice answers by day and mistake group.
use super::{MistakeKind, kind, source::SourceDecision};
use crate::domain_error::DomainResult;
use crate::{api::AppState, practice::evaluation::PracticeEvaluation};
use chrono::NaiveDate;
use serde::Serialize;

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
) -> DomainResult<()> {
    super::sqlite::record_attempt(state.library(), row, evaluation).await
}

#[derive(Serialize)]
pub struct MistakePracticeDay {
    /// The local practice day, or the calendar day carried by a Standalone import.
    pub day: NaiveDate,
    pub player: String,
    pub game_plan: String,
    pub mistake_kind: String,
    pub attempts: i64,
    /// Answers that matched the best decision.
    pub best: i64,
    /// Mean equity loss of the attempts.
    pub average_equity_loss: f64,
}

#[derive(Serialize)]
pub struct MistakePracticeHistory {
    /// Newest day first; at most 500 day-and-group rows.
    pub items: Vec<MistakePracticeDay>,
}

pub(crate) async fn list_history_service(
    s: &AppState,
) -> Result<MistakePracticeHistory, crate::domain_error::DomainError> {
    super::sqlite::history(s.library()).await
}

/// The mean of a group's saved losses, the same on both stores: the sum at
/// the six decimals the losses are saved with, divided by the attempts.
pub(super) fn average_loss(total: f64, attempts: i64) -> f64 {
    crate::analysis_statistics::summed_loss(total) / attempts as f64
}
