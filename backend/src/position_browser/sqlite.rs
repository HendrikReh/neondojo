//! Saved filters of every kind on the SQLite library.
//!
//! The same rules as [`filters`](super::filters): at most 200 filters, names
//! unique without regard to case, versions checked on every change. The
//! library has one writer, so the advisory lock PostgreSQL takes around the
//! count is not needed. Names sort by `nd_lower` and then by code point,
//! where PostgreSQL uses its database collation.

use super::{FilterDefinition, SavedFilter, conflict};
use crate::{
    domain_error::DomainError,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
};
use anyhow::Context;
use rusqlite::{Connection, OptionalExtension, Row, ffi, params};
use uuid::Uuid;

/// The saved filters of the kind whose scope is `?1`.
const SAVED_SELECT: &str = "SELECT f.id, f.name, f.definition, f.version, f.created_at,
        f.updated_at, coalesce((f.definition ->> 'database_id') IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM databases d
                WHERE d.id = unhex(replace(f.definition ->> 'database_id', '-', ''))), 0)
    FROM position_filters f
    WHERE coalesce(f.definition ->> '$.scope', 'positions') = ?1";

fn saved<D: FilterDefinition>(row: &Row<'_>) -> rusqlite::Result<SavedFilter<D>> {
    Ok(SavedFilter {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        definition: row.get::<_, Json<D>>(2)?.0,
        version: row.get(3)?,
        created_at: row.get::<_, Micros>(4)?.0,
        updated_at: row.get::<_, Micros>(5)?.0,
        database_missing: row.get(6)?,
    })
}

fn by_id<D: FilterDefinition>(
    db: &Connection,
    id: Uuid,
) -> rusqlite::Result<Option<SavedFilter<D>>> {
    db.query_row(
        &format!("{SAVED_SELECT} AND f.id = ?2"),
        params![D::SCOPE, Id(id)],
        saved,
    )
    .optional()
}

/// A name another filter already has is a conflict, as PostgreSQL's unique
/// violation is.
fn write_error(error: rusqlite::Error) -> DomainError {
    if matches!(&error, rusqlite::Error::SqliteFailure(failure, _)
        if failure.extended_code == ffi::SQLITE_CONSTRAINT_UNIQUE)
    {
        conflict("A position filter with this name already exists")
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

pub(super) async fn list<D: FilterDefinition>(
    library: &Store,
) -> Result<Vec<SavedFilter<D>>, DomainError> {
    library
        .read(|db| {
            Ok(db
                .prepare(&format!("{SAVED_SELECT} ORDER BY nd_lower(f.name), f.id"))?
                .query_map([D::SCOPE], saved)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

pub(super) async fn create<D: FilterDefinition>(
    library: &Store,
    name: String,
    definition: D,
) -> Result<SavedFilter<D>, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.database_id())?;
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
            Ok(by_id(tx, id)?.context("The new filter is missing")?)
        })
        .await
}

pub(super) async fn update<D: FilterDefinition>(
    library: &Store,
    id: Uuid,
    name: String,
    definition: D,
    expected_version: i64,
) -> Result<SavedFilter<D>, DomainError> {
    library
        .write(move |tx| {
            require_database(tx, definition.database_id())?;
            let changed = tx
                .execute(
                    "UPDATE position_filters SET name = ?2, definition = ?3,
                         version = version + 1, updated_at = ?5
                     WHERE id = ?1 AND version = ?4
                       AND coalesce(definition ->> '$.scope', 'positions') = ?6",
                    params![
                        Id(id),
                        name,
                        Json(&definition),
                        expected_version,
                        Micros(tx.now()),
                        D::SCOPE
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

pub(super) async fn delete<D: FilterDefinition>(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "DELETE FROM position_filters WHERE id = ?1 AND version = ?2
                   AND coalesce(definition ->> '$.scope', 'positions') = ?3",
                params![Id(id), expected_version, D::SCOPE],
            )?;
            if changed == 0 {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM position_filters WHERE id = ?1
                       AND coalesce(definition ->> '$.scope', 'positions') = ?2)",
                    params![Id(id), D::SCOPE],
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
