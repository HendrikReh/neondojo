//! PostgreSQL schema migrations.

use anyhow::{Context, Result};
use sqlx::{
    PgPool,
    migrate::{Migrate, MigrateError, Migrator},
};
use std::collections::{HashMap, HashSet};

/// The embedded migrations: the baseline followed by later changes.
pub static MIGRATOR: Migrator = sqlx::migrate!("./tests/fixtures/postgres/migrations");

/// Applies pending PostgreSQL migrations.
pub fn run(
    pool: &PgPool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'static>> {
    let pool = pool.clone();
    Box::pin(async move {
        let mut conn = pool
            .acquire()
            .await
            .context("Acquiring migration connection")?;
        apply_embedded_migrations(&mut conn)
            .await
            .context("Applying migrations")?;
        drop(conn);
        Ok(())
    })
}

/// Runs [`MIGRATOR`] against a concrete [`sqlx::PgConnection`] without going
/// through `Migrator::run`'s generic `Acquire`/`Migrate` RPIT future, which
/// trips rustc's higher-ranked `Send` inference inside `CoreRuntime::start`.
async fn apply_embedded_migrations(conn: &mut sqlx::PgConnection) -> Result<(), MigrateError> {
    if MIGRATOR.locking {
        conn.lock().await?;
    }
    conn.ensure_migrations_table().await?;
    if let Some(version) = conn.dirty_version().await? {
        return Err(MigrateError::Dirty(version));
    }
    let applied_migrations = conn.list_applied_migrations().await?;
    if !MIGRATOR.ignore_missing {
        let known: HashSet<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        for applied in &applied_migrations {
            if !known.contains(&applied.version) {
                return Err(MigrateError::VersionMissing(applied.version));
            }
        }
    }
    let applied_map: HashMap<i64, _> = applied_migrations
        .into_iter()
        .map(|m| (m.version, m))
        .collect();
    for migration in MIGRATOR.iter() {
        if migration.migration_type.is_down_migration() {
            continue;
        }
        match applied_map.get(&migration.version) {
            Some(applied) => {
                if migration.checksum != applied.checksum {
                    return Err(MigrateError::VersionMismatch(migration.version));
                }
            }
            None => {
                conn.apply(migration).await?;
            }
        }
    }
    if MIGRATOR.locking {
        conn.unlock().await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baseline_starts_at_version_one_with_sha384_checksums() {
        let first = MIGRATOR.iter().next().expect("baseline migration");
        assert_eq!(first.version, 1);
        assert!(MIGRATOR.iter().all(|m| m.checksum.len() == 48));
        let versions: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
        for pair in versions.windows(2) {
            assert!(
                pair[0] < pair[1],
                "migration versions must be strictly increasing: {} >= {}",
                pair[0],
                pair[1]
            );
        }
    }
}
