#[cfg(any(test, feature = "postgres-reference"))]
use crate::search::literal_pattern;
use crate::{api::AppState, import::ImportedMatch, model::*};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};
use uuid::Uuid;

pub(crate) mod sqlite;

// Keep large source artifacts out of every summary/list response at the SQL boundary.
#[cfg(any(test, feature = "postgres-reference"))]
const MATCH_SUMMARY: &str = "SELECT id,NOT collection_only AS source_available,filename,format,white,black,match_length,position_count,created_at FROM matches";

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn import_match(
    pool: &PgPool,
    filename: &str,
    format: &str,
    bytes: &[u8],
    sgf: &str,
    imported: &ImportedMatch,
) -> Result<ImportResponse> {
    import_match_in_database(
        pool,
        filename,
        format,
        bytes,
        sgf,
        imported,
        crate::databases::default_database_id(pool).await?,
    )
    .await
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn import_match_in_database(
    pool: &PgPool,
    filename: &str,
    format: &str,
    bytes: &[u8],
    sgf: &str,
    imported: &ImportedMatch,
    database_id: Uuid,
) -> Result<ImportResponse> {
    import_source_in_database(
        pool,
        filename,
        format,
        bytes,
        sgf,
        imported,
        Vec::new(),
        database_id,
    )
    .await
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Import a source file together with the irregularities its conversion
/// resolved. They are saved with the match and returned in the response.
#[allow(clippy::too_many_arguments)]
pub async fn import_source_in_database(
    pool: &PgPool,
    filename: &str,
    format: &str,
    bytes: &[u8],
    sgf: &str,
    imported: &ImportedMatch,
    warnings: Vec<ImportWarning>,
    database_id: Uuid,
) -> Result<ImportResponse> {
    let prepared = MatchImport::prepare(filename, format, bytes, sgf, imported)
        .await?
        .with_warnings(warnings);
    let mut tx = pool.begin().await?;
    let result = insert_match_import(&mut tx, database_id, prepared).await?;
    tx.commit().await?;
    Ok(result)
}

/// [`import_source_in_database`] on the store `state` runs on.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn import_source(
    state: &AppState,
    filename: &str,
    format: &str,
    bytes: &[u8],
    sgf: &str,
    imported: &ImportedMatch,
    warnings: Vec<ImportWarning>,
    database_id: Uuid,
) -> Result<ImportResponse> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            let prepared = MatchImport::prepare(filename, format, bytes, sgf, imported)
                .await?
                .with_warnings(warnings);
            sqlite::insert_match_import(library, database_id, prepared).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            import_source_in_database(
                pool,
                filename,
                format,
                bytes,
                sgf,
                imported,
                warnings,
                database_id,
            )
            .await
        }
    }
}

/// [`get_match`] on the store `state` runs on.
pub(crate) async fn get_match_on(state: &AppState, id: Uuid) -> Result<Option<MatchSummary>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::get_match(library, id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => get_match(pool, id).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Library entry archived from exactly these source bytes, preferring `preferred` when it was copied.
pub(crate) async fn library_match_by_source(
    pool: &PgPool,
    bytes: &[u8],
    preferred: Uuid,
) -> Result<Option<MatchSummary>> {
    let hash = format!("{:x}", Sha256::digest(bytes));
    // One indexed (database_id, sha256) probe per library database also finds moved entries.
    Ok(sqlx::query_as(
        "SELECT m.id,true AS source_available,m.filename,m.format,m.white,m.black,m.match_length,m.position_count,m.created_at
         FROM databases d
         CROSS JOIN LATERAL (SELECT id,filename,format,white,black,match_length,position_count,created_at,collection_only
               FROM matches WHERE database_id=d.id AND sha256=$1) m
         WHERE NOT d.collection_only AND NOT m.collection_only AND d.id<>$3
         ORDER BY d.id=$2 DESC,m.created_at,m.id LIMIT 1",
    )
    .bind(hash)
    .bind(preferred)
    .bind(crate::play::PAUSED_MATCHES_DATABASE_ID)
    .fetch_optional(pool)
    .await?)
}

pub(crate) struct MatchImport<'a> {
    filename: &'a str,
    format: &'a str,
    bytes: &'a [u8],
    sgf: &'a str,
    imported: &'a ImportedMatch,
    hash: String,
    metadata: crate::databases::SourceMetadata,
    source_moves: Vec<crate::import::sgf::SourceMove>,
    source_analysis: Vec<crate::imported_analysis::ImportedAnalysisData>,
    beaver_enabled: Option<bool>,
    max_cube_value: Option<i32>,
    warnings: Vec<ImportWarning>,
}

impl<'a> MatchImport<'a> {
    pub(crate) async fn prepare(
        filename: &'a str,
        format: &'a str,
        bytes: &'a [u8],
        sgf: &'a str,
        imported: &'a ImportedMatch,
    ) -> Result<Self> {
        ensure!(
            !imported.positions.is_empty(),
            "The file contains no checker moves"
        );
        ensure!(
            imported.positions.len() <= 100_000,
            "Too many positions in one file"
        );
        let analysis_source = sgf.to_owned();
        let declared_cap = imported.max_cube_value.unwrap_or(32768);
        let parsed_format = crate::import::MatchFormat::from_extension(format);
        let original = bytes.to_vec();
        // Hashing and parsing a large source would stall the async runtime.
        let (hash, metadata, source_moves, source_analysis, (beaver_enabled, max_cube_value)) =
            tokio::task::spawn_blocking(move || {
                let hash = format!("{:x}", Sha256::digest(&original));
                let metadata = crate::databases::source_metadata(&analysis_source);
                let (moves, analysis) =
                    crate::imported_analysis::extract_with_moves(&analysis_source)?;
                let rules = match parsed_format {
                    Some(crate::import::MatchFormat::Sgf | crate::import::MatchFormat::Bgf) => (Some(false), Some(declared_cap)),
                    Some(fmt) => match fmt.extract_rollout_rules(&original) {
                        Ok(rules) => rules,
                        Err(error) => {
                            tracing::warn!(format = fmt.id(), %error, "Could not extract rollout rules during import");
                            (None, None)
                        }
                    },
                    None => (None, None),
                };
                anyhow::Ok((hash, metadata, moves, analysis, rules))
            })
            .await??;
        Ok(Self {
            filename,
            format,
            bytes,
            sgf,
            imported,
            hash,
            metadata,
            source_moves,
            source_analysis,
            beaver_enabled,
            max_cube_value,
            warnings: Vec::new(),
        })
    }

    pub(crate) fn with_warnings(mut self, warnings: Vec<ImportWarning>) -> Self {
        self.warnings = warnings;
        self
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn insert_match_import(
    tx: &mut Transaction<'_, Postgres>,
    database_id: Uuid,
    prepared: MatchImport<'_>,
) -> Result<ImportResponse> {
    let MatchImport {
        filename,
        format,
        bytes,
        sgf,
        imported,
        hash,
        metadata,
        source_moves,
        source_analysis,
        beaver_enabled,
        max_cube_value,
        warnings,
    } = prepared;
    let id = Uuid::new_v4();
    // Match moves and database deletion lock the owner before touching matches.
    let available: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM databases WHERE id=$1 AND NOT collection_only AND id<>$2 FOR KEY SHARE",
    )
    .bind(database_id)
    .bind(crate::play::PAUSED_MATCHES_DATABASE_ID)
    .fetch_optional(&mut **tx)
    .await?;
    ensure!(available.is_some(), "Database not found");
    let inserted: Option<Uuid> = sqlx::query_scalar("INSERT INTO matches(id,filename,format,sha256,white,black,match_length,position_count,original,sgf,database_id,played_on,tournament,round,place,result_state,white_score,black_score,import_warnings,beaver_enabled,max_cube_value) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21) ON CONFLICT(database_id,sha256) DO NOTHING RETURNING id")
        .bind(id).bind(filename).bind(format).bind(&hash).bind(&imported.players[0]).bind(&imported.players[1])
        .bind(imported.match_length).bind(imported.positions.len() as i32).bind(bytes).bind(sgf).bind(database_id).bind(metadata.played_on).bind(metadata.tournament).bind(metadata.round).bind(metadata.place).bind(metadata.result_state).bind(metadata.white_score).bind(metadata.black_score).bind(sqlx::types::Json(&warnings)).bind(beaver_enabled).bind(max_cube_value)
        .fetch_optional(&mut **tx).await?;
    if inserted.is_none() {
        let existing = sqlx::query_as::<_, MatchSummary>(&format!(
            "{MATCH_SUMMARY} WHERE sha256=$1 AND database_id=$2"
        ))
        .bind(hash)
        .bind(database_id)
        .fetch_one(&mut **tx)
        .await?;
        return Ok(ImportResponse {
            r#match: existing,
            duplicate: true,
            warnings: Vec::new(),
        });
    }
    for (batch, positions) in imported.positions.chunks(500).enumerate() {
        let mut query = QueryBuilder::<Postgres>::new(
            "INSERT INTO positions(id,match_uuid,ordinal,game_no,ply,player,dice,board,position_id,gnubg_match_id,notation) ",
        );
        query.push_values(positions.iter().enumerate(), |mut q, (index, p)| {
            q.push_bind(Uuid::new_v4())
                .push_bind(id)
                .push_bind((batch * 500 + index) as i32)
                .push_bind(p.game_no)
                .push_bind(p.ply)
                .push_bind(p.player)
                .push_bind(p.dice.to_vec())
                .push_bind(&p.board)
                .push_bind(&p.position_id)
                .push_bind(&p.match_id)
                .push_bind(&p.notation);
        });
        query.build().execute(&mut **tx).await?;
    }
    insert_games(tx, id, &imported.games).await?;
    crate::move_catalog::insert_moves(tx, id, &source_moves).await?;
    crate::imported_analysis::insert_records(tx, id, &source_analysis).await?;
    let summary = sqlx::query_as::<_, MatchSummary>(&format!("{MATCH_SUMMARY} WHERE id=$1"))
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
    Ok(ImportResponse {
        r#match: summary,
        duplicate: false,
        warnings,
    })
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn insert_games(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    match_id: Uuid,
    games: &[MatchGame],
) -> Result<()> {
    for batch in games.chunks(500) {
        let mut query = QueryBuilder::<Postgres>::new(
            "INSERT INTO match_games(match_uuid,game_no,position_count,white_score,black_score,crawford,cube_enabled) ",
        );
        query.push_values(batch, |mut q, game| {
            q.push_bind(match_id)
                .push_bind(game.game_no)
                .push_bind(game.position_count)
                .push_bind(game.white_score)
                .push_bind(game.black_score)
                .push_bind(game.crawford)
                .push_bind(game.cube_enabled);
        });
        query.build().execute(&mut **tx).await?;
    }
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
/// The game catalog of a match. Results are not derived; scope checks need
/// only the games.
const GAME_CATALOG: &str = "SELECT game_no,position_count,white_score,black_score,crawford,cube_enabled FROM match_games WHERE match_uuid=$1 ORDER BY game_no";
#[cfg(any(test, feature = "postgres-reference"))]
pub async fn game_catalog(pool: &PgPool, match_id: Uuid) -> Result<Option<Vec<MatchGame>>> {
    let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM matches WHERE id=$1)")
        .bind(match_id)
        .fetch_one(&mut *tx)
        .await?;
    if !exists {
        return Ok(None);
    }
    let games = sqlx::query_as::<_, MatchGame>(GAME_CATALOG)
        .bind(match_id)
        .fetch_all(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some(games))
}

/// [`game_catalog`] on the store `state` runs on.
pub(crate) async fn game_catalog_on(
    state: &AppState,
    match_id: Uuid,
) -> Result<Option<Vec<MatchGame>>> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => sqlite::game_catalog(library, match_id).await,
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => game_catalog(pool, match_id).await,
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn import_warnings(pool: &PgPool, match_id: Uuid) -> Result<Option<Vec<ImportWarning>>> {
    let warnings: Option<sqlx::types::Json<Vec<ImportWarning>>> =
        sqlx::query_scalar("SELECT import_warnings FROM matches WHERE id=$1")
            .bind(match_id)
            .fetch_optional(pool)
            .await?;
    Ok(warnings.map(|sqlx::types::Json(warnings)| warnings))
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn match_games(pool: &PgPool, match_id: Uuid) -> Result<Option<Vec<MatchGame>>> {
    match game_catalog(pool, match_id).await? {
        Some(games) => Ok(Some(enrich_game_results(pool, match_id, games).await?)),
        None => Ok(None),
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// The game catalog with results inside the caller's snapshot. Unlike
/// [`match_games`] it never builds a missing catalog; call [`game_catalog`]
/// before opening a read-only snapshot.
pub(crate) async fn match_games_on(
    connection: &mut sqlx::PgConnection,
    match_id: Uuid,
) -> Result<Vec<MatchGame>> {
    let games = sqlx::query_as::<_, MatchGame>(GAME_CATALOG)
        .bind(match_id)
        .fetch_all(&mut *connection)
        .await?;
    enrich_game_results(&mut *connection, match_id, games).await
}

// Computed metadata deliberately stays out of match_games and retained source-less
// collection context. A damaged/unavailable source must not hide the catalog.
#[cfg(any(test, feature = "postgres-reference"))]
async fn enrich_game_results(
    executor: impl sqlx::PgExecutor<'_>,
    id: Uuid,
    games: Vec<MatchGame>,
) -> Result<Vec<MatchGame>> {
    let source: Option<String> =
        sqlx::query_scalar("SELECT sgf FROM matches WHERE id=$1 AND NOT collection_only")
            .bind(id)
            .fetch_optional(executor)
            .await?;
    apply_game_results(games, source).await
}

async fn apply_game_results(
    mut games: Vec<MatchGame>,
    source: Option<String>,
) -> Result<Vec<MatchGame>> {
    if let Some(source) = source.filter(|source| !source.trim().is_empty()) {
        let parsed = tokio::task::spawn_blocking(move || {
            crate::import::sgf::parse_sgf_with_context(&source)
        })
        .await?;
        if let Ok((imported, _)) = parsed {
            for game in &mut games {
                if let Some(source_game) = imported.games.iter().find(|g| g.game_no == game.game_no)
                    && source_game.white_score == game.white_score
                    && source_game.black_score == game.black_score
                    && source_game.position_count == game.position_count
                {
                    game.result = source_game.result.clone();
                }
            }
        }
    }
    Ok(games)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn get_match(pool: &PgPool, id: Uuid) -> Result<Option<MatchSummary>> {
    Ok(sqlx::query_as(&format!("{MATCH_SUMMARY} WHERE id=$1"))
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn matches(pool: &PgPool, q: &str, after: Option<Uuid>, limit: i64) -> Result<MatchPage> {
    let mut query =
        QueryBuilder::<Postgres>::new(format!("{MATCH_SUMMARY} WHERE NOT collection_only"));
    if !q.is_empty() {
        let pattern = literal_pattern(q);
        // UNION collects indexed hits before fetching summaries; avoid an OR with
        // correlated child-position scans across the entire match library.
        query
            .push(" AND id IN (SELECT id FROM matches WHERE search_text LIKE ")
            .push_bind(pattern.clone())
            .push(" UNION SELECT ")
            .push(crate::annotations::ANNOTATION_MATCH_UUID_EXPR)
            .push(" FROM ")
            .push(crate::annotations::ANNOTATION_MATCH_JOIN_SQL)
            .push(" WHERE a.search_text LIKE ")
            .push_bind(pattern)
            .push(")");
    }
    if let Some(after) = after {
        query.push(" AND id > ").push_bind(after);
    }
    query.push(" ORDER BY id LIMIT ").push_bind(limit + 1);
    let mut items = query
        .build_query_as::<MatchSummary>()
        .fetch_all(pool)
        .await?;
    let next_cursor = if items.len() > limit as usize {
        items.pop();
        items.last().map(|m| m.id)
    } else {
        None
    };
    Ok(MatchPage { items, next_cursor })
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Positions embedded in independent cards can have no local match. For a
/// local match, use the game's source rule.
pub(crate) async fn evaluation_cube_rule(
    pool: &PgPool,
    position: &Position,
) -> Result<crate::import::EvaluationCubeRule> {
    let row: Option<(Option<bool>, Option<i32>)> = sqlx::query_as(
        "SELECT g.cube_enabled, CASE WHEN m.format IN ('bgf','sgf') THEN m.max_cube_value END
         FROM matches m LEFT JOIN match_games g ON g.match_uuid=m.id AND g.game_no=$2 WHERE m.id=$1",
    )
    .bind(position.match_uuid)
    .bind(position.game_no)
    .fetch_optional(pool)
    .await?;
    cube_rule(position, row)
}

/// The evaluation cube rule of `position` from its game's cube rule and its
/// match's cube cap, `None` for a position without a local match.
pub(crate) fn cube_rule(
    position: &Position,
    row: Option<(Option<bool>, Option<i32>)>,
) -> Result<crate::import::EvaluationCubeRule> {
    use crate::backgammon::ids::{Field, MatchId};
    use crate::import::EvaluationCubeRule;
    let (enabled, cap) = match row {
        None => (position.cube_enabled.unwrap_or(true), None),
        Some((enabled, cap)) => (
            enabled.context("The source game's cube rule is unavailable")?,
            cap,
        ),
    };
    if !enabled {
        return Ok(EvaluationCubeRule::Cubeless);
    }
    if cap.is_none_or(|value| value == 32768) {
        return Ok(EvaluationCubeRule::Standard);
    }
    let id = MatchId::decode(&position.gnubg_match_id).context("Invalid source Match ID")?;
    Ok(EvaluationCubeRule::for_game(
        enabled,
        cap,
        id.get(Field::CRAWFORD) == 1,
        id.get(Field::LENGTH),
        [id.get(Field::SCORE_0), id.get(Field::SCORE_1)],
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn get_position(pool: &PgPool, id: Uuid) -> Result<Option<Position>> {
    Ok(sqlx::query_as("SELECT * FROM positions WHERE id=$1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn positions(
    pool: &PgPool,
    match_id: Option<Uuid>,
    position_id: Option<&str>,
    after: Option<Uuid>,
    limit: i64,
) -> Result<PositionPage> {
    positions_scoped_in_database(pool, match_id, position_id, after, limit, None, None).await
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn positions_scoped_in_database(
    pool: &PgPool,
    match_id: Option<Uuid>,
    position_id: Option<&str>,
    after: Option<Uuid>,
    limit: i64,
    game_no: Option<i32>,
    database_id: Option<Uuid>,
) -> Result<PositionPage> {
    ensure!(
        game_no.is_none() || match_id.is_some(),
        "game_no requires match_id"
    );
    let mut query = QueryBuilder::<Postgres>::new(concat!(
        "SELECT * FROM positions WHERE NOT ",
        crate::play::review_blocked_sql!("positions.match_uuid")
    ));
    if let Some(database_id) = database_id {
        query
            .push(" AND match_uuid IN (SELECT id FROM matches WHERE database_id=")
            .push_bind(database_id)
            .push(")");
    }

    if let Some(game_no) = game_no {
        query.push(" AND game_no = ").push_bind(game_no);
    }
    if let Some(id) = match_id {
        query.push(" AND match_uuid = ").push_bind(id);
    }
    if let Some(id) = position_id {
        query.push(" AND position_id = ").push_bind(id);
    }
    if let Some(cursor) = after {
        if let Some(match_id) = match_id {
            query
                .push(" AND ordinal > (SELECT ordinal FROM positions WHERE id = ")
                .push_bind(cursor)
                .push(" AND match_uuid = ")
                .push_bind(match_id)
                .push(")");
        } else {
            query.push(" AND id > ").push_bind(cursor);
        }
    }
    query
        .push(if match_id.is_some() {
            " ORDER BY ordinal LIMIT "
        } else {
            " ORDER BY id LIMIT "
        })
        .push_bind(limit + 1);
    let mut items = query.build_query_as::<Position>().fetch_all(pool).await?;
    let next_cursor = if items.len() > limit as usize {
        items.pop();
        items.last().map(|p| p.id)
    } else {
        None
    };
    Ok(PositionPage { items, next_cursor })
}

#[cfg(any(test, feature = "postgres-reference"))]
pub async fn dice_stats_scoped(pool: &PgPool, id: Uuid, game_no: Option<i32>) -> Result<DiceStats> {
    let counts: Vec<(i32,i32,i64)> = sqlx::query_as("SELECT LEAST(dice[1],dice[2]) AS a, GREATEST(dice[1],dice[2]) AS b, count(*) FROM positions WHERE match_uuid=$1 AND ($2::integer IS NULL OR game_no=$2) GROUP BY a,b")
        .bind(id).bind(game_no).fetch_all(pool).await?;
    Ok(dice_distribution(&counts))
}

fn dice_distribution(counts: &[(i32, i32, i64)]) -> DiceStats {
    let total = counts.iter().map(|(_, _, n)| n).sum();
    let mut rolls = Vec::new();
    for a in 1..=6 {
        for b in a..=6 {
            rolls.push(DiceCount {
                dice: [a, b],
                count: counts
                    .iter()
                    .find(|(x, y, _)| *x == a && *y == b)
                    .map(|(_, _, n)| *n)
                    .unwrap_or(0),
                expected_probability: if a == b { 1.0 / 36.0 } else { 2.0 / 36.0 },
            });
        }
    }
    DiceStats { total, rolls }
}
