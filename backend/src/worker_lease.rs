//! Lease checks for exclusive benchmark and Engine Duel workers.
use anyhow::Result;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::Instant;
#[cfg(any(test, feature = "postgres-reference"))]
use tokio::time::timeout_at;
use uuid::Uuid;

pub(crate) const LEASE: Duration = Duration::from_secs(30);
pub(crate) const RENEW_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Owner {
    Benchmark,
    EngineDuel,
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Return when the worker no longer owns a confirmed live lease. Keep polling
/// the measurement while the database is busy, up to the last known deadline.
pub(crate) async fn watch(
    owner: Owner,
    pool: &PgPool,
    id: Uuid,
    token: Uuid,
    mut renewed: Instant,
) -> Result<()> {
    let (table, token_column, interval) = match owner {
        Owner::Benchmark => ("benchmark_runs", "worker_token", Duration::from_millis(500)),
        Owner::EngineDuel => ("engine_match_runs", "lease_token", RENEW_INTERVAL),
    };
    let owned = format!("FROM {table} WHERE id=$1 AND {token_column}=$2 AND status='running'");
    let check = format!("SELECT EXISTS(SELECT 1 {owned} AND lease_until>now())");
    let renew = format!(
        "WITH owned AS MATERIALIZED (SELECT id,lease_until {owned} FOR UPDATE)
         UPDATE {table} SET lease_until=statement_timestamp()+make_interval(secs=>$3)
         FROM owned WHERE {table}.id=owned.id AND owned.lease_until>clock_timestamp()"
    );
    loop {
        let deadline = renewed + LEASE;
        let poll = async {
            tokio::time::sleep(interval).await;
            let mut db = pool.acquire().await?;
            let attempt = Instant::now();
            if attempt.duration_since(renewed) >= RENEW_INTERVAL {
                // Check expiry after acquiring the row lock. An UPDATE alone
                // can evaluate its predicate before waiting for another writer.
                let updated = sqlx::query(&renew)
                    .bind(id)
                    .bind(token)
                    .bind(LEASE.as_secs_f64())
                    .execute(&mut *db)
                    .await?;
                renewed = attempt;
                Ok(updated.rows_affected() == 1)
            } else {
                sqlx::query_scalar(&check)
                    .bind(id)
                    .bind(token)
                    .fetch_one(&mut *db)
                    .await
            }
        };
        match timeout_at(deadline, poll).await {
            Ok(Ok(true)) => {}
            Ok(Err(error)) if crate::jobs::transient(&error) => {
                tracing::warn!(%id, ?owner, %error, "Retrying worker lease check");
            }
            Ok(Ok(false)) | Err(_) => return Ok(()),
            Ok(Err(error)) => return Err(error.into()),
        }
    }
}

/// The runs of `owner` on a library: its table, the column of its worker's
/// token, and how often [`watch_library`] checks a run.
fn library_runs(owner: Owner) -> (&'static str, &'static str, Duration) {
    match owner {
        Owner::Benchmark => ("benchmark_runs", "worker_token", Duration::from_millis(500)),
        Owner::EngineDuel => ("engine_match_runs", "lease_token", RENEW_INTERVAL),
    }
}

/// Extend the lease of the run `token` holds on a library, even one that
/// expired while the renewal waited for the writer. Whether it was still
/// held.
///
/// A library fences a worker by its token and the `running` status, not by
/// the lease's expiry. On PostgreSQL an expired lease means another backend
/// may have taken the run. A library has one owner, which its file lock
/// guarantees, and that process starts no other benchmark or duel while one
/// runs. So only a cancellation, a release or failure, or a claim after the
/// worker's task ended takes a run away, and each changes the status or the
/// token. The lease is still written: a claim recovers a run whose task died
/// without finishing once its lease expires.
pub(crate) async fn renew_library(
    owner: Owner,
    library: &crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
) -> Result<bool> {
    use crate::sqlite_store::codec::{Id, Micros};
    let (table, token_column, _) = library_runs(owner);
    let renew = format!(
        "UPDATE {table} SET lease_until = ?3
         WHERE id = ?1 AND {token_column} = ?2 AND status = 'running'"
    );
    let lease = chrono::Duration::from_std(LEASE)?;
    library
        .write(move |tx| -> Result<bool> {
            let lease_until = tx.now() + lease;
            Ok(tx.execute(
                &renew,
                rusqlite::params![Id(id), Id(token), Micros(lease_until)],
            )? == 1)
        })
        .await
}

/// Whether `token` still holds the run on a library; see [`renew_library`].
pub(crate) fn holds_library(
    owner: Owner,
    db: &rusqlite::Connection,
    id: Uuid,
    token: Uuid,
) -> Result<bool> {
    use crate::sqlite_store::codec::Id;
    let (table, token_column, _) = library_runs(owner);
    Ok(db.query_row(
        &format!(
            "SELECT EXISTS(SELECT 1 FROM {table}
                 WHERE id = ?1 AND {token_column} = ?2 AND status = 'running')"
        ),
        rusqlite::params![Id(id), Id(token)],
        |row| row.get(0),
    )?)
}

/// [`watch`] on a library: return when the worker no longer holds its run,
/// renewing the lease while it does.
///
/// Unlike PostgreSQL's watch it sets no deadline. Its single writer runs one
/// write at a time, so a renewal can wait behind a long write until the
/// lease has run out; it still holds the run when it gets its turn (see
/// [`renew_library`]). The worker stops when it loses the run, not when the
/// writer is busy.
pub(crate) async fn watch_library(
    owner: Owner,
    library: &crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    mut renewed: Instant,
) -> Result<()> {
    let (_, _, interval) = library_runs(owner);
    loop {
        tokio::time::sleep(interval).await;
        let attempt = Instant::now();
        let held = if attempt.duration_since(renewed) >= RENEW_INTERVAL {
            let held = renew_library(owner, library, id, token).await?;
            renewed = attempt;
            held
        } else {
            library
                .read(move |db| holds_library(owner, db, id, token))
                .await?
        };
        if !held {
            return Ok(());
        }
    }
}
