//! Practice questions and scored attempts from the standalone reviewer's XG sources.
use super::{DecisionLibrary, ReviewTarget};
use crate::{
    domain_error::DomainError,
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    match_analysis::Decision as EvaluationDecision,
    model::{MatchGame, Position},
    practice::{
        self,
        evaluation::{self, PracticeAnswer, PracticeEvaluation, SavedEvaluation},
    },
    recurring_mistakes::{MistakeAnswer, MistakeSource, imported_projection},
};
use anyhow::{Context, Result, ensure};
use chrono::{Local, NaiveDate};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, PartialEq, Serialize)]
pub struct PracticeHistoryDay {
    pub day: NaiveDate,
    pub player: String,
    pub attempts: i64,
    pub best: i64,
    pub average_equity_loss: f64,
}

pub(super) struct PracticeAttempt {
    pub id: Uuid,
    pub day: NaiveDate,
    pub player: String,
    pub answer: String,
    pub best: bool,
    pub equity_loss: f64,
}

pub struct ImportedPracticeQuestion {
    pub position: Position,
    pub kind: &'static str,
    pub players: [String; 2],
    pub game_no: i32,
    pub event: i32,
    pub original: MistakeAnswer,
    attempt_id: Uuid,
    decision: EvaluationDecision,
    record: ImportedAnalysisData,
    thresholds: crate::configuration::ErrorThresholds,
}

impl ImportedPracticeQuestion {
    /// A valid answer without comparable XG data has no evaluation.
    pub fn check(
        &self,
        answer: &PracticeAnswer,
    ) -> Result<Option<PracticeEvaluation>, DomainError> {
        evaluation::evaluate_xg_stored(
            self.kind,
            &self.position,
            SavedEvaluation {
                engine: &self.original.engine,
                plies: self.original.plies,
                decision: Some(&self.decision),
                candidates: &[],
                native: false,
            },
            &self.record,
            answer,
            self.thresholds,
        )
        .map_err(DomainError::from)
    }
}

impl DecisionLibrary {
    pub async fn practice_question(
        &self,
        target: ReviewTarget,
    ) -> Result<Option<ImportedPracticeQuestion>> {
        let event_id = match target {
            ReviewTarget::Played(id) | ReviewTarget::BeforeRoll(id) => id,
        };
        let decision = self.event(event_id).await?;
        if !decision.source_available {
            return Ok(None);
        }
        let played = decision.played;
        let ply = decision.checker.as_ref().map(|pos| pos.ply);
        let Some(source) = imported_projection::source_move(&played, ply) else {
            return Ok(None);
        };
        let record_kind = if target.is_before_roll() {
            "cube"
        } else {
            &played.kind
        };
        let Some(record) = decision
            .analysis
            .into_iter()
            .find(|r| r.kind == record_kind)
        else {
            return Ok(None);
        };
        let match_id = played.match_uuid;
        let game_no = played.game_no;
        let cube_enabled = match self {
            Self::Sqlite(db) => db.read(move |db| {
                let games: String = db.query_row("SELECT games FROM matches WHERE id=? AND collection_only=0",
                    [match_id.as_bytes()], |row| row.get(0))?;
                Ok(serde_json::from_str::<Vec<MatchGame>>(&games)?.into_iter()
                    .find(|game| game.game_no == game_no).and_then(|game| game.cube_enabled))
            }).await?,
            Self::Postgres(core) => sqlx::query_scalar(
                "SELECT g.cube_enabled FROM match_games g JOIN matches m ON m.id=g.match_uuid
                 WHERE g.match_uuid=$1 AND g.game_no=$2 AND m.format='xg' AND NOT m.collection_only",
            ).bind(match_id).bind(game_no).fetch_one(&core.state().pool).await?,
        };
        let Some(projected) = imported_projection::project(
            &record,
            &source,
            match_id,
            played.position_uuid,
            MatchFormat::Xg,
            cube_enabled,
        ) else {
            return Ok(None);
        };
        let d = projected.decision;
        let kind = crate::cube_context::decision_question_kind(&d.kind, &d.played);
        let eligible = if kind == "checker" {
            practice::validate_checker_context(&projected.position).is_ok()
        } else {
            crate::cube_context::is_cube_practice_eligible(
                &projected.position,
                kind == "cube_response",
            )
        };
        if !eligible || d.equity_loss <= 0.0 {
            return Ok(None);
        }
        let engine = record
            .engine_version
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .map_or_else(
                || record.engine.clone(),
                |v| format!("{} {v}", record.engine),
            );
        let method = record
            .candidates
            .iter()
            .find(|c| c.rank == 1)
            .and_then(|c| c.method.as_deref())
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(&record.method)
            .to_owned();
        let original = MistakeAnswer {
            played: d.played.clone(),
            best: d.best.clone(),
            equity_loss: d.equity_loss,
            engine,
            plies: projected.depth_plies,
            depth: projected.depth,
            method: Some(method),
            source: Some(MistakeSource::Xg),
        };
        // The standalone library has no analysis settings and grades with the
        // default thresholds, as its error search does.
        let thresholds = match self {
            Self::Sqlite(_) => crate::configuration::ErrorThresholds::default(),
            Self::Postgres(core) => evaluation::practice_thresholds(core.state()).await?,
        };
        Ok(Some(ImportedPracticeQuestion {
            position: projected.position,
            kind,
            players: decision.players,
            game_no,
            event: played.move_no,
            original,
            attempt_id: Uuid::new_v4(),
            decision: d,
            record,
            thresholds,
        }))
    }

    /// In SQLite a scored answer is acknowledged after commit. Reusing the
    /// loaded question for a retry keeps the same attempt identity.
    pub async fn check_practice_answer(
        &self,
        question: &ImportedPracticeQuestion,
        answer: &PracticeAnswer,
    ) -> Result<Option<PracticeEvaluation>, DomainError> {
        let day = Local::now().date_naive();
        let evaluation = question.check(answer)?;
        if let (Self::Sqlite(db), Some(evaluation)) = (self, &evaluation) {
            let player = usize::try_from(question.position.player)
                .ok()
                .and_then(|index| question.players.get(index))
                .context("Invalid practice player")?;
            let (verdict, equity_loss) = evaluation.outcome();
            let saved = db
                .record_practice_attempt(PracticeAttempt {
                    id: question.attempt_id,
                    day,
                    player: player.trim().to_owned(),
                    answer: evaluation.chosen().to_owned(),
                    best: verdict == "best",
                    equity_loss: equity_loss.max(0.0),
                })
                .await?;
            if !saved {
                return Err(DomainError::conflict(
                    "A different answer was already saved for this practice question",
                ));
            }
        }
        Ok(evaluation)
    }

    /// The latest 500 day-and-player groups, ordered newest day first.
    pub async fn practice_history(&self) -> Result<Vec<PracticeHistoryDay>> {
        let Self::Sqlite(db) = self else {
            anyhow::bail!("Practice history in the reviewer requires standalone SQLite");
        };
        db.practice_history().await
    }

    /// Error search returns up to fifteen rows. Preserve its order for practice.
    pub async fn practice_page(
        &self,
        targets: Vec<ReviewTarget>,
    ) -> Result<Vec<ImportedPracticeQuestion>> {
        ensure!(
            targets.len() <= 15,
            "Practice results accepts one page of errors"
        );
        let mut questions = Vec::new();
        for target in targets {
            questions.extend(self.practice_question(target).await?);
        }
        Ok(questions)
    }
}
