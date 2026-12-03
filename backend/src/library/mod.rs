//! The main NeonDojo library file.
//!
//! [`SCHEMA`] is the SQLite form of the PostgreSQL schema: one table per
//! PostgreSQL table, in the encodings of [`crate::sqlite_store::codec`].
//! [`transfer`] carries an existing PostgreSQL library over into a new file.
//! The backend areas move onto this schema one by one; see
//! `docs/superpowers/plans/2026-12-03-sqlite-main-port.md`.

pub mod functions;
pub mod transfer;

#[cfg(test)]
mod tests;

use crate::sqlite_store::{Schema, Store};
use anyhow::Result;
use chrono::Utc;
use rusqlite::Transaction;
use std::path::PathBuf;

/// `NDJ2`. The Standalone library uses `NDJ1`, so neither app opens the
/// other's file by mistake.
pub const APPLICATION_ID: i32 = 0x4e44_4a32;

pub static SCHEMA: Schema = Schema {
    application_id: APPLICATION_ID,
    steps: &[version_1],
    functions: functions::register,
};

/// Rows every library starts with: the built-in match collections, the
/// study preferences and the NeonGammon installation slot. `?1` is now.
const SEED: [&str; 2] = [
    "INSERT INTO databases
         (id, name, description, version, is_default, collection_only, created_at, updated_at)
     VALUES
         (x'00000000000000000000000000000001', 'My matches', '', 2, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000002', 'Saved positions',
          'Internal storage for independent saved occurrences', 1, 0, 1, ?1, ?1),
         (x'00000000000000000000000000000003', 'Bot Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000004', 'Paused Matches', '', 1, 0, 0, ?1, ?1),
         (x'00000000000000000000000000000005', 'Engine Duels', '', 1, 0, 0, ?1, ?1),
         (x'81a18d0f38c14db881c0a743adbc4480', 'Unsorted',
          'Matches ohne konkrete Zuordnung', 3, 1, 0, ?1, ?1)",
    "INSERT INTO learning_preferences (id, updated_at) VALUES (1, ?1)",
];

fn version_1(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("schema_v1.sql"))?;
    let now = Utc::now().timestamp_micros();
    for statement in SEED {
        tx.execute(statement, [now])?;
    }
    tx.execute(
        "INSERT INTO engine_installations (engine_id) VALUES ('bgsage')",
        [],
    )?;
    Ok(())
}

/// Open the library at `path`, creating it when the file does not exist.
pub async fn open(path: PathBuf) -> Result<Store> {
    Store::open(path, &SCHEMA).await
}
