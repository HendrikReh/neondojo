//! Match import and match reads on the SQLite library.
//!
//! An import writes the match, its positions, game and move catalogs and the
//! analyses of the source file in one write, together with the rows
//! PostgreSQL derives in triggers ([`crate::library::derived`]).

use super::MatchImport;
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
    match_length, position_count, created_at FROM matches";

pub(crate) fn summary(row: &Row<'_>) -> rusqlite::Result<MatchSummary> {
    Ok(MatchSummary {
        id: row.get::<_, Id>(0)?.0,
        source_available: row.get::<_, Flag>(1)?.0,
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

/// The collection imports go to when the caller names none.
pub(crate) fn default_database_id(db: &Connection) -> Result<Uuid> {
    Ok(db
        .query_row("SELECT id FROM databases WHERE is_default", [], |row| {
            row.get::<_, Id>(0)
        })?
        .0)
}

/// Everything an import writes, owned so the write can run on the writer thread.
struct Insert {
    database_id: Uuid,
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

/// Import a prepared source into `database_id`, or answer with the match
/// already imported there from the same bytes.
pub(crate) async fn insert_match_import(
    library: &Store,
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
    let insert = Insert {
        database_id,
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
    };
    library.write(move |tx| write_import(tx, insert)).await
}

fn write_import(tx: &mut WriteTx<'_>, insert: Insert) -> Result<ImportResponse> {
    let Insert {
        database_id,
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
    } = insert;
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
             result_state, white_score, black_score, source_metadata_loaded, import_warnings,
             beaver_enabled, max_cube_value, created_at, match_no, player_source_platform)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
             ?18, 1, ?19, ?20, ?21, ?22, ?23, ?24)",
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
    db.execute(
        "UPDATE matches SET games_cataloged = 1 WHERE id = ?1 AND NOT games_cataloged",
        [Id(match_id)],
    )?;
    Ok(())
}

fn insert_moves(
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
    db.execute(
        "UPDATE matches SET moves_cataloged = 1 WHERE id = ?1",
        [Id(match_id)],
    )?;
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
    db.execute(
        "UPDATE matches SET imported_analysis_loaded = 1 WHERE id = ?1",
        [Id(match_id)],
    )?;
    Ok(())
}

/// The positions of a stored match, keyed by `(game_no, ply)`.
fn stored_positions(db: &Connection, match_id: Uuid) -> Result<HashMap<(i32, i32), Uuid>> {
    Ok(db
        .prepare("SELECT game_no, ply, id FROM positions WHERE match_uuid = ?1")?
        .query_map([Id(match_id)], |row| {
            Ok(((row.get(0)?, row.get(1)?), row.get::<_, Id>(2)?.0))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Catalog the games, source moves and imported analyses of a match imported
/// before the library kept them, from its stored source: PostgreSQL's
/// `move_catalog::ensure_catalog` and `imported_analysis::ensure_catalog`, in
/// that order. A catalogued match is left as it is. The sources are parsed
/// outside the write; the write catalogs only what is still missing then.
pub(crate) async fn ensure_source_catalogs(library: &Store, match_id: Uuid) -> Result<()> {
    let source: Option<(bool, bool, String)> = library
        .read(move |db| {
            Ok::<_, anyhow::Error>(
                db.query_row(
                    "SELECT moves_cataloged, imported_analysis_loaded,
                         CASE WHEN moves_cataloged THEN '' ELSE sgf END
                     FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| {
                        Ok((
                            row.get::<_, Flag>(0)?.0,
                            row.get::<_, Flag>(1)?.0,
                            row.get(2)?,
                        ))
                    },
                )
                .optional()?,
            )
        })
        .await?;
    let Some((moves_cataloged, analyses_loaded, sgf)) = source else {
        return Ok(());
    };
    if !moves_cataloged {
        let (imported, moves) =
            tokio::task::spawn_blocking(move || crate::import::sgf::parse_sgf_source_moves(&sgf))
                .await??;
        library
            .write(move |tx| -> Result<()> {
                let pending: bool = tx.query_row(
                    "SELECT NOT moves_cataloged FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get::<_, Flag>(0).map(|flag| flag.0),
                )?;
                if pending {
                    insert_games(tx, match_id, &imported.games)?;
                    let positions = stored_positions(tx, match_id)?;
                    insert_moves(tx, match_id, &positions, &moves)?;
                }
                Ok(())
            })
            .await?;
    }
    if !analyses_loaded {
        ensure_imported_catalog(library, match_id).await?;
    }
    Ok(())
}

/// Catalog the imported analyses of a match imported before the library kept
/// them, from its stored source: PostgreSQL's
/// `imported_analysis::ensure_catalog`. False when the match does not exist.
/// The source is parsed outside the write; the write catalogs the analyses
/// only if they are still missing then.
pub(crate) async fn ensure_imported_catalog(library: &Store, match_id: Uuid) -> Result<bool> {
    let source: Option<(bool, String, Vec<u8>, String)> = library
        .read(move |db| {
            Ok::<_, anyhow::Error>(
                db.query_row(
                    "SELECT imported_analysis_loaded, format,
                         CASE WHEN imported_analysis_loaded THEN x'' ELSE original END,
                         CASE WHEN imported_analysis_loaded THEN '' ELSE sgf END
                     FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| {
                        Ok((
                            row.get::<_, Flag>(0)?.0,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                        ))
                    },
                )
                .optional()?,
            )
        })
        .await?;
    let Some((loaded, format, original, sgf)) = source else {
        return Ok(false);
    };
    if !loaded {
        let format = crate::import::MatchFormat::from_extension(&format)
            .context("Unknown stored match format")?;
        let records = tokio::task::spawn_blocking(move || {
            let source = match format.rereader() {
                Some(read) => read(&original)?,
                None => sgf,
            };
            crate::imported_analysis::extract(&source)
        })
        .await??;
        library
            .write(move |tx| -> Result<()> {
                let pending: bool = tx.query_row(
                    "SELECT NOT imported_analysis_loaded FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get::<_, Flag>(0).map(|flag| flag.0),
                )?;
                if pending {
                    let positions = stored_positions(tx, match_id)?;
                    insert_analyses(tx, match_id, &positions, &records)?;
                }
                Ok(())
            })
            .await?;
    }
    Ok(true)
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

/// [`get_position`](super::get_position) inside a read.
pub(crate) fn get_position(db: &Connection, id: Uuid) -> Result<Option<crate::model::Position>> {
    Ok(db
        .query_row(
            &format!("SELECT {POSITION} FROM positions p WHERE p.id = ?1"),
            [Id(id)],
            |row| position(row, 0),
        )
        .optional()?)
}

/// A game's cube rule, its match's cube cap, and whether the match has a
/// game catalog at all.
type GameCubeRow = (Option<bool>, Option<i32>, bool);

/// [`evaluation_cube_rule`](super::evaluation_cube_rule) on a library. A
/// match without a game catalog gets one from its source first, as
/// [`game_catalog`](super::game_catalog) builds it on PostgreSQL.
pub(crate) async fn evaluation_cube_rule(
    library: &Store,
    position: &crate::model::Position,
) -> Result<crate::import::EvaluationCubeRule> {
    let (match_id, game_no) = (position.match_uuid, position.game_no);
    let read = move |db: &Connection| -> Result<Option<GameCubeRow>> {
        Ok(db
            .query_row(
                "SELECT g.cube_enabled, CASE WHEN m.format IN ('bgf', 'sgf') THEN m.max_cube_value END,
                     EXISTS (SELECT 1 FROM match_games c WHERE c.match_uuid = m.id)
                 FROM matches m LEFT JOIN match_games g ON g.match_uuid = m.id AND g.game_no = ?2
                 WHERE m.id = ?1",
                params![Id(match_id), game_no],
                |row| {
                    Ok((
                        row.get::<_, Option<Flag>>(0)?.map(|flag| flag.0),
                        row.get(1)?,
                        row.get::<_, Flag>(2)?.0,
                    ))
                },
            )
            .optional()?)
    };
    let row = match library.read(read).await? {
        Some((None, cap, false)) => {
            catalog_games(library, match_id).await?;
            library
                .read(read)
                .await?
                .map(|(enabled, _, _)| (enabled, cap))
        }
        row => row.map(|(enabled, cap, _)| (enabled, cap)),
    };
    super::cube_rule(position, row)
}

/// [`game_catalog`](super::game_catalog) on a library: the games of a
/// match, cataloged from its source first if it has no catalog. `None` for
/// a missing match.
pub(crate) async fn game_catalog(
    library: &Store,
    match_id: Uuid,
) -> Result<Option<Vec<MatchGame>>> {
    let read = move |db: &Connection| -> Result<Option<Vec<MatchGame>>> {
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
    };
    match library.read(read).await? {
        Some(games) if games.is_empty() => {
            catalog_games(library, match_id).await?;
            library.read(read).await
        }
        games => Ok(games),
    }
}

/// Catalog the games of a match whose catalog is empty, from its stored
/// source, as [`game_catalog`](super::game_catalog) does on PostgreSQL.
async fn catalog_games(library: &Store, match_id: Uuid) -> Result<()> {
    let source: Option<String> = library
        .read(move |db| -> Result<_> {
            Ok(db
                .query_row(
                    "SELECT sgf FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await?;
    let Some(source) = source else {
        return Ok(());
    };
    let games =
        tokio::task::spawn_blocking(move || crate::import::parse_sgf(&source).map(|m| m.games))
            .await??;
    library
        .write(move |tx| -> Result<()> {
            let empty: bool = tx.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM match_games WHERE match_uuid = ?1)",
                [Id(match_id)],
                |row| row.get(0),
            )?;
            if empty {
                insert_games(tx, match_id, &games)?;
            }
            Ok(())
        })
        .await
}
