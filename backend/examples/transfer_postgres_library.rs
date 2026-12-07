//! Copy a PostgreSQL NeonDojo library into a new SQLite library.
//!
//! ```sh
//! DATABASE_URL=postgres://user:password@host:port/database \
//!     tools/with_standalone_sqlite.sh cargo run --release --locked -p neondojo \
//!     --example transfer_postgres_library -- /path/to/library.sqlite3
//! ```
//!
//! PostgreSQL is only read. The destination must not exist; it appears once
//! every table has been copied and reconciled.
use anyhow::{Context, Result, ensure};
use neondojo::library::transfer::{CancellationToken, TransferProgress, transfer_url_with};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    ensure!(args.len() == 1, "expected DESTINATION");
    let destination = PathBuf::from(&args[0]);
    let source = std::env::var("DATABASE_URL")
        .context("Set DATABASE_URL to the PostgreSQL library to transfer")?;
    println!(
        "{:<34} {:>10}  {:>8}  content hash",
        "table", "rows", "seconds"
    );
    let report = transfer_url_with(
        &source,
        &destination,
        |progress| {
            let TransferProgress::Copied { table, .. } = progress else {
                return;
            };
            println!(
                "{:<34} {:>10}  {:>8.2}  {}",
                table.name,
                table.rows,
                table.copy_time.as_secs_f64(),
                table.content_hash
            );
        },
        CancellationToken::new(),
    )
    .await?;

    let rows: u64 = report.tables.iter().map(|table| table.rows).sum();
    println!();
    for (name, value) in &report.counters {
        println!("sequence {name} continues after {value}");
    }
    println!(
        "{} tables and {rows} rows from migration {} reconciled",
        report.tables.len(),
        report.source_migration
    );
    println!(
        "copied in {:.1} s, verified in {:.1} s, {:.1} MiB, SQLite {}",
        report.copy_time.as_secs_f64(),
        report.verify_time.as_secs_f64(),
        report.file_bytes as f64 / (1024.0 * 1024.0),
        neondojo::sqlite_store::sqlite_version()
    );
    println!("{}", destination.display());
    Ok(())
}
