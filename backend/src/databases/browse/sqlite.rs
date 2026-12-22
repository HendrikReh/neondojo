//! The library browse on the SQLite library.
//!
//! Same filters, sorts, pages, cursors and columns as the PostgreSQL browse
//! in the parent module. Two differences follow from the store:
//!
//! - Text sorts compare by code point. PostgreSQL compares by the collation
//!   of its database, which orders spaces, punctuation and accents
//!   differently.
//! - PostgreSQL chooses the reviewed analysis in lateral joins. Here a
//!   materialized CTE chooses it once per row of the page, and once per
//!   matching row when the page is sorted by an analysis value.

use super::*;
use crate::databases::match_edit::can_display_pr_sql;
use crate::{
    play::{active_competition_sqlite, finished_session_sqlite},
    sqlite_store::{
        Store,
        codec::{Flag, Id, Ids, Json, Micros},
        sql::{Sql, uuid},
    },
};
use rusqlite::{
    Connection, OptionalExtension, Row,
    types::{Value, ValueRef},
};

/// The id of the job an analysis id names, for a row `s` with `analysis_id`.
const SELECTED_JOB_ID: &str = "CASE WHEN s.analysis_id LIKE 'job:%'
    THEN unhex(replace(substr(s.analysis_id, 5), '-', '')) END";

/// The selected job's result when it is a complete, rated whole-match
/// analysis of the current source; `rated_match_pr_where_sql!` on a library.
/// Reads `m`, `ps` and the selected job `j`.
const PR_GUARD: &str = concat!(
    "CASE WHEN j.match_uuid = m.id AND j.source_revision = m.source_revision",
    " AND j.kind = 'match' AND j.game_no IS NULL AND j.status = 'completed'",
    " AND NOT m.collection_only",
    " AND j.total_games > 0 AND j.completed_games = j.total_games",
    " AND NOT m.play_assisted AND (m.play_mode IS NULL OR (m.play_mode = 'competition'",
    " AND (ps.id IS NULL OR ",
    finished_session_sqlite!("ps"),
    ")))",
    " AND CAST(j.result->>'total_games' AS TEXT) = CAST(j.total_games AS TEXT)",
    " AND CAST(j.result->>'completed_games' AS TEXT) = CAST(j.total_games AS TEXT)",
    " AND CAST(j.result->>'analyzed_moves' AS TEXT) = CAST(j.result->>'total_moves' AS TEXT)",
    " AND CAST(j.result->>'$.players[0].unavailable' AS TEXT) = '0'",
    " AND CAST(j.result->>'$.players[1].unavailable' AS TEXT) = '0'",
    " AND CAST(j.result->>'$.performance_rating.games' AS TEXT) = CAST(j.total_games AS TEXT)",
    " AND nd_valid_rating_profile(j.result->>'$.performance_rating.method',",
    " j.result->>'$.performance_rating.profile', j.result->>'engine', j.result->>'plies')",
    " AND CAST(j.result->>'$.performance_rating.players[0].player' AS TEXT) = '0'",
    " AND CAST(j.result->>'$.performance_rating.players[1].player' AS TEXT) = '1'",
    " THEN "
);

fn pr_result() -> String {
    format!(
        "{PR_GUARD}{} END",
        crate::match_analysis::xg::sqlite::rated_result()
    )
}

/// Use the same complete, selected PR result as the match table. Only
/// the fixed-width hex ID enters the query text, never an engine label.
pub(crate) fn rating_profile_clause(id: Uuid) -> String {
    format!(
        "AND EXISTS (SELECT 1 FROM effective_analysis_selections s
        JOIN jobs j ON j.id=s.job_id LEFT JOIN play_sessions ps ON ps.library_match_id=s.match_id
        WHERE s.match_id=m.id AND nd_rating_profile(({})->>'$.performance_rating.profile')=x'{}')",
        pr_result(),
        id.simple()
    )
}

// A missing coverage field carries no evidence of an incomplete result.
macro_rules! incomplete_result {
    ($job:literal) => {
        concat!(
            "(CAST(",
            $job,
            ".result->>'completed_games' AS INTEGER) < CAST(",
            $job,
            ".result->>'total_games' AS INTEGER)",
            " OR CAST(",
            $job,
            ".result->>'analyzed_moves' AS INTEGER) < CAST(",
            $job,
            ".result->>'total_moves' AS INTEGER)",
            " OR CAST(",
            $job,
            ".result->>'$.players[0].unavailable' AS INTEGER) > 0",
            " OR CAST(",
            $job,
            ".result->>'$.players[1].unavailable' AS INTEGER) > 0)"
        )
    };
}

/// The Library's analysis status: a queued or running whole-match job first,
/// then the selected analysis, then the newest catalog entry. Reads `m`,
/// `ps`, the selected job `j` and the row `s`.
const ANALYSIS_STATUS: &str = concat!(
    "coalesce(",
    "CASE WHEN NOT m.collection_only AND (ps.id IS NULL OR NOT ",
    active_competition_sqlite!("ps"),
    ") THEN (SELECT CASE WHEN max(q.status = 'running') THEN 'running' ELSE 'queued' END",
    " FROM jobs q WHERE q.match_uuid = m.id AND q.source_revision = m.source_revision",
    " AND q.kind = 'match' AND q.game_no IS NULL AND q.status IN ('queued', 'running')",
    " HAVING count(*) > 0) END, ",
    "CASE WHEN s.analysis_id LIKE 'imported:%' THEN 'imported'",
    " WHEN j.status = 'completed' AND (j.kind = 'analysis' OR j.game_no IS NOT NULL) THEN 'partial'",
    " WHEN j.status = 'completed' AND ",
    incomplete_result!("j"),
    " THEN 'partial'",
    " ELSE j.status END, ",
    // The newest catalog entry, completed ones first, of the three kinds.
    // Each key orders like `(status = 'completed', created_at, analysis_id)`:
    // one flag character, a 20-digit instant and the id padded to 45
    // characters, followed by the status the row shows.
    "nullif(substr(max(",
    "coalesce((SELECT (c.status = 'completed') || printf('%020d%-45s', c.created_at, c.analysis_id)",
    " || CASE WHEN c.status = 'completed' AND (c.scope <> 'match' OR ",
    incomplete_result!("fallback_job"),
    ") THEN 'partial' ELSE c.status END",
    " FROM analysis_catalog_match_jobs c JOIN jobs fallback_job ON fallback_job.id=c.job_id WHERE c.match_id = m.id",
    " ORDER BY c.status = 'completed' DESC, c.created_at DESC, c.analysis_id DESC LIMIT 1), ''), ",
    "coalesce((SELECT '1' || printf('%020d%-45s', c.created_at, c.analysis_id) || 'partial'",
    " FROM analysis_catalog_position_jobs c WHERE c.match_id = m.id",
    " ORDER BY c.created_at DESC, c.analysis_id DESC LIMIT 1), ''), ",
    "coalesce((SELECT '1' || printf('%020d%-45s', c.created_at, c.analysis_id) || 'imported'",
    " FROM analysis_catalog_imported c WHERE c.match_id = m.id), '')), 67), ''))"
);

/// CTEs that add `analysis_id`, `pr_result` and `analysis_status` to the rows
/// of the CTE `input`, which have an `id` column, as the CTE `output`.
fn analysis_ctes(input: &str, output: &str) -> String {
    let pr_result = pr_result();
    format!(
        "{output}_selected AS MATERIALIZED (SELECT i.*, (SELECT e.analysis_id
             FROM effective_analysis_selections e WHERE e.match_id = i.id) AS analysis_id
             FROM {input} i),
         {output} AS MATERIALIZED (SELECT s.*, j.id AS selected_job, {pr_result} AS pr_result,
             {ANALYSIS_STATUS} AS analysis_status
             FROM {output}_selected s JOIN matches m ON m.id = s.id
             LEFT JOIN play_sessions ps ON ps.library_match_id = m.id
             LEFT JOIN jobs j ON j.id = {SELECTED_JOB_ID})"
    )
}

const WHITE_PR: &str = concat!(
    "CASE WHEN ",
    can_display_pr_sql!(),
    " THEN coalesce(pr.white_pr, CAST(x.pr_result->>'$.performance_rating.players[0].value' AS REAL)) END"
);
const BLACK_PR: &str = concat!(
    "CASE WHEN ",
    can_display_pr_sql!(),
    " THEN coalesce(pr.black_pr, CAST(x.pr_result->>'$.performance_rating.players[1].value' AS REAL)) END"
);

const WHITE_NET_LUCK: &str = "(ml.white_luck - ml.black_luck)";
const BLACK_NET_LUCK: &str = "(ml.black_luck - ml.white_luck)";

/// `MATCH_COLUMNS` on a library, for an analyzed row `x`, its match `m`, its
/// session `ps` and its match note `a`. Read by [`database_match`].
fn match_columns() -> String {
    format!(
        "coalesce((SELECT r.id FROM study_report_snapshots r WHERE r.session_id = ps.id
             ORDER BY r.game_no DESC, r.created_at DESC LIMIT 1),
             CASE WHEN ps.state->>'phase' = 'match_over'
                 AND json_type(ps.state, '$.review') = 'object' THEN ps.id END),
         ps.id, ps.paused_from_database_id IS NOT NULL, CAST(ps.state->>'phase' AS TEXT),
         m.play_mode, m.play_assisted, m.id, NOT m.collection_only,
         coalesce(m.source_match_no, m.match_no), m.filename, m.format, m.white, m.black,
         m.match_length, m.position_count, m.created_at,
         coalesce(m.source_database_id, m.database_id),
         coalesce(nullif(m.display_name, ''), m.filename), m.played_on, m.tournament, m.round,
         m.place, m.result_state, m.white_score, m.black_score, {WHITE_PR}, {BLACK_PR},
         CAST(x.pr_result->>'$.performance_rating.method' AS TEXT),
         CAST(x.pr_result->>'$.performance_rating.profile' AS TEXT), x.analysis_status,
         (SELECT count(*) FROM match_games g WHERE g.match_uuid = m.id),
         json_array_length(m.import_warnings), coalesce(a.tags, '[]'), coalesce(a.comment, ''),
         m.metadata_version, pr.white_pr, pr.black_pr, coalesce(a.version, 0),
         (SELECT a.profile_id FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
              WHERE mp.match_id = m.id AND mp.side = 0 LIMIT 1),
         (SELECT a.profile_id FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
              WHERE mp.match_id = m.id AND mp.side = 1 LIMIT 1),
         {WHITE_NET_LUCK}, {BLACK_NET_LUCK},
         json_quote(coalesce((SELECT r.state FROM match_review_states r WHERE r.match_id=m.id),'new')),
         m.source_revision, x.analysis_id,
         CASE WHEN x.analysis_id LIKE 'imported:%' THEN
             (SELECT revision FROM imported_analysis_revisions WHERE match_id=m.id)
         ELSE (SELECT revision FROM native_analysis_revisions WHERE job_id=x.selected_job) END"
    )
}

const MATCH_COLUMN_COUNT: usize = 46;

const SHOWN_JOINS: &str = " FROM shown x JOIN matches m ON m.id = x.id
    LEFT JOIN play_sessions ps ON ps.library_match_id = m.id
    LEFT JOIN annotations a ON a.match_uuid = m.id
    LEFT JOIN match_pr_overrides pr ON pr.match_id = m.id
    LEFT JOIN match_luck ml ON ml.match_id = m.id AND ml.source_revision = m.source_revision";

fn database_match(row: &Row<'_>) -> rusqlite::Result<DatabaseMatch> {
    let play_mode = row
        .get::<_, Option<String>>(4)?
        .map(|mode| {
            serde_json::from_value(serde_json::Value::String(mode)).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    4,
                    rusqlite::types::Type::Text,
                    error.into(),
                )
            })
        })
        .transpose()?;
    Ok(DatabaseMatch {
        review_state: row.get::<_, Json<ReviewState>>(42)?.0,
        source_revision: row.get(43)?,
        analysis_id: row.get(44)?,
        analysis_revision: row.get(45)?,
        occurrence: None,
        player_sides: None,
        opponent_player_id: None,
        study_report_id: row.get::<_, Option<Id>>(0)?.map(|id| id.0),
        play_session_id: row.get::<_, Option<Id>>(1)?.map(|id| id.0),
        play_paused: row.get::<_, Flag>(2)?.0,
        play_phase: row.get(3)?,
        play_mode,
        play_assisted: row.get::<_, Flag>(5)?.0,
        id: row.get::<_, Id>(6)?.0,
        source_available: row.get::<_, Flag>(7)?.0,
        match_no: row.get(8)?,
        filename: row.get(9)?,
        format: row.get(10)?,
        white: row.get(11)?,
        black: row.get(12)?,
        white_player_id: row.get::<_, Option<Id>>(38)?.map(|id| id.0),
        black_player_id: row.get::<_, Option<Id>>(39)?.map(|id| id.0),
        match_length: row.get(13)?,
        position_count: row.get(14)?,
        created_at: row.get::<_, Micros>(15)?.0,
        database_id: row.get::<_, Id>(16)?.0,
        display_name: row.get(17)?,
        played_on: row.get(18)?,
        tournament: row.get(19)?,
        round: row.get(20)?,
        place: row.get(21)?,
        result_state: row.get(22)?,
        white_score: row.get(23)?,
        black_score: row.get(24)?,
        white_pr: row.get(25)?,
        black_pr: row.get(26)?,
        pr_method: row.get(27)?,
        pr_profile: row.get(28)?,
        analysis_status: row.get(29)?,
        game_count: row.get(30)?,
        import_warning_count: row.get(31)?,
        tags: row.get::<_, Json<Vec<String>>>(32)?.0,
        comment: row.get(33)?,
        version: row.get(34)?,
        white_pr_override: row.get(35)?,
        black_pr_override: row.get(36)?,
        white_net_luck: row.get(40)?,
        black_net_luck: row.get(41)?,
        annotation_version: row.get(37)?,
    })
}

/// The library row of one match, saved-position context included.
pub(crate) async fn library_match(library: &Store, id: Uuid) -> DomainResult<DatabaseMatch> {
    library
        .read(move |db| -> DomainResult<_> {
            let sql = format!(
                "WITH page AS MATERIALIZED (SELECT m.id AS id FROM matches m WHERE m.id = ?1),
                 {}
                 SELECT {}{SHOWN_JOINS}",
                analysis_ctes("page", "shown"),
                match_columns()
            );
            db.query_row(&sql, [Id(id)], database_match)
                .optional()?
                .ok_or_else(DomainError::missing)
        })
        .await
}

/// Return the matches in the order of `ids`, skipping missing matches.
pub(crate) fn library_matches(
    db: &Connection,
    ids: &[Uuid],
) -> rusqlite::Result<Vec<DatabaseMatch>> {
    let sql = format!(
        "WITH page AS MATERIALIZED (SELECT m.id AS id, r.key AS n
             FROM json_each(?1) r JOIN matches m ON m.id = unhex(r.value)),
         {}
         SELECT {}{SHOWN_JOINS} ORDER BY x.n",
        analysis_ctes("page", "shown"),
        match_columns()
    );
    db.prepare(&sql)?
        .query_map([crate::sqlite_store::codec::Ids(ids)], database_match)?
        .collect()
}

/// The Library's analysis status of `match_ids`. With `changed_job`, only
/// the match that job belongs to, if it is one of them.
pub(crate) async fn library_analysis_statuses_on_library(
    library: &Store,
    match_ids: Vec<Uuid>,
    changed_job: Option<Uuid>,
) -> anyhow::Result<Vec<(Uuid, Option<String>)>> {
    library
        .read(move |db| analysis_statuses(db, &match_ids, changed_job))
        .await
}

/// `unrated_match_ids` on a library.
pub(crate) async fn unrated_match_ids_on_library(
    library: &Store,
    player_id: Uuid,
    virtual_profile: bool,
) -> DomainResult<Vec<Uuid>> {
    use crate::player_insights::{InsightPlayer, PlayerStatsQuery};
    let player = if virtual_profile {
        InsightPlayer::Virtual(player_id)
    } else {
        InsightPlayer::Profile(player_id)
    };
    library
        .read(move |db| -> DomainResult<_> {
            Ok(scoped_unrated(db, &PlayerStatsQuery::new(player))?)
        })
        .await
}

/// Apply the report window before testing whether a side can receive a new PR.
pub(crate) fn scoped_unrated(
    db: &Connection,
    query: &crate::player_insights::PlayerStatsQuery,
) -> rusqlite::Result<Vec<Uuid>> {
    use crate::player_insights::{
        InsightPlayer,
        sqlite::{ScopeParams, scope_sql},
    };
    let virtual_profile = matches!(query.player, InsightPlayer::Virtual(_));
    let params = ScopeParams::from_query(query);
    let sql = format!(
                "WITH {selection}, sides AS MATERIALIZED ({sides}),
                 candidates AS MATERIALIZED (SELECT m.id, m.played_on, m.source_revision
                     FROM matches m JOIN scoped sel ON sel.id=m.id
                     WHERE m.id IN (SELECT match_id FROM sides)),
                 {analyzed}
                 SELECT x.id FROM analyzed x
                 WHERE coalesce(x.analysis_status, '') NOT IN ('queued', 'running', 'completed')
                   AND NOT EXISTS (SELECT 1 FROM jobs j
                       WHERE j.match_uuid = x.id AND j.source_revision = x.source_revision
                         AND j.kind = 'match' AND j.game_no IS NULL AND j.status = 'completed')
                   AND EXISTS (SELECT 1 FROM sides s WHERE s.match_id = x.id AND CASE s.side
                       WHEN 0 THEN x.pr_result->>'$.performance_rating.players[0].value'
                       WHEN 1 THEN x.pr_result->>'$.performance_rating.players[1].value' END IS NULL)
                 ORDER BY x.played_on DESC NULLS LAST, x.id",
                selection=scope_sql(query),
                sides = crate::player_scope::sqlite::sides(virtual_profile, true),
                analyzed = analysis_ctes("candidates", "analyzed"),
            );
    db.prepare(&sql)?
        .query_map(params.values(), |row| Ok(row.get::<_, Id>(0)?.0))?
        .collect()
}

/// Shared by the collection counter and queue preparation. The outer match is m.
pub(crate) const ELIGIBLE: &str = concat!(
    "NOT m.collection_only AND NOT EXISTS (SELECT 1 FROM play_sessions ps
      WHERE ps.library_match_id=m.id AND (ps.paused_from_database_id IS NOT NULL OR ",
    active_competition_sqlite!("ps"),
    ")) AND NOT EXISTS (SELECT 1 FROM jobs j WHERE j.match_uuid=m.id
      AND j.source_revision=m.source_revision AND j.kind='match' AND j.game_no IS NULL
      AND j.status IN ('queued','running','completed'))
      AND NOT EXISTS (SELECT 1 FROM imported_analyses a WHERE a.match_uuid=m.id
      AND a.kind IN ('checker','cube') AND nd_analysis_has_values(a.data))"
);

pub(crate) async fn unanalyzed_match_ids_on_library(
    library: &Store,
    database_id: Option<Uuid>,
) -> DomainResult<Vec<Uuid>> {
    filtered_analysis_ids(
        library,
        LibraryQuery {
            database_id,
            ..Default::default()
        },
    )
    .await
}

pub(crate) async fn filtered_analysis_ids(
    library: &Store,
    mut p: LibraryQuery,
) -> DomainResult<Vec<Uuid>> {
    let (plan, _) = prepare_browse_plan(&mut p)?;
    refresh_decisions(library, &p).await?;
    let mut q = filtered_query(&plan, &p, "DISTINCT m.id")?;
    q.push(&format!(
        " AND {ELIGIBLE} ORDER BY m.played_on DESC NULLS LAST, m.created_at DESC, m.id"
    ));
    library
        .read(move |db| -> DomainResult<_> {
            let mut statement = db.prepare(&q.text)?;
            let rows = statement.query_map(rusqlite::params_from_iter(&q.params), |row| {
                Ok(row.get::<_, Id>(0)?.0)
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
}

async fn refresh_decisions(library: &Store, p: &LibraryQuery) -> DomainResult<()> {
    if p.refinements.loss_milli.is_some() {
        crate::recurring_mistakes::sqlite::refresh_scope_opt(library, p.database_id, None, false)
            .await?;
    }
    Ok(())
}

/// [`library_analysis_statuses_on_library`] inside a read the caller holds.
pub(crate) fn analysis_statuses(
    db: &Connection,
    match_ids: &[Uuid],
    changed_job: Option<Uuid>,
) -> anyhow::Result<Vec<(Uuid, Option<String>)>> {
    let mut sql = Sql::default();
    let ids = match_ids
        .iter()
        .map(|id| sql.bind(uuid(*id)))
        .collect::<Vec<_>>()
        .join(", ");
    sql.push(&format!(
        "WITH page AS MATERIALIZED (SELECT m.id AS id FROM matches m WHERE m.id IN ({ids})"
    ));
    if let Some(job) = changed_job {
        let job = sql.bind(uuid(job));
        sql.push(&format!(
            " AND m.id = (SELECT coalesce(j.match_uuid, p.match_uuid) FROM jobs j
                 LEFT JOIN positions p ON p.id = j.position_uuid
                 WHERE j.kind IN ('match', 'analysis') AND j.id = {job})"
        ));
    }
    sql.push(&format!(
        "), {} SELECT x.id, x.analysis_status FROM shown x",
        analysis_ctes("page", "shown")
    ));
    let mut statement = db.prepare(&sql.text)?;
    let rows = statement.query_map(rusqlite::params_from_iter(&sql.params), |row| {
        Ok((row.get::<_, Id>(0)?.0, row.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The sides of the scoped player in match `m`: 1 White, 2 Black, 3 both.
fn sides_expr(virtual_profile: bool, player: &str) -> String {
    format!(
        "(SELECT max(mp.side = 0) + 2 * max(mp.side = 1) {}{player})",
        crate::player_scope::match_sides_from(virtual_profile)
    )
}

/// The SQLite expression of a plan's sort. Analysis sorts read the analyzed
/// row `x`; player sorts read `sides`.
fn sort_expr(sort: &str, sides: &str, rated: bool) -> String {
    const SCORE: &str = "CASE WHEN m.white_score IS NOT NULL AND m.black_score IS NOT NULL
        THEN (m.white_score << 32) + m.black_score END";
    match sort {
        "occurrence_database" if rated => "nd_lower(x.occurrence_database_name)".into(),
        "occurrence_game" if rated => "x.occurrence_game_no".into(),
        "occurrence_move" if rated => "x.occurrence_move_no".into(),
        "occurrence_database" => "nd_lower(occurrence_db.name)".into(),
        "occurrence_game" => "hit.game_no".into(),
        "occurrence_move" => "hit.ply".into(),
        "id" | "match_no" => "m.match_no".into(),
        "created_at" => "m.created_at".into(),
        "played_at" => "m.played_on".into(),
        "name" => "nd_lower(coalesce(nullif(m.display_name, ''), m.filename))".into(),
        "white" => "nd_lower(m.white)".into(),
        "black" => "nd_lower(m.black)".into(),
        "match_length" => "m.match_length".into(),
        "tournament" => "nd_lower(nullif(m.tournament, ''))".into(),
        "round" => "nd_lower(nullif(m.round, ''))".into(),
        "place" => "nd_lower(nullif(m.place, ''))".into(),
        "play_mode" => "m.play_mode".into(),
        "format" => "nd_lower(m.format)".into(),
        "position_count" => "m.position_count".into(),
        "game_count" => "(SELECT count(*) FROM match_games g WHERE g.match_uuid = m.id)".into(),
        "white_net_luck" => WHITE_NET_LUCK.into(),
        "black_net_luck" => BLACK_NET_LUCK.into(),
        "analysis_status" => "x.analysis_status".into(),
        "tags" => "nd_lower(nullif((SELECT group_concat(t.value, ', ' ORDER BY t.key)
            FROM json_each(a.tags) t), ''))"
            .into(),
        "comment" => "nd_lower(nullif(a.comment, ''))".into(),
        "score" => SCORE.into(),
        "result" => "m.result_state".into(),
        "white_pr" => WHITE_PR.into(),
        "black_pr" => BLACK_PR.into(),
        "opponent" => {
            format!("CASE {sides} WHEN 1 THEN nd_lower(m.black) WHEN 2 THEN nd_lower(m.white) END")
        }
        "player_score" => format!(
            "CASE WHEN m.white_score IS NOT NULL AND m.black_score IS NOT NULL THEN
                CASE {sides} WHEN 2 THEN (m.black_score << 32) + m.white_score
                ELSE (m.white_score << 32) + m.black_score END END"
        ),
        "player_pr" => format!(
            "CASE {sides} WHEN 1 THEN {WHITE_PR} WHEN 2 THEN {BLACK_PR}
                ELSE CASE WHEN {WHITE_PR} IS NULL THEN {BLACK_PR}
                    WHEN {BLACK_PR} IS NULL THEN {WHITE_PR}
                    ELSE ({WHITE_PR} + {BLACK_PR}) / 2 END END"
        ),
        _ => unreachable!("sort_spec accepted {sort}"),
    }
}

/// A score pair packed for sorting: White's (or the player's) score in the
/// high 32 bits.
fn packed_score(key: &str) -> Option<i64> {
    let (high, low) = key.strip_prefix('{')?.strip_suffix('}')?.split_once(',')?;
    Some((high.parse::<i64>().ok()? << 32) + low.parse::<i64>().ok()?)
}

/// The SQL value a cursor key stands for.
fn key_value(key: &str, cast: &str) -> DomainResult<Value> {
    let invalid = || DomainError::invalid("Cursor contains an invalid sort value");
    Ok(match cast {
        "integer" | "bigint" => Value::Integer(key.parse().map_err(|_| invalid())?),
        "integer[]" => Value::Integer(packed_score(key).ok_or_else(invalid)?),
        "float8" => Value::Real(key.parse().map_err(|_| invalid())?),
        "timestamptz" => Value::Integer(
            DateTime::parse_from_str(key, "%Y-%m-%d %H:%M:%S%.f%#z")
                .map_err(|_| invalid())?
                .timestamp_micros(),
        ),
        _ => Value::Text(key.to_owned()),
    })
}

/// A sort value as cursor text, written the way PostgreSQL prints it.
fn key_text(value: ValueRef<'_>, cast: &str) -> rusqlite::Result<Option<String>> {
    let integer = || value.as_i64();
    Ok(match value {
        ValueRef::Null => None,
        _ => Some(match cast {
            "integer" | "bigint" => integer()?.to_string(),
            "integer[]" => {
                let packed = integer()?;
                format!("{{{},{}}}", packed >> 32, packed & 0xffff_ffff)
            }
            "float8" => value.as_f64()?.to_string(),
            "timestamptz" => {
                let micros = integer()?;
                let instant = DateTime::from_timestamp_micros(micros)
                    .ok_or(rusqlite::types::FromSqlError::OutOfRange(micros))
                    .map_err(|error| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Integer,
                            error.into(),
                        )
                    })?;
                let fraction = format!("{:06}", instant.timestamp_subsec_micros());
                let fraction = fraction.trim_end_matches('0');
                let seconds = instant.format("%Y-%m-%d %H:%M:%S");
                if fraction.is_empty() {
                    format!("{seconds}+00")
                } else {
                    format!("{seconds}.{fraction}+00")
                }
            }
            _ => value.as_str()?.to_owned(),
        }),
    })
}

/// `library_filters` on a library, for a match `m`, its session `ps` and
/// an occurrence `hit`.
fn note_owners(q: &mut Sql, predicate: &str) {
    q.push(&format!(
        " AND m.id IN (SELECT {} FROM {} WHERE {predicate})",
        crate::annotations::ANNOTATION_MATCH_UUID_EXPR,
        crate::annotations::ANNOTATION_MATCH_JOIN_SQL
    ));
}

fn filters(
    q: &mut Sql,
    p: &LibraryQuery,
    date_field: &str,
    player: Option<(&str, bool)>,
) -> DomainResult<()> {
    let like = |q: &mut Sql, expr: &str, value: &Option<String>| {
        if let Some(v) = value.as_deref().filter(|v| !v.trim().is_empty()) {
            let pattern = q.bind(literal_pattern(v.trim()));
            q.push(&format!(" AND {expr} LIKE {pattern} ESCAPE '\\'"));
        }
    };
    if let Some(ids) = &p.comparison_match_ids {
        let ids = q.bind(Ids(ids).json());
        q.push(&format!(
            " AND m.id IN (SELECT unhex(value) FROM json_each({ids}))"
        ));
    }
    if let Some(id) = p.database_id {
        let id = q.bind(uuid(id));
        q.push(&format!(" AND m.database_id = {id}"));
    }
    if let Some(v) = p.q.as_deref().filter(|v| !v.trim().is_empty()) {
        let pattern = q.bind(literal_pattern(v.trim()));
        q.push(&format!(
            " AND m.id IN (SELECT id FROM matches WHERE search_text LIKE {pattern} ESCAPE '\\'
                 OR nd_lower(display_name) LIKE {pattern} ESCAPE '\\'
                 OR nd_lower(tournament) LIKE {pattern} ESCAPE '\\'
                 OR nd_lower(round) LIKE {pattern} ESCAPE '\\'
                 UNION SELECT {} FROM {} WHERE a.search_text LIKE {pattern} ESCAPE '\\')",
            crate::annotations::ANNOTATION_MATCH_UUID_EXPR,
            crate::annotations::ANNOTATION_MATCH_JOIN_SQL,
        ));
    }
    if let Some((player, virtual_profile)) = player {
        q.push(&format!(
            " AND EXISTS(SELECT 1 {}{player})",
            crate::player_scope::match_sides_from(virtual_profile)
        ));
    }
    if let Some(v) = p.player.as_deref().filter(|v| !v.trim().is_empty()) {
        let pattern = q.bind(literal_pattern(v.trim()));
        q.push(&format!(
            " AND (nd_lower(m.white) LIKE {pattern} ESCAPE '\\'
                 OR nd_lower(m.black) LIKE {pattern} ESCAPE '\\')"
        ));
    }
    if date_field == "played" {
        if let Some(v) = p.date_from {
            // A year-only match overlaps any date range that intersects that year.
            let year = q.bind(v.format("%Y").to_string());
            let date = q.bind(v.to_string());
            q.push(&format!(
                " AND m.played_on >= {year} AND (length(m.played_on) = 4 OR m.played_on >= {date})"
            ));
        }
        if let Some(v) = p.date_to {
            let v = q.bind(v.to_string());
            q.push(&format!(" AND m.played_on <= {v}"));
        }
    } else {
        let micros = |date: NaiveDate| {
            date.and_hms_opt(0, 0, 0)
                .expect("midnight exists")
                .and_utc()
                .timestamp_micros()
        };
        if let Some(v) = p.date_from {
            let v = q.bind(micros(v));
            q.push(&format!(" AND m.created_at >= {v}"));
        }
        if let Some(v) = p.date_to {
            let end = v
                .succ_opt()
                .ok_or_else(|| DomainError::invalid("date_to is out of range"))?;
            let end = q.bind(micros(end));
            q.push(&format!(" AND m.created_at < {end}"));
        }
    }
    like(q, "nd_lower(m.tournament)", &p.tournament);
    like(q, "nd_lower(m.round)", &p.round);
    like(q, "nd_lower(m.place)", &p.place);
    like(
        q,
        "nd_lower(coalesce(nullif(m.display_name, ''), m.filename))",
        &p.match_name,
    );
    // A tag and a comment can belong to different notes on the same match.
    if let Some(v) = p.tag.as_ref() {
        let tag = q.bind(normalize_tag(v)?);
        note_owners(
            q,
            &format!("EXISTS(SELECT 1 FROM json_each(a.tags) t WHERE t.value={tag})"),
        );
    }
    if let Some(v) = p.comment.as_ref() {
        let pattern = q.bind(literal_pattern(v));
        note_owners(
            q,
            &format!("nd_lower(a.comment) LIKE {pattern} ESCAPE '\\'"),
        );
    }
    if let Some(state) = p.refinements.review {
        match state {
            ReviewState::New => {
                q.push(
                    " AND NOT EXISTS(SELECT 1 FROM match_review_states r WHERE r.match_id=m.id)",
                );
            }
            _ => {
                let key = q.bind(state.key().to_owned());
                q.push(&format!(
                    " AND m.id IN (SELECT match_id FROM match_review_states WHERE state={key})"
                ));
            }
        }
    }
    if let Some(days) = p.refinements.recent_days {
        let start = Utc::now().date_naive() - chrono::Days::new(u64::from(days) - 1);
        let since = q.bind(
            start
                .and_hms_opt(0, 0, 0)
                .expect("midnight exists")
                .and_utc()
                .timestamp_micros(),
        );
        q.push(&format!(" AND m.created_at >= {since}"));
    }
    if let Some(milli) = p.refinements.loss_milli {
        let loss = q.bind(f64::from(milli) / 1000.);
        q.push(&format!(
            " AND m.id IN (SELECT match_id FROM decision_index WHERE equity_loss >= {loss})"
        ));
    }
    if let Some(v) = &p.position_id {
        let v = q.bind(v.clone());
        q.push(&format!(
            " AND (ps.id IS NULL OR NOT {}) AND hit.position_id = {v}",
            active_competition_sqlite!("ps")
        ));
    }
    if let Some(v) = &p.match_type {
        q.push(if v == "money" {
            " AND m.match_length = 0"
        } else {
            " AND m.match_length > 0"
        });
    }
    if let Some(v) = &p.result {
        match v.as_str() {
            "player_won" | "player_lost" => {
                let (id, virtual_player) =
                    player.ok_or_else(|| DomainError::invalid("Missing player"))?;
                let sides = sides_expr(virtual_player, id);
                let op = if v == "player_won" { ">" } else { "<" };
                q.push(&format!(
                    " AND m.result_state='completed' AND
                  (CASE {sides} WHEN 1 THEN m.white_score-m.black_score
                    WHEN 2 THEN m.black_score-m.white_score END) {op} 0"
                ));
            }
            "white_won" | "black_won" | "draw" => {
                q.push(" AND m.result_state = 'completed' AND m.white_score IS NOT NULL")
                    .push(" AND m.black_score IS NOT NULL AND m.white_score")
                    .push(match v.as_str() {
                        "white_won" => " > ",
                        "black_won" => " < ",
                        _ => " = ",
                    })
                    .push("m.black_score");
            }
            _ => {
                let v = q.bind(v.clone());
                q.push(&format!(" AND m.result_state = {v}"));
            }
        }
    }
    if let Some(v) = p.match_points_min {
        let v = q.bind(i64::from(v));
        q.push(&format!(" AND m.match_length >= {v}"));
    }
    if let Some(v) = p.match_points_max {
        let v = q.bind(i64::from(v));
        q.push(&format!(" AND m.match_length <= {v}"));
    }
    if let Some(has_warnings) = p.has_warnings {
        if has_warnings {
            q.push(" AND json_array_length(m.import_warnings) > 0");
        } else {
            q.push(" AND json_array_length(m.import_warnings) = 0");
        }
    }
    if let Some(v) = p.format.as_deref().filter(|v| !v.trim().is_empty()) {
        let v = q.bind(v.trim().to_string());
        q.push(&format!(" AND nd_lower(m.format) = nd_lower({v})"));
    }
    Ok(())
}

/// Filters that depend on resolved analysis status or visible PR values,
/// applied to the `rated x JOIN matches m LEFT JOIN match_pr_overrides pr
/// LEFT JOIN play_sessions ps` relation.
fn analysis_filters(q: &mut Sql, p: &LibraryQuery, player: Option<(&str, bool)>) {
    if p.refinements.engine.is_some() || p.refinements.min_plies.is_some() {
        q.push(" AND EXISTS (SELECT 1 FROM jobs j WHERE j.id=x.selected_job");
        if let Some(engine) = &p.refinements.engine {
            let value = q.bind(engine.clone());
            q.push(&format!(
                " AND coalesce(j.engine_snapshot->>'engine_id','gnubg')={value}"
            ));
        }
        if let Some(depth) = p.refinements.min_plies {
            let value = q.bind(i64::from(depth));
            q.push(&format!(" AND j.plies >= {value}"));
        }
        q.push(")");
    }
    if let Some(status) = p.analysis_status.as_deref() {
        match status {
            "none" => q.push(" AND x.analysis_status IS NULL"),
            "active" => q.push(" AND x.analysis_status IN ('queued', 'running')"),
            other => {
                let v = q.bind(other.to_string());
                q.push(&format!(" AND x.analysis_status = {v}"))
            }
        };
    }
    if p.pr_min.is_some() || p.pr_max.is_some() {
        let min_param = p.pr_min.map(|v| q.bind(v));
        let max_param = p.pr_max.map(|v| q.bind(v));
        let side_cond = |expr: &str| {
            let mut cond = format!("{expr} IS NOT NULL");
            if let Some(min_p) = &min_param {
                cond.push_str(&format!(" AND {expr} >= {min_p}"));
            }
            if let Some(max_p) = &max_param {
                cond.push_str(&format!(" AND {expr} <= {max_p}"));
            }
            cond
        };
        let white_cond = side_cond(WHITE_PR);
        let black_cond = side_cond(BLACK_PR);
        if let Some((id, v)) = player {
            let sides = sides_expr(v, id);
            q.push(&format!(
                " AND (({white_cond} AND ({sides} & 1)<>0) OR ({black_cond} AND ({sides} & 2)<>0))"
            ));
        } else {
            q.push(&format!(" AND (({white_cond}) OR ({black_cond}))"));
        }
    }
}

const OCCURRENCE_JOIN: &str = " JOIN positions hit ON hit.match_uuid = m.id
    JOIN databases occurrence_db ON occurrence_db.id = m.database_id";
const OCCURRENCE_COLUMNS: &str = ", hit.id AS occurrence_id, hit.ordinal AS occurrence_ordinal,
    hit.game_no AS occurrence_game_no, hit.ply AS occurrence_move_no,
    occurrence_db.name AS occurrence_database_name";
const CARRIED_OCCURRENCE_COLUMNS: &str = ", x.occurrence_id, x.occurrence_ordinal,
    x.occurrence_game_no, x.occurrence_move_no, x.occurrence_database_name";
const PLAY_JOIN: &str = " LEFT JOIN play_sessions ps ON ps.library_match_id = m.id";
const NOTE_JOIN: &str = " LEFT JOIN annotations a ON a.match_uuid = m.id";
const LUCK_JOIN: &str =
    " LEFT JOIN match_luck ml ON ml.match_id = m.id AND ml.source_revision = m.source_revision";

/// The matches the filters select, before cursor and page.
fn from_filtered(
    q: &mut Sql,
    plan: &BrowsePlan,
    p: &LibraryQuery,
    player: Option<(&str, bool)>,
    note_join: bool,
    luck_join: bool,
) -> DomainResult<()> {
    q.push(" FROM matches m");
    if plan.occurrences {
        q.push(PLAY_JOIN);
    }
    if note_join {
        q.push(NOTE_JOIN);
    }
    if luck_join {
        q.push(LUCK_JOIN);
    }
    if plan.occurrences {
        q.push(OCCURRENCE_JOIN);
    }
    q.push(" WHERE NOT m.collection_only");
    filters(q, p, &plan.date_field, player)
}

/// The rows after the cursor; `id`, `ordinal` and `hit` name the row's match
/// id and occurrence.
fn after_cursor(
    q: &mut Sql,
    expr: &str,
    plan: &BrowsePlan,
    c: &LibraryCursor,
    key: Option<Value>,
    [id, ordinal, hit]: [&str; 3],
) {
    let after = match &c.occurrence {
        Some(o) => {
            let (cid, cord, chit) = (
                q.bind(uuid(c.id)),
                q.bind(i64::from(o.ordinal)),
                q.bind(uuid(o.id)),
            );
            format!("({id}, {ordinal}, {hit}) > ({cid}, {cord}, {chit})")
        }
        None => format!("{id} > {}", q.bind(uuid(c.id))),
    };
    match key {
        Some(key) => {
            let key = q.bind(key);
            let op = if plan.direction == "asc" { ">" } else { "<" };
            q.push(&format!(
                " AND ({expr} {op} {key} OR {expr} IS NULL OR ({expr} = {key} AND {after}))"
            ));
        }
        None => {
            q.push(&format!(" AND ({expr} IS NULL AND {after})"));
        }
    }
}

/// The value of the sort at an anchor cursor's row, or an error when the row
/// has left the filters.
fn anchor_key(
    db: &Connection,
    plan: &BrowsePlan,
    p: &LibraryQuery,
    c: &LibraryCursor,
) -> DomainResult<Option<String>> {
    let mut q = Sql::default();
    let player = p
        .player_scope()
        .map(|(id, virtual_profile)| (q.bind(uuid(id)), virtual_profile));
    let player = player
        .as_ref()
        .map(|(id, virtual_profile)| (id.as_str(), *virtual_profile));
    let sides = player.map(|(id, v)| sides_expr(v, id)).unwrap_or_default();
    let expr = sort_expr(&plan.sort, &sides, false);
    q.push(&format!("SELECT {expr}"));
    from_filtered(&mut q, plan, p, player, true, plan.sort_uses_luck)?;
    let id = q.bind(uuid(c.id));
    q.push(&format!(" AND m.id = {id}"));
    if let Some(o) = &c.occurrence {
        let (hit, ordinal) = (q.bind(uuid(o.id)), q.bind(i64::from(o.ordinal)));
        q.push(&format!(" AND hit.id = {hit} AND hit.ordinal = {ordinal}"));
    }
    db.query_row(&q.text, rusqlite::params_from_iter(&q.params), |row| {
        row.get::<_, Option<String>>(0)
    })
    .optional()?
    .ok_or_else(|| DomainError::invalid("Cursor anchor is missing from the current filters"))
}

/// `browse` on a library.
pub(crate) async fn browse_library(
    library: &Store,
    mut p: LibraryQuery,
) -> DomainResult<LibraryPage> {
    let (plan, after) = prepare_browse_plan(&mut p)?;
    let cursor = decode_browse_cursor(after, &plan)?;
    refresh_decisions(library, &p).await?;
    library
        .read(move |db| -> DomainResult<_> { browse_on(db, &plan, &p, cursor, None) })
        .await
}

/// Stream the full profile in browse order from one read snapshot. The same
/// filters, PR resolution and side projection apply as on numbered pages.
pub(crate) async fn visit_player_matches(
    library: &Store,
    mut query: LibraryQuery,
    mut visit: impl FnMut(DatabaseMatch) -> Result<(), crate::domain_error::DomainError>
    + Send
    + 'static,
) -> DomainResult<()> {
    if query.player_id.is_none() && query.virtual_player_id.is_none() {
        return Err(DomainError::invalid("A player is required"));
    }
    query.page = None;
    query.after = None;
    let (plan, _) = prepare_browse_plan(&mut query)?;
    refresh_decisions(library, &query).await?;
    library
        .read(move |db| -> DomainResult<_> {
            browse_on(db, &plan, &query, None, Some(&mut visit))?;
            Ok(())
        })
        .await
}

// Sorting has no effect on eligibility or total counts.
/// Compute the distribution only on demand. A position search can return
/// multiple occurrences for one match, which must count only once here.
pub(crate) async fn library_insights(
    library: &Store,
    mut p: LibraryQuery,
) -> DomainResult<LibraryInsights> {
    let (plan, _) = prepare_browse_plan(&mut p)?;
    refresh_decisions(library, &p).await?;
    let projection = if plan.filters_use_analysis {
        "DISTINCT m.id,x.analysis_status"
    } else {
        "DISTINCT m.id"
    };
    let mut q = filtered_query(&plan, &p, projection)?;
    let source = if plan.filters_use_analysis {
        "rated_scope AS (SELECT * FROM scope)".to_owned()
    } else {
        analysis_ctes("scope", "rated_scope")
    };
    let names = if let Some((id, v)) = p.player_scope() {
        let sides = sides_expr(v, &q.bind(uuid(id)));
        format!(
            "SELECT CASE {sides} WHEN 1 THEN m.black WHEN 2 THEN m.white END AS name FROM rated_scope r JOIN matches m ON m.id=r.id"
        )
    } else {
        "SELECT white AS name FROM rated_scope r JOIN matches m ON m.id=r.id
          UNION ALL SELECT black FROM rated_scope r JOIN matches m ON m.id=r.id"
            .to_owned()
    };
    q.text=format!("WITH scope AS MATERIALIZED ({}), {source},
        names AS ({names}),
        leaders AS (SELECT name,count(*) AS n FROM names WHERE trim(name)<>'' GROUP BY name ORDER BY n DESC,name LIMIT 5),
        months AS (SELECT strftime('%Y-%m',m.created_at/1000000,'unixepoch') AS month,count(*) AS n
                   FROM rated_scope r JOIN matches m ON m.id=r.id GROUP BY month ORDER BY month DESC LIMIT 6)
        SELECT 'status',coalesce(analysis_status,''),count(*) FROM rated_scope GROUP BY analysis_status
        UNION ALL SELECT 'month',month,n FROM months
        UNION ALL SELECT 'name',name,n FROM leaders",q.text);
    library
        .read(move |db| -> DomainResult<_> {
            let mut stmt = db.prepare(&q.text)?;
            let mut rows = stmt.query(rusqlite::params_from_iter(&q.params))?;
            let mut out = LibraryInsights::default();
            while let Some(row) = rows.next()? {
                let label: String = row.get(1)?;
                let n: i64 = row.get(2)?;
                match row.get::<_, String>(0)?.as_str() {
                    "month" => out.months.push((label, n)),
                    "name" => out.players.push((label, n)),
                    _ => {
                        out.total += n;
                        match label.as_str() {
                            "completed" => out.completed += n,
                            "imported" => out.imported += n,
                            "partial" => out.partial += n,
                            _ => {}
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
}

fn filtered_query(plan: &BrowsePlan, p: &LibraryQuery, projection: &str) -> DomainResult<Sql> {
    let mut q = Sql::default();
    let player = p.player_scope().map(|(id, v)| (q.bind(uuid(id)), v));
    let player_ref = player.as_ref().map(|(id, v)| (id.as_str(), *v));
    if plan.filters_use_analysis {
        q.push("WITH candidates AS MATERIALIZED (SELECT m.id AS id");
        from_filtered(&mut q, plan, p, player_ref, false, false)?;
        q.push(&format!(
            "), {} SELECT {projection} FROM rated x JOIN matches m ON m.id = x.id
                     LEFT JOIN match_pr_overrides pr ON pr.match_id = m.id
                     LEFT JOIN play_sessions ps ON ps.library_match_id = m.id WHERE true",
            analysis_ctes("candidates", "rated")
        ));
        analysis_filters(&mut q, p, player_ref);
    } else {
        q.push(&format!("SELECT {projection}"));
        from_filtered(&mut q, plan, p, player_ref, false, false)?;
    }
    Ok(q)
}

fn browse_on(
    db: &Connection,
    plan: &BrowsePlan,
    p: &LibraryQuery,
    cursor: Option<LibraryCursor>,
    mut visit: Option<
        &mut dyn FnMut(DatabaseMatch) -> Result<(), crate::domain_error::DomainError>,
    >,
) -> DomainResult<LibraryPage> {
    let cursor = match cursor {
        Some(mut c) => {
            if c.anchor {
                c.key = anchor_key(db, plan, p, &c)?;
            }
            check_cursor_key(&c, plan)?;
            let key = c
                .key
                .as_deref()
                .map(|key| key_value(key, plan.cast))
                .transpose()?;
            Some((c, key))
        }
        None => None,
    };
    let total = match plan.offset {
        Some(_) => {
            let q = filtered_query(plan, p, "count(*)")?;
            Some(
                db.query_row(&q.text, rusqlite::params_from_iter(&q.params), |row| {
                    row.get::<_, i64>(0)
                })?,
            )
        }
        None => None,
    };

    let mut q = Sql::default();
    let player = p.player_scope().map(|(id, v)| (q.bind(uuid(id)), v));
    let player = player.as_ref().map(|(id, v)| (id.as_str(), *v));
    let sides = player.map(|(id, v)| sides_expr(v, id)).unwrap_or_default();
    let expr = sort_expr(&plan.sort, &sides, plan.uses_analysis);
    let order = plan.sort_order();
    let occurrence_columns = if plan.occurrences {
        OCCURRENCE_COLUMNS
    } else {
        ""
    };
    let carried = if plan.occurrences {
        CARRIED_OCCURRENCE_COLUMNS
    } else {
        ""
    };
    q.push("WITH ");
    if plan.uses_analysis {
        // Every matching row needs its analysis before filtering or sorting.
        q.push(&format!(
            "candidates AS MATERIALIZED (SELECT m.id AS id{occurrence_columns}"
        ));
        from_filtered(&mut q, plan, p, player, false, false)?;
        q.push(&format!(
            "), {}, page AS MATERIALIZED (SELECT x.id{carried}, x.selected_job,x.analysis_id,x.pr_result,x.analysis_status, {expr} AS page_sort
                 FROM rated x JOIN matches m ON m.id = x.id
                 LEFT JOIN match_pr_overrides pr ON pr.match_id = m.id
                 LEFT JOIN play_sessions ps ON ps.library_match_id = m.id",
            analysis_ctes("candidates", "rated")
        ));
        if plan.compact {
            q.push(NOTE_JOIN);
        }
        if plan.sort_uses_luck {
            q.push(LUCK_JOIN);
        }
        q.push(" WHERE true");
        analysis_filters(&mut q, p, player);
        if let Some((c, key)) = &cursor {
            after_cursor(
                &mut q,
                &expr,
                plan,
                c,
                key.clone(),
                ["x.id", "x.occurrence_ordinal", "x.occurrence_id"],
            );
        }
        q.push(&format!(" ORDER BY page_sort{order}, x.id ASC"));
        if plan.occurrences {
            q.push(", x.occurrence_ordinal ASC, x.occurrence_id ASC");
        }
    } else {
        // Sort and limit narrow rows before reading notes, games and analysis.
        q.push(&format!(
            "page AS MATERIALIZED (SELECT m.id AS id{occurrence_columns}, {expr} AS page_sort"
        ));
        from_filtered(&mut q, plan, p, player, plan.compact, plan.sort_uses_luck)?;
        if let Some((c, key)) = &cursor {
            after_cursor(
                &mut q,
                &expr,
                plan,
                c,
                key.clone(),
                ["m.id", "hit.ordinal", "hit.id"],
            );
        }
        q.push(&format!(" ORDER BY {expr}{order}, m.id ASC"));
        if plan.occurrences {
            q.push(", hit.ordinal ASC, hit.id ASC");
        }
    }
    let limit = q.bind(if visit.is_some() { -1 } else { plan.limit + 1 });
    let offset = q.bind(plan.offset.unwrap_or(0));
    q.push(&format!(" LIMIT {limit} OFFSET {offset}), "));
    if plan.uses_analysis {
        q.push("shown AS (SELECT * FROM page)");
    } else {
        q.push(&analysis_ctes("page", "shown"));
    }
    q.push(&format!("SELECT {}, x.page_sort{carried}", match_columns()));
    if let Some((id, virtual_profile)) = player {
        let sides_from = crate::player_scope::match_sides_from(virtual_profile);
        q.push(&format!(
            ", (SELECT json_group_array(side) FROM (SELECT DISTINCT mp.side AS side {sides_from}{id}
                 ORDER BY mp.side)),
               (SELECT a.profile_id FROM match_players o JOIN player_aliases a ON a.id = o.alias_id
                 WHERE o.match_id = m.id AND o.side NOT IN (SELECT mp.side {sides_from}{id})
                 ORDER BY o.side LIMIT 1)"
        ));
    }
    q.push(SHOWN_JOINS);
    q.push(&format!(" ORDER BY x.page_sort{order}, x.id ASC"));
    if plan.occurrences {
        q.push(", x.occurrence_ordinal ASC, x.occurrence_id ASC");
    }

    let mut statement = db.prepare(&q.text)?;
    let mut rows = statement.query(rusqlite::params_from_iter(&q.params))?;
    let mut page = Vec::new();
    while let Some(row) = rows.next()? {
        let mut item = database_match(row)?;
        let key = key_text(row.get_ref(MATCH_COLUMN_COUNT)?, plan.cast)?;
        let mut next = MATCH_COLUMN_COUNT + 1;
        let occurrence = if plan.occurrences {
            let id = row.get::<_, Id>(next)?.0;
            item.occurrence = Some(LibraryOccurrence {
                id,
                game_no: row.get(next + 2)?,
                move_no: row.get(next + 3)?,
                database_name: row.get(next + 4)?,
            });
            let ordinal = row.get(next + 1)?;
            next += 5;
            Some(OccurrenceCursor { id, ordinal })
        } else {
            None
        };
        if player.is_some() {
            item.player_sides = Some(row.get::<_, Json<Vec<i16>>>(next)?.0);
            item.opponent_player_id = row.get::<_, Option<Id>>(next + 1)?.map(|id| id.0);
        }
        if let Some(accept) = &mut visit {
            accept(item)?;
            continue;
        }
        page.push(BrowseRow {
            item,
            occurrence,
            key,
        });
    }
    assemble_page(page, plan, total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{
        query_tests,
        test_support::{MISSING_GNUBG, OnLibrary},
    };

    #[tokio::test]
    async fn annotation_counts_scan_notes_once_even_when_sorting_by_analysis() {
        let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let size = if query_tests::benchmark() {
            10_000
        } else {
            1_000
        };
        app.store().write(move|tx|->anyhow::Result<()>{
            query_tests::matches(tx,size)?;
            tx.execute("INSERT INTO annotations (id,match_uuid,tags,comment,version,updated_at)
                SELECT id,id,CASE WHEN match_no%100=0 THEN json_array('race') ELSE '[]' END,'note',1,0
                FROM matches WHERE match_no%5=0",[])?;
            Ok(())
        }).await.unwrap();
        app.store().read(move|db|->DomainResult<()>{
            for (tag,comment,count) in [(Some("race"),None,size/100),(None,Some("note"),size/5),(Some("race"),Some("note"),size/100)]{
                let mut query=LibraryQuery{tag:tag.map(String::from),comment:comment.map(String::from),sort:Some("analysis_status".into()),page:Some(1),..Default::default()};
                let (plan,_)=prepare_browse_plan(&mut query)?;
                assert!(plan.uses_analysis && !plan.filters_use_analysis);
                let sql=filtered_query(&plan,&query,"count(*)")?;
                assert!(!sql.text.contains("effective_analysis_selections"));
                let mut explain=db.prepare(&format!("EXPLAIN QUERY PLAN {}",sql.text))?;
                let plan=explain.query_map(rusqlite::params_from_iter(&sql.params),|r|r.get::<_,String>(3))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let mut stmt=db.prepare(&sql.text)?;
                let start=std::time::Instant::now();
                let n:i32=stmt.query_row(rusqlite::params_from_iter(&sql.params),|r|r.get(0))?;
                let elapsed=start.elapsed();
                let steps=stmt.get_status(rusqlite::StatementStatus::FullscanStep);
                println!("{tag:?} {comment:?} {n} matches in {elapsed:?}, {steps} scan steps, {plan:?}");
                assert_eq!(n,count);
                assert!(steps<4*size,"unexpected repeated scan: {plan:?}");
            }
            Ok(())
        }).await.unwrap();
        app.close().await;
    }
}
