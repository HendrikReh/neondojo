//! Match collections on the SQLite library.

use super::{Database, DatabaseRemoval, MetadataWrite, conflict};
use crate::{
    api::{ApiError, ApiResult, STORE_CLOSED},
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    play::PAUSED_MATCHES_DATABASE_ID,
    sqlite_store::{
        Store,
        codec::{Flag, Id, Micros},
    },
};
use axum::http::StatusCode;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

const DB_SELECT: &str = "SELECT d.id, d.name, d.description, d.version, d.is_default,
    d.is_system, d.created_at, d.updated_at,
    (SELECT count(*) FROM matches m WHERE m.database_id = d.id)
    FROM databases d";

fn database(row: &Row<'_>) -> rusqlite::Result<Database> {
    Ok(Database {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        description: row.get(2)?,
        version: row.get(3)?,
        is_default: row.get::<_, Flag>(4)?.0,
        is_system: row.get::<_, Flag>(5)?.0,
        created_at: row.get::<_, Micros>(6)?.0,
        updated_at: row.get::<_, Micros>(7)?.0,
        match_count: row.get(8)?,
    })
}

fn database_by_id(db: &Connection, id: Uuid) -> rusqlite::Result<Database> {
    db.query_row(&format!("{DB_SELECT} WHERE d.id = ?1"), [Id(id)], database)
}

pub(super) async fn list(library: &Store) -> ApiResult<Vec<Database>> {
    library
        .read(|db| -> ApiResult<_> {
            let mut statement = db.prepare(&format!(
                "{DB_SELECT} WHERE NOT d.collection_only
                 ORDER BY d.is_default DESC, nd_lower(d.name), d.id"
            ))?;
            let rows = statement.query_map([], database)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
}

pub(super) async fn create(library: &Store, name: &str, description: &str) -> ApiResult<Database> {
    let (name, description) = (name.to_owned(), description.to_owned());
    library
        .write(move |tx| -> ApiResult<_> {
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO databases (id, name, description, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![Id(id), name, description, now],
            )?;
            Ok(database_by_id(tx, id)?)
        })
        .await
}

pub(super) async fn rename(
    library: &Store,
    id: Uuid,
    name: &str,
    description: &str,
    version: i64,
) -> ApiResult<Database> {
    let (name, description) = (name.to_owned(), description.to_owned());
    library
        .write(move |tx| -> ApiResult<_> {
            let changed = tx.execute(
                "UPDATE databases SET name = ?2, description = ?3, version = version + 1,
                     updated_at = ?5
                 WHERE id = ?1 AND version = ?4 AND NOT collection_only
                     AND (NOT is_system OR name = ?2)",
                params![Id(id), name, description, version, Micros(tx.now())],
            )?;
            if changed == 0 {
                let renamed_system: Option<bool> = tx
                    .query_row(
                        "SELECT is_system AND name <> ?2 FROM databases
                         WHERE id = ?1 AND NOT collection_only",
                        params![Id(id), name],
                        |row| row.get::<_, Flag>(0),
                    )
                    .optional()?
                    .map(|flag| flag.0);
                return Err(match renamed_system {
                    Some(true) => conflict("System databases cannot be renamed"),
                    Some(false) => conflict("Database changed; reload before saving"),
                    None => ApiError::missing(),
                });
            }
            Ok(database_by_id(tx, id)?)
        })
        .await
}

/// Delete a collection or empty a system collection. Removing the matches of
/// a collection needs the deletion and retention rules of the library
/// actions, which have not moved to SQLite yet, so only a collection without
/// matches can be removed here.
pub(super) async fn remove(
    library: &Store,
    id: Uuid,
    expected_version: i64,
    removal: DatabaseRemoval,
) -> ApiResult<StatusCode> {
    library
        .write(move |tx| -> ApiResult<_> {
            let found = tx
                .query_row(
                    "SELECT version, is_system FROM databases WHERE id = ?1 AND NOT collection_only",
                    [Id(id)],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Flag>(1)?.0)),
                )
                .optional()?;
            let Some((version, is_system)) = found else {
                return Err(ApiError::missing());
            };
            match removal {
                DatabaseRemoval::Delete { .. } if is_system => {
                    return Err(conflict("System databases cannot be deleted"));
                }
                DatabaseRemoval::Clear if !is_system => {
                    return Err(conflict("Only system databases can be cleared"));
                }
                DatabaseRemoval::Clear if id == PAUSED_MATCHES_DATABASE_ID => {
                    return Err(conflict("Paused Matches cannot be cleared"));
                }
                _ => {}
            }
            if version != expected_version {
                return Err(conflict("Database changed; reload before deleting"));
            }
            let holds_matches: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM matches WHERE database_id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if holds_matches {
                if matches!(
                    removal,
                    DatabaseRemoval::Delete {
                        delete_matches: false
                    }
                ) {
                    return Err(conflict(
                        "Database is not empty; delete_matches=true is required",
                    ));
                }
                return Err(ApiError(StatusCode::SERVICE_UNAVAILABLE, STORE_CLOSED.into()));
            }
            match removal {
                DatabaseRemoval::Clear => tx.execute(
                    "UPDATE databases SET version = version + 1, updated_at = ?2 WHERE id = ?1",
                    params![Id(id), Micros(tx.now())],
                )?,
                DatabaseRemoval::Delete { .. } => {
                    tx.execute("DELETE FROM databases WHERE id = ?1", [Id(id)])?
                }
            };
            Ok(StatusCode::NO_CONTENT)
        })
        .await
}

/// Save the edited metadata of a match at `w.version`.
pub(super) async fn write_match_metadata(
    library: &Store,
    id: Uuid,
    w: MetadataWrite,
) -> ApiResult<()> {
    library
        .write(move |tx| -> ApiResult<_> {
            let current = tx
                .query_row(
                    "SELECT played_on FROM matches
                     WHERE id = ?1 AND metadata_version = ?2 AND NOT collection_only",
                    params![Id(id), w.version],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?;
            let Some(played_on) = current else {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM matches WHERE id = ?1 AND NOT collection_only)",
                    [Id(id)],
                    |row| row.get(0),
                )?;
                return Err(if exists {
                    conflict("Metadata changed; reload before saving")
                } else {
                    ApiError::missing()
                });
            };
            let new_played_on = w.played_on.map(|date| date.to_string());
            tx.execute(
                "UPDATE matches SET display_name = ?2, played_on = ?3, tournament = ?4, round = ?5,
                     place = ?6, result_state = ?7, white_score = ?8, black_score = ?9,
                     metadata_version = metadata_version + 1, source_metadata_loaded = 1,
                     native_match_context_pending = 0
                 WHERE id = ?1",
                params![
                    Id(id),
                    w.display_name.trim(),
                    new_played_on,
                    w.tournament,
                    w.round,
                    w.place,
                    w.result_state,
                    w.white_score,
                    w.black_score,
                ],
            )?;
            if played_on != new_played_on {
                crate::library::derived::forget_decision_index_match(tx, id)?;
            }
            Ok(())
        })
        .await
}

pub(super) fn library_database_exists(db: &Connection, id: Uuid) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM databases WHERE id = ?1 AND NOT collection_only)",
        [Id(id)],
        |row| row.get(0),
    )
}

/// Why `id` cannot receive imported or moved matches, if it cannot.
pub(super) fn destination_refusal(db: &Connection, id: Uuid) -> rusqlite::Result<Option<ApiError>> {
    if id == PAUSED_MATCHES_DATABASE_ID {
        return Ok(Some(conflict(
            "Only paused sessions can be added to Paused Matches",
        )));
    }
    if id == ENGINE_DUELS_DATABASE_ID {
        return Ok(Some(conflict(
            "Only engine duels can be added to Engine Duels",
        )));
    }
    Ok((!library_database_exists(db, id)?).then(ApiError::missing))
}
