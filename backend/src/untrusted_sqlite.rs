//! Reading SQLite files that NeonDojo did not write (Anki collections,
//! BackgammonDB opening books). Their schema is attacker-controlled: a view,
//! trigger or virtual table can stand in for an expected table and run SQL
//! functions while NeonDojo reads it.
use rusqlite::{Connection, OpenFlags, config::DbConfig};
use std::{
    fs::OpenOptions,
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{self, Path},
};

const READ_ONLY: OpenFlags =
    OpenFlags::SQLITE_OPEN_READ_ONLY.union(OpenFlags::SQLITE_OPEN_NO_MUTEX);

/// Opens a detached SQLite image. Immutable mode keeps SQLite from accessing
/// journal or WAL sidecars in the source directory.
pub(crate) fn open(path: impl AsRef<Path>) -> rusqlite::Result<Connection> {
    let path = path.as_ref();
    let absolute = path::absolute(path).map_err(|_| rusqlite::Error::InvalidPath(path.into()))?;
    let bytes = absolute.as_os_str().as_encoded_bytes();
    if bytes.contains(&0) {
        return Err(rusqlite::Error::InvalidPath(path.into()));
    }
    let mut uri = String::from("file://");
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &byte in bytes {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push('%');
            uri.push(char::from(HEX[usize::from(byte >> 4)]));
            uri.push(char::from(HEX[usize::from(byte & 15)]));
        }
    }
    uri.push_str("?immutable=1");
    open_hardened(Path::new(&uri), READ_ONLY | OpenFlags::SQLITE_OPEN_URI)
}

/// Reads committed WAL frames from an app-owned library or a private copy.
/// SQLite may create sidecars next to this path.
pub(crate) fn open_with_wal(path: &Path) -> rusqlite::Result<Connection> {
    // The bundled SQLite build enables URI parsing for a leading "file:".
    let path = path::absolute(path).map_err(|_| rusqlite::Error::InvalidPath(path.into()))?;
    open_hardened(&path, READ_ONLY)
}

/// Immutable connections report DELETE mode even for a WAL image, so check the
/// on-disk read and write versions when requiring a self-contained backup.
pub(crate) fn has_rollback_header(path: &Path) -> io::Result<bool> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let mut header = [0; 20];
    if file.metadata()?.is_file() {
        file.read_exact(&mut header)?;
    }
    if &header[..16] != b"SQLite format 3\0" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid SQLite header",
        ));
    }
    Ok(header[18..] == [1, 1])
}

fn open_hardened(path: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    let connection = Connection::open_with_flags(path, flags)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    Ok(connection)
}

/// Whether `name` is an ordinary table, not a view or a virtual table.
pub(crate) fn is_regular_table(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
    connection.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1 \
         AND upper(sql) NOT LIKE '%VIRTUAL%')",
        [name],
        |row| row.get(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_open_reads_a_checkpointed_image_without_creating_sidecars() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("A ?100% #ö.sqlite");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "PRAGMA journal_mode=WAL; CREATE TABLE items(value);
                 INSERT INTO items VALUES (42); PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        assert!(!has_rollback_header(&path).unwrap());
        let db = open(&path).unwrap();
        assert_eq!(
            db.query_row("SELECT value FROM items", [], |row| row.get::<_, i32>(0))
                .unwrap(),
            42
        );
        assert!(
            !db.db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA)
                .unwrap()
        );
        assert!(db.db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE).unwrap());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn only_ordinary_tables_are_regular() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.sqlite");
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE plain(a); CREATE TABLE keyed(k PRIMARY KEY) WITHOUT ROWID;
                 CREATE VIEW shown AS SELECT 1; CREATE VIRTUAL TABLE listed USING fts5(a);",
            )
            .unwrap();
        let connection = open(&path).unwrap();
        assert!(is_regular_table(&connection, "plain").unwrap());
        assert!(is_regular_table(&connection, "keyed").unwrap());
        assert!(!is_regular_table(&connection, "shown").unwrap());
        assert!(!is_regular_table(&connection, "listed").unwrap());
        assert!(!is_regular_table(&connection, "missing").unwrap());
        assert!(
            connection.execute_batch("CREATE TABLE written(a)").is_err(),
            "read-only"
        );
    }
}
