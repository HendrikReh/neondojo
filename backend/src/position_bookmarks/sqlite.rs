//! Bookmarks on the SQLite library.
//!
//! The library has one writer, so the match locks PostgreSQL takes to order
//! a bookmark against the deletion of its match are not needed: a position
//! found in the write still exists when the write commits.

use super::PositionBookmark;
use crate::{
    domain_error::DomainError,
    sqlite_store::{
        Store,
        codec::{Id, Ids, Micros},
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

fn require_position(db: &Connection, id: Uuid) -> Result<(), DomainError> {
    let found = db
        .query_row(
            "SELECT 1 FROM positions WHERE id = ?1",
            [Id(id)],
            |_| Ok(()),
        )
        .optional()?;
    found.ok_or_else(DomainError::missing)
}

fn bookmark(db: &Connection, id: Uuid) -> rusqlite::Result<PositionBookmark> {
    let saved_at = db
        .query_row(
            "SELECT saved_at FROM saved_positions WHERE position_uuid = ?1",
            [Id(id)],
            |row| row.get::<_, Micros>(0),
        )
        .optional()?
        .map(|at| at.0);
    Ok(PositionBookmark {
        position_id: id,
        saved: saved_at.is_some(),
        saved_at,
    })
}

pub(super) async fn read(library: &Store, id: Uuid) -> Result<PositionBookmark, DomainError> {
    library
        .read(move |db| {
            require_position(db, id)?;
            Ok(bookmark(db, id)?)
        })
        .await
}

/// Save the position, then classify its game plan and project its imported
/// checker analysis for the saved-position filters, in the same write. A
/// source imported before the library kept move and analysis catalogs is
/// catalogued first; a source that cannot be read is saved without them.
pub(super) async fn create(library: &Store, id: Uuid) -> Result<PositionBookmark, DomainError> {
    let legacy: Option<Uuid> = library
        .read(move |db| {
            db.query_row(
                "SELECT m.id FROM positions p JOIN matches m ON m.id = p.match_uuid
                 WHERE p.id = ?1 AND (NOT m.moves_cataloged OR NOT m.imported_analysis_loaded)",
                [Id(id)],
                |row| row.get::<_, Id>(0).map(Uuid::from),
            )
            .optional()
            .map_err(DomainError::from)
        })
        .await?;
    if let Some(source) = legacy
        && let Err(error) =
            crate::store::matches_sqlite::ensure_source_catalogs(library, source).await
    {
        tracing::warn!(id = %source, %error, "Failed to catalog a saved position source");
    }
    library
        .write(move |tx| {
            require_position(tx, id)?;
            tx.execute(
                "INSERT INTO saved_positions (position_uuid, saved_at) VALUES (?1, ?2)
                 ON CONFLICT (position_uuid) DO NOTHING",
                params![Id(id), Micros(tx.now())],
            )?;
            crate::position_game_plans::sqlite::refresh(tx, Some(id))?;
            crate::imported_analysis::projections::sqlite::refresh(tx, Some(id))?;
            Ok(bookmark(tx, id)?)
        })
        .await
}

pub(super) async fn delete(library: &Store, id: Uuid) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            require_position(tx, id)?;
            tx.execute(
                "DELETE FROM saved_positions WHERE position_uuid = ?1",
                [Id(id)],
            )?;
            Ok(())
        })
        .await
}

pub(super) async fn delete_many(library: &Store, ids: Vec<Uuid>) -> Result<u64, DomainError> {
    library
        .write(move |tx| {
            Ok(tx.execute(
                "DELETE FROM saved_positions
                 WHERE position_uuid IN (SELECT unhex(value) FROM json_each(?1))",
                [Ids(&ids)],
            )? as u64)
        })
        .await
}
