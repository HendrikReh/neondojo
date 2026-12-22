//! Read-only, bounded review of pinned native checkpoints and validated source evaluations.
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    api::AppState,
    configuration::ErrorThresholds,
    import::MatchFormat,
    imported_analysis::ImportedAnalysisData,
    match_analysis::Decision,
    model::{Job, MoveSeverity},
    move_catalog::StoredMove,
    recurring_mistakes::{imported_projection, source},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod hits;
mod projection;
pub(crate) mod sqlite;
use hits::*;
use projection::*;

// Native decision numbering includes skipped doubles that share a source
// checker event. Recover the source ordinal before filtering out any decisions.

const SCAN_LIMIT: i64 = 512;
/// Bump when `project` accepts or rejects other rows, derives another loss, or
/// changes the `hits_fingerprint` representation.
const HITS_VERSION: i32 = 3;
/// Numbered pages up to this size use the narrow hit set.
const HIT_PAGE_LIMIT: i64 = 100;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ReviewQuery {
    pub analysis_id: Option<String>,
    pub game_no: Option<i32>,
    /// 0 = White, 1 = Black.
    pub player: Option<i32>,
    /// checker or cube.
    pub kind: Option<String>,
    pub severity: Option<MoveSeverity>,
    #[serde(default)]
    pub errors_only: bool,
    /// 1–100, default 50.
    pub limit: Option<i64>,
    /// Opaque continuation; preserve filters. Restart if the job's checkpoints change.
    pub after: Option<String>,
    /// One-based result page. Mutually exclusive with `after`.
    pub page: Option<i64>,
}
#[derive(Debug, Clone, Serialize)]
pub struct ReviewDecision {
    /// Retained XG analysis identity when this cube decision has an attached rollout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_rollout_id: Option<Uuid>,
    /// Source-qualified identity, independent of pagination.
    pub id: String,
    pub position_uuid: Option<Uuid>,
    /// Source event for cube review; a skipped double links its checker event.
    pub move_id: Option<Uuid>,
    /// Exact cube context, including the position before the roll for a skipped double.
    pub review_position: Option<crate::model::Position>,
    /// Next checker move for an explicit cube event; null after the last checker move.
    pub next_checker_no: Option<i32>,
    pub game_no: i32,
    #[serde(flatten)]
    pub decision: Decision,
    pub source: crate::move_assessments::AssessmentSource,
    pub engine: String,
    pub depth: Option<String>,
    pub depth_plies: Option<i32>,
    pub job_id: Option<Uuid>,
}
impl ReviewDecision {
    /// Identify this exact evaluated cube occurrence, including skipped doubles
    /// that share a move with a checker decision.
    pub fn cube_card_reference(&self) -> Option<crate::recurring_mistakes::MistakeReference> {
        use crate::move_assessments::AssessmentSource;
        if self.decision.kind != "cube" || self.review_position.is_none() {
            return None;
        }
        crate::match_analysis::evaluated_equities(&self.decision)?;
        let (job_id, imported_analysis_id) = match self.source {
            AssessmentSource::Native if self.id.starts_with("native:") => {
                (Some(self.job_id?), None)
            }
            AssessmentSource::Imported => {
                (None, Some(self.id.strip_prefix("imported:")?.parse().ok()?))
            }
            _ => return None,
        };
        Some(crate::recurring_mistakes::MistakeReference {
            job_id,
            imported_analysis_id,
            game_no: self.game_no,
            decision_no: self.decision.decision_no,
        })
    }
}

#[derive(Serialize)]
pub struct ReviewDecisionPage {
    pub items: Vec<ReviewDecision>,
    /// A bounded scan can return an empty page with a continuation. Follow it until null.
    pub next_cursor: Option<String>,
    /// Total matching decisions when `page` is supplied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<i64>,
}
#[derive(Serialize, Deserialize)]
struct Cursor {
    scope: String,
    game: i32,
    decision: i32,
    kind: String,
    id: String,
}
struct Row {
    cube_enabled: Option<bool>,
    id: String,
    game_no: i32,
    decision_no: i32,
    kind: String,
    position_uuid: Option<Uuid>,
    data: serde_json::Value,
    event: Option<serde_json::Value>,
    checker_ply: Option<i32>,
    next_checker_no: Option<i32>,
    native: bool,
    player: i32,
    equity_loss: Option<f64>,
    position: Option<serde_json::Value>,
}

pub(crate) async fn load_review(
    state: &AppState,
    id: Uuid,
    query: ReviewQuery,
) -> DomainResult<ReviewDecisionPage> {
    sqlite::review(state.library(), id, query).await
}

const ALL_REVIEW_MAX: i64 = 200_000;
fn all_review_query(analysis_id: &str, game_no: Option<i32>, kind: Option<String>) -> ReviewQuery {
    ReviewQuery {
        analysis_id: Some(analysis_id.into()),
        game_no,
        kind,
        page: Some(1),
        limit: Some(ALL_REVIEW_MAX),
        ..Default::default()
    }
}

fn review_bounds(query: &ReviewQuery, max_limit: i64) -> DomainResult<(i64, Option<i64>)> {
    let limit = query.limit.unwrap_or(50);
    if !(1..=max_limit).contains(&limit)
        || query.game_no.is_some_and(|g| g <= 0)
        || query.player.is_some_and(|p| !(0..=1).contains(&p))
        || query
            .kind
            .as_deref()
            .is_some_and(|k| !matches!(k, "checker" | "cube"))
    {
        return Err(DomainError::invalid(
            "Invalid review limit, game, player or kind",
        ));
    }
    let offset = crate::search::page_offset(query.page, query.after.is_some(), limit)?;
    Ok((limit, offset))
}

struct ReviewScope {
    format: MatchFormat,
    has_original: bool,
    analysis_id: Option<String>,
    imported: bool,
    job: Option<Box<Job>>,
    game: Option<i32>,
    thresholds: ErrorThresholds,
    scope: String,
}

/// The analysis a review reads and the game it covers.
struct SelectedScope {
    analysis_id: Option<String>,
    imported: bool,
    job: Option<Box<Job>>,
    game: Option<i32>,
}

impl SelectedScope {
    /// The scope of `query` over the `selected` analysis.
    fn of(
        query: &ReviewQuery,
        selected: Option<crate::analysis_catalog::SelectedAnalysis>,
    ) -> Self {
        let analysis_id = selected.as_ref().map(|s| s.id());
        let imported = matches!(
            selected,
            Some(crate::analysis_catalog::SelectedAnalysis::Imported { .. })
        );
        let job = match selected {
            Some(crate::analysis_catalog::SelectedAnalysis::Job(j)) => Some(j),
            _ => None,
        };
        let game = query
            .game_no
            .or_else(|| job.as_ref().and_then(|j| j.game_no));
        Self {
            analysis_id,
            imported,
            job,
            game,
        }
    }
}

/// The key a review cursor carries: what the review read and how it graded,
/// so a cursor of another review or of changed checkpoints is refused.
fn scope_key(
    id: Uuid,
    revision: i64,
    analysis_id: &Option<String>,
    game: Option<i32>,
    query: &ReviewQuery,
    thresholds: ErrorThresholds,
    checkpoints: i64,
) -> DomainResult<String> {
    Ok(serde_json::to_string(&(
        id,
        revision,
        analysis_id,
        game,
        query.player,
        &query.kind,
        query.severity,
        query.errors_only,
        thresholds,
        checkpoints,
        "cube-before-checker",
    ))
    .map_err(anyhow::Error::from)?)
}

fn decode_review_cursor(after: Option<&str>, scope: &str) -> DomainResult<Option<Cursor>> {
    const INVALID: &str =
        "Invalid review cursor or changed filters/checkpoints; restart pagination";
    let Some(after) = after else {
        return Ok(None);
    };
    let cursor: Cursor = crate::cursor::decode(after, crate::cursor::DEFAULT_MAX_LEN, INVALID)?;
    if cursor.scope != scope {
        return Err(DomainError::invalid(INVALID));
    }
    Ok(Some(cursor))
}

/// The review of a position analysis `job` of `position`, the job's position
/// when it belongs to the reviewed match.
fn single_position_review(
    position: Option<crate::model::Position>,
    query: &ReviewQuery,
    job: &Job,
    game: Option<i32>,
    thresholds: ErrorThresholds,
    offset: Option<i64>,
) -> ReviewDecisionPage {
    let mut items = Vec::new();
    if let Some(position) = position.filter(|p| game.is_none_or(|g| g == p.game_no))
        && job.status == "completed"
        && let Some(analysis) = job
            .result
            .as_ref()
            .and_then(|r| serde_json::from_value::<crate::engine::Analysis>(r.clone()).ok())
        && analysis.plies == job.plies
        && let Some(mut decision) = crate::move_assessments::hint_decision(&position, &analysis)
    {
        let severity = if decision.evaluation_status == "evaluated" {
            thresholds.classify(decision.equity_loss)
        } else {
            MoveSeverity::None
        };
        decision.severity = severity.as_str().into();
        if query.player.is_none_or(|p| p == position.player)
            && query.kind.as_deref().is_none_or(|k| k == "checker")
            && (!query.errors_only || severity != MoveSeverity::None)
            && query.severity.is_none_or(|s| s == severity)
        {
            items.push(ReviewDecision {
                imported_rollout_id: None,
                id: format!("hint:{}", job.id),
                position_uuid: Some(position.id),
                move_id: None,
                review_position: None,
                next_checker_no: None,
                game_no: position.game_no,
                decision,
                source: crate::move_assessments::AssessmentSource::Native,
                engine: analysis.engine,
                depth: Some(format!("{}-ply", job.plies)),
                depth_plies: Some(job.plies),
                job_id: Some(job.id),
            });
        }
    }
    let total = items.len() as i64;
    if offset.is_some_and(|offset| offset > 0) || query.after.is_some() {
        items.clear();
    }
    ReviewDecisionPage {
        items,
        next_cursor: None,
        total: query.page.map(|_| total),
    }
}

/// How a scan projects, grades, filters and pages its rows.
#[derive(Clone)]
struct ScanSpec {
    scope: String,
    context: projection::MatchContext,
    job: Option<Box<Job>>,
    thresholds: ErrorThresholds,
    severity: Option<MoveSeverity>,
    errors_only: bool,
    limit: i64,
    offset: Option<i64>,
}

impl ScanSpec {
    fn of(
        id: Uuid,
        query: &ReviewQuery,
        resolved: &ReviewScope,
        limit: i64,
        offset: Option<i64>,
    ) -> Self {
        Self {
            scope: resolved.scope.clone(),
            context: projection::MatchContext {
                id,
                format: resolved.format,
                has_original: resolved.has_original,
            },
            job: resolved.job.clone(),
            thresholds: resolved.thresholds,
            severity: query.severity,
            errors_only: query.errors_only,
            limit,
            offset,
        }
    }
}

/// One batch of at most [`SCAN_LIMIT`] + 1 rows after `matched` earlier
/// matches: the decisions on the requested page, the cursor after the last
/// row inspected while rows remain, and how many rows matched.
fn scan_batch(
    rows: Vec<Row>,
    scan: &ScanSpec,
    matched: i64,
) -> (Vec<ReviewDecision>, Option<Cursor>, i64) {
    let mut batch = Vec::new();
    let count = rows.len();
    let mut last = None;
    let mut inspected = 0;
    let mut matched_in_batch = 0;
    for row in rows.into_iter().take(SCAN_LIMIT as usize) {
        if scan.offset.is_none() && batch.len() == scan.limit as usize {
            break;
        }
        inspected += 1;
        last = Some(Cursor {
            scope: scan.scope.clone(),
            game: row.game_no,
            decision: row.decision_no,
            kind: row.kind.clone(),
            id: row.id.clone(),
        });
        let Some(result) = filtered_decision(
            row,
            scan.context,
            scan.job.as_deref(),
            scan.errors_only,
            scan.severity,
            scan.thresholds,
        ) else {
            continue;
        };
        let index = matched + matched_in_batch;
        if scan
            .offset
            .is_none_or(|offset| index >= offset && index - offset < scan.limit)
        {
            batch.push(result);
        }
        matched_in_batch += 1;
    }
    (batch, last.filter(|_| inspected < count), matched_in_batch)
}

/// The page a scan ends with.
fn finish_scan(
    items: Vec<ReviewDecision>,
    continuation: Option<Cursor>,
    offset: Option<i64>,
    matched: i64,
) -> DomainResult<ReviewDecisionPage> {
    let next_cursor = continuation
        .map(|c| crate::cursor::encode(&c))
        .transpose()?;
    Ok(ReviewDecisionPage {
        items,
        next_cursor,
        total: offset.map(|_| matched),
    })
}
