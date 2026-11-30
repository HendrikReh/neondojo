//! Publish completed local exports without exposing partial or private contents.
use crate::domain_error::DomainError;
use std::{fs, io, path::Path};
use tempfile::NamedTempFile;

pub(crate) async fn write(
    target: &Path,
    source: impl io::Read + Send + 'static,
    description: &'static str,
) -> Result<(), DomainError> {
    let target = target.to_owned();
    tokio::task::spawn_blocking(move || replace(&target, source))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|err| DomainError::invalid(format!("Cannot write {description}: {err}")))
}

fn replace(target: &Path, mut source: impl io::Read) -> io::Result<()> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // NamedTempFile creates the sibling exclusively with owner-only permissions
    // and owns cleanup even when reading, writing, syncing or renaming fails.
    let mut temp = NamedTempFile::new_in(parent)?;
    match fs::metadata(target) {
        Ok(metadata) => {
            let permissions = metadata.permissions();
            if permissions.readonly() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "destination is read-only",
                ));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = temp.as_file().metadata()?.permissions().mode() & permissions.mode();
                temp.as_file()
                    .set_permissions(fs::Permissions::from_mode(mode & 0o600))?;
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    io::copy(&mut source, &mut temp)?;
    temp.as_file().sync_all()?;
    temp.persist(target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[cfg(unix)]
    #[test]
    fn exports_are_private_from_creation_through_replacement() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export");
        let mode = || fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        for existing in [None, Some(0o600), Some(0o644), Some(0o200)] {
            if let Some(mode) = existing {
                fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();
            }
            replace(&target, &b"private"[..]).unwrap();
            assert_eq!(mode(), existing.unwrap_or(0o600) & 0o600);
            fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(fs::read(&target).unwrap(), b"private");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
        fs::set_permissions(&target, fs::Permissions::from_mode(0o400)).unwrap();
        assert_eq!(
            replace(&target, &b"new"[..]).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(mode(), 0o400);
        assert_eq!(fs::read(&target).unwrap(), b"private");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn incomplete_export_leaves_previous_file_intact_and_reports_invalid_path() {
        struct FailedRead(std::path::PathBuf);
        impl Read for FailedRead {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                let entries = fs::read_dir(&self.0)?.collect::<io::Result<Vec<_>>>()?;
                assert_eq!(entries.len(), 2);
                let temp = entries
                    .iter()
                    .find(|entry| entry.file_name() != "export")
                    .unwrap();
                assert!(temp.file_type()?.is_file());
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    assert_eq!(temp.metadata()?.permissions().mode() & 0o077, 0);
                }
                Err(io::Error::other("failed to finish export"))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export");
        fs::write(&target, b"previous export").unwrap();
        let source = b"incomplete export"
            .as_slice()
            .chain(FailedRead(dir.path().to_owned()));
        let err = write(&target, source, "backup file").await.unwrap_err();
        assert_eq!(
            err.kind,
            crate::domain_error::ErrorKind::UnprocessableEntity
        );
        assert_eq!(fs::read(&target).unwrap(), b"previous export");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let result = write(
            &dir.path().join("missing/export"),
            io::empty(),
            "Anki package",
        )
        .await;
        assert_eq!(
            result.unwrap_err().kind,
            crate::domain_error::ErrorKind::UnprocessableEntity
        );
    }
}
