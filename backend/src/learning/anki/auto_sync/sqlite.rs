//! Automatic Anki sync on the SQLite library.
//!
//! The library has one writer, so a claim needs no `FOR UPDATE SKIP
//! LOCKED`: it picks the next due deck and marks it running inside one
//! write. A finished attempt fences on the claim's `running_until`, as on
//! PostgreSQL. Linked decks list by `nd_lower` of their names and then by
//! id; PostgreSQL's `lower` follows its collation.

use super::*;
use crate::sqlite_store::{
    Store,
    codec::{Id, Micros},
};
use rusqlite::{OptionalExtension, Row, params};

impl SyncOutcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Synced => "synced",
            Self::NoMatches => "no_matches",
            Self::Failed => "failed",
        }
    }

    fn parse(text: &str) -> rusqlite::Result<Self> {
        match text {
            "synced" => Ok(Self::Synced),
            "no_matches" => Ok(Self::NoMatches),
            "failed" => Ok(Self::Failed),
            _ => Err(rusqlite::Error::InvalidColumnType(
                0,
                text.into(),
                rusqlite::types::Type::Text,
            )),
        }
    }
}

impl SyncProblem {
    fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::InvalidDeck => "invalid_deck",
            Self::Conflict => "conflict",
            Self::Timeout => "timeout",
            Self::AnkiError => "anki_error",
            Self::InternalError => "internal_error",
        }
    }

    fn parse(text: &str) -> rusqlite::Result<Self> {
        match text {
            "unreachable" => Ok(Self::Unreachable),
            "invalid_deck" => Ok(Self::InvalidDeck),
            "conflict" => Ok(Self::Conflict),
            "timeout" => Ok(Self::Timeout),
            "anki_error" => Ok(Self::AnkiError),
            "internal_error" => Ok(Self::InternalError),
            _ => Err(rusqlite::Error::InvalidColumnType(
                0,
                text.into(),
                rusqlite::types::Type::Text,
            )),
        }
    }
}

fn outcome(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<SyncOutcome>> {
    row.get::<_, Option<String>>(index)?
        .as_deref()
        .map(SyncOutcome::parse)
        .transpose()
}

fn problem(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<SyncProblem>> {
    row.get::<_, Option<String>>(index)?
        .as_deref()
        .map(SyncProblem::parse)
        .transpose()
}

fn time(row: &Row<'_>, index: usize) -> rusqlite::Result<Option<DateTime<Utc>>> {
    Ok(row.get::<_, Option<Micros>>(index)?.map(|time| time.0))
}

/// The decks linked to Anki, before their status.
pub(super) async fn linked_decks(library: &Store) -> ApiResult<Vec<LinkedAnkiDeck>> {
    library
        .read(|db| {
            Ok(db
                .prepare(
                    "SELECT d.id, d.name, s.profile, s.last_synced_at, s.received_reviews,
                         s.sent_reviews, s.paused, s.collection_key, s.last_outcome,
                         s.last_problem,
                         (SELECT count(*) FROM anki_sync_history h
                          WHERE h.deck_id = s.deck_id AND h.outcome = 'failed'
                              AND h.resolved_at IS NULL)
                     FROM anki_auto_sync s JOIN decks d ON d.id = s.deck_id
                     ORDER BY nd_lower(d.name), d.id",
                )?
                .query_map([], |row| {
                    Ok(LinkedAnkiDeck {
                        deck_id: row.get::<_, Id>(0)?.0,
                        deck_name: row.get(1)?,
                        profile: row.get(2)?,
                        last_synced_at: time(row, 3)?,
                        received_reviews: row.get(4)?,
                        sent_reviews: row.get(5)?,
                        paused: row.get(6)?,
                        collection_key: row.get(7)?,
                        last_outcome: outcome(row, 8)?,
                        last_problem: problem(row, 9)?,
                        open_errors: row.get(10)?,
                        status: OverviewStatus::default(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// The latest `limit` attempts of the deck `id`; a deck that is not linked
/// is missing.
pub(super) async fn history(
    library: &Store,
    id: Uuid,
    limit: i64,
) -> ApiResult<Vec<AnkiSyncHistoryEntry>> {
    library
        .read(move |db| {
            let linked: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM anki_auto_sync WHERE deck_id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if !linked {
                return Err(ApiError::missing());
            }
            Ok(db
                .prepare(
                    "SELECT id, profile, finished_at, received_reviews, sent_reviews, outcome,
                         problem, error_detail, resolved_at
                     FROM anki_sync_history WHERE deck_id = ?1
                     ORDER BY finished_at DESC, id DESC LIMIT ?2",
                )?
                .query_map(params![Id(id), limit], |row| {
                    Ok(AnkiSyncHistoryEntry {
                        id: row.get::<_, Id>(0)?.0,
                        profile: row.get(1)?,
                        finished_at: row.get::<_, Micros>(2)?.0,
                        received_reviews: row.get(3)?,
                        sent_reviews: row.get(4)?,
                        outcome: SyncOutcome::parse(&row.get::<_, String>(5)?)?,
                        problem: problem(row, 6)?,
                        error_detail: row.get(7)?,
                        resolved_at: time(row, 8)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// The link of the deck `id`, empty while it has none, or `None` for a
/// missing deck.
pub(super) async fn settings(library: &Store, id: Uuid) -> ApiResult<Option<AutoSyncSettings>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT s.profile, s.last_synced_at, s.last_received_at, s.last_outcome
                     FROM decks d LEFT JOIN anki_auto_sync s ON s.deck_id = d.id
                     WHERE d.id = ?1",
                    [Id(id)],
                    |row| {
                        Ok(AutoSyncSettings {
                            profile: row.get(0)?,
                            last_synced_at: time(row, 1)?,
                            last_received_at: time(row, 2)?,
                            last_outcome: outcome(row, 3)?,
                        })
                    },
                )
                .optional()?)
        })
        .await
}

/// Link the deck `id` to the Anki collection `key` open in `profile`. A
/// link to another collection starts afresh; a link to the same one is
/// kept, and answers `None`.
pub(super) async fn link(
    library: &Store,
    id: Uuid,
    profile: String,
    key: String,
) -> ApiResult<Option<AutoSyncSettings>> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            Ok(tx
                .query_row(
                    "INSERT INTO anki_auto_sync (deck_id, link_id, profile, collection_key,
                         next_attempt_at)
                     SELECT id, ?2, ?3, ?4, ?5 FROM decks WHERE id = ?1
                     ON CONFLICT (deck_id) DO UPDATE SET
                         link_id = excluded.link_id, profile = excluded.profile,
                         collection_key = excluded.collection_key,
                         next_attempt_at = excluded.next_attempt_at, last_synced_at = NULL,
                         last_received_at = NULL, last_outcome = NULL, last_problem = NULL,
                         received_reviews = 0, sent_reviews = 0, paused = 0,
                         running_until = NULL
                     WHERE anki_auto_sync.collection_key <> excluded.collection_key
                     RETURNING profile, last_synced_at, last_received_at, last_outcome",
                    params![Id(id), Id(Uuid::new_v4()), profile, key, now],
                    |row| {
                        Ok(AutoSyncSettings {
                            profile: row.get(0)?,
                            last_synced_at: time(row, 1)?,
                            last_received_at: time(row, 2)?,
                            last_outcome: outcome(row, 3)?,
                        })
                    },
                )
                .optional()?)
        })
        .await
}

/// Remove the link of the deck `id`. Its history stays, unlisted.
pub(super) async fn unlink(library: &Store, id: Uuid) -> ApiResult<()> {
    library
        .write(move |tx| {
            tx.execute("DELETE FROM anki_auto_sync WHERE deck_id = ?1", [Id(id)])?;
            Ok(())
        })
        .await
}

/// [`set_paused`](super::set_paused) on the library.
pub(super) async fn set_paused(library: &Store, id: Uuid, paused: bool) -> ApiResult<()> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "UPDATE anki_auto_sync SET paused = ?2,
                     next_attempt_at = CASE WHEN paused AND NOT ?2 THEN ?3
                         ELSE next_attempt_at END
                 WHERE deck_id = ?1",
                params![Id(id), paused, Micros(tx.now())],
            )?;
            if changed == 0 {
                return Err(ApiError::missing());
            }
            Ok(())
        })
        .await
}

/// The Anki collection the deck `id` is linked to.
pub(super) async fn collection_key(library: &Store, id: Uuid) -> ApiResult<Option<String>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT collection_key FROM anki_auto_sync WHERE deck_id = ?1",
                    [Id(id)],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
}

/// Whether any deck is linked to Anki.
pub(super) async fn any_linked(library: &Store) -> ApiResult<bool> {
    library
        .read(|db| {
            Ok(
                db.query_row("SELECT EXISTS(SELECT 1 FROM anki_auto_sync)", [], |row| {
                    row.get(0)
                })?,
            )
        })
        .await
}

/// [`claim`](super::claim) on the library.
pub(super) async fn claim(
    library: &Store,
    key: String,
    requested: Option<Uuid>,
    retry: Retry,
) -> ApiResult<Option<ClaimedSync>> {
    let retry_of = match retry {
        Retry::Entry(id) => Some(id),
        _ => None,
    };
    let open_errors = matches!(retry, Retry::OpenErrors);
    library
        .write(move |tx| {
            let now = tx.now();
            Ok(tx
                .query_row(
                    "UPDATE anki_auto_sync SET running_until = ?2
                     WHERE deck_id = (
                         SELECT deck_id FROM anki_auto_sync s WHERE collection_key = ?1
                             AND (running_until IS NULL OR running_until <= ?6)
                             AND CASE WHEN ?3 IS NULL THEN NOT paused AND next_attempt_at <= ?6
                                      ELSE deck_id = ?3 END
                             AND ((?4 IS NULL AND NOT ?5) OR EXISTS (
                                 SELECT 1 FROM anki_sync_history h WHERE h.deck_id = s.deck_id
                                     AND (?5 OR h.id = ?4) AND h.outcome = 'failed'
                                     AND h.resolved_at IS NULL))
                         ORDER BY next_attempt_at, deck_id LIMIT 1)
                     RETURNING deck_id, link_id, running_until, received_reviews, sent_reviews",
                    params![
                        key,
                        Micros(now + chrono::Duration::seconds(CLAIM_SECONDS.into())),
                        requested.map(Id),
                        retry_of.map(Id),
                        open_errors,
                        Micros(now),
                    ],
                    |row| {
                        Ok(ClaimedSync {
                            deck_id: row.get::<_, Id>(0)?.0,
                            link_id: row.get::<_, Id>(1)?.0,
                            running_until: row.get::<_, Micros>(2)?.0,
                            received_reviews: row.get(3)?,
                            sent_reviews: row.get(4)?,
                            retry_of,
                            retry_open_errors: open_errors,
                        })
                    },
                )
                .optional()?)
        })
        .await
}

/// [`finish`](super::finish) on the library, with the `detail` of its
/// error. The history keeps the latest `limit` attempts.
pub(super) async fn finish(
    library: &Store,
    claimed: ClaimedSync,
    outcome: SyncOutcome,
    problem: Option<SyncProblem>,
    detail: Option<String>,
    limit: i64,
) -> ApiResult<SyncAttemptResult> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let totals: Option<(String, i64, i64)> = tx
                .query_row(
                    "UPDATE anki_auto_sync SET last_outcome = ?4,
                         last_synced_at = CASE WHEN ?4 = 'synced' THEN ?5 ELSE last_synced_at END,
                         next_attempt_at = ?6, last_problem = ?7, running_until = NULL
                     WHERE deck_id = ?1 AND link_id = ?2 AND running_until = ?3
                     RETURNING profile, received_reviews, sent_reviews",
                    params![
                        Id(claimed.deck_id),
                        Id(claimed.link_id),
                        Micros(claimed.running_until),
                        outcome.as_str(),
                        now,
                        Micros(now.0 + chrono::Duration::seconds(SYNC_INTERVAL_SECONDS.into())),
                        problem.map(SyncProblem::as_str),
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((profile, received, sent)) = totals else {
                return Err(conflict("The Anki link changed during synchronization"));
            };
            let received_reviews = received - claimed.received_reviews;
            let sent_reviews = sent - claimed.sent_reviews;
            tx.execute(
                "INSERT INTO anki_sync_history (id, deck_id, profile, finished_at,
                     received_reviews, sent_reviews, outcome, problem, error_detail)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    Id(Uuid::new_v4()),
                    Id(claimed.deck_id),
                    profile,
                    now,
                    received_reviews,
                    sent_reviews,
                    outcome.as_str(),
                    problem.map(SyncProblem::as_str),
                    detail,
                ],
            )?;
            if matches!(outcome, SyncOutcome::Synced)
                && (claimed.retry_open_errors || claimed.retry_of.is_some())
            {
                tx.execute(
                    "UPDATE anki_sync_history SET resolved_at = ?2
                     WHERE deck_id = ?1 AND outcome = 'failed' AND resolved_at IS NULL
                         AND (?3 OR id = ?4)",
                    params![
                        Id(claimed.deck_id),
                        now,
                        claimed.retry_open_errors,
                        claimed.retry_of.map(Id),
                    ],
                )?;
            }
            tx.execute(
                "DELETE FROM anki_sync_history WHERE id IN (
                     SELECT id FROM anki_sync_history WHERE deck_id = ?1
                     ORDER BY finished_at DESC, id DESC LIMIT -1 OFFSET ?2)",
                params![Id(claimed.deck_id), limit],
            )?;
            let open_errors = tx.query_row(
                "SELECT count(*) FROM anki_sync_history
                 WHERE deck_id = ?1 AND outcome = 'failed' AND resolved_at IS NULL",
                [Id(claimed.deck_id)],
                |row| row.get(0),
            )?;
            Ok(SyncAttemptResult {
                outcome,
                received_reviews,
                sent_reviews,
                open_errors,
                error_detail: detail,
            })
        })
        .await
}
