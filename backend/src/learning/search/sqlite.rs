//! Card search, the card view and card answers on the SQLite library.
//!
//! The same filters, sorts and pages as the PostgreSQL search in the parent
//! module, which also assembles them. A card's payload keeps its ids as
//! text; the library stores them as 16-byte BLOBs, so the note scope
//! converts them with `unhex`. Text sorts compare by code point; PostgreSQL
//! uses its database collation.

use super::{CardQuery, CardReviewState, CardRows, CardTableSort, PageRows};
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    learning::{
        CardAnswer, CardRow,
        sqlite::{CARD, card_row},
    },
    model::Position,
    search::literal_pattern,
    sqlite_store::{
        Store,
        codec::{Id, Ids, Json},
        sql::{Sql, uuid},
    },
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

/// A UUID the card `c`'s payload holds at the JSON path `$path`, as the
/// library stores ids.
macro_rules! payload_id {
    ($path:literal) => {
        concat!("unhex(replace(c.payload ->> '", $path, "', '-', ''))")
    };
}

// All six ways to reach a source annotation require one of these two identities.
const HAS_NOTE_SOURCE: &str = "(c.payload ->> '$.source.match_id' IS NOT NULL OR c.payload ->> '$.source.position_id' IS NOT NULL)";

/// Match notes from the card’s match, position, game and move.
pub(in crate::learning) const NOTE_SCOPE: &str = concat!(
    "(a.match_uuid = ",
    payload_id!("$.source.match_id"),
    " OR a.position_uuid = ",
    payload_id!("$.source.position_id"),
    " OR a.match_uuid = (SELECT p.match_uuid FROM positions p WHERE p.id = ",
    payload_id!("$.source.position_id"),
    ") OR a.game_uuid = (SELECT g.id FROM match_games g WHERE g.match_uuid = ",
    payload_id!("$.source.match_id"),
    " AND g.game_no = c.payload ->> '$.source.game_no')",
    " OR a.game_uuid = (SELECT g.id FROM positions p
         JOIN match_games g ON g.match_uuid = p.match_uuid AND g.game_no = p.game_no
         WHERE p.id = ",
    payload_id!("$.source.position_id"),
    ") OR a.move_uuid IN (SELECT mv.id FROM match_moves mv WHERE mv.position_uuid = ",
    payload_id!("$.source.position_id"),
    " OR (mv.match_uuid = ",
    payload_id!("$.source.match_id"),
    " AND mv.game_no = c.payload ->> '$.source.game_no'
         AND c.payload ->> '$.played' <> 'no double'
         AND mv.player = c.payload ->> '$.position.player'
         AND mv.kind = CASE WHEN c.payload ->> '$.kind' = 'checker' THEN 'checker' ELSE 'cube' END
         AND mv.move_no = (SELECT count(*) FROM move_analyses ma WHERE ma.job_id = ",
    payload_id!("$.source.job_id"),
    " AND ma.game_no = c.payload ->> '$.source.game_no'
             AND ma.decision_no <= c.payload ->> '$.source.decision_no'
             AND ma.data ->> 'played' <> 'no double'))))"
);

/// Build card filters using `now` for due-time comparisons.
pub(in crate::learning) fn filters(
    sql: &mut Sql,
    q: &CardQuery,
    deck: Option<Uuid>,
    now: DateTime<Utc>,
) {
    if let Some(id) = deck {
        let id = sql.bind(uuid(id));
        sql.push(&format!(
            " JOIN deck_cards chosen ON chosen.card_id = c.id WHERE chosen.deck_id = {id}"
        ));
    } else {
        sql.push(" WHERE true");
    }
    if q.without_deck == Some(true) {
        sql.push(" AND NOT EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id = c.id)");
    }
    if let Some(kind) = q.kind {
        let kind = sql.bind(kind.as_str().to_owned());
        sql.push(&format!(" AND c.payload ->> '$.kind' = {kind}"));
    }
    if let Some(plan) = q.game_plan {
        let classifier = sql.bind(crate::game_plan::CLASSIFIER.to_owned());
        let plan = sql.bind(crate::position_game_plans::label(plan).to_owned());
        sql.push(&format!(
            " AND EXISTS (SELECT 1 FROM learning_card_game_plans gp WHERE gp.card_id = c.id
                 AND gp.classifier = {classifier} AND gp.game_plan = {plan})"
        ));
    }
    if let Some(status) = q.status {
        match status {
            CardReviewState::New => sql.push(" AND EXISTS (SELECT 1 FROM study_card_availability a WHERE a.id=c.id AND a.study_is_new)"),
            CardReviewState::Due => {
                let now = sql.bind(now.timestamp_micros());
                sql.push(&format!(" AND c.due_at <= {now} AND EXISTS (SELECT 1 FROM study_card_availability a WHERE a.id=c.id AND a.study_due_at <= {now})"))
            }
            CardReviewState::Difficult => sql.push(" AND (
                EXISTS (SELECT 1 FROM card_reviews r WHERE r.card_id=c.id AND r.rating='again' LIMIT 1 OFFSET 1)
                OR EXISTS (SELECT 1 FROM review_sessions r WHERE r.card_id=c.id
                    AND r.attempt_result ->> 'verdict'='error' LIMIT 1 OFFSET 1))"),
            CardReviewState::Reviewed => sql.push(" AND c.review_count + c.anki_review_count > 0"),
        };
    }
    if let Some(id) = &q.position_id {
        let id = sql.bind(id.clone());
        sql.push(&format!(
            " AND c.payload ->> '$.position.position_id' = {id}"
        ));
    }
    if let Some(player) = &q.player {
        let pattern = sql.bind(literal_pattern(player));
        sql.push(&format!(
            " AND nd_lower(c.payload ->> ('$.players[' || (c.payload ->> '$.position.player') || ']'))
                 LIKE {pattern} ESCAPE '\\'"
        ));
    }
    if let Some(topics) = &q.topics {
        for tag in topics.split(',') {
            let prefix = sql.bind(format!("{tag}::"));
            let tag = sql.bind(tag.to_owned());
            sql.push(&format!(
                " AND EXISTS (SELECT 1 FROM json_each(c.tags) t WHERE t.value = {tag}
                     OR substr(t.value, 1, length({prefix})) = {prefix})"
            ));
        }
    }
    if let Some(comment) = &q.comment {
        let pattern = sql.bind(literal_pattern(comment));
        sql.push(&format!(
            " AND {HAS_NOTE_SOURCE} AND EXISTS (SELECT 1 FROM annotations a WHERE {NOTE_SCOPE}
                 AND nd_lower(a.comment) LIKE {pattern} ESCAPE '\\')"
        ));
    }
    if let Some(tag) = &q.tag {
        let tag = sql.bind(tag.clone());
        sql.push(&format!(
            " AND (EXISTS (SELECT 1 FROM json_each(c.tags) t WHERE t.value = {tag})
                 OR ({HAS_NOTE_SOURCE} AND EXISTS (SELECT 1 FROM annotations a WHERE {NOTE_SCOPE}
                     AND EXISTS (SELECT 1 FROM json_each(a.tags) t WHERE t.value = {tag}))))"
        ));
    }
    if let Some(text) = &q.q {
        let pattern = sql.bind(literal_pattern(text));
        sql.push(&format!(
            " AND (nd_lower(coalesce(c.payload ->> '$.players[0]', '') || ' '
                     || coalesce(c.payload ->> '$.players[1]', '') || ' '
                     || coalesce(c.payload ->> '$.prompt', '') || ' '
                     || coalesce(c.payload ->> '$.position.position_id', '') || ' '
                     || coalesce(c.payload ->> '$.position.gnubg_match_id', '') || ' '
                     || coalesce((SELECT group_concat(t.value, ' ') FROM json_each(c.tags) t), ''))
                     LIKE {pattern} ESCAPE '\\'
                 OR ({HAS_NOTE_SOURCE} AND EXISTS (SELECT 1 FROM annotations a WHERE {NOTE_SCOPE}
                     AND a.search_text LIKE {pattern} ESCAPE '\\'))
                 OR EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id = c.id
                     AND dc.deck_id IN (SELECT d.id FROM decks d
                          WHERE nd_lower(d.name) LIKE {pattern} ESCAPE '\\')))"
        ));
    }
}

/// Process eight batches of 512 cards, then probe one more card to detect remaining work.
const GAME_PLAN_BATCHES: [i64; 9] = [512, 512, 512, 512, 512, 512, 512, 512, 1];

/// Prepare the game-plan batches in one write transaction.
pub(in crate::learning) async fn prepare_game_plans(
    library: &Store,
    query: &CardQuery,
) -> DomainResult<()> {
    if query.game_plan.is_none() {
        return Ok(());
    }
    let classifier = crate::game_plan::CLASSIFIER;
    let left = library
        .write_background(move |tx| {
            for (batch, limit) in GAME_PLAN_BATCHES.into_iter().enumerate() {
                let rows = tx
                    .prepare(
                        "SELECT c.id, coalesce(c.payload -> '$.position', 'null')
                         FROM learning_cards c WHERE NOT EXISTS (SELECT 1
                             FROM learning_card_game_plans g
                             WHERE g.card_id = c.id AND g.classifier = ?1)
                         ORDER BY c.id LIMIT ?2",
                    )?
                    .query_map(params![classifier, limit], |row| {
                        Ok((
                            row.get::<_, Id>(0)?.0,
                            row.get::<_, Json<serde_json::Value>>(1)?.0,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if rows.is_empty() {
                    return Ok::<_, DomainError>(false);
                }
                if batch == GAME_PLAN_BATCHES.len() - 1 {
                    return Ok(true);
                }
                let mut insert = tx.prepare(
                    "INSERT INTO learning_card_game_plans (card_id, classifier, game_plan)
                     VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                )?;
                for (id, position) in rows {
                    let plan = serde_json::from_value::<Position>(position)
                        .ok()
                        .and_then(|position| {
                            crate::game_plan::classify_for_player(&position.board, position.player)
                        })
                        .map(crate::position_game_plans::label);
                    insert.execute(params![Id(id), classifier, plan])?;
                }
            }
            Ok(false)
        })
        .await?;
    if left {
        return Err(DomainError::invalid(
            "Game plan filtering is preparing this collection. Retry to continue.",
        ));
    }
    Ok(())
}

/// The sort key of `sort` for the card `c`.
fn sort_key(sort: CardTableSort) -> String {
    match sort {
        CardTableSort::Question => "nd_lower(coalesce(nullif(trim(c.payload ->> '$.prompt'), ''),
                coalesce(c.payload ->> '$.players[0]', '') || ' vs '
                    || coalesce(c.payload ->> '$.players[1]', '')))"
            .into(),
        CardTableSort::Tags => format!(
            "(SELECT nd_lower(group_concat(tag, ', ' ORDER BY tag)) FROM (
                SELECT DISTINCT tag FROM (
                    SELECT t.value AS tag FROM json_each(c.tags) t
                    UNION
                    SELECT t.value AS tag FROM annotations a, json_each(a.tags) t WHERE {NOTE_SCOPE}
                )
            ))"
        ),
        CardTableSort::DueAt => "c.due_at".into(),
        CardTableSort::ReviewCount => "(c.review_count + c.anki_review_count)".into(),
        CardTableSort::CreatedAt => "c.created_at".into(),
    }
}

fn page_queries(
    q: &CardQuery,
    deck: Option<Uuid>,
    now: DateTime<Utc>,
    limit: i64,
    offset: Option<i64>,
    sort: Option<(CardTableSort, bool)>,
) -> (Sql, Sql) {
    let mut count = Sql::default();
    count.push("SELECT count(*) FROM learning_cards c");
    filters(&mut count, q, deck, now);
    let mut sql = Sql::default();
    sql.push(&format!("SELECT {CARD} FROM learning_cards c"));
    filters(&mut sql, q, deck, now);
    // With a selected deck its membership index supplies both the cursor and order.
    let id_key = if deck.is_some() {
        "chosen.card_id"
    } else {
        "c.id"
    };
    if let Some(after) = q.after {
        let after = sql.bind(uuid(after));
        sql.push(&format!(" AND {id_key} > {after}"));
    }
    sql.push(" ORDER BY ");
    if let Some((sort, descending)) = sort {
        sql.push(&sort_key(sort));
        sql.push(if descending {
            " DESC NULLS LAST, "
        } else {
            " ASC NULLS LAST, "
        });
    }
    let limit_value = sql.bind(limit + 1);
    sql.push(&format!("{id_key} LIMIT {limit_value}"));
    if let Some(offset) = offset {
        let offset = sql.bind(offset);
        sql.push(&format!(" OFFSET {offset}"));
    }
    (count, sql)
}

fn study_holds(
    db: &Connection,
    ids: &[Uuid],
    now: DateTime<Utc>,
) -> rusqlite::Result<Vec<(Uuid, super::StudyHold)>> {
    db.prepare(
        "SELECT card_id,held_until FROM anki_imported_progress
                 WHERE card_id IN (SELECT unhex(value) FROM json_each(?1)) AND held_until>?2",
    )?
    .query_map(params![Ids(ids), now.timestamp_micros()], |r| {
        let until: i64 = r.get(1)?;
        let hold = if until == i64::MAX {
            super::StudyHold::Suspended
        } else {
            super::StudyHold::BuriedUntil(r.get::<_, crate::sqlite_store::codec::Micros>(1)?.0)
        };
        Ok((r.get::<_, Id>(0)?.0, hold))
    })?
    .collect::<rusqlite::Result<_>>()
}

pub(super) async fn page(
    library: &Store,
    q: CardQuery,
    deck: Option<Uuid>,
    limit: i64,
    offset: Option<i64>,
    sort: Option<(CardTableSort, bool)>,
    exact: bool,
) -> DomainResult<PageRows> {
    library
        .read(move |db| {
            if let Some(id) = deck {
                require_deck(db, id)?;
            }
            let now = Utc::now();
            let (count, sql) = page_queries(&q, deck, now, limit, offset, sort);
            let mut rows = db
                .prepare(&sql.text)?
                .query_map(rusqlite::params_from_iter(&sql.params), card_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            // A window needs just a lower bound. Keep the existing API's exact snapshot count.
            let total = if exact {
                db.query_row(
                    &count.text,
                    rusqlite::params_from_iter(&count.params),
                    |r| r.get(0),
                )?
            } else {
                offset.unwrap_or_default() + rows.len() as i64
            };
            let more = PageRows::cut(&mut rows, limit);
            let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
            let (memberships, notes) = if ids.is_empty() {
                (Vec::new(), Vec::new())
            } else {
                let memberships = db
                    .prepare(
                        "SELECT dc.card_id, d.id, d.name FROM deck_cards dc
                         JOIN decks d ON d.id = dc.deck_id
                         WHERE dc.card_id IN (SELECT unhex(value) FROM json_each(?1))
                         ORDER BY nd_lower(d.name), d.id",
                    )?
                    .query_map([Ids(&ids)], |row| {
                        Ok((row.get::<_, Id>(0)?.0, row.get::<_, Id>(1)?.0, row.get(2)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let notes = db
                    .prepare(&format!(
                        "SELECT c.id, a.tags, a.comment FROM learning_cards c
                         JOIN annotations a ON {NOTE_SCOPE}
                         WHERE c.id IN (SELECT unhex(value) FROM json_each(?1))
                         ORDER BY a.target_kind, a.id"
                    ))?
                    .query_map([Ids(&ids)], |row| {
                        Ok((
                            row.get::<_, Id>(0)?.0,
                            row.get::<_, Json<Vec<String>>>(1)?.0,
                            row.get(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                (memberships, notes)
            };
            let holds = study_holds(db, &ids, now)?;
            Ok(PageRows {
                holds,
                total,
                rows,
                more,
                memberships,
                notes,
            })
        })
        .await
}

pub(super) async fn count(library: &Store, query: CardQuery) -> DomainResult<i64> {
    prepare_game_plans(library, &query).await?;
    library
        .read(move |db| {
            if let Some(deck) = query.deck_id {
                require_deck(db, deck)?;
            }
            let mut sql = Sql::default();
            sql.push("SELECT count(*) FROM learning_cards c");
            filters(&mut sql, &query, query.deck_id, Utc::now());
            Ok(
                db.query_row(&sql.text, rusqlite::params_from_iter(&sql.params), |r| {
                    r.get(0)
                })?,
            )
        })
        .await
}

pub(in crate::learning) fn require_deck(db: &Connection, id: Uuid) -> DomainResult<()> {
    let exists: bool = db.query_row(
        "SELECT EXISTS (SELECT 1 FROM decks WHERE id = ?1)",
        [Id(id)],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(DomainError::missing())
    }
}

/// The card `id` on `db`, if there is one.
pub(in crate::learning) fn read_card(db: &Connection, id: Uuid) -> DomainResult<Option<CardRow>> {
    Ok(db
        .query_row(
            &format!("SELECT {CARD} FROM learning_cards c WHERE c.id = ?1"),
            [Id(id)],
            card_row,
        )
        .optional()?)
}

/// The tags and comments of the notes of the card `id`.
fn notes(db: &Connection, id: Uuid) -> DomainResult<Vec<(Vec<String>, String)>> {
    let live = db
        .prepare(&format!(
            "SELECT a.tags, a.comment FROM learning_cards c JOIN annotations a ON {NOTE_SCOPE}
             WHERE c.id = ?1 ORDER BY a.target_kind, a.id"
        ))?
        .query_map([Id(id)], |row| {
            Ok((row.get::<_, Json<Vec<String>>>(0)?.0, row.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if live.is_empty() {
        let archived: Option<String> = db.query_row(
            "SELECT json_extract(payload,'$.ndeck_annotations') FROM learning_cards WHERE id=?",
            [Id(id)],
            |r| r.get(0),
        )?;
        if let Some(archived) = archived {
            return Ok(serde_json::from_str(&archived).map_err(anyhow::Error::from)?);
        }
    }
    Ok(live)
}

pub(super) async fn card(library: &Store, id: Uuid) -> DomainResult<Option<CardRows>> {
    library
        .read(move |db| {
            let Some(row) = read_card(db, id)? else {
                return Ok(None);
            };
            let decks = db
                .prepare(
                    "SELECT d.id, d.name FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id
                     WHERE dc.card_id = ?1 ORDER BY nd_lower(d.name), d.id",
                )?
                .query_map([Id(id)], |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let notes = notes(db, id)?;
            let hold = study_holds(db, &[id], Utc::now())?
                .pop()
                .map(|(_, hold)| hold);
            Ok(Some(CardRows {
                row,
                decks,
                notes,
                hold,
            }))
        })
        .await
}

pub(in crate::learning) fn answer(db: &Connection, row: &CardRow) -> DomainResult<CardAnswer> {
    let Some(content) = row.decision() else {
        return Ok(row.anki_answer());
    };
    let mut notes = notes(db, row.id)?;
    notes.push((row.tags.clone(), String::new()));
    Ok(crate::learning::content::answer(content, notes))
}

#[cfg(test)]
#[path = "measurements.rs"]
mod measurements;
