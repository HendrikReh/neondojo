//! The SQLite member of an Anki package. The legacy name in a newer
//! package can refer to a one-card compatibility notice.
use anyhow::{Context, Result, bail, ensure};
use prost::Message;
use rusqlite::Connection;
use std::io::{Read, Seek, Write};
use tempfile::NamedTempFile;
use zip::{ZipArchive, result::ZipError};

const MAX_METADATA: u64 = 4096;
pub(super) const MAX_DB_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Message)]
struct Metadata {
    #[prost(uint32, tag = "1")]
    version: u32,
}

pub(super) fn version<R: Read + Seek>(archive: &mut ZipArchive<R>) -> Result<u32> {
    let compressed = archive.index_for_name("collection.anki21b").is_some();
    let legacy_v2 = archive.index_for_name("collection.anki21").is_some();
    match archive.by_name("meta") {
        Ok(meta) => {
            let mut bytes = Vec::new();
            meta.take(MAX_METADATA + 1).read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 <= MAX_METADATA,
                "Package metadata is too large"
            );
            Ok(Metadata::decode(bytes.as_slice())
                .context("Invalid Anki package metadata")?
                .version)
        }
        Err(ZipError::FileNotFound) if compressed => {
            bail!("Compressed Anki package is missing metadata")
        }
        Err(ZipError::FileNotFound) => Ok(if legacy_v2 { 2 } else { 1 }),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn with_notes_table<R: Read + Seek, T>(
    package: R,
    read: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    with_notes_table_limit(package, MAX_DB_BYTES, read)
}

pub(super) fn with_notes_table_limit<R: Read + Seek, T>(
    package: R,
    limit: u64,
    read: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    let mut archive = ZipArchive::new(package)?;
    ensure!(archive.len() <= 20_000, "Too many package entries");
    let name = match version(&mut archive)? {
        1 => "collection.anki2",
        2 => "collection.anki21",
        3 => "collection.anki21b",
        version => bail!("Unsupported Anki package version {version}"),
    };
    let member = archive
        .by_name(name)
        .with_context(|| format!("Missing {name}"))?;
    ensure!(member.size() <= limit, "Collection is too large");
    let mut file = NamedTempFile::new()?;
    let mut input = member.take(limit + 1);
    let copied = if name == "collection.anki21b" {
        let mut decoder = zstd::stream::read::Decoder::new(&mut input)?;
        decoder.window_log_max(limit.ilog2())?;
        std::io::copy(&mut decoder.take(limit + 1), &mut file)?
    } else {
        std::io::copy(&mut input, &mut file)?
    };
    ensure!(
        input.limit() > 0 && copied <= limit,
        "Collection is too large"
    );
    file.flush()?;
    let db = crate::untrusted_sqlite::open(file.path())?;
    // Modern Anki stores the entire tag directory in a WITHOUT ROWID index with
    // this collation. SQLite requires it even for a sequential scan.
    db.create_collation("unicase", |a, b| {
        unicase::UniCase::new(a).cmp(&unicase::UniCase::new(b))
    })?;
    ensure!(
        crate::untrusted_sqlite::is_regular_table(&db, "notes")?,
        "Expected a standard notes table"
    );
    read(&db)
}

/// Source identity and text as stored in the package, before template rendering.
pub struct PackageNote<'a> {
    pub id: i64,
    pub guid: &'a str,
    pub model: i64,
    pub modified: i64,
    pub tags: &'a str,
    /// Field values in model order, separated by U+001F (including empty fields).
    pub fields: &'a str,
}

/// Stream notes from a bounded collection file without expanding all field
/// values or requiring an Anki interpreter.
pub fn visit_package_notes(
    path: &std::path::Path,
    mut visit: impl FnMut(PackageNote<'_>) -> Result<()>,
) -> Result<()> {
    let package = std::fs::File::open(path)?;
    ensure!(
        package.metadata()?.len() <= super::flashcards::MAX_UPLOAD as u64,
        "Package is too large"
    );
    with_notes_table(package, |db| {
        let mut stmt = db.prepare("SELECT id,guid,mid,mod,tags,flds FROM notes")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            visit(PackageNote {
                id: row.get(0)?,
                guid: row.get_ref(1)?.as_str()?,
                model: row.get(2)?,
                modified: row.get(3)?,
                tags: row.get_ref(4)?.as_str()?,
                fields: row.get_ref(5)?.as_str()?,
            })?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use zip::write::SimpleFileOptions;

    fn package(entries: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            archive
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data).unwrap();
        }
        archive.finish().unwrap()
    }

    #[test]
    fn version_marker_selects_the_database_and_rejects_unknown_versions() {
        let temp = NamedTempFile::new().unwrap();
        let db = Connection::open(temp.path()).unwrap();
        db.execute_batch("CREATE TABLE notes(guid TEXT); INSERT INTO notes VALUES('original')")
            .unwrap();
        drop(db);
        let db = std::fs::read(temp.path()).unwrap();
        let compressed = zstd::stream::encode_all(db.as_slice(), 1).unwrap();
        for archive in [
            package(&[("collection.anki2", &db)]),
            package(&[("collection.anki2", b"stub"), ("collection.anki21", &db)]),
            package(&[
                ("meta", &[8, 3]),
                ("collection.anki2", b"stub"),
                ("collection.anki21b", &compressed),
            ]),
        ] {
            let guid: String = with_notes_table(archive, |db| {
                Ok(db.query_row("SELECT guid FROM notes", [], |row| row.get(0))?)
            })
            .unwrap();
            assert_eq!(guid, "original");
        }
        for archive in [
            package(&[("meta", &[8, 4]), ("collection.anki2", &db)]),
            package(&[("meta", &[8, 3]), ("collection.anki2", &db)]),
            package(&[
                ("collection.anki21b", &compressed),
                ("collection.anki2", &db),
            ]),
        ] {
            assert!(with_notes_table(archive, |_| Ok(())).is_err());
        }
    }

    #[test]
    fn compressed_collection_obeys_decompressed_database_limit() {
        let compressed =
            zstd::stream::encode_all(std::io::repeat(0).take(MAX_DB_BYTES + 1), 1).unwrap();
        let archive = package(&[("meta", &[8, 3]), ("collection.anki21b", &compressed)]);
        assert_eq!(
            with_notes_table(archive, |_| Ok(()))
                .unwrap_err()
                .to_string(),
            "Collection is too large"
        );
    }
}
