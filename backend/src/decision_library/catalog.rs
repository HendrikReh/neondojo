//! Prepare the same played events and immutable source analyses as the PostgreSQL importer.
use super::error_search::{self, ErrorProjection};
use crate::{imported_analysis::extract_with_moves, model::MatchGame, move_catalog::StoredMove};
use anyhow::{Context, Result};
use rusqlite::{Transaction, params};
use std::collections::HashMap;
use uuid::Uuid;

type Occurrences = HashMap<(i32, i32), Uuid>;

struct Row {
    id: Uuid,
    game: i32,
    event: i32,
    position: Option<Uuid>,
    data: String,
}

pub(super) struct Catalog {
    moves: Vec<Row>,
    analyses: Vec<Row>,
}

impl Catalog {
    pub(super) fn prepare(sgf: &str, match_id: Uuid, positions: &Occurrences) -> Result<Self> {
        let (moves, analyses) = extract_with_moves(sgf)?;
        let occurrence = |game, ply: Option<i32>| {
            ply.map(|p| {
                positions
                    .get(&(game, p))
                    .copied()
                    .context("Catalog checker position missing")
            })
            .transpose()
        };
        let moves = moves
            .into_iter()
            .map(|m| {
                let position = occurrence(m.game_no, m.checker_ply)?;
                let id = Uuid::new_v4();
                let stored = StoredMove {
                    id,
                    match_uuid: match_id,
                    game_no: m.game_no,
                    move_no: m.move_no,
                    kind: m.kind.into(),
                    player: m.player,
                    notation: m.notation,
                    position_uuid: position,
                    board: m.board,
                    dice: m.dice.into(),
                    position_id: m.position_id,
                    gnubg_match_id: m.match_id,
                };
                Ok(Row {
                    id,
                    game: m.game_no,
                    event: m.move_no,
                    position,
                    data: serde_json::to_string(&stored)?,
                })
            })
            .collect::<Result<_>>()?;
        let analyses = analyses
            .into_iter()
            .map(|a| {
                Ok(Row {
                    id: Uuid::new_v4(),
                    game: a.game_no,
                    event: a.source_move_no,
                    position: occurrence(a.game_no, a.checker_ply)?,
                    data: serde_json::to_string(&a)?,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self { moves, analyses })
    }

    #[cfg(test)]
    pub(super) fn first_checker_event_id(&self) -> Uuid {
        self.moves.iter().find(|m| m.position.is_some()).unwrap().id
    }

    pub(super) fn error_projections(&self, games: &[MatchGame]) -> Result<Vec<ErrorProjection>> {
        let moves: HashMap<_, StoredMove> = self
            .moves
            .iter()
            .map(|row| Ok(((row.game, row.event), serde_json::from_str(&row.data)?)))
            .collect::<Result<_>>()?;
        let mut errors = Vec::new();
        for row in &self.analyses {
            let record: crate::imported_analysis::ImportedAnalysisData =
                serde_json::from_str(&row.data)?;
            if let Some(event) = moves.get(&(row.game, row.event)) {
                errors.extend(error_search::project(
                    event,
                    &record,
                    record.checker_ply,
                    games,
                ));
            }
        }
        Ok(errors)
    }

    pub(super) fn insert(&self, tx: &Transaction<'_>, id: Uuid) -> Result<()> {
        let mut moves = tx.prepare_cached("INSERT INTO match_moves(id,match_uuid,game_no,move_no,position_uuid,data) VALUES(?,?,?,?,?,?)")?;
        for m in &self.moves {
            moves.execute(params![
                m.id.as_bytes(),
                id.as_bytes(),
                m.game,
                m.event,
                m.position.as_ref().map(Uuid::as_bytes),
                m.data
            ])?;
        }
        let mut analyses = tx.prepare_cached("INSERT INTO imported_analyses(id,match_uuid,game_no,source_move_no,position_uuid,data,source_ordinal) VALUES(?,?,?,?,?,?,?)")?;
        for (i, a) in self.analyses.iter().enumerate() {
            analyses.execute(params![
                a.id.as_bytes(),
                id.as_bytes(),
                a.game,
                a.event,
                a.position.as_ref().map(Uuid::as_bytes),
                a.data,
                i
            ])?;
        }
        Ok(())
    }
}

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("catalogs.sql"))?;
    let mut matches = tx.prepare("SELECT id,sgf FROM matches")?;
    let mut decisions = tx.prepare("SELECT id,json_extract(position,'$.game_no'),json_extract(position,'$.ply') FROM decisions WHERE match_id=?")?;
    let mut rows = matches.query([])?;
    while let Some(row) = rows.next()? {
        let id = Uuid::from_bytes(row.get(0)?);
        let positions = decisions
            .query_map([id.as_bytes()], |r| {
                Ok(((r.get(1)?, r.get(2)?), Uuid::from_bytes(r.get(0)?)))
            })?
            .collect::<rusqlite::Result<Occurrences>>()?;
        Catalog::prepare(&row.get::<_, String>(1)?, id, &positions)?.insert(tx, id)?;
    }
    tx.pragma_update(None, "user_version", 2)?;
    Ok(())
}

pub(super) fn event_analysis(
    db: &rusqlite::Connection,
    event: &StoredMove,
) -> Result<Vec<crate::imported_analysis::ImportedAnalysisData>> {
    let mut query = db.prepare(
        "SELECT data FROM imported_analyses WHERE match_uuid=? AND game_no=? AND source_move_no=? ORDER BY source_ordinal",
    )?;
    let rows = query.query_map(
        params![event.match_uuid.as_bytes(), event.game_no, event.move_no],
        |r| r.get::<_, String>(0),
    )?;
    rows.map(|row| Ok(serde_json::from_str(&row?)?)).collect()
}
