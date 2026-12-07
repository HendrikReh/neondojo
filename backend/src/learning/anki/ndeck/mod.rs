//! Portable NeonDojo deck exchange on the embedded library.
mod archive;
mod merge;
mod tables;
#[cfg(test)]
mod tests;
use crate::{api::AppState, domain_error::DomainError, sqlite_store::Priority};
use std::path::{Path, PathBuf};
use uuid::Uuid;
pub(crate) async fn export(
    state: &AppState,
    id: Uuid,
    progress: bool,
    all_media: bool,
    path: &Path,
) -> Result<PathBuf, DomainError> {
    let library = state
        .library()
        .ok_or_else(|| DomainError::unavailable("Open a SQLite library to export a deck"))?;
    if path
        .extension()
        .and_then(|s| s.to_str())
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("ndeck"))
    {
        return Err(DomainError::invalid("Choose a .ndeck destination"));
    }
    let _permit = state
        .anki_limits
        .exports
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::too_many_requests("Deck exports are busy"))?;
    let data = library
        .read(move |db| archive::build(db, id, progress, all_media))
        .await
        .map_err(|e| DomainError::invalid(format!("Cannot export .ndeck: {e}")))?;
    crate::export_file::write(path, data, "NeonDojo deck").await?;
    Ok(path.to_owned())
}
pub(crate) async fn import(
    state: &AppState,
    path: &Path,
    progress: bool,
) -> Result<Uuid, DomainError> {
    let library = state
        .library()
        .ok_or_else(|| DomainError::unavailable("Open a SQLite library to import a deck"))?;
    let _permit = state
        .anki_limits
        .package_import
        .clone()
        .try_acquire_owned()
        .map_err(|_| DomainError::too_many_requests("A deck import is already running"))?;
    let path = path.to_owned();
    let pkg = tokio::task::spawn_blocking(move || archive::open(&path))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| DomainError::invalid(format!("Invalid .ndeck: {e}")))?;
    library
        .write_with(Priority::Background, move |tx| {
            merge::restore(tx, pkg, progress, tx.now().timestamp_micros())
        })
        .await
        .map_err(|e| DomainError::invalid(format!("Cannot merge .ndeck: {e}")))
}
