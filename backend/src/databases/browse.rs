use super::*;

mod sqlite;
pub(crate) use sqlite::{
    ELIGIBLE, analysis_statuses as library_analysis_statuses_on_connection, browse_library,
    filtered_analysis_ids, library_analysis_statuses_on_library, library_insights, library_match,
    library_matches, scoped_unrated, unanalyzed_match_ids_on_library, unrated_match_ids_on_library,
};
pub(crate) use sqlite::{rating_profile_clause, visit_player_matches};

// Select the PR source independently of any active whole-match job.
// Incomplete or imported selected results never borrow another source's rating.

pub(crate) const DATE_FIELDS: &[&str] = &["played", "imported"];
pub(crate) const MATCH_TYPES: &[&str] = &["match", "money"];
pub(crate) const RESULT_STATES: &[&str] = &[
    "completed",
    "ongoing",
    "unknown",
    "player_won",
    "player_lost",
    "white_won",
    "black_won",
    "draw",
];
pub(crate) const ANALYSIS_STATUS_FILTERS: &[&str] = &[
    "none",
    "imported",
    "partial",
    "completed",
    "failed",
    "active",
];

pub(crate) fn valid_match_points_range(min: Option<i32>, max: Option<i32>) -> bool {
    min.is_none_or(|v| v >= 0)
        && max.is_none_or(|v| v >= 0)
        && min.zip(max).is_none_or(|(a, b)| a <= b)
}

pub(crate) fn valid_pr_range(min: Option<f64>, max: Option<f64>) -> bool {
    min.is_none_or(|v| v.is_finite() && v >= 0.0)
        && max.is_none_or(|v| v.is_finite() && v >= 0.0)
        && min.zip(max).is_none_or(|(a, b)| a <= b)
}

pub(crate) fn sort_spec(sort: &str) -> Option<(&'static str, &'static str)> {
    Some(match sort {
        "occurrence_database" => ("lower(occurrence_db.name)", "text"),
        "occurrence_game" => ("hit.game_no", "integer"),
        "occurrence_move" => ("hit.ply", "integer"),
        "id" | "match_no" => ("m.match_no", "bigint"),
        "created_at" => ("m.created_at", "timestamptz"),
        "played_at" => ("m.played_on", "date"),
        "name" => (
            "lower(coalesce(nullif(m.display_name,''),m.filename))",
            "text",
        ),
        "white" => ("lower(m.white)", "text"),
        "black" => ("lower(m.black)", "text"),
        "match_length" => ("m.match_length", "integer"),
        "tournament" => ("lower(nullif(m.tournament,''))", "text"),
        "round" => ("lower(nullif(m.round,''))", "text"),
        "place" => ("lower(nullif(m.place,''))", "text"),
        "play_mode" => ("m.play_mode", "text"),
        "format" => ("lower(m.format)", "text"),
        "position_count" => ("m.position_count", "integer"),
        "game_count" => ("game_count", "bigint"),
        "white_net_luck" => ("ml.white_luck - ml.black_luck", "float8"),
        "black_net_luck" => ("ml.black_luck - ml.white_luck", "float8"),
        "analysis_status" => ("analysis.status", "text"),
        "tags" => ("lower(nullif(array_to_string(a.tags,', '),''))", "text"),
        "comment" => ("lower(nullif(a.comment,''))", "text"),
        "score" => (
            "CASE WHEN m.white_score IS NOT NULL AND m.black_score IS NOT NULL THEN ARRAY[m.white_score,m.black_score] END",
            "integer[]",
        ),
        "result" => ("m.result_state", "text"),
        "white_pr" => (
            "(prj.result #>> '{performance_rating,players,0,value}')::float8",
            "float8",
        ),
        "black_pr" => (
            "(prj.result #>> '{performance_rating,players,1,value}')::float8",
            "float8",
        ),
        "opponent" => (
            "CASE scoped_player.sides WHEN 1 THEN lower(m.black) WHEN 2 THEN lower(m.white) END",
            "text",
        ),
        "player_score" => (
            "CASE WHEN m.white_score IS NOT NULL AND m.black_score IS NOT NULL THEN
                CASE scoped_player.sides WHEN 2 THEN ARRAY[m.black_score,m.white_score]
                ELSE ARRAY[m.white_score,m.black_score] END END",
            "integer[]",
        ),
        "player_pr" => (
            "CASE scoped_player.sides
                WHEN 1 THEN (prj.result #>> '{performance_rating,players,0,value}')::float8
                WHEN 2 THEN (prj.result #>> '{performance_rating,players,1,value}')::float8
                ELSE (SELECT avg(value::float8) FROM (VALUES
                    (prj.result #>> '{performance_rating,players,0,value}'),
                    (prj.result #>> '{performance_rating,players,1,value}')) AS ratings(value)) END",
            "float8",
        ),
        _ => return None,
    })
}

pub(super) fn bounded_text(value: &Option<String>) -> DomainResult<()> {
    if value.as_ref().is_some_and(|v| v.chars().count() > 240) {
        return Err(DomainError::invalid(
            "Filter text is limited to 240 characters",
        ));
    }
    Ok(())
}

pub(super) fn valid_score_key(key: &str) -> bool {
    let Some(values) = key.strip_prefix('{').and_then(|v| v.strip_suffix('}')) else {
        return false;
    };
    let values: Vec<_> = values.split(',').collect();
    values.len() == 2
        && values
            .iter()
            .all(|v| v.parse::<i32>().is_ok_and(|n| n >= 0))
}

struct BrowsePlan {
    sort: String,
    cast: &'static str,
    direction: String,
    date_field: String,
    limit: i64,
    offset: Option<i64>,
    scope: String,
    occurrences: bool,
    compact: bool,
    uses_analysis: bool,
    filters_use_analysis: bool,
    sort_uses_luck: bool,
}

impl BrowsePlan {
    fn sort_order(&self) -> &'static str {
        if self.direction == "asc" {
            " ASC NULLS LAST"
        } else {
            " DESC NULLS LAST"
        }
    }
}

fn prepare_browse_plan(p: &mut LibraryQuery) -> DomainResult<(BrowsePlan, Option<String>)> {
    for v in [
        &p.q,
        &p.player,
        &p.tag,
        &p.comment,
        &p.position_id,
        &p.tournament,
        &p.round,
        &p.place,
        &p.match_name,
        &p.format,
    ] {
        bounded_text(v)?;
    }
    p.validate_refinements()?;

    let sort = p.sort.clone().unwrap_or("created_at".into());
    if p.position_id.is_none()
        && ["occurrence_database", "occurrence_game", "occurrence_move"].contains(&sort.as_str())
    {
        return Err(DomainError::invalid(
            "Occurrence sorting requires a position filter",
        ));
    }
    let sort_uses_player = ["opponent", "player_score", "player_pr"].contains(&sort.as_str());
    if sort_uses_player && p.player_scope().is_none() {
        return Err(DomainError::invalid(
            "Player-relative sorting requires a player profile",
        ));
    }
    let (_expr, cast) =
        sort_spec(&sort).ok_or_else(|| DomainError::invalid("Unknown sort field"))?;
    let direction = p.direction.clone().unwrap_or("desc".into());
    if !["asc", "desc"].contains(&direction.as_str()) {
        return Err(DomainError::invalid("direction must be asc or desc"));
    }
    let date_field = p.date_field.clone().unwrap_or("played".into());
    if !DATE_FIELDS.contains(&date_field.as_str()) {
        return Err(DomainError::invalid(
            "date_field must be played or imported",
        ));
    }
    if p.date_from.zip(p.date_to).is_some_and(|(a, b)| a > b) {
        return Err(DomainError::invalid("date_from must not exceed date_to"));
    }
    if !valid_match_points_range(p.match_points_min, p.match_points_max) {
        return Err(DomainError::invalid("Invalid match points range"));
    }
    if !valid_pr_range(p.pr_min, p.pr_max) {
        return Err(DomainError::invalid("Invalid PR range"));
    }
    if p.analysis_status
        .as_deref()
        .is_some_and(|v| !ANALYSIS_STATUS_FILTERS.contains(&v))
    {
        return Err(DomainError::invalid("Invalid analysis_status filter"));
    }
    if p.match_type
        .as_deref()
        .is_some_and(|v| !MATCH_TYPES.contains(&v))
    {
        return Err(DomainError::invalid("match_type must be match or money"));
    }
    if p.result
        .as_deref()
        .is_some_and(|v| !RESULT_STATES.contains(&v))
    {
        return Err(DomainError::invalid("Invalid result state"));
    }
    let limit = p.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(DomainError::invalid("limit must be between 1 and 200"));
    }
    let after = p.after.take();
    let offset = crate::search::page_offset(p.page.take(), after.is_some(), limit)?;
    p.limit = None;
    let scope = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(p).map_err(anyhow::Error::from)?)
    );
    let occurrences = p.position_id.is_some();
    let compact = ["tags", "comment"].contains(&sort.as_str());
    let sort_uses_analysis =
        ["white_pr", "black_pr", "analysis_status", "player_pr"].contains(&sort.as_str());
    let filters_use_analysis = p.refinements.engine.is_some()
        || p.refinements.min_plies.is_some()
        || p.analysis_status.is_some()
        || p.pr_min.is_some()
        || p.pr_max.is_some();
    let sort_uses_luck = ["white_net_luck", "black_net_luck"].contains(&sort.as_str());
    Ok((
        BrowsePlan {
            sort,
            cast,
            direction,
            date_field,
            limit,
            offset,
            scope,
            occurrences,
            compact,
            filters_use_analysis,
            uses_analysis: sort_uses_analysis || filters_use_analysis,
            sort_uses_luck,
        },
        after,
    ))
}

/// Sorts whose value may be missing, so a cursor may carry no key.
const NULLABLE_SORTS: &[&str] = &[
    "played_at",
    "white_pr",
    "black_pr",
    "white_net_luck",
    "black_net_luck",
    "tournament",
    "round",
    "place",
    "analysis_status",
    "tags",
    "comment",
    "score",
    "play_mode",
    "opponent",
    "player_score",
    "player_pr",
];

/// The cursor in `after`, checked against the plan of the page it continues.
/// An anchor cursor still needs its key read from the anchor row.
fn decode_browse_cursor(
    after: Option<String>,
    plan: &BrowsePlan,
) -> DomainResult<Option<LibraryCursor>> {
    let Some(raw) = after else {
        return Ok(None);
    };
    if raw.len() > crate::cursor::DEFAULT_MAX_LEN {
        return Err(DomainError::invalid("Cursor is too long"));
    }
    let c: LibraryCursor = crate::cursor::decode(
        &raw,
        crate::cursor::DEFAULT_MAX_LEN,
        "Cursor is invalid or belongs to different filters",
    )?;
    if c.scope != plan.scope {
        return Err(DomainError::invalid(
            "Cursor is invalid or belongs to different filters",
        ));
    }
    if c.anchor != plan.compact
        || (c.anchor && c.key.is_some())
        || c.occurrence.is_some() != plan.occurrences
        || c.occurrence.as_ref().is_some_and(|o| o.ordinal < 0)
    {
        return Err(DomainError::invalid("Cursor contains an invalid anchor"));
    }
    Ok(Some(c))
}

/// Refuse a cursor key that the sort cannot produce.
fn check_cursor_key(c: &LibraryCursor, plan: &BrowsePlan) -> DomainResult<()> {
    let valid = match c.key.as_deref() {
        None => NULLABLE_SORTS.contains(&plan.sort.as_str()),
        Some(key) => match plan.cast {
            "integer" => key.parse::<i32>().is_ok(),
            "bigint" => key.parse::<i64>().is_ok(),
            "integer[]" => valid_score_key(key),
            "float8" => key.parse::<f64>().is_ok_and(f64::is_finite),
            "date" => key.parse::<MatchDate>().is_ok(),
            "timestamptz" => DateTime::parse_from_str(key, "%Y-%m-%d %H:%M:%S%.f%#z").is_ok(),
            _ => c.anchor || key.chars().count() <= 2048,
        },
    };
    if !valid {
        return Err(DomainError::invalid(
            "Cursor contains an invalid sort value",
        ));
    }
    Ok(())
}

/// One row of a browse page with what its cursor needs.
struct BrowseRow {
    item: DatabaseMatch,
    occurrence: Option<OccurrenceCursor>,
    /// The sort value as cursor text; unused by anchor cursors.
    key: Option<String>,
}

/// The page of `rows`, which hold up to one row more than the plan's limit.
fn assemble_page(
    rows: Vec<BrowseRow>,
    plan: &BrowsePlan,
    total: Option<i64>,
) -> DomainResult<LibraryPage> {
    let more = rows.len() > plan.limit as usize;
    let mut items = Vec::new();
    let mut last = None;
    for row in rows.into_iter().take(plan.limit as usize) {
        last = Some(LibraryCursor {
            occurrence: row.occurrence,
            scope: plan.scope.clone(),
            key: if plan.compact { None } else { row.key },
            id: row.item.id,
            anchor: plan.compact,
        });
        items.push(row.item);
    }
    let next_cursor = if more {
        last.map(|c| crate::cursor::encode(&c)).transpose()?
    } else {
        None
    };
    Ok(LibraryPage {
        items,
        next_cursor,
        total,
    })
}
