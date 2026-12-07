//! The study queue, the daily allowance of new cards, card previews,
//! reveals, first attempts and ratings on the SQLite library.
//!
//! A write holds the library's single write lock from `BEGIN IMMEDIATE`, so
//! PostgreSQL's card row locks have no counterpart. Due times are compared
//! with the time a read starts, as PostgreSQL's `now()` is its
//! transaction's start time.

use crate::{
    api::{ApiError, ApiResult},
    learning::{
        AttemptData, AttemptRow, AttemptedCard, CardAttemptRequest, CardRow, LearningSummary,
        NextCard, RevealedCard, ReviewCard, ReviewCounts, ReviewResult, StudyDeck,
        attempts::{attempted, revealed},
        conflict,
        daily::{NewCardAllowance, local_day_start},
        scheduler,
        search::sqlite::{answer, read_card},
        sqlite::{CARD, card_row},
    },
    practice::evaluation::{PracticeAnswer, PracticeEvaluation},
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
    },
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// [`allowance`](super::super::daily::allowance) on a library. A review's
/// Anki counterpart counts when its id, in milliseconds, is at most the
/// review's time.
fn allowance(db: &Connection) -> ApiResult<NewCardAllowance> {
    let (per_day, introduced_today) = db.query_row(
        "SELECT (SELECT new_cards_per_day FROM learning_preferences),
                (SELECT count(DISTINCT r.card_id) FROM card_reviews r
                 WHERE r.reviewed_at >= ?1
                   AND (NOT EXISTS (SELECT 1 FROM anki_imported_progress p WHERE p.card_id=r.card_id)
                        OR coalesce(r.result ->> '$.review_count', 1) = 1)
                   AND NOT EXISTS (SELECT 1 FROM card_reviews earlier
                                   WHERE earlier.card_id = r.card_id
                                     AND earlier.reviewed_at < ?1)
                   AND NOT EXISTS (SELECT 1 FROM anki_received_reviews a
                                   WHERE a.card_id = r.card_id
                                     AND a.review_id <= r.reviewed_at / 1000))",
        [Micros(local_day_start())],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(NewCardAllowance {
        per_day,
        introduced_today,
    })
}

/// [`read_preferences`](super::super::daily::read_preferences) on a library.
pub(in crate::learning) async fn new_cards_per_day(library: &Store) -> ApiResult<i32> {
    library
        .read(|db| {
            Ok(db.query_row(
                "SELECT new_cards_per_day FROM learning_preferences",
                [],
                |row| row.get(0),
            )?)
        })
        .await
}

/// [`write_preferences`](super::super::daily::write_preferences) on a
/// library.
pub(in crate::learning) async fn set_new_cards_per_day(
    library: &Store,
    value: i32,
) -> ApiResult<()> {
    library
        .write(move |tx| {
            tx.execute(
                "UPDATE learning_preferences SET new_cards_per_day = ?1, updated_at = ?2",
                params![value, Micros(tx.now())],
            )?;
            Ok(())
        })
        .await
}

/// [`summary`](super::super::queue::summary) on a library.
pub(in crate::learning) async fn summary(library: &Store) -> ApiResult<LearningSummary> {
    library
        .read(|db| {
            let allowance = allowance(db)?;
            let now = Micros(Utc::now());
            let (card_count, due_count, review_due_count, new_count, next_due_at, deck_id, deck_name) =
                db.query_row(
                    "WITH counts AS (
                         SELECT count(*) AS card_count,
                                count(*) FILTER (WHERE c.study_due_at <= ?1) AS due_count,
                                count(*) FILTER (WHERE c.study_due_at <= ?1
                                    AND NOT c.study_is_new) AS review_due_count,
                                count(*) FILTER (WHERE c.study_due_at <= ?1
                                    AND c.study_is_new) AS new_count,
                                min(c.study_due_at) FILTER (WHERE c.study_due_at > ?1) AS next_due_at
                         FROM study_card_availability c
                         WHERE EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id = c.id)
                     ), oldest AS (
                         SELECT c.id FROM study_card_availability c
                         WHERE c.due_at <= ?1 AND c.study_due_at <= ?1
                           AND (NOT c.study_is_new OR ?2)
                           AND EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id = c.id)
                         ORDER BY c.study_is_new, c.due_at, c.id LIMIT 1
                     ), next_deck AS (
                         SELECT d.id, d.name FROM oldest
                         JOIN deck_cards dc ON dc.card_id = oldest.id
                         JOIN decks d ON d.id = dc.deck_id
                         ORDER BY d.created_at, d.id LIMIT 1
                     )
                     SELECT counts.*, next_deck.id, next_deck.name
                     FROM counts LEFT JOIN next_deck ON true",
                    params![now, allowance.remaining() > 0],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, i64>(2)?,
                            row.get::<_, i64>(3)?,
                            row.get::<_, Option<Micros>>(4)?,
                            row.get::<_, Option<Id>>(5)?,
                            row.get::<_, Option<String>>(6)?,
                        ))
                    },
                )?;
            let new_available_today = new_count.min(allowance.remaining());
            Ok(LearningSummary {
                card_count,
                due_count,
                review_due_count,
                new_count,
                new_cards_per_day: allowance.per_day,
                new_available_today,
                today_count: review_due_count + new_available_today,
                next_due_at: next_due_at.map(|time| time.0),
                next_deck: deck_id
                    .zip(deck_name)
                    .map(|(id, name)| StudyDeck { id: id.0, name }),
            })
        })
        .await
}

/// The saved first attempt of the card `card`'s version.
fn active_attempt(db: &Connection, card: &CardRow) -> ApiResult<Option<AttemptRow>> {
    Ok(db
        .query_row(
            "SELECT id, attempt_request_id, attempt_input, attempt_result FROM review_sessions
             WHERE card_id = ?1 AND card_version = ?2 AND attempt_request_id IS NOT NULL",
            params![Id(card.id), card.version],
            |row| {
                Ok(AttemptRow {
                    session_id: row.get::<_, Id>(0)?.0,
                    request_id: row.get::<_, Id>(1)?.0,
                    submitted: row.get::<_, Json<PracticeAnswer>>(2)?.0,
                    evaluation: row.get::<_, Json<PracticeEvaluation>>(3)?.0,
                })
            },
        )
        .optional()?)
}

/// [`next`](super::super::queue::next) on a library.
pub(in crate::learning) async fn next(library: &Store, id: Uuid) -> ApiResult<NextCard> {
    library
        .read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM decks WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(ApiError::missing());
            }
            let allowance = allowance(db)?;
            let now = Micros(Utc::now());
            let (total, due, new): (i64, i64, i64) = db.query_row(
                "SELECT count(*),
                        count(*) FILTER (WHERE c.study_due_at <= ?2
                            AND NOT c.study_is_new),
                        count(*) FILTER (WHERE c.study_due_at <= ?2
                            AND c.study_is_new)
                 FROM study_card_availability c JOIN deck_cards dc ON dc.card_id = c.id
                 WHERE dc.deck_id = ?1",
                params![Id(id), now],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            // Due reviews come first. A new card needs today's allowance,
            // unless its answer has already been checked.
            let row = db
                .query_row(
                    &format!(
                        "SELECT {CARD} FROM study_card_availability c JOIN deck_cards dc ON dc.card_id = c.id
                         WHERE dc.deck_id = ?1 AND c.due_at <= ?2 AND c.study_due_at <= ?2
                           AND (NOT c.study_is_new OR ?3
                                OR EXISTS (SELECT 1 FROM review_sessions s
                                           WHERE s.card_id = c.id AND s.card_version = c.version
                                             AND s.attempt_request_id IS NOT NULL))
                         ORDER BY c.study_is_new, c.due_at, c.id
                         LIMIT 1"
                    ),
                    params![Id(id), now, allowance.remaining() > 0],
                    card_row,
                )
                .optional()?;
            let (card, active_attempt) = match row {
                Some(row) => {
                    let attempt = match active_attempt(db, &row)? {
                        Some(attempt) => {
                            Some(attempted(&row, answer(db, &row)?, attempt.into_data())?)
                        }
                        None => None,
                    };
                    (Some(row.question()), attempt)
                }
                None => (None, None),
            };
            Ok(NextCard {
                card,
                counts: ReviewCounts {
                    total,
                    due,
                    new,
                    new_available: new.min(allowance.remaining()),
                },
                active_attempt,
            })
        })
        .await
}

/// Refuse a card whose match is in a running competition: the
/// [`require_review_available`](crate::play::require_review_available) of
/// a card on a library.
fn require_review_available(db: &Connection, card: &CardRow) -> ApiResult<()> {
    if let Some(content) = card.decision()
        && crate::play::review_blocked(db, content.source.match_id)?
    {
        return Err(ApiError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

/// [`preview`](super::super::exercises::preview) on a library.
pub(in crate::learning) async fn preview(
    library: &Store,
    id: Uuid,
) -> ApiResult<crate::learning::CardAnswer> {
    library
        .read(move |db| {
            let row = read_card(db, id)?.ok_or_else(ApiError::missing)?;
            require_review_available(db, &row)?;
            answer(db, &row)
        })
        .await
}

/// A day after `now`, when a review session expires.
fn expiry(now: DateTime<Utc>) -> Micros {
    Micros(now + chrono::Duration::days(1))
}

/// [`reveal_card`](super::reveal_card) on a library.
pub(in crate::learning) async fn reveal(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> ApiResult<RevealedCard> {
    library
        .write(move |tx| {
            let row = read_card(tx, id)?.ok_or_else(ApiError::missing)?;
            if row.version != expected_version {
                return Err(conflict("Card changed; reload it before revealing"));
            }
            let now = tx.now();
            if let Some(attempt) = active_attempt(tx, &row)? {
                return revealed(&row, answer(tx, &row)?, attempt.session_id, now);
            }
            let session_id = Uuid::new_v4();
            let card = revealed(&row, answer(tx, &row)?, session_id, now)?;
            tx.execute(
                "INSERT INTO review_sessions (id, card_id, card_version, expires_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![Id(session_id), Id(id), row.version, expiry(now)],
            )?;
            Ok(card)
        })
        .await
}

/// [`rate_card`](super::rate_card) on a library.
pub(in crate::learning) async fn rate(
    library: &Store,
    id: Uuid,
    body: ReviewCard,
) -> ApiResult<ReviewResult> {
    library
        .write(move |tx| {
            let row = read_card(tx, id)?.ok_or_else(ApiError::missing)?;
            let previous = tx
                .query_row(
                    "SELECT session_id, rating, result FROM card_reviews
                     WHERE card_id = ?1 AND request_id = ?2",
                    params![Id(id), Id(body.request_id)],
                    |row| {
                        Ok((
                            row.get::<_, Id>(0)?.0,
                            row.get::<_, String>(1)?,
                            row.get::<_, Json<ReviewResult>>(2)?.0,
                        ))
                    },
                )
                .optional()?;
            if let Some((session, rating, result)) = previous {
                if session != body.session_id || rating != body.rating.as_str() {
                    return Err(conflict(
                        "request_id was already used for a different review",
                    ));
                }
                return Ok(result);
            }
            let session = tx
                .query_row(
                    "SELECT card_version, expires_at, attempt_request_id IS NOT NULL
                     FROM review_sessions WHERE id = ?1 AND card_id = ?2",
                    params![Id(body.session_id), Id(id)],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, Micros>(1)?.0,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()?;
            let (version, expires, is_attempt) =
                session.ok_or_else(|| conflict("Reveal this card before rating"))?;
            let now = tx.now();
            if version != row.version || (!is_attempt && expires < now) {
                return Err(conflict(
                    "Review session is stale; reload and reveal the card",
                ));
            }
            if !is_attempt && active_attempt(tx, &row)?.is_some() {
                return Err(conflict("Rate the saved first attempt for this card"));
            }
            let mut result = scheduler::rate(&row, body.rating, now)?;
            tx.execute(
                "UPDATE learning_cards SET stability = ?2, difficulty = ?3, last_review = ?4,
                     due_at = ?5, version = ?6, review_count = ?7, updated_at = ?4
                 WHERE id = ?1",
                params![
                    Id(id),
                    result.stability,
                    result.difficulty,
                    Micros(now),
                    Micros(result.due_at),
                    result.version,
                    result.review_count,
                ],
            )?;
            result.review_count += row.anki_review_count;
            tx.execute(
                "INSERT INTO card_reviews (card_id, request_id, session_id, rating, result, reviewed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    Id(id),
                    Id(body.request_id),
                    Id(body.session_id),
                    body.rating.as_str(),
                    Json(&result),
                    Micros(now),
                ],
            )?;
            Ok(result)
        })
        .await
}

/// The card `id` at `expected_version`.
pub(in crate::learning) fn attempt_card(
    db: &Connection,
    id: Uuid,
    expected_version: i64,
) -> ApiResult<CardRow> {
    let row = read_card(db, id)?.ok_or_else(ApiError::missing)?;
    if row.version != expected_version {
        return Err(conflict("Card changed; reload it before answering"));
    }
    Ok(row)
}

/// What a first attempt needs before its answer is evaluated.
pub(in crate::learning) enum AttemptStart {
    /// The card's version already has this attempt.
    Done(Box<AttemptedCard>),
    /// The card to evaluate the answer for.
    Evaluate(Box<CardRow>),
}

/// The checks of [`submit_card_attempt`](super::super::submit_card_attempt)
/// before its evaluation, on a library.
pub(in crate::learning) async fn start_attempt(
    library: &Store,
    id: Uuid,
    body: CardAttemptRequest,
) -> ApiResult<AttemptStart> {
    library
        .read(move |db| {
            let row = attempt_card(db, id, body.expected_version)?;
            if let Some(previous) = active_attempt(db, &row)? {
                previous.confirm_request(&body)?;
                let answer = answer(db, &row)?;
                return Ok(AttemptStart::Done(Box::new(attempted(
                    &row,
                    answer,
                    previous.into_data(),
                )?)));
            }
            if row.decision().is_none() {
                return Err(ApiError::invalid("Reveal the Anki card before rating"));
            }
            require_review_available(db, &row)?;
            Ok(AttemptStart::Evaluate(Box::new(row)))
        })
        .await
}

/// The write of [`submit_card_attempt`](super::super::submit_card_attempt)
/// after its evaluation, on a library: the attempt is saved unless the
/// card's version already has one.
pub(in crate::learning) async fn finish_attempt(
    library: &Store,
    id: Uuid,
    body: CardAttemptRequest,
    evaluation: PracticeEvaluation,
) -> ApiResult<AttemptedCard> {
    library
        .write(move |tx| {
            let row = attempt_card(tx, id, body.expected_version)?;
            let attempt = if let Some(previous) = active_attempt(tx, &row)? {
                previous.confirm_request(&body)?;
                previous.into_data()
            } else {
                require_review_available(tx, &row)?;
                let session_id = Uuid::new_v4();
                tx.execute(
                    "INSERT INTO review_sessions (id, card_id, card_version, expires_at,
                         attempt_request_id, attempt_input, attempt_result)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        Id(session_id),
                        Id(id),
                        row.version,
                        expiry(tx.now()),
                        Id(body.request_id),
                        Json(&body.answer),
                        Json(&evaluation),
                    ],
                )?;
                AttemptData {
                    session_id,
                    submitted: body.answer,
                    evaluation,
                }
            };
            let answer = answer(tx, &row)?;
            attempted(&row, answer, attempt)
        })
        .await
}
