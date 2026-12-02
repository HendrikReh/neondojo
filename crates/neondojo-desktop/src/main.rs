use tracing_subscriber::EnvFilter;

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "neondojo=info".into()),
        )
        .init();

    use neondojo_desktop::decision_review::{self, Storage};
    let mut args = std::env::args_os()
        .skip(1)
        .filter(|arg| !arg.to_string_lossy().starts_with("-psn_"));
    let storage = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("--sqlite-version") => {
            println!("{}", neondojo::decision_library::sqlite_version());
            return Ok(());
        }
        Some("--sqlite-library") => Some(Storage::Sqlite(
            args.next()
                .ok_or_else(|| anyhow::anyhow!("--sqlite-library requires a database path"))?
                .into(),
        )),
        Some("--postgres-review") => Some(Storage::Postgres),
        None if cfg!(feature = "standalone-sqlite") => {
            let directory = dirs::data_dir()
                .ok_or_else(|| anyhow::anyhow!("Application Support directory unavailable"))?
                .join("NeonDojo Standalone");
            std::fs::create_dir_all(&directory)?;
            Some(Storage::Sqlite(directory.join("library.sqlite3")))
        }
        Some(arg) if cfg!(feature = "standalone-sqlite") => {
            anyhow::bail!("Unknown standalone argument {arg}")
        }
        _ => None,
    };
    if let Some(storage) = storage {
        let source = args.next().map(Into::into);
        anyhow::ensure!(args.next().is_none(), "Expected at most one XG source path");
        decision_review::run(storage, source);
    } else {
        neondojo_desktop::run();
    }
    Ok(())
}
