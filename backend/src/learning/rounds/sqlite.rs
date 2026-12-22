//! Practice rounds and transfer rounds on the SQLite library.
//!
//! Each change runs in one write, whose lock from `BEGIN IMMEDIATE`
//! replaces PostgreSQL's round row lock. Reading a round is a write too: a
//! transfer round's first pass completes when it is read at its end. An
//! answer is checked in one write, evaluated outside the store, and saved
//! in a second write that checks the round again, as PostgreSQL's two
//! transactions do.

use super::{Item, Round, advance_notes};
use super::{
    PracticeRound, RoundAdvance, RoundAnswer, RoundResult, RoundSummary, check_version,
    practice_round, question_answer, question_card,
};
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    api::AppState,
    learning::{
        CardContent, CardQuery, CardRow, conflict, evaluate_card,
        reviews::sqlite::attempt_card,
        search::sqlite::{
            answer as card_answer, filters, prepare_game_plans, read_card, require_deck,
        },
    },
    play::review_blocked,
    sqlite_store::{
        Store,
        codec::{Id, Json, Micros},
        sql::Sql,
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// The round `id`, if there is one.
fn round(db: &Connection, id: Uuid) -> DomainResult<Round> {
    db.query_row(
        "SELECT id, version, pass, transfer, completed_at FROM card_practice_rounds WHERE id = ?1",
        [Id(id)],
        round_row,
    )
    .optional()?
    .ok_or_else(DomainError::missing)
}

fn round_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Round> {
    Ok(Round {
        id: row.get::<_, Id>(0)?.0,
        version: row.get(1)?,
        pass: row.get(2)?,
        transfer: row
            .get::<_, Option<Json<serde_json::Value>>>(3)?
            .map(|value| value.0),
        completed_at: row.get::<_, Option<Micros>>(4)?.map(|time| time.0),
    })
}

/// The first item of the round's pass that has not been advanced.
fn current(db: &Connection, round: &Round) -> DomainResult<Option<Item>> {
    Ok(db
        .query_row(
            "SELECT ordinal, card_id, answered_by, submitted, result, question, marked
             FROM card_practice_items
             WHERE round_id = ?1 AND pass = ?2 AND NOT advanced ORDER BY ordinal LIMIT 1",
            params![Id(round.id), round.pass],
            |row| {
                Ok(Item {
                    ordinal: row.get(0)?,
                    card_id: row.get::<_, Id>(1)?.0,
                    answered_by: row.get::<_, Option<Id>>(2)?.map(|id| id.0),
                    submitted: row
                        .get::<_, Option<Json<serde_json::Value>>>(3)?
                        .map(|value| value.0),
                    result: row
                        .get::<_, Option<Json<RoundResult>>>(4)?
                        .map(|value| value.0),
                    question: row
                        .get::<_, Option<Json<CardContent>>>(5)?
                        .map(|value| value.0),
                    marked: row.get(6)?,
                })
            },
        )
        .optional()?)
}

/// The card an item asks about: its saved question, or the card.
fn item_card(db: &Connection, item: &Item) -> DomainResult<Option<CardRow>> {
    match &item.question {
        Some(question) => Ok(Some(question_card(item.card_id, question))),
        None => read_card(db, item.card_id),
    }
}

fn snapshot(db: &Connection, round: Round) -> DomainResult<PracticeRound> {
    let item = current(db, &round)?;
    let card = match &item {
        Some(item) => item_card(db, item)?,
        None => None,
    };
    let counts = db.query_row(
        "SELECT count(*), count(*) FILTER (WHERE advanced) FROM card_practice_items
         WHERE round_id = ?1 AND pass = ?2",
        params![Id(round.id), round.pass],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let summary = db.query_row(
        "SELECT count(*) FILTER (WHERE result ->> '$.evaluation.verdict' = 'error'),
                count(*) FILTER (WHERE result ->> '$.evaluation.verdict'
                    IN ('best', 'playable', 'forced')),
                count(*) FILTER (WHERE result IS NOT NULL AND result ->> '$.evaluation' IS NULL),
                count(*) FILTER (WHERE advanced AND result IS NULL),
                count(*) FILTER (WHERE pass = 1
                    AND (marked OR result ->> '$.evaluation.verdict' = 'error')),
                count(*) FILTER (WHERE result ->> 'confidence'=1 AND result ->> '$.evaluation.verdict' IN ('best','playable','forced')),
                count(*) FILTER (WHERE result ->> 'confidence'=1 AND result ->> '$.evaluation' IS NOT NULL),
                count(*) FILTER (WHERE result ->> 'confidence'=0 AND result ->> '$.evaluation.verdict' IN ('best','playable','forced')),
                count(*) FILTER (WHERE result ->> 'confidence'=0 AND result ->> '$.evaluation' IS NOT NULL)
         FROM card_practice_items WHERE round_id = ?1 AND pass = ?2",
        params![Id(round.id), round.pass],
        |row| {
            Ok(RoundSummary {
                errors: row.get(0)?,
                correct: row.get(1)?,
                revealed: row.get(2)?,
                skipped: row.get(3)?,
                retry_count: row.get(4)?,
                sure:[row.get(5)?,row.get(6)?], unsure:[row.get(7)?,row.get(8)?],
            })
        },
    )?;
    Ok(practice_round(&round, item, card, counts, summary))
}

/// Snapshot the round and complete a transfer round’s first pass when it reaches the end.
fn finish(db: &Connection, round: Round, now: Micros) -> DomainResult<PracticeRound> {
    let needs_completion = round.transfer.is_some() && round.completed_at.is_none();
    let snapshot = snapshot(db, round)?;
    if needs_completion && snapshot.pass == 1 && snapshot.index == snapshot.total {
        db.execute(
            "UPDATE card_practice_rounds SET completed_at = coalesce(completed_at, ?2) WHERE id = ?1",
            params![Id(snapshot.id), now],
        )?;
    }
    Ok(snapshot)
}

/// A new version of the round, at the pass `pass`.
fn bump(db: &Connection, round: Round, pass: i16) -> DomainResult<Round> {
    Ok(db.query_row(
        "UPDATE card_practice_rounds SET version = version + 1, pass = ?2 WHERE id = ?1
         RETURNING id, version, pass, transfer, completed_at",
        params![Id(round.id), pass],
        round_row,
    )?)
}

/// Refuse a card whose match is in a running competition.
fn require_review_available(db: &Connection, content: &CardContent) -> DomainResult<()> {
    if review_blocked(db, content.source.match_id)? {
        return Err(DomainError::invalid(
            "Complete the competition match before requesting analysis",
        ));
    }
    Ok(())
}

/// Deliberately omit the browser's filters and third-party faces in a blind drill.
pub(crate) async fn start_mixed(library: &Store) -> DomainResult<PracticeRound> {
    library
        .write(|tx| {
            let cards = tx
                .prepare(
                    "SELECT id FROM learning_cards
            WHERE payload ->> 'kind' IN ('checker','cube_offer','cube_response')
            AND EXISTS(SELECT 1 FROM deck_cards dc WHERE dc.card_id=learning_cards.id)
            ORDER BY random() LIMIT 10",
                )?
                .query_map([], |row| Ok(row.get::<_, Id>(0)?.0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            create_round(tx, cards)
        })
        .await
}

/// [`start`](super::start) on a library.
pub(super) async fn start(
    library: &Store,
    query: CardQuery,
    limit: i64,
) -> DomainResult<PracticeRound> {
    prepare_game_plans(library, &query).await?;
    library
        .write(move |tx| {
            if let Some(deck) = query.deck_id {
                require_deck(tx, deck)?;
            }
            let mut sql = Sql::default();
            sql.push("SELECT c.id FROM learning_cards c");
            filters(&mut sql, &query, query.deck_id, tx.now());
            let limit = sql.bind(limit);
            sql.push(&format!(" ORDER BY random() LIMIT {limit}"));
            let cards = tx
                .prepare(&sql.text)?
                .query_map(rusqlite::params_from_iter(&sql.params), |row| {
                    Ok(row.get::<_, Id>(0)?.0)
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            create_round(tx, cards)
        })
        .await
}

/// Start an unscheduled drill for explicit card identities, preserving their order.
pub(crate) async fn start_cards(library: &Store, cards: Vec<Uuid>) -> DomainResult<PracticeRound> {
    if cards.is_empty() || cards.len() > 200 {
        return Err(DomainError::invalid(
            "Choose between 1 and 200 practice cards",
        ));
    }
    library.write(move |tx| {
        let count: usize = tx.query_row(
            "SELECT count(*) FROM learning_cards WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
            [crate::sqlite_store::codec::Ids(&cards)], |row| row.get(0))?;
        if count != cards.len() {
            return Err(conflict("Practice cards changed or repeated. Refresh the selection."));
        }
        create_round(tx, cards)
    }).await
}

fn create_round(
    tx: &crate::sqlite_store::WriteTx<'_>,
    cards: Vec<Uuid>,
) -> DomainResult<PracticeRound> {
    if cards.is_empty() {
        return Err(DomainError::invalid("No cards match the practice filters"));
    }
    let id = Uuid::new_v4();
    let now = Micros(tx.now());
    tx.execute(
        "INSERT INTO card_practice_rounds (id, started_at) VALUES (?1, ?2)",
        params![Id(id), now],
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO card_practice_items (round_id, pass, ordinal, card_id)
         VALUES (?1, 1, ?2, ?3)",
    )?;
    for (ordinal, card) in cards.into_iter().enumerate() {
        insert.execute(params![Id(id), ordinal as i64, Id(card)])?;
    }
    drop(insert);
    let round = round(tx, id)?;
    snapshot(tx, round)
}

/// Start the transfer round in the transaction that chose its questions.
pub(in crate::learning) fn start_transfer(
    db: &Connection,
    now: Micros,
    metadata: serde_json::Value,
    questions: Vec<CardContent>,
) -> DomainResult<PracticeRound> {
    let id = Uuid::new_v4();
    db.execute(
        "INSERT INTO card_practice_rounds (id, transfer, started_at) VALUES (?1, ?2, ?3)",
        params![Id(id), Json(&metadata), now],
    )?;
    let mut insert = db.prepare(
        "INSERT INTO card_practice_items (round_id, pass, ordinal, card_id, question)
         VALUES (?1, 1, ?2, ?3, ?4)",
    )?;
    for (ordinal, question) in questions.iter().enumerate() {
        insert.execute(params![
            Id(id),
            ordinal as i64,
            Id(Uuid::new_v4()),
            Json(question)
        ])?;
    }
    drop(insert);
    let round = round(db, id)?;
    finish(db, round, now)
}

/// [`read`](super::read) on a library.
pub(super) async fn read(library: &Store, id: Uuid) -> DomainResult<PracticeRound> {
    library
        .write(move |tx| {
            let round = round(tx, id)?;
            finish(tx, round, Micros(tx.now()))
        })
        .await
}

/// What an answer needs before its evaluation.
enum Answering {
    /// The item already has this answer.
    Done(Box<PracticeRound>),
    /// The card to evaluate the answer for, and its decision.
    Evaluate(Box<CardRow>, Option<Box<CardContent>>),
}

/// [`answer`](super::answer) on a library. `submitted` is the answer as
/// the item saves it.
pub(super) async fn answer(
    state: &AppState,
    library: &Store,
    id: Uuid,
    body: RoundAnswer,
    submitted: Option<serde_json::Value>,
) -> DomainResult<PracticeRound> {
    let (request_id, version, card_version, has_answer) = (
        body.request_id,
        body.version,
        body.card_version,
        body.answer.is_some(),
    );
    let seen = submitted.clone();
    let checked = library
        .write(move |tx| {
            let round = round(tx, id)?;
            let item = current(tx, &round)?.ok_or_else(|| conflict("Practice pass is complete"))?;
            if item.answered_by == Some(request_id) && item.submitted == seen {
                return Ok(Answering::Done(Box::new(finish(
                    tx,
                    round,
                    Micros(tx.now()),
                )?)));
            }
            check_version(&round, version)?;
            if item.result.is_some() {
                return Err(conflict("This practice card was already answered"));
            }
            let card = item_card(tx, &item)?.ok_or_else(DomainError::missing)?;
            if card.version != card_version {
                return Err(conflict("Card changed; reload it before answering"));
            }
            let content = card.decision().cloned();
            if content.is_none() && has_answer {
                return Err(DomainError::invalid(
                    "Reveal this Anki card to view the answer",
                ));
            }
            if let Some(content) = &content {
                require_review_available(tx, content)?;
            }
            Ok(Answering::Evaluate(Box::new(card), content.map(Box::new)))
        })
        .await?;
    let (card, content) = match checked {
        Answering::Done(round) => return Ok(*round),
        Answering::Evaluate(card, content) => (*card, content.map(|content| *content)),
    };
    let evaluation = match (&content, &body.answer) {
        (Some(content), Some(input)) => Some(evaluate_card(state, content, input).await?),
        _ => None,
    };
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let round = round(tx, id)?;
            let item = current(tx, &round)?.ok_or_else(|| conflict("Practice pass is complete"))?;
            if item.answered_by == Some(body.request_id) && item.submitted == submitted {
                return finish(tx, round, now);
            }
            check_version(&round, body.version)?;
            if item.question.is_none() {
                attempt_card(tx, item.card_id, body.card_version)?;
            }
            if let Some(content) = &content {
                require_review_available(tx, content)?;
            }
            let result = RoundResult {
                answer: match (&item.question, content) {
                    (Some(_), Some(content)) => question_answer(content),
                    _ => card_answer(tx, &card)?,
                },
                evaluation,
                submitted: body.answer,
                confidence: body.confidence,
            };
            tx.execute(
                "UPDATE card_practice_items SET answered_by = ?4, submitted = ?5, result = ?6
                 WHERE round_id = ?1 AND pass = ?2 AND ordinal = ?3",
                params![
                    Id(id),
                    round.pass,
                    item.ordinal,
                    Id(body.request_id),
                    submitted.as_ref().map(Json),
                    Json(&result),
                ],
            )?;
            let pass = round.pass;
            let round = bump(tx, round, pass)?;
            finish(tx, round, now)
        })
        .await
}

/// [`advance`](super::advance) on a library.
pub(super) async fn advance(
    library: &Store,
    id: Uuid,
    body: RoundAdvance,
) -> DomainResult<PracticeRound> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let round = round(tx, id)?;
            check_version(&round, body.version)?;
            let item = current(tx, &round)?.ok_or_else(|| conflict("Practice pass is complete"))?;
            let answered = item.result.is_some();
            if !answered && item_card(tx, &item)?.is_some() {
                return Err(conflict("Answer the practice card before advancing"));
            }
            let (diagnosis, lesson) = advance_notes(body.diagnosis, body.lesson)?;
            tx.execute(
                "UPDATE card_practice_items SET advanced = 1, marked = ?4, diagnosis = ?5, lesson = ?6
                 WHERE round_id = ?1 AND pass = ?2 AND ordinal = ?3",
                params![
                    Id(id),
                    round.pass,
                    item.ordinal,
                    answered && (body.marked || item.marked),
                    diagnosis,
                    lesson,
                ],
            )?;
            let pass = round.pass;
            let round = bump(tx, round, pass)?;
            finish(tx, round, now)
        })
        .await
}

/// [`mark`](super::mark) on a library.
pub(super) async fn mark(
    library: &Store,
    id: Uuid,
    body: RoundAdvance,
) -> DomainResult<PracticeRound> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let round = round(tx, id)?;
            check_version(&round, body.version)?;
            let item = current(tx, &round)?
                .filter(|item| round.pass == 1 && item.result.is_some())
                .ok_or_else(|| conflict("Answer the card before marking it"))?;
            tx.execute(
                "UPDATE card_practice_items SET marked = ?4
                 WHERE round_id = ?1 AND pass = ?2 AND ordinal = ?3",
                params![Id(id), round.pass, item.ordinal, body.marked],
            )?;
            let pass = round.pass;
            let round = bump(tx, round, pass)?;
            finish(tx, round, now)
        })
        .await
}

/// [`retry`](super::retry) on a library.
pub(super) async fn retry(library: &Store, id: Uuid, version: i64) -> DomainResult<PracticeRound> {
    library
        .write(move |tx| {
            let now = Micros(tx.now());
            let round = round(tx, id)?;
            check_version(&round, version)?;
            if round.pass != 1 || current(tx, &round)?.is_some() {
                return Err(conflict("Finish the first pass before retrying"));
            }
            let inserted = tx.execute(
                "INSERT INTO card_practice_items (round_id, pass, ordinal, card_id, question)
                 SELECT round_id, 2, row_number() OVER (ORDER BY ordinal) - 1, card_id, question
                 FROM card_practice_items
                 WHERE round_id = ?1 AND pass = 1
                     AND (marked OR result ->> '$.evaluation.verdict' = 'error')",
                [Id(id)],
            )?;
            if inserted == 0 {
                return Err(conflict("No practice cards to retry"));
            }
            let round = bump(tx, round, 2)?;
            finish(tx, round, now)
        })
        .await
}
