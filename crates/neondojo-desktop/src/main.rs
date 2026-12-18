fn main() -> anyhow::Result<()> {
    neondojo_desktop::diagnostics::init_desktop_logging("neondojo=info");

    let mut args = std::env::args_os()
        .skip(1)
        .filter(|arg| !arg.to_string_lossy().starts_with("-psn_"));
    match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("--library-schema") => {
            println!("{}", neondojo::library::Library::schema_version());
            return Ok(());
        }
        Some("--sqlite-version") => {
            println!("{}", neondojo::sqlite_store::sqlite_version());
            return Ok(());
        }
        Some("--main-library") => {
            let library: std::path::PathBuf = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("--main-library requires a library path"))?
                .into();
            anyhow::ensure!(args.next().is_none(), "Expected one library path");
            neondojo::sqlite_store::ensure_supported_sqlite()?;
            neondojo_desktop::app_context::open_main_library(library);
        }
        None => {}
        Some(arg) => anyhow::bail!("Unknown argument {arg}"),
    }
    neondojo_desktop::run();
    Ok(())
}
