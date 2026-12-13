//! Saved position filters on the SQLite library.
//!
//! The same rules as [`filters`](super::filters): at most 200 filters, names
//! unique without regard to case, versions checked on every change. The
//! library has one writer, so the advisory lock PostgreSQL takes around the
//! count is not needed. Names sort by `nd_lower` and then by code point,
//! where PostgreSQL uses its database collation.

use super::{
    DecisionFilterDefinition, LibraryFilterDefinition, PositionFilterDefinition,
    SavedDecisionSearch, SavedLibraryFilter, SavedPositionFilter, conflict,
};
use crate::{
    domain_error::DomainError,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
};
use rusqlite::{Connection, OptionalExtension, Row, ffi, params};
use uuid::Uuid;

const SAVED_SELECT: &str = "SELECT f.id, f.name, f.definition, f.version, f.created_at,
        f.updated_at, coalesce((f.definition ->> 'database_id') IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM databases d
                WHERE d.id = unhex(replace(f.definition ->> 'database_id', '-', ''))), 0)
    FROM position_filters f";

fn saved(row: &Row<'_>) -> rusqlite::Result<SavedPositionFilter> {
    Ok(SavedPositionFilter {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        definition: row.get::<_, Json<PositionFilterDefinition>>(2)?.0,
        version: row.get(3)?,
        created_at: row.get::<_, Micros>(4)?.0,
        updated_at: row.get::<_, Micros>(5)?.0,
        database_missing: row.get(6)?,
    })
}

fn by_id(db: &Connection, id: Uuid) -> rusqlite::Result<Option<SavedPositionFilter>> {
    db.query_row(&format!("{SAVED_SELECT} WHERE f.id = ?1"), [Id(id)], saved)
        .optional()
}

/// A name another filter already has is a conflict, as PostgreSQL's unique
/// violation is.
fn write_error(error: rusqlite::Error) -> DomainError {
    if matches!(&error, rusqlite::Error::SqliteFailure(failure, _)
        if failure.extended_code == ffi::SQLITE_CONSTRAINT_UNIQUE)
    {
        conflict("A position filter with this name already exists").into()
    } else {
        error.into()
    }
}

pub(super) fn require_database(db: &Connection, id: Option<Uuid>) -> Result<(), DomainError> {
    if let Some(id) = id
        && !crate::databases::library_database_exists_on_library(db, id)?
    {
        return Err(DomainError::invalid(
            "The filter's database no longer exists; choose an existing database explicitly",
        ));
    }
    Ok(())
}

const POSITION_SCOPE_FILTER: &str =
    "coalesce(f.definition ->> '$.scope', 'positions') = 'positions'";
const DECISION_SCOPE_FILTER: &str = "(f.definition ->> '$.scope') = 'decisions'";
const LIBRARY_SCOPE_FILTER: &str = "(f.definition ->> '$.scope') = 'library'";

fn saved_library(row: &Row<'_>) -> rusqlite::Result<SavedLibraryFilter> {
    Ok(SavedLibraryFilter {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        definition: row.get::<_, Json<LibraryFilterDefinition>>(2)?.0,
        version: row.get(3)?,
        created_at: row.get::<_, Micros>(4)?.0,
        updated_at: row.get::<_, Micros>(5)?.0,
        database_missing: row.get(6)?,
    })
}

fn library_by_id(db: &Connection, id: Uuid) -> rusqlite::Result<Option<SavedLibraryFilter>> {
    db.query_row(
        &format!("{SAVED_SELECT} WHERE f.id = ?1 AND {LIBRARY_SCOPE_FILTER}"),
        [Id(id)],
        saved_library,
    )
    .optional()
}

fn saved_decision(row: &Row<'_>) -> rusqlite::Result<SavedDecisionSearch> {
    Ok(SavedDecisionSearch {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        definition: row.get::<_, Json<DecisionFilterDefinition>>(2)?.0,
        version: row.get(3)?,
        created_at: row.get::<_, Micros>(4)?.0,
        updated_at: row.get::<_, Micros>(5)?.0,
        database_missing: row.get(6)?,
    })
}

fn decision_by_id(db: &Connection, id: Uuid) -> rusqlite::Result<Option<SavedDecisionSearch>> {
    db.query_row(
        &format!("{SAVED_SELECT} WHERE f.id = ?1 AND {DECISION_SCOPE_FILTER}"),
        [Id(id)],
        saved_decision,
    )
    .optional()
}

pub(super) async fn list(library: &Store) -> Result<Vec<SavedPositionFilter>, DomainError> {
    library
        .read(|db| {
            Ok(db
                .prepare(&format!(
                    "{SAVED_SELECT} WHERE {POSITION_SCOPE_FILTER} ORDER BY nd_lower(f.name), f.id"
                ))?
                .query_map([], saved)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

pub(super) async fn create(
    library: &Store,
    name: String,
    definition: PositionFilterDefinition,
) -> Result<SavedPositionFilter, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.database_id)?;
            let count: i64 = tx.query_row("SELECT count(*) FROM position_filters", [], |row| {
                row.get(0)
            })?;
            if count >= 200 {
                return Err(DomainError::invalid(
                    "At most 200 saved position filters are supported",
                ));
            }
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO position_filters (id, name, definition, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![Id(id), name, Json(&definition), now],
            )
            .map_err(write_error)?;
            Ok(by_id(tx, id)?.expect("the new filter"))
        })
        .await
}

pub(super) async fn update(
    library: &Store,
    id: Uuid,
    name: String,
    definition: PositionFilterDefinition,
    expected_version: i64,
) -> Result<SavedPositionFilter, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.database_id)?;
            let changed = tx
                .execute(
                    "UPDATE position_filters SET name = ?2, definition = ?3,
                         version = version + 1, updated_at = ?5
                     WHERE id = ?1 AND version = ?4",
                    params![
                        Id(id),
                        name,
                        Json(&definition),
                        expected_version,
                        Micros(tx.now())
                    ],
                )
                .map_err(write_error)?;
            let found = by_id(tx, id)?.ok_or_else(DomainError::missing)?;
            if changed == 0 {
                return Err(DomainError::conflict(
                    "Position filter was changed; reload before saving",
                ));
            }
            Ok(found)
        })
        .await
}

pub(super) async fn delete(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "DELETE FROM position_filters WHERE id = ?1 AND version = ?2",
                params![Id(id), expected_version],
            )?;
            if changed == 0 {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM position_filters WHERE id = ?1)",
                    [Id(id)],
                    |row| row.get(0),
                )?;
                return Err(if exists {
                    DomainError::conflict("Position filter was changed; reload before deleting")
                } else {
                    DomainError::missing()
                });
            }
            Ok(())
        })
        .await
}

pub(super) async fn list_decisions(
    library: &Store,
) -> Result<Vec<SavedDecisionSearch>, DomainError> {
    library
        .read(|db| {
            Ok(db
                .prepare(&format!(
                    "{SAVED_SELECT} WHERE {DECISION_SCOPE_FILTER} ORDER BY nd_lower(f.name), f.id"
                ))?
                .query_map([], saved_decision)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

pub(super) async fn create_decision(
    library: &Store,
    name: String,
    definition: DecisionFilterDefinition,
) -> Result<SavedDecisionSearch, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.query.database_id)?;
            let count: i64 = tx.query_row("SELECT count(*) FROM position_filters", [], |row| {
                row.get(0)
            })?;
            if count >= 200 {
                return Err(DomainError::invalid(
                    "At most 200 saved position filters are supported",
                ));
            }
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO position_filters (id, name, definition, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![Id(id), name, Json(&definition), now],
            )
            .map_err(write_error)?;
            Ok(decision_by_id(tx, id)?.expect("the new decision filter"))
        })
        .await
}

pub(super) async fn update_decision(
    library: &Store,
    id: Uuid,
    name: String,
    definition: DecisionFilterDefinition,
    expected_version: i64,
) -> Result<SavedDecisionSearch, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.query.database_id)?;
            let changed = tx
                .execute(
                    "UPDATE position_filters SET name = ?2, definition = ?3,
                         version = version + 1, updated_at = ?5
                     WHERE id = ?1 AND version = ?4
                       AND (definition ->> '$.scope') = 'decisions'",
                    params![
                        Id(id),
                        name,
                        Json(&definition),
                        expected_version,
                        Micros(tx.now())
                    ],
                )
                .map_err(write_error)?;
            let found = decision_by_id(tx, id)?.ok_or_else(DomainError::missing)?;
            if changed == 0 {
                return Err(DomainError::conflict(
                    "Position filter was changed; reload before saving",
                ));
            }
            Ok(found)
        })
        .await
}

pub(super) async fn list_library(library: &Store) -> Result<Vec<SavedLibraryFilter>, DomainError> {
    library
        .read(|db| {
            Ok(db
                .prepare(&format!(
                    "{SAVED_SELECT} WHERE {LIBRARY_SCOPE_FILTER} ORDER BY nd_lower(f.name), f.id"
                ))?
                .query_map([], saved_library)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

pub(super) async fn create_library(
    library: &Store,
    name: String,
    definition: LibraryFilterDefinition,
) -> Result<SavedLibraryFilter, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.query.database_id)?;
            let count: i64 = tx.query_row("SELECT count(*) FROM position_filters", [], |row| {
                row.get(0)
            })?;
            if count >= 200 {
                return Err(DomainError::invalid(
                    "At most 200 saved position filters are supported",
                ));
            }
            let id = Uuid::new_v4();
            let now = Micros(tx.now());
            tx.execute(
                "INSERT INTO position_filters (id, name, definition, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?4)",
                params![Id(id), name, Json(&definition), now],
            )
            .map_err(write_error)?;
            Ok(library_by_id(tx, id)?.expect("the new library filter"))
        })
        .await
}

pub(super) async fn update_library(
    library: &Store,
    id: Uuid,
    name: String,
    definition: LibraryFilterDefinition,
    expected_version: i64,
) -> Result<SavedLibraryFilter, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.query.database_id)?;
            let changed = tx
                .execute(
                    "UPDATE position_filters SET name = ?2, definition = ?3,
                         version = version + 1, updated_at = ?5
                     WHERE id = ?1 AND version = ?4
                       AND (definition ->> '$.scope') = 'library'",
                    params![
                        Id(id),
                        name,
                        Json(&definition),
                        expected_version,
                        Micros(tx.now())
                    ],
                )
                .map_err(write_error)?;
            let found = library_by_id(tx, id)?.ok_or_else(DomainError::missing)?;
            if changed == 0 {
                return Err(DomainError::conflict(
                    "Position filter was changed; reload before saving",
                ));
            }
            Ok(found)
        })
        .await
}

pub(super) async fn delete_library(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "DELETE FROM position_filters
                 WHERE id = ?1 AND version = ?2
                   AND (definition ->> '$.scope') = 'library'",
                params![Id(id), expected_version],
            )?;
            if changed == 0 {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM position_filters
                     WHERE id = ?1 AND (definition ->> '$.scope') = 'library')",
                    [Id(id)],
                    |row| row.get(0),
                )?;
                return Err(if exists {
                    DomainError::conflict("Position filter was changed; reload before deleting")
                } else {
                    DomainError::missing()
                });
            }
            Ok(())
        })
        .await
}
