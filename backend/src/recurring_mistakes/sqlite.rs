//! Project the selected match analysis into the decision index using [`index::index_rows`]. A
//! search rebuilds stale matches in its scope before returning results.

use super::{
    MistakePracticeDay, MistakePracticeHistory, MistakeReference, SourceDecision,
    imported::{self, ImportedEvent, ImportedGame, ImportedRow},
    index::{self, Candidate, GroupRow, IndexRow, Published},
    search::{DecisionSearchSort, LossDirection, Search},
    source::{Game, MAX_DECISIONS, MAX_GAMES, MAX_SOURCE_BYTES, Row, SavedDecisions, TOO_BROAD},
};
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    import::MatchFormat,
    model::MatchSummary,
    play::ACTIVE_COMPETITION_SQLITE,
    practice::evaluation::PracticeEvaluation,
    sqlite_store::{
        Store, WriteTx,
        codec::{Flag, Id, Json, Micros},
    },
};
use anyhow::Context;
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use uuid::Uuid;

/// Formats whose source supplies the decisions imported analyses annotate:
/// `supplies_decisions_sql!`.
const DECISION_FORMATS: &str = "m.format IN ('xg','bgf','sgf')";

/// The library matches a request covers: `?1` database, `?2` match, `?3` the
/// lowercase player names as JSON; each may be NULL. Matches in a live
/// competition session are left out until it ends: `source::ELIGIBLE`.
fn eligible(scope: &Scope) -> String {
    // A nullable OR here makes SQLite scan unrelated matches on every rebuild.
    let match_filter = if scope.match_id.is_some() {
        "AND m.id = ?2"
    } else {
        ""
    };
    format!(
        "WITH eligible AS (
             SELECT m.* FROM matches m
             WHERE NOT m.collection_only
               AND (?1 IS NULL OR m.database_id = ?1)
               {match_filter}
               AND (?3 IS NULL OR nd_lower(trim(m.white)) IN (SELECT value FROM json_each(?3))
                    OR nd_lower(trim(m.black)) IN (SELECT value FROM json_each(?3)))
               AND NOT EXISTS (SELECT 1 FROM play_sessions live
                   WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE})
         )"
    )
}

/// `source::CHOSEN`: the job of each game of the eligible matches' selected
/// whole-match analysis, with its catalog engine. Query the match branch
/// directly so the correlated lookup cannot scan the catalog union.
fn chosen(scope: &Scope) -> String {
    format!(
        "{}, chosen AS (
             SELECT * FROM (
                 SELECT j.id AS job_id, m.id AS match_id, c.game_no, j.plies,
                     (SELECT a.engine FROM analysis_catalog_match_jobs a
                      WHERE a.match_id = m.id AND a.analysis_id = s.analysis_id) AS engine
                 FROM eligible m
                 JOIN effective_analysis_selections s ON s.match_id = m.id
                 JOIN jobs j ON j.id = s.job_id AND j.match_uuid = m.id
                 JOIN match_analysis_games c ON c.job_id = j.id
                 WHERE j.kind = 'match' AND j.status = 'completed'
                   AND j.source_revision = m.source_revision
                   AND (j.game_no IS NULL OR j.game_no = c.game_no)
             ) WHERE engine IS NOT NULL
         )",
        eligible(scope)
    )
}

/// The scope parameters `?1` to `?3` of [`eligible`].
struct Scope {
    database: Option<Id>,
    match_id: Option<Id>,
    names: Option<Json<Vec<String>>>,
}

impl Scope {
    fn new(database: Option<Uuid>, match_id: Option<Uuid>, player: Option<&[String]>) -> Self {
        Self {
            database: database.map(Id),
            match_id: match_id.map(Id),
            names: player.map(|names| Json(names.to_vec())),
        }
    }

    fn values(&self) -> [&dyn ToSql; 3] {
        [&self.database, &self.match_id, &self.names]
    }
}

fn require_database(db: &Connection, id: Uuid) -> DomainResult<()> {
    if !crate::databases::sqlite::library_database_exists(db, id)? {
        return Err(DomainError::invalid("Choose an existing database"));
    }
    Ok(())
}

/// `source::read_saved_decisions` inside a library read.
fn read_saved_decisions(
    db: &Connection,
    database: Option<Uuid>,
    match_id: Option<Uuid>,
    player: Option<&[String]>,
) -> DomainResult<SavedDecisions> {
    if let Some(id) = database {
        require_database(db, id)?;
    }
    let scope = Scope::new(database, match_id, player);
    let (games, rows) = native_rows(db, &scope)?;
    let imported = imported_rows(db, &scope, games.len(), rows.len())?;
    Ok(SavedDecisions {
        games,
        rows,
        imported,
    })
}

/// `source::native_rows`.
fn native_rows(db: &Connection, scope: &Scope) -> DomainResult<(Vec<Game>, Vec<Row>)> {
    // Rebuilding a scope runs the same view-heavy queries once per match.
    // Reuse compiled statements on each connection, binding fresh scope values.
    let chosen = chosen(scope);
    let (games, bytes): (i64, i64) = db
        .prepare_cached(&format!(
            "{chosen} SELECT count(*), (SELECT coalesce(sum(octet_length(m.sgf)), 0) FROM matches m
                 WHERE m.id IN (SELECT match_id FROM chosen)) FROM chosen"
        ))?
        .query_row(scope.values().as_slice(), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
    if games > MAX_GAMES as i64 || bytes > MAX_SOURCE_BYTES {
        return Err(DomainError::invalid(TOO_BROAD));
    }
    let games = db
        .prepare_cached(&format!(
            "{chosen} SELECT c.job_id, c.match_id, c.game_no, c.plies, c.engine,
                 CASE WHEN row_number() OVER (PARTITION BY c.match_id ORDER BY c.game_no) = 1
                     THEN m.sgf ELSE '' END,
                 m.white, m.black
             FROM chosen c JOIN matches m ON m.id = c.match_id
             ORDER BY c.match_id, c.game_no LIMIT {}",
            MAX_GAMES + 1
        ))?
        .query_map(scope.values().as_slice(), |row| {
            Ok(Game {
                job_id: row.get::<_, Id>(0)?.0,
                match_id: row.get::<_, Id>(1)?.0,
                game_no: row.get(2)?,
                plies: row.get(3)?,
                engine: row.get(4)?,
                sgf: row.get(5)?,
                white: row.get(6)?,
                black: row.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let rows = db
        .prepare_cached(&format!(
            "{chosen} SELECT a.job_id, a.game_no, a.decision_no, a.position_uuid, a.player, a.kind,
                 a.equity_loss, a.data
             FROM chosen c JOIN move_analyses a ON a.job_id = c.job_id AND a.game_no = c.game_no
             ORDER BY c.match_id, c.game_no, a.decision_no, a.id LIMIT {}",
            MAX_DECISIONS + 1
        ))?
        .query_map(scope.values().as_slice(), |row| {
            Ok((
                row.get::<_, Id>(0)?.0,
                row.get(1)?,
                row.get(2)?,
                row.get::<_, Option<Id>>(3)?.map(Uuid::from),
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get::<_, String>(7)?,
            ))
        })?
        .map(|row| -> DomainResult<Row> {
            let (job_id, game_no, decision_no, position_uuid, player, kind, equity_loss, data) =
                row?;
            Ok(Row {
                job_id,
                game_no,
                decision_no,
                position_uuid,
                player,
                kind,
                equity_loss,
                data: serde_json::from_str(&data).context("Invalid saved decision")?,
            })
        })
        .collect::<DomainResult<Vec<_>>>()?;
    if rows.len() > MAX_DECISIONS {
        return Err(DomainError::invalid(TOO_BROAD));
    }
    Ok((games, rows))
}

/// `imported::load`.
fn imported_rows(
    db: &Connection,
    scope: &Scope,
    native_games: usize,
    native_decisions: usize,
) -> DomainResult<imported::Imported> {
    let selected = "EXISTS (SELECT 1 FROM effective_analysis_selections selected
        WHERE selected.match_id = m.id AND selected.source = 'imported')";
    let foreign = format!(
        "FROM eligible m JOIN match_games g ON g.match_uuid = m.id
         WHERE {DECISION_FORMATS} AND {selected}"
    );
    let eligible = eligible(scope);
    let count: i64 = db
        .prepare_cached(&format!("{eligible} SELECT count(*) {foreign}"))?
        .query_row(scope.values().as_slice(), |row| row.get(0))?;
    if count + native_games as i64 > MAX_GAMES as i64 {
        return Err(DomainError::invalid(TOO_BROAD));
    }
    let games = db
        .prepare_cached(&format!(
            "{eligible} SELECT m.id, g.game_no, g.cube_enabled, m.format, m.white, m.black {foreign}
             ORDER BY m.id, g.game_no"
        ))?
        .query_map(scope.values().as_slice(), |row| {
            Ok((
                row.get::<_, Id>(0)?.0,
                row.get(1)?,
                row.get::<_, Option<Flag>>(2)?.map(|flag| flag.0),
                row.get::<_, String>(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })?
        .map(|row| -> DomainResult<ImportedGame> {
            let (match_id, game_no, cube_enabled, format, white, black) = row?;
            Ok(ImportedGame {
                cube_enabled,
                match_id,
                game_no,
                format: MatchFormat::from_extension(&format)
                    .context("Unknown stored match format")?,
                white,
                black,
            })
        })
        .collect::<DomainResult<Vec<_>>>()?;
    let events = db
        .prepare_cached(&format!(
            "{eligible} SELECT {}, p.ply FROM eligible m JOIN match_moves e ON e.match_uuid = m.id
             LEFT JOIN positions p ON p.id = e.position_uuid AND p.match_uuid = e.match_uuid
                 AND p.game_no = e.game_no
             WHERE {DECISION_FORMATS} AND {selected}
             ORDER BY m.id, e.game_no, e.move_no LIMIT {}",
            crate::move_catalog::sqlite::columns("e"),
            MAX_DECISIONS + 1
        ))?
        .query_map(scope.values().as_slice(), |row| {
            Ok(ImportedEvent {
                event: crate::move_catalog::sqlite::stored_move(row, 0)?
                    .expect("a match_moves row"),
                checker_ply: row.get(13)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if events.len() > MAX_DECISIONS {
        return Err(DomainError::invalid(TOO_BROAD));
    }
    let rows = db
        .prepare_cached(&format!(
            "{eligible} SELECT a.id, a.match_uuid, a.position_uuid, a.game_no, a.source_move_no, a.kind,
                 a.data
             FROM eligible m JOIN primary_imported_analyses a ON a.match_uuid = m.id
             WHERE {DECISION_FORMATS} AND a.kind IN ('checker', 'cube') AND {selected}
             ORDER BY m.id, a.game_no, a.source_move_no, a.source_ordinal LIMIT {}",
            MAX_DECISIONS + 1
        ))?
        .query_map(scope.values().as_slice(), |row| {
            Ok((
                row.get::<_, Id>(0)?.0,
                row.get::<_, Id>(1)?.0,
                row.get::<_, Option<Id>>(2)?.map(Uuid::from),
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get::<_, String>(6)?,
            ))
        })?
        .map(|row| -> DomainResult<ImportedRow> {
            let (id, match_id, position_uuid, game_no, source_move_no, kind, data) = row?;
            Ok(ImportedRow {
                id,
                match_id,
                position_uuid,
                game_no,
                source_move_no,
                kind,
                data: serde_json::from_str(&data).context("Invalid imported analysis")?,
            })
        })
        .collect::<DomainResult<Vec<_>>>()?;
    if rows.len() + native_decisions > MAX_DECISIONS {
        return Err(DomainError::invalid(TOO_BROAD));
    }
    Ok(imported::Imported {
        games,
        rows,
        events,
    })
}

/// `source::load`: the projected decisions of the scope.
pub(crate) async fn load(
    library: &Store,
    database: Option<Uuid>,
    match_id: Option<Uuid>,
    player: Option<Vec<String>>,
) -> DomainResult<Vec<SourceDecision>> {
    library
        .read(move |db| read_saved_decisions(db, database, match_id, player.as_deref()))
        .await?
        .project()
        .await
}

/// `source::load_native_match`: the projected native decisions of the
/// match `match_id`, and whether it has a completed analysis.
pub(crate) async fn load_native_match(
    library: &Store,
    match_id: Uuid,
) -> DomainResult<(bool, Vec<SourceDecision>)> {
    let (games, rows) = library
        .read(move |db| native_rows(db, &Scope::new(None, Some(match_id), None)))
        .await?;
    let has_analysis = !games.is_empty();
    let decisions = tokio::task::spawn_blocking(move || super::source::reconstruct(games, rows))
        .await
        .map_err(anyhow::Error::from)??;
    Ok((has_analysis, decisions))
}

/// `source::players`: the player choices of the scope's matches.
fn players(db: &Connection, database: Option<Uuid>) -> DomainResult<Vec<String>> {
    if let Some(id) = database {
        require_database(db, id)?;
    }
    let scope = Scope::new(database, None, None);
    let names = db
        .prepare(&format!(
            "{} SELECT DISTINCT name FROM (
                 SELECT trim(white) AS name FROM eligible
                 UNION ALL SELECT trim(black) FROM eligible)
             WHERE name <> '' ORDER BY name LIMIT 10001",
            eligible(&scope)
        ))?
        .query_map(scope.values().as_slice(), |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if names.len() > 10000 {
        return Err(DomainError::invalid(
            "Too many available players; choose a database to narrow this request",
        ));
    }
    let names = crate::player_scope::sqlite::choices(db, &names)?;
    let mut unique = std::collections::BTreeMap::new();
    for name in names {
        unique.entry(name.to_lowercase()).or_insert(name);
    }
    Ok(unique.into_values().collect())
}

// The decision index.

/// `index::CANDIDATES`: each non-collection match's current fingerprint and
/// stored entry. SQLite can materialize the entire selection view before
/// the LEFT JOIN, so constrain the inner query too for a single match.
fn candidates_sql(selection_filter: &str, filter: &str) -> String {
    format!(
        "SELECT m.id, sel.analysis_id, sel.source, sel.job_id,
         m.source_revision, nd_lower(trim(m.white)), nd_lower(trim(m.black)),
         EXISTS (SELECT 1 FROM play_sessions live
             WHERE live.library_match_id = m.id AND {ACTIVE_COMPETITION_SQLITE}) AS blocked,
         coalesce((SELECT group_concat(CASE g.cube_enabled WHEN 1 THEN '1' WHEN 0 THEN '0'
                 ELSE '?' END, '' ORDER BY g.game_no)
             FROM match_games g WHERE g.match_uuid = m.id), ''),
         n.revision, i.revision,
         coalesce(m.played_on, date(m.created_at / 1000000, 'unixepoch', 'localtime')),
         m.white, m.black, n.job_id, i.match_id, x.fingerprint
     FROM matches m
     LEFT JOIN (SELECT * FROM effective_analysis_selections {selection_filter}) sel
         ON sel.match_id = m.id
     LEFT JOIN native_analysis_revisions n ON n.job_id = sel.job_id
     LEFT JOIN imported_analysis_revisions i ON i.match_id = m.id AND sel.source = 'imported'
     LEFT JOIN decision_index_matches x ON x.match_id = m.id
     WHERE NOT m.collection_only {filter}"
    )
}

/// A match's candidate and whether its index entry is stale.
fn candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<(Candidate, bool)> {
    let bool_text = |flag: bool| if flag { "true" } else { "false" };
    let blocked = row.get::<_, Flag>(7)?.0;
    let imported_revision: Option<String> = row.get(10)?;
    // PostgreSQL's concat_ws skips the NULL parts, so an empty imported
    // revision, which `nullif` turns into NULL, is left out.
    let mut parts = vec![
        index::version(),
        row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        row.get::<_, Option<Id>>(3)?
            .map(|id| id.0.to_string())
            .unwrap_or_default(),
        row.get::<_, i64>(4)?.to_string(),
        row.get(5)?,
        row.get(6)?,
        bool_text(blocked).to_owned(),
        row.get(8)?,
        row.get::<_, Option<String>>(9)?
            .unwrap_or_else(|| "0:0".to_owned()),
    ];
    parts.extend(imported_revision.filter(|revision| !revision.is_empty()));
    let played: crate::databases::MatchDate = row.get(11)?;
    // The fallback date can change when the Mac changes time zones.
    parts.push(played.to_string());
    let candidate = Candidate {
        id: row.get::<_, Id>(0)?.0,
        fingerprint: parts.join("|"),
        played,
        white: row.get(12)?,
        black: row.get(13)?,
        stored: row.get(16)?,
    };
    let stale = !candidate.is_current();
    Ok((candidate, stale))
}

fn candidate_on(db: &Connection, id: Uuid) -> DomainResult<Option<Candidate>> {
    Ok(db
        .prepare_cached(&candidates_sql("WHERE match_id = ?1", "AND m.id = ?1"))?
        .query_row([Id(id)], candidate)
        .optional()?
        .map(|(candidate, _)| candidate))
}

/// Restrict both the match lookup and the selection view to the exact IDs
/// returned by the report's materialized `scoped` CTE.
pub(crate) fn report_candidates_sql(scope: &str) -> String {
    let candidates = candidates_sql(
        "WHERE match_id IN (SELECT id FROM scoped)",
        "AND m.id IN (SELECT id FROM scoped) ORDER BY m.id",
    );
    format!("WITH {scope} {candidates}")
}

/// Select stale fingerprints using the candidate projection for this scope.
pub(crate) fn stale_matches(
    db: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Uuid>> {
    db.prepare_cached(sql)?
        .query_map(args, candidate)?
        .filter_map(|row| match row {
            Ok((candidate, true)) => Some(Ok(candidate.id)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}

/// Rebuild the stale matches of a scope. PostgreSQL refuses with 503 until
/// its worker has rebuilt them.
pub(crate) async fn refresh_scope(
    library: &Store,
    database: Option<Uuid>,
    names: Vec<String>,
    independent_only: bool,
) -> DomainResult<()> {
    refresh_scope_opt(library, database, Some(names), independent_only).await
}

pub(crate) async fn refresh_scope_opt(
    library: &Store,
    database: Option<Uuid>,
    names: Option<Vec<String>>,
    independent_only: bool,
) -> DomainResult<()> {
    let stale = library
        .read(move |db| -> DomainResult<_> {
            let player_clause = if names.is_some() {
                "AND (nd_lower(trim(m.white)) IN (SELECT value FROM json_each(?2))
                      OR nd_lower(trim(m.black)) IN (SELECT value FROM json_each(?2)))"
            } else {
                "AND (?2 IS NULL)"
            };
            let sql = candidates_sql(
                "",
                &format!(
                    "AND (?1 IS NULL OR m.database_id = ?1)
                     {player_clause}
                     AND (NOT ?3 OR {})
                     ORDER BY m.id",
                    index::INDEPENDENT_MATCH
                ),
            );
            let names_param = names.map(Json);
            Ok(stale_matches(
                db,
                &sql,
                params![database.map(Id), names_param, independent_only],
            )?)
        })
        .await?;
    publish_stale(library, stale).await
}

pub(crate) async fn publish_stale(library: &Store, stale: Vec<Uuid>) -> DomainResult<()> {
    for id in stale {
        publish(library, id).await?;
    }
    Ok(())
}

/// `index::publish`: re-index one match until the stored entry matches its
/// saved decisions. The decisions are projected outside the write, which
/// stores them only if the match still has the fingerprint they were read
/// under.
pub(super) async fn publish(library: &Store, id: Uuid) -> DomainResult<()> {
    for _ in 0..index::MAX_PUBLISH_ATTEMPTS {
        let read = library
            .read(
                move |db| -> DomainResult<Option<(Candidate, SavedDecisions)>> {
                    let Some(candidate) = candidate_on(db, id)?.filter(|c| !c.is_current()) else {
                        return Ok(None);
                    };
                    Ok(Some((
                        candidate,
                        read_saved_decisions(db, None, Some(id), None)?,
                    )))
                },
            )
            .await?;
        let Some((candidate, saved)) = read else {
            return Ok(());
        };
        let rows = index::index_rows(saved.project().await?)?;
        let published = library
            .write_background(move |tx| store(tx, &candidate, &rows))
            .await?;
        if let Published::Current = published {
            return Ok(());
        }
    }
    Err(DomainError::invalid(index::CHANGED))
}

/// `index::store` inside the library's single write.
fn store(tx: &WriteTx<'_>, candidate: &Candidate, rows: &[IndexRow]) -> DomainResult<Published> {
    let Some(current) = candidate_on(tx, candidate.id)? else {
        return Ok(Published::Current);
    };
    if current.is_current() {
        return Ok(Published::Current);
    }
    if current.fingerprint != candidate.fingerprint
        || current.played != candidate.played
        || current.white != candidate.white
        || current.black != candidate.black
    {
        return Ok(Published::Outdated);
    }
    tx.execute(
        "DELETE FROM decision_index_matches WHERE match_id = ?1",
        [Id(candidate.id)],
    )?;
    tx.execute(
        "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
         VALUES (?1, ?2, ?3)",
        params![Id(candidate.id), candidate.fingerprint, Micros(tx.now())],
    )?;
    let played = candidate.played.to_string();
    let mut insert = tx.prepare(
        "INSERT INTO decision_index (match_id, seq, game_no, decision_no, player_name,
             question_kind, game_plan, opportunity, mistake_kind, equity_loss, match_length,
             away_own, away_opponent, cube_value, cube_owner, theme, theme_notes, played_on, hit)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
             ?18, ?19)",
    )?;
    for row in rows {
        insert.execute(params![
            Id(candidate.id),
            row.seq,
            row.game_no,
            row.decision_no,
            row.player_name,
            row.question_kind,
            row.game_plan,
            row.opportunity,
            row.mistake_kind,
            row.equity_loss,
            row.match_length,
            row.away_own,
            row.away_opponent,
            row.cube_value,
            row.cube_owner,
            row.theme,
            row.theme_notes,
            played,
            Json(&row.hit),
        ])?;
    }
    Ok(Published::Current)
}

pub(crate) const SCORE_SITUATION_EXPR: &str = "CASE
    WHEN d.match_length = 0 THEN 'money'
    WHEN d.away_own IS NULL OR d.away_opponent IS NULL THEN NULL
    WHEN d.away_own = 1 AND d.away_opponent = 1 THEN 'dmp'
    WHEN d.away_own = 2 AND d.away_opponent > 2 THEN 'gammon_go'
    WHEN d.away_own > 2 AND d.away_opponent = 2 THEN 'gammon_save'
    WHEN d.away_own > d.away_opponent THEN 'trailing'
    WHEN d.away_own = d.away_opponent THEN 'even'
    ELSE 'leading'
END";

/// `?1` names as JSON, `?2` database, `?3` game plan, `?4` independent only, `?5` score situation.
fn scoped_sql() -> String {
    format!(
        "WITH scoped AS (
             SELECT d.match_id, d.game_plan, d.opportunity, d.mistake_kind, d.equity_loss,
                 d.theme, d.played_on
             FROM decision_index d JOIN matches m ON m.id = d.match_id
             WHERE d.player_name IN (SELECT value FROM json_each(?1))
               AND (?2 IS NULL OR m.database_id = ?2)
               AND (?3 IS NULL OR d.game_plan = ?3)
               AND (NOT ?4 OR {})
               AND (?5 IS NULL OR ({}) = ?5)
         ), halves AS (
             SELECT match_id, ntile(2) OVER (ORDER BY min(played_on), match_id) AS half
             FROM scoped GROUP BY match_id
         )",
        index::INDEPENDENT_MATCH,
        SCORE_SITUATION_EXPR
    )
}

/// `index::groups`.
#[allow(clippy::too_many_arguments)]
fn groups(
    db: &Connection,
    database: Option<Uuid>,
    names: &[String],
    plan: Option<crate::game_plan::GamePlan>,
    min_loss: f64,
    independent_only: bool,
    theme: Option<crate::checker_themes::CheckerTheme>,
    score_situation: Option<crate::player_insights::ScoreSituation>,
) -> DomainResult<(Vec<super::MistakeGroup>, usize, usize)> {
    let plan = plan.map(crate::position_game_plans::label);
    let theme = theme.map(crate::checker_themes::CheckerTheme::label);
    let score_situation = score_situation.map(crate::player_insights::ScoreSituation::label);
    let scope = params![
        Json(names),
        database.map(Id),
        plan,
        independent_only,
        score_situation
    ];
    let (decisions, matches): (i64, i64) = db.query_row(
        &format!(
            "{} SELECT count(*), count(DISTINCT match_id) FROM scoped",
            scoped_sql()
        ),
        scope,
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let rows = db
        .prepare(&format!(
            "{}, {}",
            scoped_sql(),
            index::GROUP_SQL.replace("$6", "?6").replace("$7", "?7")
        ))?
        .query_map(
            params![
                Json(names),
                database.map(Id),
                plan,
                independent_only,
                score_situation,
                min_loss,
                theme
            ],
            |row| {
                Ok(GroupRow {
                    game_plan: row.get(0)?,
                    kind: row.get(1)?,
                    errors: row.get(2)?,
                    matches: row.get(3)?,
                    loss: row.get(4)?,
                    earlier_errors: row.get(5)?,
                    recent_errors: row.get(6)?,
                    decisions: row.get(7)?,
                    earlier_decisions: row.get(8)?,
                    recent_decisions: row.get(9)?,
                })
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    Ok((index::assemble(rows)?, count(decisions), count(matches)))
}

/// The player's matches in a scope: `?1` database, `?2` names as JSON, `?3`
/// independent only.
fn player_matches() -> String {
    format!(
        "FROM matches m
         WHERE NOT m.collection_only AND (?1 IS NULL OR m.database_id = ?1)
           AND (nd_lower(trim(m.white)) IN (SELECT value FROM json_each(?2))
                OR nd_lower(trim(m.black)) IN (SELECT value FROM json_each(?2)))
           AND (NOT ?3 OR {})",
        index::INDEPENDENT_MATCH
    )
}

/// `index::coverage`.
fn coverage(
    db: &Connection,
    database: Option<Uuid>,
    names: &[String],
    independent_only: bool,
) -> DomainResult<(usize, usize)> {
    let (matches, unanalyzed): (i64, i64) = db.query_row(
        &format!(
            "SELECT count(*), count(*) FILTER (WHERE NOT EXISTS (
                 SELECT 1 FROM decision_index d WHERE d.match_id = m.id))
             {}",
            player_matches()
        ),
        params![database.map(Id), Json(names), independent_only],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    Ok((count(matches), count(unanalyzed)))
}

/// [`list_mistakes_service`](super::list_mistakes_service) on a library,
/// after its query checks.
pub(super) async fn mistakes(
    library: &Store,
    query: super::MistakesQuery,
    player: Option<String>,
    loss: f64,
) -> Result<super::Mistakes, crate::domain_error::DomainError> {
    let database = query.database_id;
    let resolve = query.resolve.clone();
    let (players, resolved) = library
        .read(move |db| -> DomainResult<(Vec<String>, Option<String>)> {
            let players = players(db, database)?;
            let configured = resolve.as_deref().map(super::validate_player).transpose()?;
            let shown = crate::player_scope::sqlite::my_choice(db, configured)?;
            let resolved = shown.and_then(|shown| {
                players
                    .iter()
                    .find(|player| player.to_lowercase() == shown.to_lowercase())
                    .cloned()
            });
            Ok((players, resolved))
        })
        .await?;
    let mut result = super::Mistakes {
        players,
        groups: vec![],
        analyzed_decisions: 0,
        analyzed_matches: 0,
        player_matches: 0,
        unanalyzed_matches: 0,
        resolved_player: resolved,
    };
    let Some(player) = player else {
        return Ok(result);
    };
    let independent_only = query.independent_only.unwrap_or(false);
    let names = names(library, player).await?;
    refresh_scope(library, database, names.clone(), independent_only).await?;
    let plan = query.game_plan;
    let theme = query.theme;
    let score_situation = query.score_situation;
    let (groups, decisions, matches, coverage) = library
        .read(move |db| -> DomainResult<_> {
            let (groups, decisions, matches) = groups(
                db,
                database,
                &names,
                plan,
                loss,
                independent_only,
                theme,
                score_situation,
            )?;
            let coverage = coverage(db, database, &names, independent_only)?;
            Ok((groups, decisions, matches, coverage))
        })
        .await?;
    result.groups = groups;
    result.analyzed_decisions = decisions;
    result.analyzed_matches = matches;
    (result.player_matches, result.unanalyzed_matches) = coverage;
    Ok(result)
}

/// The lowercase match names of a player choice: `player_scope::names`.
pub(super) async fn names(library: &Store, player: String) -> DomainResult<Vec<String>> {
    library
        .read(move |db| -> DomainResult<_> { Ok(crate::player_scope::sqlite::names(db, &player)?) })
        .await
}

/// [`list_unanalyzed_matches_service`](super::list_unanalyzed_matches_service)
/// on a library, after its query checks.
pub(super) async fn unanalyzed_matches(
    library: &Store,
    player: String,
    database: Option<Uuid>,
    independent_only: bool,
    limit: i64,
) -> DomainResult<Vec<MatchSummary>> {
    if let Some(id) = database {
        library.read(move |db| require_database(db, id)).await?;
    }
    let names = names(library, player).await?;
    refresh_scope(library, database, names.clone(), independent_only).await?;
    library
        .read(move |db| -> DomainResult<_> {
            Ok(db
                .prepare(&format!(
                    "SELECT m.id, NOT m.collection_only, m.filename, m.format, m.white, m.black,
                         m.match_length, m.position_count, m.created_at, 0
                     {}
                       AND NOT EXISTS (SELECT 1 FROM decision_index d WHERE d.match_id = m.id)
                     ORDER BY m.created_at DESC, m.id DESC LIMIT ?4",
                    player_matches()
                ))?
                .query_map(
                    params![database.map(Id), Json(&names), independent_only, limit],
                    crate::store::matches_sqlite::summary,
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// [`practice_mistakes_service`](super::practice_mistakes_service) on a
/// library: the decisions practice questions are chosen from.
pub(super) async fn practice_rows(
    library: &Store,
    database: Option<Uuid>,
    names: Vec<String>,
    independent_only: bool,
) -> DomainResult<Vec<SourceDecision>> {
    let mut rows = load(library, database, None, Some(names)).await?;
    if independent_only {
        let matches: Vec<Uuid> = rows
            .iter()
            .map(|row| row.question.position.match_uuid)
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let independent: std::collections::HashSet<Uuid> = library
            .read(move |db| -> DomainResult<_> {
                Ok(db
                    .prepare(&format!(
                        "SELECT m.id FROM matches m
                         WHERE m.id IN (SELECT unhex(value) FROM json_each(?1)) AND {}",
                        index::INDEPENDENT_MATCH
                    ))?
                    .query_map(
                        [Json(
                            matches
                                .iter()
                                .map(|id| id.simple().to_string())
                                .collect::<Vec<_>>(),
                        )],
                        |row| row.get::<_, Id>(0),
                    )?
                    .map(|id| id.map(Uuid::from))
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await?;
        rows.retain(|row| independent.contains(&row.question.position.match_uuid));
    }
    Ok(rows)
}

/// The match of a practice reference: `load_question`'s lookup.
pub(super) async fn reference_match(
    library: &Store,
    reference: &MistakeReference,
) -> DomainResult<Option<Uuid>> {
    let (job_id, imported_id) = (reference.job_id, reference.imported_analysis_id);
    library
        .read(move |db| -> DomainResult<Option<Uuid>> {
            Ok(match job_id {
                Some(job_id) => db
                    .query_row(
                        "SELECT match_uuid FROM jobs WHERE id = ?1 AND kind = 'match'",
                        [Id(job_id)],
                        |row| row.get::<_, Option<Id>>(0),
                    )
                    .optional()?
                    .flatten()
                    .map(Uuid::from),
                None => db
                    .query_row(
                        "SELECT match_uuid FROM imported_analyses WHERE id = ?1",
                        [imported_id.map(Id)],
                        |row| row.get::<_, Id>(0),
                    )
                    .optional()?
                    .map(Uuid::from),
            })
        })
        .await
}

/// `history::record`: one row per checked answer.
pub(super) async fn record_attempt(
    library: &Store,
    row: &SourceDecision,
    evaluation: &PracticeEvaluation,
) -> DomainResult<()> {
    let (verdict, loss) = evaluation.outcome();
    let attempt = super::history::Attempt::of(row, verdict, loss);
    library
        .write(move |tx| -> DomainResult<()> {
            tx.execute(
                "INSERT INTO mistake_practice_attempts (id, attempted_at, player, game_plan,
                     mistake_kind, verdict, equity_loss)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    Id(Uuid::new_v4()),
                    Micros(tx.now()),
                    attempt.player,
                    attempt.game_plan,
                    attempt.mistake_kind,
                    attempt.verdict,
                    attempt.equity_loss
                ],
            )?;
            Ok(())
        })
        .await
}

/// Group native attempts by the Mac's local day. Standalone imports already
/// supply a calendar day, which the importer encodes as noon UTC.
pub(super) async fn history(library: &Store) -> DomainResult<MistakePracticeHistory> {
    let items = library
        .read(|db| -> DomainResult<Vec<MistakePracticeDay>> {
            db.prepare(
                "SELECT CASE game_plan
                         WHEN 'Standalone' THEN date(attempted_at / 1000000, 'unixepoch')
                         ELSE date(attempted_at / 1000000, 'unixepoch', 'localtime')
                     END AS day, player, game_plan,
                     mistake_kind, count(*), count(*) FILTER (WHERE verdict = 'best'),
                     sum(equity_loss)
                 FROM mistake_practice_attempts
                 GROUP BY 1, 2, 3, 4
                 ORDER BY 1 DESC, 2, 3, 4 LIMIT ?1",
            )?
            .query_map([super::history::MAX_ROWS], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?
            .map(|row| -> DomainResult<MistakePracticeDay> {
                let (day, player, game_plan, mistake_kind, attempts, best, total) = row?;
                Ok(MistakePracticeDay {
                    day: NaiveDate::parse_from_str(&day, "%Y-%m-%d")
                        .context("Invalid practice day")?,
                    player,
                    game_plan,
                    mistake_kind,
                    attempts,
                    best,
                    average_equity_loss: super::history::average_loss(total, attempts),
                })
            })
            .collect()
        })
        .await?;
    Ok(MistakePracticeHistory { items })
}

// The decision search.

pub(crate) const CUBE_STAGE_EXPR: &str = "CASE
    WHEN d.question_kind = 'cube_offer' AND d.cube_owner = 'centered' THEN 'initial_double'
    WHEN d.question_kind = 'cube_offer' AND d.cube_owner = 'self' THEN 'redouble'
    WHEN d.question_kind = 'cube_response' AND d.cube_value = 1 THEN 'initial_take'
    WHEN d.question_kind = 'cube_response' AND d.cube_value >= 2 THEN 'recube_take'
    ELSE NULL
END";

/// `search::FILTER` with SQLite parameters. Only references non-covering columns
/// (`d.theme`, `d.theme_notes`, `d.played_on`, `d.match_length`, `d.hit`) when those
/// filters are active so unfiltered loss queries keep using `decision_index_player_loss`
/// and theme-filtered queries use the `decision_index_player_theme` partial index.
fn filter_sql(search: &Search) -> String {
    let theme_clause = if search.theme.is_some() {
        "d.theme IS NOT NULL AND d.theme = ?12"
    } else {
        "?12 IS NULL"
    };
    let score_clause = if search.score_situation.is_some() {
        format!("({SCORE_SITUATION_EXPR}) = ?13")
    } else {
        "?13 IS NULL".to_string()
    };
    let note_clause = if search.coach_note_bit.is_some() {
        "(d.theme_notes & ?14) <> 0"
    } else {
        "?14 IS NULL"
    };
    let played_from_clause = if search.played_from.is_some() {
        "d.played_on >= ?15"
    } else {
        "?15 IS NULL"
    };
    let played_to_clause = if search.played_to.is_some() {
        "d.played_on <= ?16"
    } else {
        "?16 IS NULL"
    };
    let crawford_clause = if search.crawford.is_some() {
        "CAST(d.hit ->> '$.crawford' AS INTEGER) = ?17"
    } else {
        "?17 IS NULL"
    };
    let cube_stage_clause = if search.cube_stage.is_some() {
        format!("({CUBE_STAGE_EXPR}) = ?18")
    } else {
        "?18 IS NULL".to_string()
    };
    format!(
        "(?3 IS NULL OR d.question_kind = ?3)
   AND (?4 IS NULL OR (d.equity_loss > 0 AND d.mistake_kind = ?4))
   AND (?5 IS NULL OR d.game_plan = ?5)
   AND d.equity_loss >= ?6
   AND (?7 IS NULL OR d.equity_loss <= ?7)
   AND (?8 IS NULL OR d.away_own = ?8)
   AND (?9 IS NULL OR d.away_opponent = ?9)
   AND (?10 IS NULL OR d.cube_value = ?10)
   AND (?11 IS NULL OR d.cube_owner = ?11)
   AND ({theme_clause})
   AND ({score_clause})
   AND ({note_clause})
   AND ({played_from_clause})
   AND ({played_to_clause})
   AND ({crawford_clause})
   AND ({cube_stage_clause})"
    )
}

/// `DecisionSearchSort::keys` on the hit's JSON text or indexed columns.
fn sort_keys(sort: DecisionSearchSort) -> &'static [&'static str] {
    match sort {
        DecisionSearchSort::Match => &[
            "nd_lower(d.hit ->> '$.players[0]')",
            "nd_lower(d.hit ->> '$.players[1]')",
        ],
        DecisionSearchSort::Move => &["d.game_no", "d.decision_no"],
        DecisionSearchSort::Kind => &["coalesce(nullif(d.mistake_kind, ''), d.question_kind)"],
        DecisionSearchSort::Score => &[
            "d.away_own",
            "d.away_opponent",
            "CASE d.hit ->> '$.crawford' WHEN 1 THEN 'true' WHEN 0 THEN 'false' END",
        ],
        DecisionSearchSort::Dice => &[
            "CASE WHEN d.question_kind='checker' THEN max(d.hit ->> '$.position.dice[0]',d.hit ->> '$.position.dice[1]') END",
            "CASE WHEN d.question_kind='checker' THEN min(d.hit ->> '$.position.dice[0]',d.hit ->> '$.position.dice[1]') END",
        ],
        DecisionSearchSort::Cube => &["d.cube_value"],
        DecisionSearchSort::Played => &["nd_lower(d.hit ->> '$.played')"],
        DecisionSearchSort::Best => &["nd_lower(d.hit ->> '$.best')"],
        DecisionSearchSort::Loss => &["d.equity_loss"],
        DecisionSearchSort::Source => &[
            "nd_lower(d.hit ->> '$.engine')",
            "CAST(d.hit ->> '$.plies' AS INTEGER)",
            "d.hit ->> '$.depth'",
        ],
        DecisionSearchSort::GamePlan => &["d.game_plan"],
        DecisionSearchSort::Theme => &["d.theme"],
        DecisionSearchSort::PlayedOn => &["d.played_on"],
    }
}

/// The count and the page statement of `search`. Bind [`search_values`],
/// and for the page also `?20` limit and `?21` offset.
///
/// A single name is compared with `=`, so the loss order is read from
/// `decision_index_player_loss` without sorting (or `decision_index_player_theme`
/// when `theme` is filtered). For several names the index is still read for each,
/// and the page is chosen from its keys before any hit is read.
fn search_sql(search: &Search) -> (String, String) {
    let needs_match_join = search.database.is_some() || search.independent_only;
    let join = if needs_match_join {
        "JOIN matches m ON m.id = d.match_id"
    } else {
        ""
    };
    let db_scope = if search.database.is_some() {
        "m.database_id = ?2"
    } else {
        "?2 IS NULL"
    };
    let indep_scope = if search.independent_only {
        format!("(?19 = 0 OR {})", index::INDEPENDENT_MATCH)
    } else {
        "?19 = 0".to_string()
    };
    let names = match search.player.as_deref() {
        Some(list) if list.len() == 1 => "d.player_name = (?1 ->> '$[0]')",
        Some(_) => "d.player_name IN (SELECT value FROM json_each(?1))",
        None => "?1 IS NULL",
    };
    let index_hint =
        if search.theme.is_some() && search.player.as_ref().is_some_and(|list| list.len() == 1) {
            "INDEXED BY decision_index_player_theme"
        } else {
            ""
        };
    let filter = filter_sql(search);
    let (filtered, paging) = if let Some(report) = &search.report {
        use crate::player_insights::sqlite::{VERSUS, scope_sql};
        // Parameters 1..19 are the ordinary decision filters. Bind the report
        // separately at 21..25, after the strict positive-loss boundary at 20.
        let scope = scope_sql(report).replace('?', "?2");
        (
            format!(
                "FROM (WITH {scope} SELECT s.id,s.own_name FROM scoped s WHERE {VERSUS}) selected
            JOIN decision_index d ON d.match_id=selected.id AND +d.player_name=selected.own_name
            {join} WHERE d.equity_loss > ?20 AND {db_scope} AND {indep_scope} AND {filter}"
            ),
            "LIMIT ?26 OFFSET ?27",
        )
    } else {
        (
            format!(
                "FROM decision_index d {index_hint} {join} WHERE {names} AND {db_scope} AND {indep_scope} AND {filter}"
            ),
            "LIMIT ?20 OFFSET ?21",
        )
    };
    let count = format!("SELECT count(*) {filtered}");
    if search.sort == DecisionSearchSort::Loss {
        let order = search.direction.order_by();
        return (
            count,
            format!(
                "SELECT hit.hit, hit.theme, hit.theme_notes, hit.played_on FROM (
                     SELECT d.match_id, d.seq, d.equity_loss, d.game_no, d.decision_no
                     {filtered} ORDER BY {order} {paging}
                 ) d JOIN decision_index hit ON hit.match_id = d.match_id AND hit.seq = d.seq
                 ORDER BY {order}"
            ),
        );
    }
    let direction = match search.direction {
        LossDirection::Asc => "ASC",
        LossDirection::Desc => "DESC",
    };
    let keys = sort_keys(search.sort)
        .iter()
        .map(|key| format!("{key} {direction} NULLS LAST"))
        .collect::<Vec<_>>()
        .join(", ");
    (
        count,
        format!(
            "SELECT d.hit, d.theme, d.theme_notes, d.played_on {filtered}
             ORDER BY {keys}, d.match_id, d.seq {paging}"
        ),
    )
}

/// The values of `search`'s filters, `?1` to `?19`.
fn search_values(search: &Search) -> [Box<dyn ToSql + '_>; 19] {
    [
        Box::new(search.player.as_ref().map(Json)),
        Box::new(search.database.map(Id)),
        Box::new(search.kind),
        Box::new(search.mistake),
        Box::new(search.plan),
        Box::new(search.min_loss),
        Box::new(search.max_loss),
        Box::new(search.away),
        Box::new(search.opponent_away),
        Box::new(search.cube_value),
        Box::new(search.owner),
        Box::new(search.theme),
        Box::new(search.score_situation),
        Box::new(search.coach_note_bit),
        Box::new(search.played_from.as_deref()),
        Box::new(search.played_to.as_deref()),
        Box::new(search.crawford.map(i64::from)),
        Box::new(search.cube_stage),
        Box::new(i64::from(search.independent_only)),
    ]
}

/// `Search::read` inside a library read: the page and the total.
fn search_read(db: &Connection, search: &Search) -> DomainResult<(Vec<serde_json::Value>, usize)> {
    let (count, page) = search_sql(search);
    let filters = search_values(search);
    let mut values: Vec<&dyn ToSql> = filters.iter().map(|value| &**value as &dyn ToSql).collect();
    let scope = search
        .report
        .as_ref()
        .map(crate::player_insights::sqlite::ScopeParams::from_query);
    if let Some(params) = &scope {
        values.push(&0.0);
        values.extend(params.values());
    }
    let total: i64 = db.query_row(&count, values.as_slice(), |row| row.get(0))?;
    let total = usize::try_from(total).unwrap_or(0);
    if search.offset() >= total {
        return Ok((Vec::new(), total));
    }
    let (limit, offset) = (search.limit as i64, search.offset() as i64);
    values.extend([&limit as &dyn ToSql, &offset]);
    let items = db
        .prepare(&page)?
        .query_map(values.as_slice(), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?
        .map(|row| -> DomainResult<serde_json::Value> {
            let (hit_str, theme, theme_notes, played_on) = row?;
            let mut val: serde_json::Value =
                serde_json::from_str(&hit_str).context("Invalid indexed decision")?;
            if let Some(obj) = val.as_object_mut() {
                if let Some(theme_str) = theme {
                    obj.insert("theme".to_owned(), serde_json::Value::String(theme_str));
                }
                let notes = crate::checker_themes::CoachNote::from_bits(theme_notes);
                if !notes.is_empty() {
                    obj.insert(
                        "theme_notes".to_owned(),
                        serde_json::to_value(notes).context("Serialize theme_notes")?,
                    );
                }
                obj.insert("played_on".to_owned(), serde_json::Value::String(played_on));
            }
            Ok(val)
        })
        .collect::<DomainResult<_>>()?;
    Ok((items, total))
}

/// [`search_decisions_sorted_service`](super::search_decisions_sorted_service)
/// on a library, for a validated search whose player (when supplied) is not yet resolved.
pub(super) async fn search(
    library: &Store,
    mut search: Search,
) -> DomainResult<(Vec<serde_json::Value>, usize, Search)> {
    if let Some(id) = search.database {
        library.read(move |db| require_database(db, id)).await?;
    }
    if let Some(report) = &search.report {
        let report = *report;
        let stale = library
            .read(move |db| -> DomainResult<_> {
                use crate::player_insights::sqlite::{ScopeParams, scope_sql};
                let params = ScopeParams::from_query(&report);
                Ok(stale_matches(
                    db,
                    &report_candidates_sql(&scope_sql(&report)),
                    rusqlite::params_from_iter(params.values()),
                )?)
            })
            .await?;
        publish_stale(library, stale).await?;
    } else {
        if let Some(raw_players) = search.player.take() {
            search.player = Some(names(library, raw_players[0].clone()).await?);
        }
        refresh_scope_opt(
            library,
            search.database,
            search.player.clone(),
            search.independent_only,
        )
        .await?;
    }
    library
        .read(move |db| -> DomainResult<_> {
            let (items, total) = search_read(db, &search)?;
            Ok((items, total, search))
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::test_support::{MISSING_GNUBG, OnLibrary};

    #[tokio::test]
    async fn sqlite_work_single_match_reads_only_its_selected_decisions() {
        use crate::library::query_tests::{benchmark, check_writer_work, matches};

        let app = OnLibrary::open(MISSING_GNUBG, |s| s).await;
        let store = app.store();
        store.write(|tx| {
            matches(tx, if benchmark() { 500 } else { 12 })?;
            tx.execute_batch(
                "INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,crawford,id)
                 SELECT id,1,100,0,0,0,id FROM matches;
                 INSERT INTO jobs(id,match_uuid,kind,plies,status,created_at,updated_at,engine_config,
                                  engine_snapshot,source_revision,result,total_games,completed_games)
                 SELECT id,id,'match',2,'completed',match_no,match_no,'cfg','{}',0,
                        json_object('engine','Native'),1,1 FROM matches;
                 WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<100)
                 INSERT INTO move_analyses(job_id,game_no,decision_no,player,kind,equity_loss,data)
                 SELECT id,1,i,i%2,'checker',0.0,'{}' FROM jobs,n;
                 INSERT INTO match_analysis_games SELECT id,1,'{}' FROM jobs;
                 INSERT INTO imported_analyses(id,match_uuid,source_ordinal,game_no,source_move_no,kind,data)
                 SELECT unhex(printf('%032x',id)),job_id,decision_no,1,decision_no,'checker',
                        json_object('engine','Imported','raw',json_object('best_equity',0.1))
                 FROM move_analyses;
                 INSERT INTO analysis_selections(match_id,analysis_id,updated_at)
                 SELECT id,'imported:' || nd_uuid(id),0 FROM matches WHERE match_no=2;"
            )?;
            anyhow::Ok(())
        }).await.unwrap();
        check_writer_work(store, "one decision index source", async || {
            store
                .write(|tx| -> DomainResult<()> {
                    let id = Uuid::from_u128(1);
                    let candidate = candidate_on(tx, id)?.unwrap();
                    assert_eq!(candidate.id, id);
                    let saved = read_saved_decisions(tx, None, Some(id), None)?;
                    assert_eq!(saved.games.len(), 1);
                    assert_eq!(saved.games[0].engine, "Native");
                    assert_eq!(saved.rows.len(), 100);
                    assert!(saved.rows.iter().all(|row| row.job_id == id));
                    assert!(saved.imported.rows.is_empty());
                    Ok(())
                })
                .await
                .unwrap();
        })
        .await;
        // Rebind the same cached statements to a match with an explicit imported selection.
        store
            .write(|db| -> DomainResult<()> {
                let id = Uuid::from_u128(2);
                let saved = read_saved_decisions(db, None, Some(id), None)?;
                assert!(saved.rows.is_empty());
                assert_eq!(saved.imported.rows.len(), 100);
                assert!(saved.imported.rows.iter().all(|row| row.match_id == id));
                // A player-wide scope still supports an absent match parameter.
                let empty = read_saved_decisions(db, None, None, Some(&["carol".to_owned()]))?;
                assert!(empty.games.is_empty() && empty.imported.games.is_empty());
                Ok(())
            })
            .await
            .unwrap();
        app.close().await;
    }

    fn search_plans(
        db: &Connection,
        query: crate::recurring_mistakes::DecisionSearchQuery,
        sort: DecisionSearchSort,
        names: Vec<String>,
    ) -> DomainResult<[Vec<String>; 2]> {
        let mut search = Search::validated(query)?;
        search.sort = sort;
        search.player = (!names.is_empty()).then_some(names);
        let (count, page) = search_sql(&search);
        let filters = search_values(&search);
        let mut values: Vec<&dyn ToSql> =
            filters.iter().map(|value| &**value as &dyn ToSql).collect();
        let plan = |sql: &str, values: &[&dyn ToSql]| -> rusqlite::Result<Vec<String>> {
            db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                .query_map(values, |row| row.get::<_, String>(3))?
                .collect()
        };
        let counted = plan(&count, &values)?;
        let (limit, offset) = (50_i64, 0_i64);
        values.extend([&limit as &dyn ToSql, &offset]);
        Ok([counted, plan(&page, &values)?])
    }

    #[tokio::test]
    async fn practice_days_and_indexed_fallback_dates_use_local_time() {
        const ZONE: &str = "NEONDOJO_PRACTICE_DAY_TEST_ZONE";
        let Some(zone) = std::env::var_os(ZONE) else {
            // Local time is a process-wide setting. Give each test run a fresh zone
            // without mutating the environment of any concurrent library tests.
            let module = module_path!().split_once("::").unwrap().1;
            let name = format!("{module}::practice_days_and_indexed_fallback_dates_use_local_time");
            for zone in ["Europe/Berlin", "Pacific/Auckland"] {
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", &name, "--nocapture"])
                    .env("TZ", zone)
                    .env(ZONE, zone)
                    .output()
                    .unwrap();
                assert!(
                    child.status.success()
                        && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
                    "{zone}: {}{}",
                    String::from_utf8_lossy(&child.stdout),
                    String::from_utf8_lossy(&child.stderr)
                );
            }
            return;
        };

        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let fixture =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
        let match_id = library
            .facade
            .import_match_path(&fixture, None)
            .await
            .unwrap()
            .r#match
            .id;
        let store = library.store();
        store
            .write(move |tx| -> DomainResult<()> {
                let micros =
                    |time| Micros(chrono::DateTime::parse_from_rfc3339(time).unwrap().to_utc());
                for (time, plan, verdict, loss) in [
                    ("2026-12-06T22:30:00Z", "Opening", "error", 0.3),
                    ("2026-12-06T23:30:00Z", "Opening", "best", 0.0),
                    ("2026-12-06T23:45:00Z", "Opening", "error", 0.2),
                    ("2026-07-06T21:30:00Z", "Opening", "error", 0.1),
                    ("2026-07-06T22:30:00Z", "Opening", "best", 0.0),
                    ("2026-01-01T12:00:00Z", "Standalone", "best", 0.0),
                ] {
                    tx.execute(
                        "INSERT INTO mistake_practice_attempts
                         (id, attempted_at, player, game_plan, mistake_kind, verdict, equity_loss)
                         VALUES (?1, ?2, 'Alice', ?3, 'checker', ?4, ?5)",
                        params![Id(Uuid::new_v4()), micros(time), plan, verdict, loss],
                    )?;
                }
                tx.execute(
                    "UPDATE matches SET created_at = ?2, played_on = NULL WHERE id = ?1",
                    params![Id(match_id), micros("2026-12-06T23:30:00Z")],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let days = library
            .facade
            .list_mistake_practice_history()
            .await
            .unwrap()
            .items;
        let groups: Vec<_> = days
            .iter()
            .map(|day| {
                (
                    day.day.to_string(),
                    day.game_plan.as_str(),
                    day.attempts,
                    day.best,
                )
            })
            .collect();
        let wanted = if zone == "Europe/Berlin" {
            vec![
                ("2026-12-07", "Opening", 2, 1),
                ("2026-12-06", "Opening", 1, 0),
                ("2026-07-07", "Opening", 1, 1),
                ("2026-07-06", "Opening", 1, 0),
                ("2026-01-01", "Standalone", 1, 1),
            ]
        } else {
            vec![
                ("2026-12-07", "Opening", 3, 1),
                ("2026-07-07", "Opening", 2, 1),
                ("2026-01-01", "Standalone", 1, 1),
            ]
        };
        assert_eq!(
            groups
                .iter()
                .map(|(day, plan, attempts, best)| (day.as_str(), *plan, *attempts, *best))
                .collect::<Vec<_>>(),
            wanted,
        );
        let wanted_mean = if zone == "Europe/Berlin" {
            0.1
        } else {
            0.5 / 3.0
        };
        assert!((days[0].average_equity_loss - wanted_mean).abs() < 1e-12);

        publish(store, match_id).await.unwrap();
        store
            .write(move |tx| -> DomainResult<()> {
                let row = candidate_on(tx, match_id)?.unwrap();
                // The old index wrote UTC days and omitted the resolved date from its fingerprint.
                let suffix = format!("|{}", row.played);
                let previous = row
                    .fingerprint
                    .strip_suffix(&suffix)
                    .unwrap_or(&row.fingerprint);
                assert!(
                    tx.execute(
                        "UPDATE decision_index SET played_on = '2026-12-06' WHERE match_id = ?1",
                        [Id(match_id)],
                    )? > 0
                );
                tx.execute(
                    "UPDATE decision_index_matches SET fingerprint = ?2 WHERE match_id = ?1",
                    params![Id(match_id), previous],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        publish(store, match_id).await.unwrap();
        let assert_index_day = |expected: &'static str| async move {
            store
                .read(move |db| -> DomainResult<()> {
                    let dates = db
                        .prepare(
                            "SELECT DISTINCT played_on FROM decision_index WHERE match_id = ?1",
                        )?
                        .query_map([Id(match_id)], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    assert_eq!(dates, [expected]);
                    Ok(())
                })
                .await
                .unwrap();
        };
        assert_index_day("2026-12-07").await;

        store
            .write(move |tx| -> DomainResult<()> {
                tx.execute(
                    "UPDATE matches SET played_on = '2014-08-10' WHERE id = ?1",
                    [Id(match_id)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        publish(store, match_id).await.unwrap();
        assert_index_day("2014-08-10").await;
        library.close().await;
    }

    #[tokio::test]
    async fn loss_search_pages_use_the_player_loss_index() {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        library
            .store()
            .read(|db| -> DomainResult<()> {
                let query = serde_json::from_value(serde_json::json!({"player":"Alice"})).unwrap();
                let [count, page] = search_plans(
                    db,
                    query,
                    DecisionSearchSort::Loss,
                    vec!["alice".to_owned()],
                )?;
                let covering = "SEARCH d USING COVERING INDEX decision_index_player_loss";
                assert!(
                    count.iter().any(|step| step.starts_with(covering)),
                    "{count:?}"
                );
                let key_steps = &page[..page.iter().position(|step| step == "SCAN d").unwrap()];
                assert!(
                    key_steps.iter().any(|step| step.starts_with(covering)),
                    "{page:?}"
                );
                assert!(
                    key_steps.iter().all(|step| !step.contains("TEMP B-TREE")),
                    "{page:?}"
                );
                Ok(())
            })
            .await
            .unwrap();
        library.close().await;
    }

    #[tokio::test]
    async fn mistakes_query_and_search_filter_by_theme_and_score_situation() {
        use crate::checker_themes::CheckerTheme;
        use crate::game_plan::GamePlan;
        use crate::player_insights::ScoreSituation;
        use crate::recurring_mistakes::{DecisionSearchQuery, MistakesQuery};
        use chrono::Utc;

        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let match_id = Uuid::new_v4();
        let now = Utc::now();

        store
            .write(move |tx| -> DomainResult<()> {
                tx.execute(
                    "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                         position_count, created_at, match_no, original, sgf)
                     VALUES (?1, 'theme-score.sgf', 'sgf', '0123456789abcdef', 'Alice', 'Bob', 5, 3, ?2, 1, X'', '')",
                    params![Id(match_id), Micros(now)],
                )?;
                tx.execute(
                    "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                     VALUES (?1, 'test-fp', ?2)",
                    params![Id(match_id), Micros(now)],
                )?;
                let hit = serde_json::json!({
                    "reference": {"job_id": null, "imported_analysis_id": null, "game_no": 1, "decision_no": 1},
                    "kind": "checker",
                    "position": {
                        "id": Uuid::new_v4(),
                        "match_uuid": match_id,
                        "ordinal": 1,
                        "game_no": 1,
                        "ply": 1,
                        "player": 0,
                        "dice": [6, 1],
                        "board": crate::backgammon::initial_board().to_vec(),
                        "position_id": "4HPwATDgc/ABMA",
                        "gnubg_match_id": "cAgAAAAAAAAA",
                        "cube_enabled": true,
                        "notation": ""
                    },
                    "players": ["Alice", "Bob"],
                    "engine": "neongammon",
                    "plies": 2,
                    "played": "13/7 8/7",
                    "best": "13/7 8/7",
                    "equity_loss": 0.15,
                    "mistake_kind": "checker",
                    "game_plan": "racing",
                    "away": [1, 1],
                    "cube_value": 1,
                    "cube_owner": "centered",
                    "played_on": "2026-04-01"
                })
                .to_string();

                // Row 1: Bearoff theme at DMP (away 1-1, match_length 5)
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind,
                      game_plan, opportunity, mistake_kind, equity_loss, match_length,
                      away_own, away_opponent, cube_value, cube_owner, theme, theme_notes,
                      played_on, hit)
                     VALUES (?1, 1, 1, 1, 'alice', 'checker', 'racing', 'checker', 'checker',
                             0.15, 5, 1, 1, 1, 'centered', 'bearoff', 0, '2026-04-01', ?2)",
                    params![Id(match_id), &hit],
                )?;
                // Row 2: Hitting theme at DMP
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind,
                      game_plan, opportunity, mistake_kind, equity_loss, match_length,
                      away_own, away_opponent, cube_value, cube_owner, theme, theme_notes,
                      played_on, hit)
                     VALUES (?1, 2, 1, 2, 'alice', 'checker', 'attacking', 'checker', 'checker',
                             0.20, 5, 1, 1, 1, 'centered', 'hitting', 0, '2026-04-01', ?2)",
                    params![Id(match_id), &hit],
                )?;
                // Row 3: Bearoff theme at Money (match_length 0)
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind,
                      game_plan, opportunity, mistake_kind, equity_loss, match_length,
                      away_own, away_opponent, cube_value, cube_owner, theme, theme_notes,
                      played_on, hit)
                     VALUES (?1, 3, 2, 1, 'alice', 'checker', 'racing', 'checker', 'checker',
                             0.12, 0, NULL, NULL, 1, 'centered', 'bearoff', 0, '2026-04-01', ?2)",
                    params![Id(match_id), &hit],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        // Validate serde round-trip on MistakesQuery with theme + score_situation
        let query_json = serde_json::json!({
            "player": "Alice",
            "min_loss": 0.08,
            "theme": "bearoff",
            "score_situation": "dmp"
        });
        let parsed_q: MistakesQuery = serde_json::from_value(query_json).unwrap();
        assert_eq!(parsed_q.theme, Some(CheckerTheme::Bearoff));
        assert_eq!(parsed_q.score_situation, Some(ScoreSituation::Dmp));

        store
            .read(|db| -> DomainResult<()> {
                let names = vec!["alice".to_owned()];

                // Filter by Bearoff theme only -> matches rows 1 & 3 (racing/checker count = 2)
                let (bearoff_groups, _, _) = groups(
                    db,
                    None,
                    &names,
                    None,
                    0.08,
                    false,
                    Some(CheckerTheme::Bearoff),
                    None,
                )?;
                assert_eq!(bearoff_groups.len(), 1);
                assert_eq!(bearoff_groups[0].game_plan, GamePlan::Racing);
                assert_eq!(bearoff_groups[0].count, 2);

                // Filter by Bearoff + DMP -> matches only row 1 (count = 1, total_loss = 0.15)
                let (dmp_groups, _, _) = groups(
                    db,
                    None,
                    &names,
                    None,
                    0.08,
                    false,
                    Some(CheckerTheme::Bearoff),
                    Some(ScoreSituation::Dmp),
                )?;
                assert_eq!(dmp_groups.len(), 1);
                assert_eq!(dmp_groups[0].count, 1);
                assert!((dmp_groups[0].total_loss - 0.15).abs() < 1e-9);

                // DecisionSearchQuery with theme + score_situation returns exact 1 hit
                let mut search = Search::validated(DecisionSearchQuery {
                    player: Some("Alice".into()),
                    min_loss: Some(0.08),
                    theme: Some(CheckerTheme::Bearoff),
                    score_situation: Some(ScoreSituation::Money),
                    ..Default::default()
                })?;
                search.player = Some(names);
                let (items, total) = search_read(db, &search)?;
                assert_eq!(total, 1);
                assert_eq!(items.len(), 1);
                assert_eq!(items[0]["theme"], "bearoff");
                assert_eq!(items[0]["played_on"], "2026-04-01");
                Ok(())
            })
            .await
            .unwrap();

        library.close().await;
    }

    #[tokio::test]
    async fn theme_search_uses_player_theme_partial_index() {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        library
            .store()
            .read(|db| -> DomainResult<()> {
                let query = serde_json::from_value(serde_json::json!({
                    "player": "Alice",
                    "theme": "bearoff"
                }))
                .unwrap();
                let [count, page] = search_plans(
                    db,
                    query,
                    DecisionSearchSort::Loss,
                    vec!["alice".to_owned()],
                )?;
                let partial = "decision_index_player_theme";
                assert!(count.iter().any(|step| step.contains(partial)), "{count:?}");
                assert!(page.iter().any(|step| step.contains(partial)), "{page:?}");
                Ok(())
            })
            .await
            .unwrap();
        library.close().await;
    }

    #[tokio::test]
    async fn decision_search_supports_coach_note_cube_stage_period_crawford_optional_player_and_saved_searches()
     {
        use crate::checker_themes::{CheckerTheme, CoachNote};
        use crate::position_browser::{
            CreateDecisionSearch, DecisionFilterDefinition, UpdateDecisionSearch,
        };
        use crate::recurring_mistakes::{CubeStage, DecisionSearchQuery};
        use chrono::{NaiveDate, Utc};

        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let match_id = Uuid::new_v4();
        let now = Utc::now();

        store
            .write(move |tx| -> DomainResult<()> {
                tx.execute(
                    "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                         position_count, created_at, match_no, original, sgf)
                     VALUES (?1, 'wave3-search.sgf', 'sgf', 'abcdef0123456789', 'Alice', 'Bob', 7, 3, ?2, 1, X'', '')",
                    params![Id(match_id), Micros(now)],
                )?;
                tx.execute(
                    "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                     VALUES (?1, 'wave3-fp', ?2)",
                    params![Id(match_id), Micros(now)],
                )?;
                let make_hit = |crawford: bool| {
                    serde_json::json!({
                        "reference": {"job_id": null, "imported_analysis_id": null, "game_no": 1, "decision_no": 1},
                        "kind": "checker",
                        "position": {
                            "id": Uuid::new_v4(),
                            "match_uuid": match_id,
                            "ordinal": 1,
                            "game_no": 1,
                            "ply": 1,
                            "player": 0,
                            "dice": [6, 1],
                            "board": crate::backgammon::initial_board().to_vec(),
                            "position_id": "4HPwATDgc/ABMA",
                            "gnubg_match_id": "cAgAAAAAAAAA",
                            "cube_enabled": true,
                            "notation": ""
                        },
                        "players": ["Alice", "Bob"],
                        "engine": "neongammon",
                        "plies": 2,
                        "played": "13/7 8/7",
                        "best": "24/18 13/12",
                        "equity_loss": 0.14,
                        "mistake_kind": "checker",
                        "game_plan": "attacking",
                        "away": [3, 4],
                        "crawford": crawford,
                        "cube_value": 1,
                        "cube_owner": null,
                        "practicable": true
                    })
                    .to_string()
                };
                let hit_non_crawford = make_hit(false);
                let hit_crawford = make_hit(true);

                // Row 1: Alice, checker, MissedLooseHit bit, 2026-04-01, crawford = false
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind,
                      game_plan, opportunity, mistake_kind, equity_loss, match_length,
                      away_own, away_opponent, cube_value, cube_owner, theme, theme_notes,
                      played_on, hit)
                     VALUES (?1, 1, 1, 1, 'alice', 'checker', 'attacking', 'checker', 'checker',
                             0.14, 7, 3, 4, 1, 'centered', 'hitting', ?2, '2026-04-01', ?3)",
                    params![
                        Id(match_id),
                        CoachNote::MissedLooseHit.bit() | CoachNote::MissedHit.bit(),
                        &hit_non_crawford
                    ],
                )?;
                // Row 2: Bob, cube_offer redouble (cube_owner='self', cube_value=2), 2026-01-15, crawford = true
                tx.execute(
                    "INSERT INTO decision_index
                     (match_id, seq, game_no, decision_no, player_name, question_kind,
                      game_plan, opportunity, mistake_kind, equity_loss, match_length,
                      away_own, away_opponent, cube_value, cube_owner, theme, theme_notes,
                      played_on, hit)
                     VALUES (?1, 2, 1, 2, 'bob', 'cube_offer', 'racing', 'missed_double', 'missed_double',
                             0.18, 7, 1, 4, 2, 'self', NULL, 0, '2026-01-15', ?2)",
                    params![Id(match_id), &hit_crawford],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        store
            .read(|db| -> DomainResult<()> {
                // Optional player: None returns both Alice & Bob
                let search = Search::validated(DecisionSearchQuery {
                    player: None,
                    min_loss: Some(0.05),
                    ..Default::default()
                })?;
                let (items, total) = search_read(db, &search)?;
                assert_eq!(total, 2);
                assert_eq!(items.len(), 2);

                // CoachNote filter + projected theme_notes array
                let search = Search::validated(DecisionSearchQuery {
                    player: None,
                    coach_note: Some(CoachNote::MissedLooseHit),
                    ..Default::default()
                })?;
                let (items, total) = search_read(db, &search)?;
                assert_eq!(total, 1);
                assert_eq!(items[0]["theme"], "hitting");
                let notes: Vec<CoachNote> =
                    serde_json::from_value(items[0]["theme_notes"].clone()).unwrap();
                assert!(notes.contains(&CoachNote::MissedLooseHit));
                assert!(notes.contains(&CoachNote::MissedHit));

                // CubeStage::Redouble + Crawford + played_to
                let search = Search::validated(DecisionSearchQuery {
                    player: None,
                    cube_stage: Some(CubeStage::Redouble),
                    crawford: Some(true),
                    played_to: Some(NaiveDate::from_ymd_opt(2026, 2, 1).unwrap()),
                    ..Default::default()
                })?;
                let (items, total) = search_read(db, &search)?;
                assert_eq!(total, 1);
                assert_eq!(items[0]["played_on"], "2026-01-15");

                // played_from excludes Row 2 (2026-01-15), keeps Row 1 (2026-04-01)
                let search = Search::validated(DecisionSearchQuery {
                    player: None,
                    played_from: Some(NaiveDate::from_ymd_opt(2026, 3, 1).unwrap()),
                    ..Default::default()
                })?;
                let (_, total) = search_read(db, &search)?;
                assert_eq!(total, 1);
                Ok(())
            })
            .await
            .unwrap();

        // Saved Decision Searches CRUD inside existing `position_filters` table
        let def = DecisionFilterDefinition::from_query(
            DecisionSearchQuery {
                player: Some("Alice".into()),
                theme: Some(CheckerTheme::Bearoff),
                min_loss: Some(0.05),
                ..Default::default()
            },
            Some("quarter".into()),
        );
        let created = library
            .facade
            .save_decision_search(CreateDecisionSearch {
                name: "90-day Bearoff".into(),
                definition: def.clone(),
            })
            .await
            .unwrap();
        assert_eq!(created.name, "90-day Bearoff");
        assert_eq!(created.definition.period.as_deref(), Some("quarter"));
        // Must NOT leak into Saved Positions list_saved_searches!
        assert!(
            library
                .facade
                .list_saved_searches()
                .await
                .unwrap()
                .is_empty()
        );
        let list = library.facade.list_saved_decision_searches().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, created.id);

        let updated = library
            .facade
            .update_saved_decision_search(
                created.id,
                UpdateDecisionSearch {
                    name: "90-day Bearoff Updated".into(),
                    definition: def,
                    expected_version: created.version,
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.version, created.version + 1);
        library
            .facade
            .delete_saved_decision_search(updated.id, updated.version)
            .await
            .unwrap();
        assert!(
            library
                .facade
                .list_saved_decision_searches()
                .await
                .unwrap()
                .is_empty()
        );

        library.close().await;
    }
}

#[cfg(test)]
mod revisions;
