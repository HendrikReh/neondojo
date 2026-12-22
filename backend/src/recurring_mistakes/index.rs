//! Persisted per-match index of the decisions in the displayed analysis.
//!
//! Mistake groups and the decision search read this index with SQL. A match
//! is re-indexed when its fingerprint changes: another analysis is displayed,
//! its saved analysis revision changed, the source or a player name changed,
//! or the index format moved on.
use super::{
    can_practice_correct_cube, kind, opportunity,
    search::{DecisionHit, context, owner_filter},
    source::SourceDecision,
};
use crate::databases::MatchDate;
use crate::domain_error::DomainResult;
use uuid::Uuid;

/// Bump when the stored columns or the hit format change.
pub(super) const INDEX_VERSION: &str = "5";
/// Loads of one match per worker pass while its saved decisions keep changing.
pub(super) const MAX_PUBLISH_ATTEMPTS: usize = 3;
pub(super) const CHANGED: &str =
    "Saved analyses changed repeatedly during decision index preparation";

#[derive(Clone)]
pub(super) struct Candidate {
    pub(super) id: Uuid,
    pub(super) fingerprint: String,
    pub(super) played: MatchDate,
    pub(super) white: String,
    pub(super) black: String,
    pub(super) stored: Option<String>,
}

impl Candidate {
    pub(super) fn is_current(&self) -> bool {
        self.stored.as_deref() == Some(self.fingerprint.as_str())
    }
}

pub(super) fn version() -> String {
    format!("{INDEX_VERSION}:{}", crate::game_plan::CLASSIFIER)
}

/// What `store` found under the match lock.
pub(super) enum Published {
    /// The index holds the match's current state, or the match left its scope.
    Current,
    /// The decisions changed after they were loaded; load them again.
    Outdated,
}

/// One indexed decision of a match, in the columns of `decision_index`.
pub(super) struct IndexRow {
    pub(super) seq: i32,
    pub(super) game_no: i32,
    pub(super) decision_no: i32,
    pub(super) player_name: String,
    pub(super) question_kind: String,
    pub(super) game_plan: &'static str,
    pub(super) opportunity: Option<&'static str>,
    pub(super) mistake_kind: &'static str,
    pub(super) equity_loss: f64,
    pub(super) match_length: i32,
    pub(super) away_own: Option<i32>,
    pub(super) away_opponent: Option<i32>,
    pub(super) cube_value: i32,
    pub(super) cube_owner: &'static str,
    /// Main tactical theme of a checker error; `None` for cube decisions,
    /// correct plays and plays that cannot be replayed.
    pub(super) theme: Option<&'static str>,
    /// Coach's notes of a checker error as bits ([`crate::checker_themes::CoachNote`]).
    pub(super) theme_notes: i64,
    pub(super) hit: serde_json::Value,
}

/// The theme of a checker error from its position, roll and two plays.
pub(super) fn checker_theme(row: &SourceDecision) -> Option<crate::checker_themes::Classification> {
    if row.question.kind != "checker" || row.decision.equity_loss <= 0.0 {
        return None;
    }
    let position = &row.question.position;
    let board: [i32; 26] = position.board.as_slice().try_into().ok()?;
    let dice: [i32; 2] = position.dice.as_slice().try_into().ok()?;
    crate::checker_themes::classify(
        &board,
        position.player,
        dice,
        &row.decision.best,
        &row.decision.played,
    )
}

/// The index rows of a match's projected decisions: those with a cube
/// context and a named deciding player, numbered in order.
pub(super) fn index_rows(rows: Vec<SourceDecision>) -> DomainResult<Vec<IndexRow>> {
    let mut indexed = Vec::new();
    for row in rows {
        let Some(context) = context(&row) else {
            continue;
        };
        let Some(name) = usize::try_from(row.decision.player)
            .ok()
            .and_then(|index| row.question.players.get(index))
            .map(|name| name.trim().to_lowercase())
        else {
            continue;
        };
        let practicable = row.decision.equity_loss > 0.0 || can_practice_correct_cube(&row);
        let theme = checker_theme(&row);
        indexed.push(IndexRow {
            seq: i32::try_from(indexed.len()).map_err(anyhow::Error::from)?,
            game_no: row.question.reference.game_no,
            decision_no: row.question.reference.decision_no,
            player_name: name,
            question_kind: row.question.kind.clone(),
            game_plan: crate::position_game_plans::label(row.plan),
            opportunity: opportunity(&row.decision).map(super::history::kind_name),
            mistake_kind: super::history::kind_name(kind(&row.decision)),
            equity_loss: row.decision.equity_loss,
            match_length: context.match_length,
            away_own: context.away.map(|away| away[0]),
            away_opponent: context.away.map(|away| away[1]),
            cube_value: context.cube_value,
            cube_owner: owner_filter(&context, row.decision.player).name(),
            theme: theme.as_ref().map(|theme| theme.theme.label()),
            theme_notes: theme.map_or(0, |theme| theme.notes),
            hit: serde_json::to_value(DecisionHit::new(row, &context, practicable))
                .map_err(anyhow::Error::from)?,
        });
    }
    Ok(indexed)
}

/// Decisions needed on each side of the comparison before a trend is shown.
pub(super) const MIN_TREND_DECISIONS: i64 = 10;

pub(super) struct GroupRow {
    pub(super) game_plan: String,
    pub(super) kind: String,
    pub(super) errors: i64,
    pub(super) matches: i64,
    pub(super) loss: f64,
    pub(super) earlier_errors: i64,
    pub(super) recent_errors: i64,
    pub(super) decisions: Option<i64>,
    pub(super) earlier_decisions: Option<i64>,
    pub(super) recent_decisions: Option<i64>,
}

/// A match played without learning aids: an import, or a bot match in
/// Competition mode that used no hint, Coach, Tutor or Training feedback.
/// The match database applies the same rule before it shows a PR.
pub(super) const INDEPENDENT_MATCH: &str =
    "(NOT m.play_assisted AND coalesce(m.play_mode,'competition')='competition')";

/// The CTEs and final SELECT of the groups, appended to each store's `scoped`
/// decisions and `halves`, which splits the player's matches by date into an
/// earlier and a recent half, so each group can show whether its error rate
/// is moving. `$6` is the minimum loss and `$7` is an optional theme label; [`assemble`] orders the rows.
pub(super) const GROUP_SQL: &str = "opportunities AS (
            SELECT s.game_plan,s.opportunity AS kind,count(*) AS decisions,
                   count(*) FILTER (WHERE h.half=1) AS earlier_decisions,
                   count(*) FILTER (WHERE h.half=2) AS recent_decisions
            FROM scoped s JOIN halves h USING (match_id)
            WHERE s.opportunity IS NOT NULL GROUP BY 1,2
        ), errors AS (
            SELECT s.game_plan,s.mistake_kind AS kind,count(*) AS errors,
                   count(DISTINCT s.match_id) AS matches,sum(s.equity_loss) AS loss,
                   count(*) FILTER (WHERE h.half=1) AS earlier_errors,
                   count(*) FILTER (WHERE h.half=2) AS recent_errors
            FROM scoped s JOIN halves h USING (match_id)
            WHERE s.equity_loss>=$6 AND s.equity_loss>0 AND ($7 IS NULL OR s.theme=$7) GROUP BY 1,2
        )
        SELECT e.game_plan,e.kind,e.errors,e.matches,e.loss,e.earlier_errors,e.recent_errors,
               o.decisions,o.earlier_decisions,o.recent_decisions
        FROM errors e LEFT JOIN opportunities o USING (game_plan,kind)";

/// The mistake groups of the aggregated rows, largest loss first. The loss
/// sums round to the six decimals losses are saved with, as in
/// [`analysis_statistics`](crate::analysis_statistics): each store adds them
/// in an order of its own, PostgreSQL without compensation, so their binary
/// noise differs, and the order is decided on the rounded sums.
pub(super) fn assemble(rows: Vec<GroupRow>) -> DomainResult<Vec<super::MistakeGroup>> {
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    let mut rows = rows;
    for row in &mut rows {
        row.loss = crate::analysis_statistics::summed_loss(row.loss);
    }
    rows.sort_by(|a, b| {
        b.loss
            .total_cmp(&a.loss)
            .then_with(|| a.game_plan.cmp(&b.game_plan))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    let mut groups = Vec::with_capacity(rows.len());
    for row in rows {
        let game_plan = serde_json::from_value(serde_json::Value::String(row.game_plan))
            .map_err(anyhow::Error::from)?;
        let mistake_kind = serde_json::from_value(serde_json::Value::String(row.kind))
            .map_err(anyhow::Error::from)?;
        let rates = row.decisions.filter(|n| *n > 0).map(|decisions| {
            let trend = row
                .earlier_decisions
                .zip(row.recent_decisions)
                .filter(|(earlier, recent)| {
                    *earlier >= MIN_TREND_DECISIONS && *recent >= MIN_TREND_DECISIONS
                })
                .map(|(earlier, recent)| super::MistakeTrend {
                    earlier_error_rate: row.earlier_errors as f64 / earlier as f64,
                    recent_error_rate: row.recent_errors as f64 / recent as f64,
                    earlier_decisions: count(earlier),
                    recent_decisions: count(recent),
                });
            super::MistakeRates {
                decision_count: count(decisions),
                error_rate: row.errors as f64 / decisions as f64,
                loss_per_100: row.loss / decisions as f64 * 100.0,
                small_sample: count(decisions) < super::MIN_RANKED_DECISIONS,
                trend,
            }
        });
        groups.push(super::MistakeGroup {
            game_plan,
            mistake_kind,
            count: count(row.errors),
            match_count: count(row.matches),
            total_loss: row.loss,
            rates,
        });
    }
    Ok(groups)
}
