use anyhow::Context;
use neondojo::{learning::anki_flashcards::import_rendered_into_library, library::Library};
use std::path::{Path, PathBuf};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let path = std::env::var_os("NEONDOJO_MAIN_LIBRARY")
        .context("Set NEONDOJO_MAIN_LIBRARY to the existing SQLite library")?;
    neondojo::sqlite_store::ensure_supported_sqlite()?;
    let library = Library::open_existing(PathBuf::from(path)).await?;
    for directory in std::env::args_os().skip(1) {
        for (name, count) in
            import_rendered_into_library(library.store(), Path::new(&directory)).await?
        {
            println!("{count}\t{name}");
        }
    }
    library.close().await
}
