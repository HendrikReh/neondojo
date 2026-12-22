//! The study queue, the daily allowance of new cards, card previews,
//! reveals, first attempts and ratings on the SQLite library.
//!
//! A write holds the library's single write lock from `BEGIN IMMEDIATE`, so
//! PostgreSQL's card row locks have no counterpart. Due times are compared
//! with the time a read starts, as PostgreSQL's `now()` is its
//! transaction's start time.

use crate::domain_error::{DomainError, DomainResult};
use crate::{
    learning::{
        AttemptData, AttemptRow, AttemptedCard, CardAttemptRequest, CardRow, Deck, LearningSummary,
        NextCard, RevealedCard, ReviewActivity, ReviewCard, ReviewCounts, ReviewResult, StudyDeck,
        conflict,
        daily::{NewCardAllowance, local_day_start},
        scheduler,
        search::sqlite::{answer, read_card},
    },
    practice::evaluation::{PracticeAnswer, PracticeEvaluation},
    sqlite_store::{
        Store,
        codec::{Id, Ids, Json, Micros},
    },
};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// Count an Anki review when its ID, expressed in milliseconds, is at or before the review
/// time.
pub(in crate::learning) fn allowance(db: &Connection) -> DomainResult<NewCardAllowance> {
    let (per_day, introduced_today) = db.query_row(
        include_str!("daily_allowance.sql"),
        [Micros(local_day_start())],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(NewCardAllowance {
        per_day,
        introduced_today,
    })
}

/// [`read_preferences`](super::super::daily::read_preferences) on a library.
pub(in crate::learning) async fn new_cards_per_day(library: &Store) -> DomainResult<i32> {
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
) -> DomainResult<()> {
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

pub(in crate::learning) struct Queue {
    pub(in crate::learning) total: i64,
    pub(in crate::learning) raw_due: i64,
    pub(in crate::learning) reviews: i64,
    pub(in crate::learning) new: i64,
    pub(in crate::learning) new_available: i64,
    pub(in crate::learning) next_due: Option<Micros>,
    pub(in crate::learning) first: Option<Id>,
}

// Keep each member's effective due time for the total and next due date.
// Only due members need Anki scheduling details and a position in the queue.
const PRESET_QUEUE_SQL: &str = concat!(
    include_str!("queue_members.sql"),
    ", scope AS MATERIALIZED (
        SELECT ?1 AS deck_id,c.id,c.version,c.study_due_at,c.study_is_new,c.review_count
        FROM members m JOIN study_card_availability c ON c.id=m.card_id
",
    include_str!("preset_cards.sql"),
    "), overview_reviews AS (
        SELECT d.name AS home_name,count(*) AS waiting FROM cards c
",
    include_str!("preset_eligibility.sql"),
    include_str!("preset_queue.sql")
);

// A native queue has one daily allowance and no home-specific ordering.
// The first new card is eligible whenever the allowance is positive. With
// zero remaining, only a selected deck can resume a checked answer.
const NATIVE_QUEUE_SQL: &str = concat!(
    include_str!("queue_members.sql"),
    ", cards AS MATERIALIZED (
        SELECT c.id,c.version,c.study_due_at AS due,c.study_is_new AS is_new
        FROM members m JOIN study_card_availability c ON c.id=m.card_id
    )
    SELECT count(*), count(*) FILTER(WHERE due<=?2),
           count(*) FILTER(WHERE due<=?2 AND NOT is_new),
           count(*) FILTER(WHERE due<=?2 AND is_new),
           min(?3,count(*) FILTER(WHERE due<=?2 AND is_new)),
           min(due) FILTER(WHERE due>?2),
           (SELECT id FROM cards c
            WHERE due<=?2 AND (NOT is_new OR ?3>0 OR (?1 IS NOT NULL AND EXISTS (
                SELECT 1 FROM review_sessions r WHERE r.card_id=c.id AND r.card_version=c.version
                AND r.attempt_request_id IS NOT NULL)))
            ORDER BY is_new,due,id LIMIT 1)
    FROM cards"
);

pub(in crate::learning) fn queue_sql(db: &Connection) -> rusqlite::Result<&'static str> {
    // Check once per snapshot. Imported holds still apply through the availability view.
    let preset: bool = db
        .prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM anki_card_homes)
             OR EXISTS(SELECT 1 FROM anki_local_card_schedules)",
        )?
        .query_row([], |row| row.get(0))?;
    Ok(if preset {
        PRESET_QUEUE_SQL
    } else {
        NATIVE_QUEUE_SQL
    })
}

// The picker already knows total membership and needs no future due date.
// As in the queue, ?1 holds the selected deck ID or NULL for a complete list.
// Only the picker repeats cards across memberships. Count each review once
// against its home budget, even when it appears in more than one deck.
pub(in crate::learning) const DECK_COUNTS_SQL: &str = concat!(
    "WITH scope AS (
        SELECT dc.deck_id,c.id,c.version,c.study_due_at,c.study_is_new,c.review_count
        FROM deck_cards dc JOIN study_card_availability c ON c.id=dc.card_id
        WHERE dc.deck_id IN (SELECT unhex(value) FROM json_each(?4))
",
    include_str!("preset_cards.sql"),
    "), overview_reviews AS (
        SELECT d.name AS home_name,count(DISTINCT c.id) AS waiting FROM cards c
",
    include_str!("preset_eligibility.sql"),
    "SELECT deck_id, count(*) FILTER(WHERE NOT is_new AND available),
            count(*) FILTER(WHERE is_new), count(*) FILTER(WHERE available), count(*)
     FROM eligible GROUP BY deck_id"
);

/// Native decks have only the shared daily new-card allowance. Keep the
/// availability view here so imported holds and suspensions still apply.
pub(in crate::learning) const NATIVE_DECK_COUNTS_SQL: &str = "
    SELECT deck_id, reviews, fresh, reviews + min(fresh, ?3), reviews + fresh
    FROM (
        SELECT dc.deck_id, count(*) FILTER (WHERE NOT c.study_is_new) AS reviews,
               count(*) FILTER (WHERE c.study_is_new) AS fresh
        FROM deck_cards dc JOIN study_card_availability c ON c.id=dc.card_id
        WHERE dc.deck_id IN (SELECT unhex(value) FROM json_each(?1)) AND c.study_due_at<=?2
        GROUP BY dc.deck_id
    )";

/// Both queries return eligible reviews, all due new cards, today's available
/// cards and the raw due total. Decks with no due cards keep their zero counts.
pub(in crate::learning) fn fill_deck_counts(
    db: &Connection,
    decks: &mut [Deck],
    native: &[Uuid],
    preset: &[Uuid],
    only: Option<Uuid>,
    now: Micros,
) -> DomainResult<()> {
    let remaining = allowance(db)?.remaining();
    let mut by_id: std::collections::HashMap<_, _> = decks.iter_mut().map(|d| (d.id, d)).collect();
    let mut fill = |sql: &str, args: &[&dyn rusqlite::ToSql]| -> DomainResult<()> {
        let mut statement = db.prepare_cached(sql)?;
        let mut rows = statement.query(args)?;
        while let Some(row) = rows.next()? {
            let id = row.get::<_, Id>(0)?.0;
            if let Some(deck) = by_id.get_mut(&id) {
                deck.review_due_count = row.get(1)?;
                deck.new_count = row.get(2)?;
                deck.today_due_count = row.get(3)?;
                deck.due_count = row.get(4)?;
            }
        }
        Ok(())
    };
    if !native.is_empty() {
        fill(NATIVE_DECK_COUNTS_SQL, params![Ids(native), now, remaining])?;
    }
    if !preset.is_empty() {
        fill(
            DECK_COUNTS_SQL,
            params![only.map(Id), now, remaining, Ids(preset)],
        )?;
    }
    Ok(())
}

pub(in crate::learning) fn queue(
    db: &Connection,
    deck: Option<Id>,
    now: Micros,
    native_remaining: i64,
) -> DomainResult<Queue> {
    Ok(db
        .prepare_cached(queue_sql(db)?)?
        .query_row(params![deck, now, native_remaining], |r| {
            Ok(Queue {
                total: r.get(0)?,
                raw_due: r.get(1)?,
                reviews: r.get(2)?,
                new: r.get(3)?,
                new_available: r.get(4)?,
                next_due: r.get(5)?,
                first: r.get(6)?,
            })
        })?)
}

fn local_midnight_utc(date: NaiveDate) -> DateTime<Utc> {
    use chrono::TimeZone;
    Local
        .from_local_datetime(&date.and_time(NaiveTime::MIN))
        .earliest()
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|| {
            let today = Local::now().date_naive();
            let offset_days = (date - today).num_days();
            local_day_start() + Duration::days(offset_days)
        })
}

#[cfg(test)]
mod streak_tests;

// The seed is a boundary. Count consecutive reviewed days before today, then
// include today only if reviewed. Convert each local midnight separately so
// the indexed ranges can span 23 or 25 hours.
const REVIEW_STREAK_SQL: &str = "
    WITH RECURSIVE streak(day) AS (
        VALUES(?1)
        UNION ALL
        SELECT date(day, '-1 day') FROM streak
        WHERE EXISTS (
            SELECT 1 FROM card_reviews
            WHERE reviewed_at >= unixepoch(day, '-1 day', 'utc') * 1000000
              AND reviewed_at <  unixepoch(day, 'utc') * 1000000
        )
    )
    SELECT count(*) - 1 + EXISTS (
        SELECT 1 FROM card_reviews
        WHERE reviewed_at >= unixepoch(?1, 'utc') * 1000000
          AND reviewed_at <  unixepoch(?1, '+1 day', 'utc') * 1000000
    ) FROM streak";

fn review_streak(db: &Connection, today: NaiveDate) -> DomainResult<u64> {
    Ok(db
        .prepare_cached(REVIEW_STREAK_SQL)?
        .query_row([today.to_string()], |row| row.get(0))?)
}

fn review_log_summary(db: &Connection) -> DomainResult<(Option<f64>, u64, ReviewActivity)> {
    let today = Local::now().date_naive();
    let mut activity = ReviewActivity::default();
    let start_7d = local_midnight_utc(today - Duration::days(6));
    let (total, passed,checked,correct,mean_loss): (u64,u64,u64,u64,Option<f64>) = db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE r.rating != 'again'),
            count(s.attempt_result),
            count(*) FILTER (WHERE s.attempt_result ->> 'verdict' IN ('best','playable','forced')),
            avg(s.attempt_result ->> 'equity_loss')
         FROM card_reviews r LEFT JOIN review_sessions s ON s.id=r.session_id AND s.card_id=r.card_id
         WHERE r.reviewed_at >= ?1",
        [Micros(start_7d)],
        |r| Ok((r.get(0)?, r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    )?;
    let retention_7d = (total > 0).then(|| passed as f64 / total as f64);
    activity.checked_7d = checked;
    activity.correct_7d = correct;
    activity.mean_loss_7d = mean_loss;
    let streak_days = review_streak(db, today)?;

    // Convert timestamps to local dates rather than dividing by 24 hours across DST.
    let first = today - Duration::days(27);
    let mut ratings = db.prepare(
        "SELECT date(reviewed_at / 1000000, 'unixepoch','localtime'),count(*)
        FROM card_reviews WHERE reviewed_at >= ?1 GROUP BY 1",
    )?;
    let mut rows = ratings.query([Micros(local_midnight_utc(first))])?;
    while let Some(row) = rows.next()? {
        let day = row
            .get::<_, String>(0)?
            .parse::<NaiveDate>()
            .map_err(anyhow::Error::from)?;
        if let Some(slot) = activity.ratings.get_mut((day - first).num_days() as usize) {
            *slot = row.get(1)?;
        }
    }
    let mut forecast = db.prepare(
        "SELECT date(max(c.study_due_at,?1) / 1000000, 'unixepoch','localtime'),count(*)
         FROM study_card_availability c
         WHERE NOT c.study_is_new AND c.study_due_at < ?2
           AND EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id = c.id) GROUP BY 1",
    )?;
    let mut rows = forecast.query(params![
        Micros(local_midnight_utc(today)),
        Micros(local_midnight_utc(today + Duration::days(30)))
    ])?;
    while let Some(row) = rows.next()? {
        let day = row
            .get::<_, String>(0)?
            .parse::<NaiveDate>()
            .map_err(anyhow::Error::from)?;
        if let Some(slot) = activity.upcoming.get_mut((day - today).num_days() as usize) {
            *slot = row.get(1)?;
        }
    }
    Ok((retention_7d, streak_days, activity))
}

/// [`summary`](super::super::queue::summary) on a library.
pub(in crate::learning) async fn summary(library: &Store) -> DomainResult<LearningSummary> {
    library
        .read(|db| {
            let allowance = allowance(db)?;
            let now = Micros(Utc::now());
            let q = queue(db, None, now, allowance.remaining())?;
            let (retention_7d, streak_days, activity) = review_log_summary(db)?;
            let reviews_today = activity.ratings[27];
            let upcoming_7d = std::array::from_fn(|i| activity.upcoming[i]);
            let next_deck = if let Some(first) = q.first {
                db.query_row(
                    "SELECT d.id,d.name FROM decks d JOIN deck_cards dc ON dc.deck_id=d.id
                    WHERE dc.card_id=?1 ORDER BY d.created_at,d.id LIMIT 1",
                    [first],
                    |r| {
                        Ok(StudyDeck {
                            id: r.get::<_, Id>(0)?.0,
                            name: r.get(1)?,
                        })
                    },
                )
                .optional()?
            } else {
                None
            };
            Ok(LearningSummary {
                card_count: q.total,
                due_count: q.raw_due,
                review_due_count: q.reviews,
                new_count: q.new,
                new_cards_per_day: allowance.per_day,
                new_available_today: q.new_available,
                today_count: q.reviews + q.new_available,
                next_due_at: q.next_due.map(|m| m.0),
                next_deck,
                reviews_today,
                retention_7d,
                streak_days,
                upcoming_7d,
                activity,
            })
        })
        .await
}

/// The saved first attempt of the card `card`'s version.
fn active_attempt(db: &Connection, card: &CardRow) -> DomainResult<Option<AttemptRow>> {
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

pub(in crate::learning) async fn next(library: &Store, id: Uuid) -> DomainResult<NextCard> {
    library
        .read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM decks WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            let allowance = allowance(db)?;
            let now = Micros(Utc::now());
            let q = queue(db, Some(Id(id)), now, allowance.remaining())?;
            let row = if let Some(first) = q.first {
                read_card(db, first.0)?
            } else {
                None
            };
            let home = row
                .as_ref()
                .map(|card| super::preset::Home::load(db, card))
                .transpose()?
                .flatten()
                .map(|h| h.schedule());
            let (card, active_attempt) = match row {
                Some(row) => {
                    let attempt = match active_attempt(db, &row)? {
                        Some(attempt) => Some(attempted(db, &row, attempt.into_data())?),
                        None => None,
                    };
                    (Some(row.question()), attempt)
                }
                None => (None, None),
            };
            Ok(NextCard {
                home,
                card,
                counts: ReviewCounts {
                    total: q.total,
                    due: q.reviews,
                    new: q.new,
                    new_available: q.new_available,
                },
                active_attempt,
            })
        })
        .await
}

/// Refuse a card whose match is in a running competition.
fn require_review_available(db: &Connection, card: &CardRow) -> DomainResult<()> {
    if let Some(content) = card.decision()
        && crate::play::review_blocked(db, content.source.match_id)?
    {
        return Err(DomainError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

pub(crate) async fn decision_history(
    library: &Store,
    position: crate::model::Position,
    kind: String,
) -> DomainResult<Option<crate::learning::DecisionHistory>> {
    let signature = crate::learning::card_writes::decision_signature(&position, &kind);
    library
        .read(move |db| {
            let id: Option<Id> = db
                .query_row(
                    "SELECT id FROM learning_cards WHERE signature = ?1",
                    [signature],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(id) = id else {
                return Ok(None);
            };
            let row = read_card(db, id.0)?.ok_or_else(DomainError::missing)?;
            require_review_available(db, &row)?;
            let mut statement = db.prepare(
                "SELECT reviewed_at, rating FROM card_reviews WHERE card_id=?1
                 ORDER BY reviewed_at DESC, request_id DESC LIMIT 10",
            )?;
            let ratings = statement
                .query_map([id], |r| Ok((r.get::<_, Micros>(0)?.0, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Some(crate::learning::DecisionHistory {
                card: row.question(),
                ratings,
            }))
        })
        .await
}

/// [`preview`](super::super::exercises::preview) on a library.
pub(in crate::learning) async fn preview(
    library: &Store,
    id: Uuid,
) -> DomainResult<crate::learning::CardAnswer> {
    library
        .read(move |db| {
            let row = read_card(db, id)?.ok_or_else(DomainError::missing)?;
            require_review_available(db, &row)?;
            answer(db, &row)
        })
        .await
}

/// A day after `now`, when a review session expires.
fn expiry(now: DateTime<Utc>) -> Micros {
    Micros(now + chrono::Duration::days(1))
}

fn revealed(
    db: &Connection,
    row: &CardRow,
    session_id: Uuid,
    now: DateTime<Utc>,
) -> DomainResult<RevealedCard> {
    let intervals = match super::preset::Home::load(db, row)? {
        Some(home) => home.previews(row, now)?,
        None => scheduler::previews(row, now)?,
    };
    Ok(RevealedCard {
        card_id: row.id,
        version: row.version,
        answer: answer(db, row)?,
        session_id,
        intervals,
    })
}

fn attempted(db: &Connection, row: &CardRow, attempt: AttemptData) -> DomainResult<AttemptedCard> {
    Ok(AttemptedCard {
        revealed: revealed(db, row, attempt.session_id, Utc::now())?,
        submitted: attempt.submitted,
        evaluation: attempt.evaluation,
    })
}

/// [`reveal_card`](super::reveal_card) on a library.
pub(in crate::learning) async fn reveal(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> DomainResult<RevealedCard> {
    library
        .write(move |tx| {
            let row = read_card(tx, id)?.ok_or_else(DomainError::missing)?;
            if row.version != expected_version {
                return Err(conflict("Card changed; reload it before revealing"));
            }
            let now = tx.now();
            if let Some(attempt) = active_attempt(tx, &row)? {
                return revealed(tx, &row, attempt.session_id, now);
            }
            let session_id = Uuid::new_v4();
            let card = revealed(tx, &row, session_id, now)?;
            tx.execute(
                "INSERT INTO review_sessions (id, card_id, card_version, expires_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![Id(session_id), Id(id), row.version, expiry(now)],
            )?;
            Ok(card)
        })
        .await
}

pub(in crate::learning) async fn rate(
    library: &Store,
    id: Uuid,
    body: ReviewCard,
) -> DomainResult<ReviewResult> {
    Ok(rate_with_undo(library, id, body).await?.0)
}

/// Ephemeral receipt for the precise native schedule preceding a desktop rating.
/// Never serialized or constructed by a client.
#[derive(Clone, Debug)]
pub struct RatingUndo {
    card: Uuid,
    version: i64,
    request: Uuid,
    session: Uuid,
    stability: Option<f64>,
    difficulty: Option<f64>,
    due: DateTime<Utc>,
    last: Option<DateTime<Utc>>,
    reviews: i32,
    imported: i32,
}

pub(crate) async fn rate_with_undo(
    library: &Store,
    id: Uuid,
    body: ReviewCard,
) -> DomainResult<(ReviewResult, Option<RatingUndo>)> {
    library
        .write(move |tx| {
            let row = read_card(tx, id)?.ok_or_else(DomainError::missing)?;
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
                return Ok((result,None));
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
            let home=super::preset::Home::load(tx,&row)?;
            let mut result=match &home {
                Some(home)=>home.grade(tx,&row,body.rating,now)?,
                None=>scheduler::rate(&row,body.rating,now)?,
            };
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
            let undo=if let Some(home)=home {
                home.count_answer(tx,id,body.request_id,now)?;
                None
            } else {
                Some(RatingUndo{card:id,version:result.version,request:body.request_id,session:body.session_id,
                    stability:row.stability,difficulty:row.difficulty,due:row.due_at,last:row.last_review,
                    reviews:row.review_count,imported:row.anki_review_count})
            };
            Ok((result,undo))
        })
        .await
}

/// Anki reserves outgoing IDs in a writer transaction before sending. Refuse an
/// exported rating even when the network request has not yet finished.
pub(crate) async fn undo_rating(library: &Store, receipt: RatingUndo) -> DomainResult<()> {
    library
        .write(move |tx| {
            let id = Id(receipt.card);
            let row = read_card(tx, receipt.card)?.ok_or_else(DomainError::missing)?;
            if row.version != receipt.version
                || row.anki_review_count != receipt.imported
                || row.review_count != receipt.reviews + 1
                || super::preset::Home::load(tx, &row)?.is_some()
                || active_attempt(tx, &row)?.is_some()
            {
                return Err(conflict(
                    "The schedule has changed. Cannot undo this rating.",
                ));
            }
            let removed = tx.execute(
                "DELETE FROM card_reviews WHERE card_id=?1 AND request_id=?2 AND session_id=?3
          AND NOT EXISTS(SELECT 1 FROM anki_review_exports WHERE card_id=?1 AND request_id=?2)
          AND NOT EXISTS(SELECT 1 FROM anki_deck_answers WHERE card_id=?1 AND request_id=?2)",
                params![id, Id(receipt.request), Id(receipt.session)],
            )?;
            if removed != 1 {
                return Err(conflict(
                    "The rating was synced or changed. Cannot undo it.",
                ));
            }
            tx.execute(
                "UPDATE learning_cards SET stability=?2,difficulty=?3,due_at=?4,last_review=?5,
            review_count=?6,version=version+1,updated_at=?7 WHERE id=?1",
                params![
                    id,
                    receipt.stability,
                    receipt.difficulty,
                    Micros(receipt.due),
                    receipt.last.map(Micros),
                    receipt.reviews,
                    Micros(tx.now())
                ],
            )?;
            // Restore the checked first answer under a fresh session. Late retries of
            // the original rating must never grade the restored card.
            tx.execute(
                "UPDATE review_sessions SET id=?1,card_version=?2 WHERE id=?3 AND card_id=?4
            AND attempt_request_id IS NOT NULL",
                params![
                    Id(Uuid::new_v4()),
                    receipt.version + 1,
                    Id(receipt.session),
                    id
                ],
            )?;
            Ok(())
        })
        .await
}

/// The card `id` at `expected_version`.
pub(in crate::learning) fn attempt_card(
    db: &Connection,
    id: Uuid,
    expected_version: i64,
) -> DomainResult<CardRow> {
    let row = read_card(db, id)?.ok_or_else(DomainError::missing)?;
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
) -> DomainResult<AttemptStart> {
    library
        .read(move |db| {
            let row = attempt_card(db, id, body.expected_version)?;
            if let Some(previous) = active_attempt(db, &row)? {
                previous.confirm_request(&body)?;
                return Ok(AttemptStart::Done(Box::new(attempted(
                    db,
                    &row,
                    previous.into_data(),
                )?)));
            }
            if row.decision().is_none() {
                return Err(DomainError::invalid("Reveal the Anki card before rating"));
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
) -> DomainResult<AttemptedCard> {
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
            attempted(tx, &row, attempt)
        })
        .await
}
