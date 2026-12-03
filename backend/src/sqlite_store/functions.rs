//! SQL functions the library schema relies on.
//!
//! The PostgreSQL schema used `lower()` and PL/pgSQL functions in indexes,
//! generated columns and triggers. SQLite's `lower()` folds ASCII only, so the
//! library registers its own deterministic functions on every connection and
//! the schema refers to those. A function listed here is part of the file
//! format: once a released schema version uses it, its results must not change.

use rusqlite::{Connection, functions::FunctionFlags};

/// Deterministic, and safe to call from the schema with `trusted_schema=OFF`.
pub(crate) const SCHEMA_FUNCTION: FunctionFlags = FunctionFlags::SQLITE_UTF8
    .union(FunctionFlags::SQLITE_DETERMINISTIC)
    .union(FunctionFlags::SQLITE_INNOCUOUS);

/// Unicode lowercase used for case-insensitive names, search keys and unique
/// indexes: `Müller` and `MÜLLER` share one key.
pub fn fold(text: &str) -> String {
    text.to_lowercase()
}

/// Register every schema function on `db`.
pub fn register(db: &Connection) -> rusqlite::Result<()> {
    // nd_lower(text) -> text; NULL stays NULL.
    db.create_scalar_function("nd_lower", 1, SCHEMA_FUNCTION, |context| {
        Ok(context.get::<Option<String>>(0)?.map(|text| fold(&text)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nd_lower_folds_unicode_and_keeps_like_wildcards_literal() {
        let db = Connection::open_in_memory().unwrap();
        register(&db).unwrap();
        let lower = |text: Option<&str>| -> Option<String> {
            db.query_row("SELECT nd_lower(?1)", [text], |row| row.get(0))
                .unwrap()
        };
        for (input, expected) in [
            ("Müller", "müller"),
            ("MÜLLER", "müller"),
            ("Über", "über"),
            ("Straße", "straße"),
            ("ÉMILE Zoë", "émile zoë"),
            ("50%_\\ done", "50%_\\ done"),
            ("", ""),
        ] {
            assert_eq!(lower(Some(input)).as_deref(), Some(expected), "{input}");
        }
        assert_eq!(lower(None), None);
        // Built-in lower() is the reason this function exists.
        let builtin: String = db
            .query_row("SELECT lower('MÜLLER')", [], |row| row.get(0))
            .unwrap();
        assert_eq!(builtin, "mÜller");
    }
}
