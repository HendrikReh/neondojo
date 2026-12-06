//! Lease checks for exclusive benchmark and Engine Duel workers.
use anyhow::Result;
use sqlx::PgPool;
use std::time::Duration;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

pub(crate) const LEASE: Duration = Duration::from_secs(30);
pub(crate) const RENEW_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Owner {
    Benchmark,
    EngineDuel,
}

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

/// [`watch`] on a library. Its single writer takes no row locks, so a
/// renewal never waits behind another write's lock; the deadline still
/// bounds a write that waits for the writer.
pub(crate) async fn watch_library(
    owner: Owner,
    library: &crate::sqlite_store::Store,
    id: Uuid,
    token: Uuid,
    mut renewed: Instant,
) -> Result<()> {
    use crate::sqlite_store::codec::{Id, Micros};
    let (table, token_column, interval) = match owner {
        Owner::Benchmark => ("benchmark_runs", "worker_token", Duration::from_millis(500)),
        Owner::EngineDuel => ("engine_match_runs", "lease_token", RENEW_INTERVAL),
    };
    let owned = format!(
        "WHERE id = ?1 AND {token_column} = ?2 AND status = 'running' AND lease_until > ?3"
    );
    let check = format!("SELECT EXISTS(SELECT 1 FROM {table} {owned})");
    let renew = format!("UPDATE {table} SET lease_until = ?4 {owned}");
    let lease = chrono::Duration::from_std(LEASE)?;
    loop {
        let deadline = renewed + LEASE;
        let poll = async {
            tokio::time::sleep(interval).await;
            let attempt = Instant::now();
            if attempt.duration_since(renewed) >= RENEW_INTERVAL {
                let renew = renew.clone();
                let held = library
                    .write(move |tx| -> Result<bool> {
                        let now = tx.now();
                        Ok(tx.execute(
                            &renew,
                            rusqlite::params![Id(id), Id(token), Micros(now), Micros(now + lease)],
                        )? == 1)
                    })
                    .await?;
                renewed = attempt;
                Ok::<_, anyhow::Error>(held)
            } else {
                let check = check.clone();
                library
                    .read(move |db| -> Result<bool> {
                        Ok(db.query_row(
                            &check,
                            rusqlite::params![Id(id), Id(token), Micros(chrono::Utc::now())],
                            |row| row.get(0),
                        )?)
                    })
                    .await
            }
        };
        match timeout_at(deadline, poll).await {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) | Err(_) => return Ok(()),
            Ok(Err(error)) => return Err(error),
        }
    }
}
