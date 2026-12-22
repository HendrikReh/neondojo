//! Match collections on the SQLite library.

use super::{
    Database, DatabaseRemoval, ExportFormat, ExportSources, LibraryBulkJobStatus, MAX_EXPORT_BYTES,
    MatchDate, MetadataWrite, XgSource, conflict,
};
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    play::{ACTIVE_COMPETITION_SQLITE, PAUSED_MATCHES_DATABASE_ID},
    sqlite_store::{
        Store,
        codec::{Flag, Id, Ids, Micros},
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

fn db_select() -> String {
    format!(
        "SELECT d.id, d.name, d.description, d.version, d.is_default,
    d.is_system, d.created_at, d.updated_at,
    (SELECT count(*) FROM matches m WHERE m.database_id = d.id),
    (SELECT count(*) FROM matches m WHERE m.database_id = d.id AND NOT m.collection_only
        AND (EXISTS (SELECT 1 FROM jobs j WHERE j.match_uuid = m.id
                AND j.source_revision = m.source_revision
                AND j.kind = 'match' AND j.game_no IS NULL AND j.status = 'completed')
            OR EXISTS (SELECT 1 FROM imported_analyses a WHERE a.match_uuid = m.id
                AND a.kind IN ('checker', 'cube') AND nd_analysis_has_values(a.data))))
    ,(SELECT count(*) FROM matches m WHERE m.database_id=d.id AND {})
    FROM databases d",
        super::browse::ELIGIBLE
    )
}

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
        analyzed_count: row.get(9)?,
        eligible_count: row.get(10)?,
    })
}

fn database_by_id(db: &Connection, id: Uuid) -> rusqlite::Result<Database> {
    db.query_row(
        &format!("{} WHERE d.id = ?1", db_select()),
        [Id(id)],
        database,
    )
}

pub(super) async fn list(library: &Store) -> DomainResult<Vec<Database>> {
    library
        .read(|db| -> DomainResult<_> {
            let mut statement = db.prepare(&format!(
                "{} WHERE NOT d.collection_only
                 ORDER BY d.is_default DESC, nd_lower(d.name), d.id",
                db_select()
            ))?;
            let rows = statement.query_map([], database)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
}

pub(super) async fn create(
    library: &Store,
    name: &str,
    description: &str,
) -> DomainResult<Database> {
    let (name, description) = (name.to_owned(), description.to_owned());
    library
        .write(move |tx| -> DomainResult<_> {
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
) -> DomainResult<Database> {
    let (name, description) = (name.to_owned(), description.to_owned());
    library
        .write(move |tx| -> DomainResult<_> {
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
                    None => DomainError::missing(),
                });
            }
            Ok(database_by_id(tx, id)?)
        })
        .await
}

/// Delete a collection or empty a system collection, with the matches it
/// holds when `removal` asks for them: each keeps its saved positions in a
/// saved-position host, as a deleted match does.
pub(super) async fn remove(
    library: &Store,
    id: Uuid,
    expected_version: i64,
    removal: DatabaseRemoval,
) -> DomainResult<()> {
    library
        .write(move |tx| -> DomainResult<_> {
            let found = tx
                .query_row(
                    "SELECT version, is_system FROM databases WHERE id = ?1 AND NOT collection_only",
                    [Id(id)],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Flag>(1)?.0)),
                )
                .optional()?;
            let Some((version, is_system)) = found else {
                return Err(DomainError::missing());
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
            let ids: Vec<Uuid> = tx
                .prepare("SELECT id FROM matches WHERE database_id = ?1 ORDER BY id")?
                .query_map([Id(id)], |row| row.get::<_, Id>(0).map(Uuid::from))?
                .collect::<rusqlite::Result<_>>()?;
            if !ids.is_empty()
                && matches!(
                    removal,
                    DatabaseRemoval::Delete {
                        delete_matches: false
                    }
                )
            {
                return Err(conflict(
                    "Database is not empty; delete_matches=true is required",
                ));
            }
            if super::actions::sqlite::any_active(tx, &ids)? {
                return Err(conflict("Database has queued or running analyses"));
            }
            for match_id in crate::position_retention::sqlite::saved_sources(tx, &ids)? {
                crate::position_retention::sqlite::preserve(tx, match_id)?;
            }
            tx.execute("DELETE FROM matches WHERE database_id = ?1", [Id(id)])?;
            match removal {
                DatabaseRemoval::Clear => tx.execute(
                    "UPDATE databases SET version = version + 1, updated_at = ?2 WHERE id = ?1",
                    params![Id(id), Micros(tx.now())],
                )?,
                DatabaseRemoval::Delete { .. } => {
                    tx.execute("DELETE FROM databases WHERE id = ?1", [Id(id)])?
                }
            };
            Ok(())
        })
        .await
}

/// Save the edited metadata of a match at `w.version`.
pub(super) async fn write_match_metadata(
    library: &Store,
    id: Uuid,
    w: MetadataWrite,
) -> DomainResult<()> {
    library
        .write(move |tx| -> DomainResult<_> {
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
                    DomainError::missing()
                });
            };
            let new_played_on = w.played_on.map(|date| date.to_string());
            tx.execute(
                "UPDATE matches SET display_name = ?2, played_on = ?3, tournament = ?4, round = ?5,
                     place = ?6, result_state = ?7, white_score = ?8, black_score = ?9,
                     metadata_version = metadata_version + 1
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

/// Whether `id` is a match collection, not the saved-position store.
pub(crate) fn library_database_exists(db: &Connection, id: Uuid) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM databases WHERE id = ?1 AND NOT collection_only)",
        [Id(id)],
        |row| row.get(0),
    )
}

/// Why `id` cannot receive imported or moved matches, if it cannot.
pub(super) fn destination_refusal(
    db: &Connection,
    id: Uuid,
) -> rusqlite::Result<Option<DomainError>> {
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
    Ok((!library_database_exists(db, id)?).then(DomainError::missing))
}

/// Return one job status per requested ID, in request order.
pub(super) async fn bulk_job_statuses(
    library: &Store,
    ids: Vec<Uuid>,
) -> anyhow::Result<Vec<LibraryBulkJobStatus>> {
    library.read(move |db| bulk_job_statuses_in(db, &ids)).await
}

/// [`bulk_job_statuses`] inside a read the caller holds.
pub(super) fn bulk_job_statuses_in(
    db: &Connection,
    ids: &[Uuid],
) -> anyhow::Result<Vec<LibraryBulkJobStatus>> {
    let sql = format!(
        "SELECT unhex(r.value), j.match_uuid, coalesce(j.status, 'missing'),
             coalesce(j.progress, 0), coalesce(j.completed_games, 0),
             coalesce(j.total_games, 0), j.error
         FROM json_each(?1) r
         LEFT JOIN jobs j ON j.id = unhex(r.value) AND j.kind = 'match'
             AND j.game_no IS NULL
             AND NOT EXISTS (SELECT 1 FROM play_sessions live
                 WHERE live.library_match_id = j.match_uuid AND {ACTIVE_COMPETITION_SQLITE})
         ORDER BY r.key"
    );
    let rows = db
        .prepare(&sql)?
        .query_map([Ids(ids)], |row| {
            Ok(LibraryBulkJobStatus {
                id: row.get::<_, Id>(0)?.0,
                match_id: row.get::<_, Option<Id>>(1)?.map(Uuid::from),
                status: row.get(2)?,
                progress: row.get(3)?,
                completed_games: row.get(4)?,
                total_games: row.get(5)?,
                error: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Load all export sources from one snapshot.
pub(super) async fn load_export_sources(
    library: &Store,
    ids: Vec<Uuid>,
    format: ExportFormat,
) -> DomainResult<ExportSources> {
    library
        .read(move |db| -> DomainResult<_> {
            let original = format == ExportFormat::Original;
            let sizes: Vec<i64> = db
                .prepare(if original {
                    "SELECT length(original) FROM matches
                     WHERE id IN (SELECT unhex(value) FROM json_each(?1)) AND NOT collection_only"
                } else {
                    "SELECT length(CAST(sgf AS BLOB)) FROM matches
                     WHERE id IN (SELECT unhex(value) FROM json_each(?1)) AND NOT collection_only"
                })?
                .query_map([Ids(&ids)], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if sizes.len() != ids.len() {
                return Err(DomainError::missing());
            }
            if sizes.iter().sum::<i64>() > MAX_EXPORT_BYTES {
                return Err(DomainError::invalid("Export exceeds 64 MiB"));
            }
            Ok(if format == ExportFormat::Xg {
                ExportSources::Xg(
                    db.prepare(
                        "SELECT id, filename, sgf, played_on, tournament, round, place FROM matches
                         WHERE id IN (SELECT unhex(value) FROM json_each(?1)) ORDER BY id",
                    )?
                    .query_map([Ids(&ids)], |row| {
                        Ok(XgSource {
                            id: row.get::<_, Id>(0)?.0,
                            filename: row.get(1)?,
                            sgf: row.get(2)?,
                            played_on: row
                                .get::<_, Option<MatchDate>>(3)?
                                .and_then(MatchDate::exact_date),
                            tournament: row.get(4)?,
                            round: row.get(5)?,
                            place: row.get(6)?,
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?,
                )
            } else {
                ExportSources::Files(
                    db.prepare(if original {
                        "SELECT id, filename, original FROM matches
                         WHERE id IN (SELECT unhex(value) FROM json_each(?1)) ORDER BY id"
                    } else {
                        "SELECT id, filename, CAST(sgf AS BLOB) FROM matches
                         WHERE id IN (SELECT unhex(value) FROM json_each(?1)) ORDER BY id"
                    })?
                    .query_map([Ids(&ids)], |row| {
                        Ok((row.get::<_, Id>(0)?.0, row.get(1)?, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?,
                )
            })
        })
        .await
}
