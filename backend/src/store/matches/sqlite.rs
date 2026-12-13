//! Match import and match reads on the SQLite library.
//!
//! An import writes the match, its positions, game and move catalogs and the
//! analyses of the source file in one write, together with the rows
//! PostgreSQL derives in triggers ([`crate::library::derived`]).

use super::MatchImport;
use crate::api::PositionQuery;
use crate::domain_error::DomainError;
use crate::model::{DiceStats, PositionPage};
use crate::sqlite_store::sql::{Sql, uuid};
use crate::{
    import::{ImportedMatch, sgf::SourceMove},
    imported_analysis::ImportedAnalysisData,
    library::derived,
    model::{ImportResponse, ImportWarning, MatchGame, MatchSummary},
    play::PAUSED_MATCHES_DATABASE_ID,
    sqlite_store::{
        Store, WriteTx,
        codec::{Board, Flag, Id, Json, Micros},
    },
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashMap;
use uuid::Uuid;

pub(crate) const MATCH_SUMMARY: &str =
    "SELECT id, NOT collection_only, filename, format, white, black,
    match_length, position_count, created_at, source_match_id IS id FROM matches";

pub(crate) fn summary(row: &Row<'_>) -> rusqlite::Result<MatchSummary> {
    Ok(MatchSummary {
        id: row.get::<_, Id>(0)?.0,
        source_available: row.get::<_, Flag>(1)?.0,
        manual_position: row.get::<_, Flag>(9)?.0,
        filename: row.get(2)?,
        format: row.get(3)?,
        white: row.get(4)?,
        black: row.get(5)?,
        match_length: row.get(6)?,
        position_count: row.get(7)?,
        created_at: row.get::<_, Micros>(8)?.0,
    })
}

pub(crate) async fn get_match(library: &Store, id: Uuid) -> Result<Option<MatchSummary>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(&format!("{MATCH_SUMMARY} WHERE id = ?1"), [Id(id)], summary)
                .optional()?)
        })
        .await
}

/// Find an existing full match by its original source, preferring the named collection.
pub(crate) fn full_match_by_source(
    db: &Connection,
    hash: &str,
    preferred: Uuid,
) -> rusqlite::Result<Option<MatchSummary>> {
    // Walk the collections first so SQLite can probe the (database_id, sha256)
    // key instead of scanning the match library for each imported file.
    db.query_row(
        "SELECT m.id, NOT m.collection_only, m.filename, m.format, m.white, m.black,
                 m.match_length, m.position_count, m.created_at, 0
             FROM databases d
             CROSS JOIN matches m ON m.database_id = d.id AND m.sha256 = ?1
             WHERE NOT d.collection_only AND NOT m.collection_only AND d.id <> ?3
             ORDER BY d.id = ?2 DESC, m.created_at, m.id LIMIT 1",
        params![hash, Id(preferred), Id(PAUSED_MATCHES_DATABASE_ID)],
        summary,
    )
    .optional()
}

/// The collection imports go to when the caller names none.
pub(crate) fn default_database_id(db: &Connection) -> Result<Uuid> {
    Ok(db
        .query_row("SELECT id FROM databases WHERE is_default", [], |row| {
            row.get::<_, Id>(0)
        })?
        .0)
}

/// Everything an import writes, owned so the write can run on the writer thread.
pub(crate) struct OwnedImport {
    filename: String,
    format: String,
    bytes: Vec<u8>,
    sgf: String,
    imported: ImportedMatch,
    hash: String,
    metadata: crate::databases::SourceMetadata,
    source_moves: Vec<SourceMove>,
    source_analysis: Vec<ImportedAnalysisData>,
    beaver_enabled: Option<bool>,
    max_cube_value: Option<i32>,
    warnings: Vec<ImportWarning>,
}

impl From<MatchImport<'_>> for OwnedImport {
    fn from(prepared: MatchImport<'_>) -> Self {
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
        Self {
            filename: filename.to_owned(),
            format: format.to_owned(),
            bytes: bytes.to_vec(),
            sgf: sgf.to_owned(),
            imported: imported.clone(),
            hash,
            metadata,
            source_moves,
            source_analysis,
            beaver_enabled,
            max_cube_value,
            warnings,
        }
    }
}

/// Import a prepared source into `database_id`, or answer with the match
/// already imported there from the same bytes.
pub(crate) async fn insert_match_import(
    library: &Store,
    database_id: Uuid,
    prepared: MatchImport<'_>,
) -> Result<ImportResponse> {
    let import = OwnedImport::from(prepared);
    library
        .write(move |tx| write_import(tx, database_id, import))
        .await
}

/// [`insert_match_import`] inside the write `tx`.
pub(crate) fn write_import(
    tx: &mut WriteTx<'_>,
    database_id: Uuid,
    import: OwnedImport,
) -> Result<ImportResponse> {
    let OwnedImport {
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
    } = import;
    let available = tx
        .query_row(
            "SELECT 1 FROM databases WHERE id = ?1 AND NOT collection_only AND id <> ?2",
            params![Id(database_id), Id(PAUSED_MATCHES_DATABASE_ID)],
            |_| Ok(()),
        )
        .optional()?;
    ensure!(available.is_some(), "Database not found");
    let existing = tx
        .query_row(
            &format!("{MATCH_SUMMARY} WHERE sha256 = ?1 AND database_id = ?2"),
            params![hash, Id(database_id)],
            summary,
        )
        .optional()?;
    if let Some(existing) = existing {
        return Ok(ImportResponse {
            r#match: existing,
            duplicate: true,
            warnings: Vec::new(),
        });
    }
    let id = Uuid::new_v4();
    let match_no: i64 = tx.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no' RETURNING value",
        [],
        |row| row.get(0),
    )?;
    let platform =
        derived::player_platform(metadata.place.as_deref(), metadata.tournament.as_deref());
    tx.execute(
        "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
             position_count, original, sgf, database_id, played_on, tournament, round, place,
             result_state, white_score, black_score, import_warnings,
             beaver_enabled, max_cube_value, created_at, match_no, player_source_platform)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
             ?18, ?19, ?20, ?21, ?22, ?23, ?24)",
        params![
            Id(id),
            filename,
            format,
            hash,
            imported.players[0],
            imported.players[1],
            imported.match_length,
            imported.positions.len() as i64,
            bytes,
            sgf,
            Id(database_id),
            metadata.played_on.map(|date| date.to_string()),
            metadata.tournament,
            metadata.round,
            metadata.place,
            metadata.result_state,
            metadata.white_score,
            metadata.black_score,
            Json(&warnings),
            beaver_enabled.map(Flag),
            max_cube_value,
            Micros(tx.now()),
            match_no,
            platform,
        ],
    )?;
    derived::catalog_match_players(tx, id)?;
    let positions = insert_positions(tx, id, &imported)?;
    insert_games(tx, id, &imported.games)?;
    insert_moves(tx, id, &positions, &source_moves)?;
    insert_analyses(tx, id, &positions, &source_analysis)?;
    let summary = tx.query_row(&format!("{MATCH_SUMMARY} WHERE id = ?1"), [Id(id)], summary)?;
    Ok(ImportResponse {
        r#match: summary,
        duplicate: false,
        warnings,
    })
}

/// The positions of a new match, keyed by `(game_no, ply)`.
fn insert_positions(
    db: &Connection,
    match_id: Uuid,
    imported: &ImportedMatch,
) -> Result<HashMap<(i32, i32), Uuid>> {
    let mut statement = db.prepare_cached(
        "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player, die1, die2, board,
             position_id, gnubg_match_id, notation)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    let mut ids = HashMap::with_capacity(imported.positions.len());
    for (ordinal, position) in imported.positions.iter().enumerate() {
        let id = Uuid::new_v4();
        let board = Board::from_points(&position.board).map_err(anyhow::Error::msg)?;
        statement.execute(params![
            Id(id),
            Id(match_id),
            ordinal as i64,
            position.game_no,
            position.ply,
            position.player,
            position.dice[0],
            position.dice[1],
            board,
            position.position_id,
            position.match_id,
            position.notation,
        ])?;
        ids.insert((position.game_no, position.ply), id);
    }
    derived::store_played_record_fingerprints(db, &[match_id])?;
    Ok(ids)
}

/// Catalog the games of a match.
pub(crate) fn insert_games(db: &Connection, match_id: Uuid, games: &[MatchGame]) -> Result<()> {
    let mut statement = db.prepare_cached(
        "INSERT INTO match_games (id, match_uuid, game_no, position_count, white_score,
             black_score, crawford, cube_enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (match_uuid, game_no) DO NOTHING",
    )?;
    for game in games {
        statement.execute(params![
            Id(Uuid::new_v4()),
            Id(match_id),
            game.game_no,
            game.position_count,
            game.white_score,
            game.black_score,
            Flag(game.crawford),
            game.cube_enabled.map(Flag),
        ])?;
    }
    Ok(())
}

pub(crate) fn insert_moves(
    db: &Connection,
    match_id: Uuid,
    positions: &HashMap<(i32, i32), Uuid>,
    moves: &[SourceMove],
) -> Result<()> {
    let mut statement = db.prepare_cached(
        "INSERT INTO match_moves (id, match_uuid, game_no, move_no, kind, player, notation,
             position_uuid, board, die1, die2, position_id, gnubg_match_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT (match_uuid, game_no, move_no) DO NOTHING",
    )?;
    for event in moves {
        let position = event
            .checker_ply
            .map(|ply| {
                positions
                    .get(&(event.game_no, ply))
                    .copied()
                    .context("Source checker position is missing from the library")
            })
            .transpose()?;
        let board = Board::from_points(&event.board).map_err(anyhow::Error::msg)?;
        statement.execute(params![
            Id(Uuid::new_v4()),
            Id(match_id),
            event.game_no,
            event.move_no,
            event.kind,
            event.player,
            event.notation,
            position.map(Id),
            board,
            event.dice[0],
            event.dice[1],
            event.position_id,
            event.match_id,
        ])?;
    }
    Ok(())
}

fn insert_analyses(
    db: &Connection,
    match_id: Uuid,
    positions: &HashMap<(i32, i32), Uuid>,
    records: &[ImportedAnalysisData],
) -> Result<()> {
    let mut statement = db.prepare_cached(
        "INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal, game_no,
             source_move_no, kind, data)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for (ordinal, record) in records.iter().enumerate() {
        let position = record
            .checker_ply
            .and_then(|ply| positions.get(&(record.game_no, ply)).copied());
        statement.execute(params![
            Id(Uuid::new_v4()),
            Id(match_id),
            position.map(Id),
            ordinal as i64,
            record.game_no,
            record.source_move_no,
            record.kind,
            Json(record),
        ])?;
    }
    if !records.is_empty() {
        derived::mark_imported_analysis_rows(db, &[match_id])?;
    }
    Ok(())
}

/// The positions of a stored match, keyed by `(game_no, ply)`.
pub(crate) fn stored_positions(
    db: &Connection,
    match_id: Uuid,
) -> Result<HashMap<(i32, i32), Uuid>> {
    Ok(db
        .prepare("SELECT game_no, ply, id FROM positions WHERE match_uuid = ?1")?
        .query_map([Id(match_id)], |row| {
            Ok(((row.get(0)?, row.get(1)?), row.get::<_, Id>(2)?.0))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The columns [`position`] reads, from a `positions` row `p`.
pub(crate) const POSITION: &str = "p.id, p.match_uuid, p.ordinal, p.game_no, p.ply, p.player,
    p.die1, p.die2, p.board, p.position_id, p.gnubg_match_id, p.notation";

/// A position read with [`POSITION`] starting at column `at`.
pub(crate) fn position(row: &Row<'_>, at: usize) -> rusqlite::Result<crate::model::Position> {
    Ok(crate::model::Position {
        cube_enabled: None,
        id: row.get::<_, Id>(at)?.0,
        match_uuid: row.get::<_, Id>(at + 1)?.0,
        ordinal: row.get(at + 2)?,
        game_no: row.get(at + 3)?,
        ply: row.get(at + 4)?,
        player: row.get(at + 5)?,
        dice: vec![row.get(at + 6)?, row.get(at + 7)?],
        board: row.get::<_, Board>(at + 8)?.points(),
        position_id: row.get(at + 9)?,
        gnubg_match_id: row.get(at + 10)?,
        notation: row.get(at + 11)?,
    })
}

pub(crate) fn get_position(db: &Connection, id: Uuid) -> Result<Option<crate::model::Position>> {
    Ok(db
        .query_row(
            &format!("SELECT {POSITION} FROM positions p WHERE p.id = ?1"),
            [Id(id)],
            |row| position(row, 0),
        )
        .optional()?)
}

pub(crate) async fn evaluation_cube_rule(
    library: &Store,
    position: &crate::model::Position,
) -> Result<crate::import::EvaluationCubeRule> {
    let (match_id, game_no) = (position.match_uuid, position.game_no);
    let row: Option<(Option<bool>, Option<i32>)> = library
        .read(move |db| -> Result<_> {
            Ok(db
                .query_row(
                    "SELECT g.cube_enabled, CASE WHEN m.format IN ('bgf', 'sgf') THEN m.max_cube_value END
                     FROM matches m LEFT JOIN match_games g ON g.match_uuid = m.id AND g.game_no = ?2
                     WHERE m.id = ?1",
                    params![Id(match_id), game_no],
                    |row| {
                        Ok((
                            row.get::<_, Option<Flag>>(0)?.map(|flag| flag.0),
                            row.get(1)?,
                        ))
                    },
                )
                .optional()?)
        })
        .await?;
    super::cube_rule(position, row)
}

/// List the games in a match. A missing match returns `None`.
pub(crate) async fn game_catalog(
    library: &Store,
    match_id: Uuid,
) -> Result<Option<Vec<MatchGame>>> {
    library.read(move |db| catalog(db, match_id)).await
}

fn catalog(db: &Connection, match_id: Uuid) -> Result<Option<Vec<MatchGame>>> {
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM matches WHERE id = ?1)",
        [Id(match_id)],
        |row| row.get(0),
    )?;
    if !exists {
        return Ok(None);
    }
    Ok(Some(
        db.prepare(
            "SELECT game_no, position_count, white_score, black_score, crawford, cube_enabled
                     FROM match_games WHERE match_uuid = ?1 ORDER BY game_no",
        )?
        .query_map([Id(match_id)], |row| {
            Ok(MatchGame {
                game_no: row.get(0)?,
                position_count: row.get(1)?,
                white_score: row.get(2)?,
                black_score: row.get(3)?,
                crawford: row.get(4)?,
                cube_enabled: row.get(5)?,
                result: None,
            })
        })?
        .collect::<rusqlite::Result<_>>()?,
    ))
}

fn source_sgf(db: &Connection, id: Uuid) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT sgf FROM matches WHERE id = ?1 AND NOT collection_only",
        [Id(id)],
        |row| row.get(0),
    )
    .optional()
}

pub(crate) async fn match_games(library: &Store, id: Uuid) -> Result<Vec<MatchGame>, DomainError> {
    let (games, sgf) = library
        .read(move |db| -> Result<_, DomainError> {
            crate::play::require_review_available_sqlite(db, id)?;
            let games = catalog(db, id)?.ok_or_else(DomainError::missing)?;
            Ok((games, source_sgf(db, id)?))
        })
        .await?;
    Ok(super::apply_game_results(games, sgf).await?)
}

pub(crate) async fn match_sgf(library: &Store, id: Uuid) -> Result<String, DomainError> {
    library
        .read(move |db| {
            crate::play::require_review_available_sqlite(db, id)?;
            source_sgf(db, id)?.ok_or_else(DomainError::missing)
        })
        .await
}

pub(crate) async fn import_warnings(
    library: &Store,
    id: Uuid,
) -> Result<Vec<ImportWarning>, DomainError> {
    library
        .read(move |db| {
            crate::play::require_review_available_sqlite(db, id)?;
            db.query_row(
                "SELECT import_warnings FROM matches WHERE id = ?1",
                [Id(id)],
                |row| {
                    row.get::<_, Json<Vec<ImportWarning>>>(0)
                        .map(|warnings| warnings.0)
                },
            )
            .optional()?
            .ok_or_else(DomainError::missing)
        })
        .await
}

pub(crate) async fn positions(
    library: &Store,
    query: PositionQuery,
) -> Result<PositionPage, DomainError> {
    library
        .read(move |db| {
            if let Some(id) = query.match_id {
                crate::play::require_review_available_sqlite(db, id)?;
            }
            let cursor = query
                .after
                .map(|id| -> Result<_, DomainError> {
                    let cursor = get_position(db, id)?
                        .ok_or_else(|| DomainError::invalid("Unknown cursor"))?;
                    if let Some(database_id) = query.database_id {
                        let belongs: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM matches WHERE id = ?1 AND database_id = ?2)",
                    params![Id(cursor.match_uuid), Id(database_id)], |row| row.get(0)
                )?;
                        if !belongs {
                            return Err(DomainError::invalid(
                                "Cursor does not match the database filter",
                            ));
                        }
                    }
                    query.check_cursor(&cursor)?;
                    Ok(cursor)
                })
                .transpose()?;
            let page_limit = query.page_limit()?;
            let mut sql = Sql::default();
            sql.push(&format!(
                "SELECT {POSITION} FROM positions p WHERE NOT EXISTS(
            SELECT 1 FROM play_sessions live WHERE live.library_match_id = p.match_uuid AND {})",
                crate::play::ACTIVE_COMPETITION_SQLITE
            ));
            if let Some(id) = query.match_id {
                let var = sql.bind(uuid(id));
                sql.push(&format!(" AND p.match_uuid = {var}"));
            }
            if let Some(id) = query.database_id {
                let var = sql.bind(uuid(id));
                sql.push(&format!(
                    " AND p.match_uuid IN (SELECT id FROM matches WHERE database_id = {var})"
                ));
            }
            if let Some(game) = query.game_no {
                let var = sql.bind(game);
                sql.push(&format!(" AND p.game_no = {var}"));
            }
            if let Some(id) = query.position_id {
                let var = sql.bind(id);
                sql.push(&format!(" AND p.position_id = {var}"));
            }
            let order = if query.match_id.is_some() {
                "p.ordinal"
            } else {
                "p.id"
            };
            if let Some(cursor) = cursor {
                let var = if query.match_id.is_some() {
                    sql.bind(cursor.ordinal)
                } else {
                    sql.bind(uuid(cursor.id))
                };
                sql.push(&format!(" AND {order} > {var}"));
            }
            let var = sql.bind(page_limit + 1);
            sql.push(&format!(" ORDER BY {order} LIMIT {var}"));
            let mut stmt = db.prepare(&sql.text)?;
            let mut items = stmt
                .query_map(rusqlite::params_from_iter(sql.params), |row| {
                    position(row, 0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let next_cursor = if items.len() > page_limit as usize {
                items.pop();
                items.last().map(|position| position.id)
            } else {
                None
            };
            Ok(PositionPage { items, next_cursor })
        })
        .await
}

pub(crate) async fn dice_stats(
    library: &Store,
    id: Uuid,
    game: Option<i32>,
) -> Result<DiceStats, DomainError> {
    library
        .read(move |db| {
            crate::play::require_review_available_sqlite(db, id)?;
            let mut sql = Sql::default();
            let match_id = sql.bind(uuid(id));
            sql.push(&format!(
                "SELECT min(die1, die2), max(die1, die2), count(*), \
             sum(CASE WHEN player = 0 THEN 1 ELSE 0 END), \
             sum(CASE WHEN player = 1 THEN 1 ELSE 0 END) \
             FROM positions WHERE match_uuid = {match_id}"
            ));
            if let Some(game) = game {
                let var = sql.bind(game);
                sql.push(&format!(" AND game_no = {var}"));
            }
            sql.push(" GROUP BY 1, 2");
            let mut stmt = db.prepare(&sql.text)?;
            let counts = stmt
                .query_map(rusqlite::params_from_iter(sql.params), |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(super::dice_distribution(&counts))
        })
        .await
}
