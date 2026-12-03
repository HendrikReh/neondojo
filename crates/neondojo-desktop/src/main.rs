fn main() -> anyhow::Result<()> {
    neondojo_desktop::diagnostics::init_desktop_logging("neondojo=info");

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
        Some("--main-library") if !cfg!(feature = "standalone-sqlite") => {
            // The main app on a SQLite library, for the areas already ported.
            let library: std::path::PathBuf = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("--main-library requires a library path"))?
                .into();
            anyhow::ensure!(args.next().is_none(), "Expected one library path");
            neondojo::sqlite_store::ensure_supported_sqlite()?;
            neondojo_desktop::app_context::open_main_library(library);
            None
        }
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
