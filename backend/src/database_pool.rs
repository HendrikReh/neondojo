use sqlx::{PgPool, Postgres, Transaction};

/// Opens a `REPEATABLE READ READ ONLY` snapshot transaction in a single round
/// trip so multi-query browse/review reads observe a consistent database state.
pub(crate) async fn begin_read_snapshot(
    pool: &PgPool,
) -> anyhow::Result<Transaction<'static, Postgres>> {
    Ok(pool
        .begin_with("BEGIN TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{Executor, postgres::PgPoolOptions};
    use std::time::Duration;

    fn options() -> PgPoolOptions {
        PgPoolOptions::new()
            // List queries join many small per-row lookups. Their estimated cost
            // crosses PostgreSQL's JIT threshold although they touch few rows, and
            // compiling their expressions then takes longer than running them.
            .after_connect(|connection, _| {
                Box::pin(async move {
                    connection.execute("SET jit = off").await?;
                    Ok(())
                })
            })
            // SQLx 0.8 can return a live connection after BEGIN reached PostgreSQL
            // but the caller stopped waiting before SQLx recorded the transaction.
            // Use a PostgreSQL check in place of the normal checkout ping. A DO
            // block can end its own transaction only when run outside an explicit
            // transaction. An open or failed transaction makes the check error;
            // SQLx then discards the connection before handing it to a borrower.
            .test_before_acquire(false)
            .before_acquire(|connection, _| {
                Box::pin(async move {
                    connection.execute("DO $$ BEGIN ROLLBACK; END $$").await?;
                    Ok(true)
                })
            })
    }


}
