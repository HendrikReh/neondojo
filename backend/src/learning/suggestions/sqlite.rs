//! The reads of card suggestions on the SQLite library. The decisions come
//! from the recurring mistakes' loaders, which read a library too.

use super::MatchScope;
use crate::domain_error::{DomainError, DomainResult};
use crate::sqlite_store::{
    Store,
    codec::{Id, Json},
};
use rusqlite::{OptionalExtension, params};
use std::collections::HashMap;
use uuid::Uuid;

/// [`match_scope`](super::match_scope) on a library.
pub(super) async fn match_scope(library: &Store, id: Uuid) -> DomainResult<MatchScope> {
    library
        .read(move |db| {
            db.query_row(
                "SELECT database_id, white, black FROM matches WHERE id = ?1 AND NOT collection_only",
                [Id(id)],
                |row| {
                    Ok(MatchScope {
                        database_id: row.get::<_, Id>(0)?.0,
                        white: row.get(1)?,
                        black: row.get(2)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(DomainError::missing)
        })
        .await
}

/// [`existing`](super::existing) on a library.
pub(super) async fn existing(
    library: &Store,
    deck_id: Uuid,
    signatures: Vec<String>,
) -> DomainResult<HashMap<String, (Uuid, bool)>> {
    library
        .read(move |db| {
            Ok(db
                .prepare(
                    "SELECT c.signature, c.id, dc.card_id IS NOT NULL FROM learning_cards c
                     LEFT JOIN deck_cards dc ON dc.card_id = c.id AND dc.deck_id = ?1
                     WHERE c.signature IN (SELECT value FROM json_each(?2))",
                )?
                .query_map(params![Id(deck_id), Json(&signatures)], |row| {
                    Ok((row.get(0)?, (row.get::<_, Id>(1)?.0, row.get(2)?)))
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}
