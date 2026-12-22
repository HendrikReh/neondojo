//! The score variant profiles of cube cards on the SQLite library. A
//! profile keeps the card's version and the engine snapshot its answers are
//! evaluated with, for a day.

use crate::domain_error::{DomainError, DomainResult};
use crate::{
    learning::reviews::sqlite::attempt_card,
    settings::EngineSnapshot,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
};
use rusqlite::{OptionalExtension, params};
use uuid::Uuid;

/// Save the profile `id` of the card `card` at `version`, after removing
/// expired profiles.
pub(super) async fn save_profile(
    library: &Store,
    id: Uuid,
    card: Uuid,
    version: i64,
    plies: i32,
    engine: EngineSnapshot,
) -> DomainResult<()> {
    library
        .write(move |tx| {
            let now = tx.now();
            tx.execute(
                "DELETE FROM score_practice_profiles WHERE expires_at <= ?1",
                [Micros(now)],
            )?;
            attempt_card(tx, card, version)?;
            tx.execute(
                "INSERT INTO score_practice_profiles (id, card_id, card_version, plies, engine, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Id(id),
                    Id(card),
                    version,
                    plies,
                    Json(&engine),
                    Micros(now + chrono::Duration::days(1)),
                ],
            )?;
            Ok(())
        })
        .await
}

/// The card version, plies and engine of the unexpired profile `id` of the
/// card `card`.
pub(super) async fn profile(
    library: &Store,
    id: Uuid,
    card: Uuid,
) -> DomainResult<(i64, i32, EngineSnapshot)> {
    library
        .read(move |db| {
            db.query_row(
                "SELECT card_version, plies, engine FROM score_practice_profiles
                 WHERE id = ?1 AND card_id = ?2 AND expires_at > ?3",
                params![Id(id), Id(card), Micros(chrono::Utc::now())],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get::<_, Json<EngineSnapshot>>(2)?.0,
                    ))
                },
            )
            .optional()?
            .ok_or_else(DomainError::missing)
        })
        .await
}
