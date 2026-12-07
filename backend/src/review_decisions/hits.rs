use super::*;







/// One validated decision of a hit set, in review order.
pub(super) struct Hit {
    pub(super) game_no: i32,
    pub(super) decision_no: i32,
    pub(super) checker: bool,
    pub(super) id: String,
    pub(super) player: i32,
    pub(super) evaluated: bool,
    pub(super) equity_loss: f64,
}

/// The hit a review row records, when it projects to a valid decision.
pub(super) fn hit_of(
    row: Row,
    match_id: Uuid,
    format: MatchFormat,
    job: Option<&Job>,
) -> Option<Hit> {
    let (game_no, decision_no, checker, id, player) = (
        row.game_no,
        row.decision_no,
        row.kind == "checker",
        row.id.clone(),
        row.player,
    );
    let decision = project(
        row,
        projection::MatchContext {
            id: match_id,
            format,
            has_original: false,
        },
        job,
    )?
    .decision;
    Some(Hit {
        game_no,
        decision_no,
        checker,
        id,
        player,
        evaluated: decision.evaluation_status == "evaluated",
        equity_loss: decision.equity_loss,
    })
}

/// The ids on a numbered page of the hit set's `rows` (id, evaluated, loss
/// in review order) that the query's grades select, and how many it selects.
pub(super) fn hit_page_ids(
    rows: impl IntoIterator<Item = (String, bool, f64)>,
    query: &ReviewQuery,
    thresholds: ErrorThresholds,
    offset: i64,
    limit: i64,
) -> ApiResult<(Vec<String>, i64)> {
    let selected: Vec<String> = rows
        .into_iter()
        .filter(|(_, evaluated, equity_loss)| {
            severity_selected(
                review_severity(*evaluated, *equity_loss, thresholds),
                query.errors_only,
                query.severity,
            )
        })
        .map(|(id, _, _)| id)
        .collect();
    let total = selected.len() as i64;
    let page = selected
        .into_iter()
        .skip(usize::try_from(offset).map_err(anyhow::Error::from)?)
        .take(usize::try_from(limit).map_err(anyhow::Error::from)?)
        .collect();
    Ok((page, total))
}



