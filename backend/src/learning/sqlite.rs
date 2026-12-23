//! Decks, card writes, deck memberships, duplicates, tags and topics on the
//! SQLite library.
//!
//! Each write holds the library's single write lock from `BEGIN IMMEDIATE`,
//! so PostgreSQL's row and deck locks and their lock order have no
//! counterpart. Payloads are compared as parsed JSON, as `jsonb IS DISTINCT
//! FROM` does: a transferred payload keeps PostgreSQL's key order and
//! spacing. Text orders compare by code point; PostgreSQL uses its
//! collation.

use super::{
    CardContent, CardPayload, CardRow, Deck, MAX_CARDS,
    card_writes::{CardConflictPolicy, CardWrite, WrittenCards, card_signature_sql},
    conflict,
    management::{
        AddDeckCards, AddDeckCardsResult, DUPLICATES, DeleteCards, DuplicateCard, DuplicateDeck,
        DuplicatePage, DuplicatePeer, MoveCards, MoveCardsResult, RemoveCards, ResolveDuplicate,
        duplicate_identity,
    },
    search::CardQuery,
    topics::{CardTags, CardTopic, next_tags},
};
use crate::domain_error::{DomainError, DomainResult};
use crate::sqlite_store::{
    Store, WriteTx,
    codec::{Id, Ids, Json, Micros},
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

/// Load membership totals without decoding card schedules. A deck containing
/// any Anki home needs the preset query, even if it also holds native cards.
pub(in crate::learning) const DECK: &str = "SELECT d.id,d.name,d.version,d.created_at,
        (SELECT count(*) FROM deck_cards dc WHERE dc.deck_id=d.id),
        EXISTS (SELECT 1 FROM deck_cards dc JOIN anki_card_homes h ON h.card_id=dc.card_id
                WHERE dc.deck_id=d.id)
    FROM decks d";

fn read_decks(db: &Connection, only: Option<Uuid>, now: DateTime<Utc>) -> DomainResult<Vec<Deck>> {
    let tail = if only.is_some() {
        "WHERE d.id=?1"
    } else {
        "ORDER BY d.created_at,d.id"
    };
    let mut statement = db.prepare_cached(&format!("{DECK} {tail}"))?;
    let mut native = Vec::new();
    let mut preset = Vec::new();
    let mut decks = statement
        .query_map(rusqlite::params_from_iter(only.map(Id)), |row| {
            let id = row.get::<_, Id>(0)?.0;
            let card_count = row.get(4)?;
            if card_count > 0 {
                if row.get::<_, bool>(5)? {
                    preset.push(id);
                } else {
                    native.push(id);
                }
            }
            Ok(Deck {
                id,
                name: row.get(1)?,
                version: row.get(2)?,
                created_at: row.get::<_, Micros>(3)?.0,
                card_count,
                due_count: 0,
                review_due_count: 0,
                new_count: 0,
                today_due_count: 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !native.is_empty() || !preset.is_empty() {
        super::reviews::sqlite::fill_deck_counts(
            db,
            &mut decks,
            &native,
            &preset,
            only,
            Micros(now),
        )?;
    }
    Ok(decks)
}

/// The columns [`card_row`] reads, of `learning_cards` aliased `c`.
pub(in crate::learning) const CARD: &str =
    "c.id, c.version, c.payload, c.due_at, c.review_count, c.anki_review_count,
    c.stability, c.difficulty, c.last_review, c.tags, c.tags_version";

pub(in crate::learning) fn card_row(row: &Row<'_>) -> rusqlite::Result<CardRow> {
    Ok(CardRow {
        id: row.get::<_, Id>(0)?.into(),
        version: row.get(1)?,
        payload: row.get::<_, Json<CardPayload>>(2)?.0,
        due_at: row.get::<_, Micros>(3)?.0,
        review_count: row.get(4)?,
        anki_review_count: row.get(5)?,
        stability: row.get(6)?,
        difficulty: row.get(7)?,
        last_review: row.get::<_, Option<Micros>>(8)?.map(|time| time.0),
        tags: row.get::<_, Json<Vec<String>>>(9)?.0,
        tags_version: row.get(10)?,
    })
}

fn card_tags(row: &Row<'_>) -> rusqlite::Result<CardTags> {
    Ok(CardTags {
        id: row.get::<_, Id>(0)?.into(),
        tags: row.get::<_, Json<Vec<String>>>(1)?.0,
        tags_version: row.get(2)?,
    })
}

fn read_deck(db: &Connection, id: Uuid, now: DateTime<Utc>) -> DomainResult<Deck> {
    read_decks(db, Some(id), now)?
        .pop()
        .ok_or_else(DomainError::missing)
}

pub(super) async fn require_deck(library: &Store, id: Uuid) -> DomainResult<()> {
    library
        .read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM decks WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if exists {
                Ok(())
            } else {
                Err(DomainError::missing())
            }
        })
        .await
}

fn check_deck_version(tx: &WriteTx<'_>, id: Uuid, expected_version: i64) -> DomainResult<()> {
    if expected_version < 0 {
        return Err(DomainError::invalid("expected_version must be nonnegative"));
    }
    let version: i64 = tx
        .query_row("SELECT version FROM decks WHERE id = ?1", [Id(id)], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or_else(DomainError::missing)?;
    if version != expected_version {
        return Err(conflict("Deck changed; reload it before trying again"));
    }
    Ok(())
}

pub(in crate::learning) fn check_deck_capacity(
    tx: &WriteTx<'_>,
    deck_id: Uuid,
) -> DomainResult<i64> {
    let total: i64 = tx.query_row(
        "SELECT count(*) FROM deck_cards WHERE deck_id = ?1",
        [Id(deck_id)],
        |row| row.get(0),
    )?;
    if total > MAX_CARDS {
        return Err(DomainError::invalid(
            "Deck exceeds 1000 cards; use another deck or narrow the filter",
        ));
    }
    Ok(total)
}

pub(in crate::learning) fn bump_decks(tx: &WriteTx<'_>, ids: &[Uuid]) -> DomainResult<()> {
    tx.execute(
        "UPDATE decks SET version = version + 1
         WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
        [Ids(ids)],
    )?;
    Ok(())
}

pub(super) async fn list_decks(library: &Store) -> DomainResult<Vec<Deck>> {
    library.read(|db| read_decks(db, None, Utc::now())).await
}

pub(super) async fn insert_deck(library: &Store, name: String) -> DomainResult<Deck> {
    library
        .write(move |tx| {
            let id = Uuid::new_v4();
            let now = tx.now();
            tx.execute(
                "INSERT INTO decks (id, name, created_at) VALUES (?1, ?2, ?3)",
                params![Id(id), name, Micros(now)],
            )?;
            read_deck(tx, id, now)
        })
        .await
}

pub(super) async fn update_deck(
    library: &Store,
    id: Uuid,
    expected_version: i64,
    name: String,
) -> DomainResult<Deck> {
    library
        .write(move |tx| {
            check_deck_version(tx, id, expected_version)?;
            tx.execute(
                "UPDATE decks SET name = ?2, version = version + 1 WHERE id = ?1",
                params![Id(id), name],
            )?;
            read_deck(tx, id, tx.now())
        })
        .await
}

/// Deleting a deck removes its memberships. Cards, reviews and saved positions stay in the
/// library.
pub(super) async fn remove_deck(
    library: &Store,
    id: Uuid,
    expected_version: i64,
) -> DomainResult<()> {
    library
        .write(move |tx| {
            check_deck_version(tx, id, expected_version)?;
            tx.execute("DELETE FROM decks WHERE id = ?1", [Id(id)])?;
            Ok(())
        })
        .await
}

fn update_card_tags(
    tx: &WriteTx<'_>,
    card: &mut CardTags,
    add: &BTreeSet<String>,
    remove: &BTreeSet<String>,
) -> DomainResult<()> {
    if let Some(next) = next_tags(card, add, remove)? {
        *card = tx
            .prepare_cached(
                "UPDATE learning_cards SET tags = ?2, tags_version = tags_version + 1
                 WHERE id = ?1 RETURNING id, tags, tags_version",
            )?
            .query_row(params![Id(card.id), Json(next)], card_tags)?;
    }
    Ok(())
}

/// [`write_cards_with_policy`](super::write_cards_with_policy) on the library.
pub(super) async fn write_cards(
    library: &Store,
    deck_id: Uuid,
    unique: BTreeMap<String, (CardContent, BTreeSet<String>)>,
    policy: CardConflictPolicy,
) -> DomainResult<WrittenCards> {
    library
        .write(move |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM decks WHERE id = ?1)",
                [Id(deck_id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            let now = Micros(tx.now());
            let mut cards = BTreeMap::new();
            for (signature, (content, tags)) in unique {
                let payload = serde_json::to_value(&content).map_err(anyhow::Error::from)?;
                let existing: Option<(Id, Json<Value>)> = tx
                    .prepare_cached("SELECT id, payload FROM learning_cards WHERE signature = ?1")?
                    .query_row([&signature], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?;
                let (card_id, changed) = match existing {
                    None => {
                        let id = Uuid::new_v4();
                        let mut insert = tx.prepare_cached(
                            "INSERT INTO learning_cards (id, signature, payload, due_at,
                                 created_at, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?4, ?4)",
                        )?;
                        insert.execute(params![Id(id), signature, Json(&payload), now])?;
                        (id, false)
                    }
                    Some((Id(id), Json(stored))) => match policy {
                        CardConflictPolicy::UpdatePayload if stored != payload => {
                            // No FSRS fields are overwritten.
                            let mut update = tx.prepare_cached(
                                "UPDATE learning_cards SET payload = ?2, version = version + 1,
                                     updated_at = ?3
                                 WHERE id = ?1",
                            )?;
                            update.execute(params![Id(id), Json(&payload), now])?;
                            (id, true)
                        }
                        // Portable imports retain any richer local source
                        // provenance on existing cards.
                        _ => (id, false),
                    },
                };
                if !tags.is_empty() {
                    let mut card = tx
                        .prepare_cached(
                            "SELECT id, tags, tags_version FROM learning_cards WHERE id = ?1",
                        )?
                        .query_row([Id(card_id)], card_tags)?;
                    update_card_tags(tx, &mut card, &tags, &BTreeSet::new())?;
                }
                let added = tx
                    .prepare_cached(
                        "INSERT INTO deck_cards (deck_id, card_id) VALUES (?1, ?2)
                         ON CONFLICT DO NOTHING",
                    )?
                    .execute(params![Id(deck_id), Id(card_id)])?
                    == 1;
                cards.insert(
                    signature,
                    CardWrite {
                        id: card_id,
                        added,
                        changed,
                    },
                );
            }
            let total = check_deck_capacity(tx, deck_id)?;
            if cards.values().any(|card| card.added) {
                bump_decks(tx, &[deck_id])?;
            }
            Ok(WrittenCards { cards, total })
        })
        .await
}

/// Remove `cards` from `deck_id`; every one must be a member.
fn remove_memberships(tx: &WriteTx<'_>, deck_id: Uuid, cards: &[Uuid]) -> DomainResult<()> {
    tx.execute(
        "INSERT INTO removed_deck_memberships(deck_id,card_id)
         SELECT deck_id,card_id FROM deck_cards
         WHERE deck_id=?1 AND card_id IN (SELECT unhex(value) FROM json_each(?2))
         ON CONFLICT DO NOTHING",
        params![Id(deck_id), Ids(cards)],
    )?;
    let removed = tx.execute(
        "DELETE FROM deck_cards
         WHERE deck_id = ?1 AND card_id IN (SELECT unhex(value) FROM json_each(?2))",
        params![Id(deck_id), Ids(cards)],
    )?;
    if removed != cards.len() {
        return Err(conflict("Card selection changed; reload the deck"));
    }
    Ok(())
}

/// Add the existing cards among `ids` to `deck_id`; how many were not
/// members yet.
fn insert_memberships(tx: &WriteTx<'_>, deck_id: Uuid, ids: &[Uuid]) -> DomainResult<usize> {
    let added = tx.execute(
        "INSERT INTO deck_cards (deck_id, card_id)
         SELECT ?1, id FROM learning_cards WHERE id IN (SELECT unhex(value) FROM json_each(?2))
         ON CONFLICT DO NOTHING",
        params![Id(deck_id), Ids(ids)],
    )?;
    check_deck_capacity(tx, deck_id)?;
    Ok(added)
}

/// [`add_deck_cards`](super::management::add_deck_cards) on the library.
pub(super) async fn add_deck_cards(
    library: &Store,
    id: Uuid,
    body: AddDeckCards,
) -> DomainResult<AddDeckCardsResult> {
    library
        .write(move |tx| {
            check_deck_version(tx, id, body.expected_version)?;
            let cards: usize = tx.query_row(
                "SELECT count(*) FROM learning_cards
                 WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
                [Ids(&body.card_ids)],
                |row| row.get(0),
            )?;
            if cards != body.card_ids.len() {
                return Err(conflict("Card selection changed; reload the cards"));
            }
            let added = insert_memberships(tx, id, &body.card_ids)?;
            if added > 0 {
                bump_decks(tx, &[id])?;
            }
            Ok(AddDeckCardsResult {
                added,
                already_in_target: cards - added,
            })
        })
        .await
}

/// [`move_cards`](super::management::move_cards) on the library.
pub(super) async fn move_cards(
    library: &Store,
    source_id: Uuid,
    body: MoveCards,
) -> DomainResult<MoveCardsResult> {
    library
        .write(move |tx| {
            // PostgreSQL locks the decks in id order, so the first one in
            // that order reports its error.
            let mut decks = [
                (source_id, body.source_version),
                (body.target_id, body.target_version),
            ];
            decks.sort_unstable_by_key(|&(id, _)| id);
            for (id, version) in decks {
                check_deck_version(tx, id, version)?;
            }
            remove_memberships(tx, source_id, &body.card_ids)?;
            let added = insert_memberships(tx, body.target_id, &body.card_ids)?;
            let mut changed = vec![source_id];
            if added > 0 {
                changed.push(body.target_id);
            }
            bump_decks(tx, &changed)?;
            Ok(MoveCardsResult {
                moved: body.card_ids.len(),
                already_in_target: body.card_ids.len() - added,
            })
        })
        .await
}

/// [`remove_cards`](super::management::remove_cards) on the library.
pub(super) async fn remove_cards(library: &Store, id: Uuid, body: RemoveCards) -> DomainResult<()> {
    library
        .write(move |tx| {
            check_deck_version(tx, id, body.expected_version)?;
            remove_memberships(tx, id, &body.card_ids)?;
            bump_decks(tx, &[id])
        })
        .await
}

fn memberships(db: &Connection, cards: &[Uuid]) -> DomainResult<BTreeSet<(Uuid, Uuid)>> {
    Ok(db
        .prepare(
            "SELECT card_id, deck_id FROM deck_cards
             WHERE card_id IN (SELECT unhex(value) FROM json_each(?1))",
        )?
        .query_map([Ids(cards)], |row| {
            Ok((row.get::<_, Id>(0)?.into(), row.get::<_, Id>(1)?.into()))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// [`delete_cards`](super::management::delete_cards) on the library: the
/// cards' memberships, reviews and attempts cascade.
pub(super) async fn delete_cards(
    library: &Store,
    body: DeleteCards,
    expected_memberships: BTreeSet<(Uuid, Uuid)>,
    decks: Vec<Uuid>,
) -> DomainResult<()> {
    library
        .write(move |tx| {
            let ids: Vec<_> = body.cards.iter().map(|card| card.id).collect();
            let versions: HashMap<Uuid, i64> = tx
                .prepare(
                    "SELECT id, version FROM learning_cards
                     WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
                )?
                .query_map([Ids(&ids)], |row| {
                    Ok((row.get::<_, Id>(0)?.into(), row.get(1)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let changed = || conflict("Cards or deck memberships changed; reload the cards");
            if body
                .cards
                .iter()
                .any(|card| versions.get(&card.id) != Some(&card.version))
            {
                return Err(changed());
            }
            if memberships(tx, &ids)? != expected_memberships {
                return Err(changed());
            }
            tx.execute(
                "DELETE FROM learning_cards WHERE id IN (SELECT unhex(value) FROM json_each(?1))",
                [Ids(&ids)],
            )?;
            bump_decks(tx, &decks)
        })
        .await
}

/// Each card's duplicate identity, [`card_signature`](super::card_signature)
/// of its decision; NULL for an Anki card. `->` keeps JSON false as `false`
/// where `->>` would turn it into 0.
const IDENTITIES: &str = concat!(
    "WITH identities AS (
         SELECT id, ",
    card_signature_sql!(
        "(payload ->> '$.position.position_id')",
        "(payload ->> '$.position.gnubg_match_id')",
        "(payload ->> '$.kind')",
        "payload -> '$.position.cube_enabled' = 'false'"
    ),
    " AS identity
         FROM learning_cards
     ), copies AS (
         SELECT identity, count(*) AS copies
         FROM identities WHERE identity IS NOT NULL
         GROUP BY identity HAVING count(*) > 1
     )"
);

/// The cards that share an identity or belong to more than one deck.
const MATCHING: &str = "FROM identities i LEFT JOIN copies USING (identity)
     WHERE copies.copies IS NOT NULL OR EXISTS (
         SELECT 1 FROM deck_cards WHERE card_id = i.id LIMIT -1 OFFSET 1
     )";

/// [`duplicates`](super::management::duplicates) on the library.
pub(super) async fn duplicates(
    library: &Store,
    after: Option<Uuid>,
    offset: Option<i64>,
) -> DomainResult<DuplicatePage> {
    library
        .read(move |db| {
            let total = match offset {
                Some(_) => Some(db.query_row(
                    &format!("{IDENTITIES} SELECT count(*) {MATCHING}"),
                    [],
                    |row| row.get(0),
                )?),
                None => None,
            };
            let mut rows: Vec<(CardRow, Option<String>, i64)> = db
                .prepare(&format!(
                    "{IDENTITIES}, matching AS (
                         SELECT i.id, copies.identity, coalesce(copies.copies, 1) AS copies
                         {MATCHING}
                     )
                     SELECT {CARD}, m.identity, m.copies
                     FROM matching m JOIN learning_cards c ON c.id = m.id
                     WHERE ?1 IS NULL OR m.id > ?1 ORDER BY m.id LIMIT ?2 OFFSET ?3"
                ))?
                .query_map(
                    params![after.map(Id), (DUPLICATES + 1) as i64, offset.unwrap_or(0)],
                    |row| Ok((card_row(row)?, row.get(11)?, row.get(12)?)),
                )?
                .collect::<rusqlite::Result<_>>()?;
            let more = rows.len() > DUPLICATES;
            rows.truncate(DUPLICATES);
            let ids: Vec<_> = rows.iter().map(|(row, ..)| row.id).collect();
            let mut decks: HashMap<Uuid, Vec<DuplicateDeck>> = HashMap::new();
            let mut statement = db.prepare(
                "SELECT dc.card_id, d.id, d.name, d.version FROM deck_cards dc
                 JOIN decks d ON d.id = dc.deck_id
                 WHERE dc.card_id IN (SELECT unhex(value) FROM json_each(?1))
                 ORDER BY nd_lower(d.name), d.id",
            )?;
            let mut found = statement.query([Ids(&ids)])?;
            while let Some(row) = found.next()? {
                decks
                    .entry(row.get::<_, Id>(0)?.into())
                    .or_default()
                    .push(DuplicateDeck {
                        id: row.get::<_, Id>(1)?.into(),
                        name: row.get(2)?,
                        version: row.get(3)?,
                    });
            }
            let keys: Vec<String> = rows
                .iter()
                .filter_map(|(_, identity, _)| identity.clone())
                .collect();
            let mut peers = HashMap::<String, Vec<DuplicatePeer>>::new();
            if offset.is_some() && !keys.is_empty() {
                let mut statement = db.prepare(&format!(
                    "{IDENTITIES} SELECT i.identity, c.id, c.version,
                         c.review_count + c.anki_review_count
                     FROM identities i JOIN learning_cards c ON c.id = i.id
                     WHERE i.identity IN (SELECT value FROM json_each(?1)) ORDER BY c.id"
                ))?;
                let mut found = statement.query([Json(&keys)])?;
                while let Some(row) = found.next()? {
                    peers.entry(row.get(0)?).or_default().push(DuplicatePeer {
                        id: row.get::<_, Id>(1)?.into(),
                        version: row.get(2)?,
                        review_count: row.get(3)?,
                    });
                }
            }
            let items = rows
                .into_iter()
                .map(|(row, identity, copies)| DuplicateCard {
                    card: row.question(),
                    decks: decks.remove(&row.id).unwrap_or_default(),
                    duplicate_key: identity,
                    copies,
                })
                .collect();
            Ok(DuplicatePage {
                items,
                next_cursor: ids.last().copied().filter(|_| more),
                total,
                peers,
            })
        })
        .await
}

fn deck_memberships(db: &Connection, card_id: Uuid) -> DomainResult<Vec<Uuid>> {
    Ok(db
        .prepare("SELECT deck_id FROM deck_cards WHERE card_id = ?1 ORDER BY deck_id")?
        .query_map([Id(card_id)], |row| row.get::<_, Id>(0).map(Uuid::from))?
        .collect::<rusqlite::Result<_>>()?)
}

/// [`resolve_duplicate`](super::management::resolve_duplicate) on the
/// library.
pub(super) async fn resolve_duplicate(library: &Store, body: ResolveDuplicate) -> DomainResult<()> {
    library
        .write(move |tx| {
            let affected = deck_memberships(tx, body.delete_id)?;
            let mut candidates: HashMap<Uuid, (String, CardPayload, i64)> = tx
                .prepare(
                    "SELECT id, signature, payload, version FROM learning_cards
                     WHERE id IN (?1, ?2)",
                )?
                .query_map(params![Id(body.keep_id), Id(body.delete_id)], |row| {
                    Ok((
                        row.get::<_, Id>(0)?.into(),
                        (
                            row.get(1)?,
                            row.get::<_, Json<CardPayload>>(2)?.0,
                            row.get(3)?,
                        ),
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let changed = || conflict("Cards or deck memberships changed; reload duplicates");
            let keep = candidates.remove(&body.keep_id).ok_or_else(changed)?;
            let delete = candidates.remove(&body.delete_id).ok_or_else(changed)?;
            if keep.2 != body.keep_version || delete.2 != body.delete_version {
                return Err(changed());
            }
            let identity = duplicate_identity(&keep.1, &delete.1)?;
            tx.execute(
                "INSERT INTO deck_cards (deck_id, card_id)
                 SELECT deck_id, ?1 FROM deck_cards WHERE card_id = ?2 ON CONFLICT DO NOTHING",
                params![Id(body.keep_id), Id(body.delete_id)],
            )?;
            tx.execute(
                "DELETE FROM learning_cards WHERE id = ?1",
                [Id(body.delete_id)],
            )?;
            if delete.0 == identity {
                tx.execute(
                    "UPDATE learning_cards SET signature = ?2 WHERE id = ?1",
                    params![Id(body.keep_id), identity],
                )?;
            }
            bump_decks(tx, &affected)
        })
        .await
}

/// [`suggest_tags`](super::topics::suggest_tags) on the library.
pub(super) async fn suggest_tags(library: &Store) -> DomainResult<Vec<String>> {
    library
        .read(|db| {
            Ok(db
                .prepare(
                    "SELECT DISTINCT tag.value FROM learning_cards c, json_each(c.tags) tag
                     ORDER BY 1 LIMIT 500",
                )?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// [`edit_tags`](super::topics::edit_tags) on the library, with the
/// validated request.
pub(super) async fn edit_tags(
    library: &Store,
    expected: BTreeMap<Uuid, i64>,
    add: BTreeSet<String>,
    remove: BTreeSet<String>,
) -> DomainResult<Vec<CardTags>> {
    library
        .write(move |tx| {
            let ids: Vec<_> = expected.keys().copied().collect();
            let mut cards: Vec<CardTags> = tx
                .prepare(
                    "SELECT id, tags, tags_version FROM learning_cards
                     WHERE id IN (SELECT unhex(value) FROM json_each(?1)) ORDER BY signature",
                )?
                .query_map([Ids(&ids)], card_tags)?
                .collect::<rusqlite::Result<_>>()?;
            if cards.len() != expected.len() {
                return Err(DomainError::missing());
            }
            for card in &mut cards {
                if expected[&card.id] != card.tags_version {
                    return Err(conflict("Card tags changed; reload them"));
                }
                update_card_tags(tx, card, &add, &remove)?;
            }
            Ok(cards)
        })
        .await
}

fn topic(row: &Row<'_>) -> rusqlite::Result<CardTopic> {
    Ok(CardTopic {
        id: row.get::<_, Id>(0)?.into(),
        name: row.get(1)?,
        filter: row.get::<_, Json<CardQuery>>(2)?.0,
    })
}

/// [`list_topics`](super::topics::list_topics) on the library.
pub(super) async fn list_topics(library: &Store) -> DomainResult<Vec<CardTopic>> {
    library
        .read(|db| {
            Ok(db
                .prepare(
                    "SELECT id, name, filter FROM card_topics
                     ORDER BY nd_lower(name), id LIMIT 200",
                )?
                .query_map([], topic)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// [`save_topic`](super::topics::save_topic) on the library, with the
/// validated name and filter.
pub(super) async fn save_topic(
    library: &Store,
    name: String,
    filter: CardQuery,
) -> DomainResult<CardTopic> {
    library
        .write(move |tx| {
            let count: i64 =
                tx.query_row("SELECT count(*) FROM card_topics", [], |row| row.get(0))?;
            if count >= 200 {
                return Err(DomainError::invalid("At most 200 topics are allowed"));
            }
            tx.query_row(
                "INSERT INTO card_topics (id, name, filter) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO NOTHING RETURNING id, name, filter",
                params![Id(Uuid::new_v4()), name, Json(&filter)],
                topic,
            )
            .optional()?
            .ok_or_else(|| conflict("A topic with this name already exists"))
        })
        .await
}

/// [`delete_topic`](super::topics::delete_topic) on the library.
pub(super) async fn delete_topic(library: &Store, id: Uuid) -> DomainResult<()> {
    library
        .write(move |tx| {
            if tx.execute("DELETE FROM card_topics WHERE id = ?1", [Id(id)])? == 0 {
                return Err(DomainError::missing());
            }
            Ok(())
        })
        .await
}

#[cfg(test)]
mod deck_tests;

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::backgammon::initial_board;
    use crate::game_plan::GamePlan;
    use crate::learning::{CardQuery, CardTableSort, LearningPreferences};
    use crate::library::test_support::{MISSING_GNUBG, OnLibrary};
    use chrono::Duration;

    pub(in crate::learning) fn sample_checker_payload(sig: &str) -> String {
        serde_json::json!({
            "kind": "checker",
            "position": {
                "id": Uuid::new_v4(),
                "match_uuid": Uuid::new_v4(),
                "ordinal": 1,
                "game_no": 1,
                "ply": 1,
                "player": 0,
                "dice": [3, 1],
                "board": initial_board().to_vec(),
                "position_id": "4HPwATDgc/ABMA",
                "gnubg_match_id": "cAgAAAAAAAAA",
                "cube_enabled": true,
                "notation": ""
            },
            "players": ["Alice", "Bob"],
            "prompt": format!("Prompt {sig}"),
            "solution": {
                "engine": "neongammon",
                "plies": 2,
                "candidates": [],
                "decision": null
            },
            "played": "8/5 6/5",
            "source": {
                "kind": "match",
                "job_id": null,
                "analysis_id": null,
                "imported_analysis_id": null,
                "match_id": Uuid::new_v4(),
                "position_id": null,
                "game_no": 1,
                "decision_no": 1
            }
        })
        .to_string()
    }

    #[tokio::test]
    async fn deck_due_split_reconciles_review_due_new_and_daily_cap() {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let deck = library
            .facade
            .create_deck("Opening Drills".into())
            .await
            .unwrap();
        let now = Utc::now();

        store
            .write(move |tx| -> DomainResult<()> {
                let insert = |sig: &str,
                              review_count: i64,
                              due_at: DateTime<Utc>,
                              stability: Option<f64>|
                 -> rusqlite::Result<()> {
                    let id = Uuid::new_v4();
                    let (stab, diff, last_rev) = if let Some(s) = stability {
                        (
                            Some(s),
                            Some(5.0_f64),
                            Some(Micros(now - Duration::days(1))),
                        )
                    } else {
                        (None, None, None)
                    };
                    tx.execute(
                        "INSERT INTO learning_cards
                         (id, signature, payload, stability, difficulty, last_review, due_at,
                          review_count, created_at, updated_at, tags)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, '[]')",
                        params![
                            Id(id),
                            sig,
                            sample_checker_payload(sig),
                            stab,
                            diff,
                            last_rev,
                            Micros(due_at),
                            review_count,
                            Micros(now),
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO deck_cards (deck_id, card_id) VALUES (?1, ?2)",
                        params![Id(deck.id), Id(id)],
                    )?;
                    Ok(())
                };
                // 2 due review cards
                insert("rev-due-1", 3, now - Duration::hours(2), Some(4.2))?;
                insert("rev-due-2", 2, now - Duration::minutes(10), Some(3.1))?;
                // 1 future review card
                insert("rev-future", 4, now + Duration::days(3), Some(10.0))?;
                // 5 new cards
                for i in 0..5 {
                    insert(&format!("new-{i}"), 0, now - Duration::minutes(1), None)?;
                }
                Ok(())
            })
            .await
            .unwrap();

        library
            .facade
            .update_learning_preferences(LearningPreferences {
                new_cards_per_day: 3,
            })
            .await
            .unwrap();
        let decks = library.facade.list_decks().await.unwrap();
        let got = decks.iter().find(|d| d.id == deck.id).unwrap();
        assert_eq!(got.card_count, 8);
        assert_eq!(got.review_due_count, 2);
        assert_eq!(got.new_count, 5);
        assert_eq!(got.due_count, 7);
        assert_eq!(got.today_due_count, 5, "2 review due + 3 capped new");

        library
            .facade
            .update_learning_preferences(LearningPreferences {
                new_cards_per_day: 1,
            })
            .await
            .unwrap();
        let decks2 = library.facade.list_decks().await.unwrap();
        let single = decks2.iter().find(|d| d.id == deck.id).unwrap();
        assert_eq!(single.review_due_count, 2);
        assert_eq!(single.new_count, 5);
        assert_eq!(single.today_due_count, 3, "2 review due + 1 capped new");
        library.close().await;
    }

    #[tokio::test]
    async fn undo_restores_checked_attempt_and_excludes_it_from_rated_accuracy() {
        use crate::learning::{CardAttemptRequest, Rating, ReviewCard, reviews};
        use crate::practice::evaluation::{
            PracticeAnswer, PracticeEvaluation, PracticeProvenance, PracticeProvenanceKind,
            PracticeVerdict,
        };
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let deck = library
            .facade
            .create_deck("Checked".into())
            .await
            .unwrap()
            .id;
        let id = Uuid::new_v4();
        store.write(move |tx|->DomainResult<()>{
            tx.execute("INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at) VALUES(?1,'checked',?2,?3,?3,?3)",
                params![Id(id),sample_checker_payload("checked"),Micros(tx.now())])?;
            tx.execute("INSERT INTO deck_cards(deck_id,card_id) VALUES(?1,?2)",params![Id(deck),Id(id)])?;
            Ok(())
        }).await.unwrap();
        let question = library.facade.practice_mixed().await.unwrap().card.unwrap();
        assert_eq!(question.id, id);
        let request = CardAttemptRequest {
            expected_version: question.version,
            request_id: Uuid::new_v4(),
            answer: PracticeAnswer::Checker { steps: vec![] },
        };
        let evaluation = PracticeEvaluation {
            verdict: PracticeVerdict::Error,
            chosen: "13/10 6/5".into(),
            best: "8/5 6/5".into(),
            chosen_equity: None,
            best_equity: None,
            equity_loss: 0.06,
            provenance: PracticeProvenance {
                kind: PracticeProvenanceKind::Stored,
                engine: None,
                plies: None,
            },
            cube_evaluation: None,
        };
        let attempt = reviews::sqlite::finish_attempt(store, id, request, evaluation)
            .await
            .unwrap();
        let session_id = attempt.revealed.session_id;
        let (_, receipt) = library
            .facade
            .grade_with_undo(
                id,
                ReviewCard {
                    session_id,
                    request_id: Uuid::new_v4(),
                    rating: Rating::Good,
                },
            )
            .await
            .unwrap();
        let stats = library.facade.study_overview().await.unwrap().activity;
        assert_eq!(
            (stats.checked_7d, stats.correct_7d, stats.mean_loss_7d),
            (1, 0, Some(0.06))
        );
        library.facade.undo_rating(receipt.unwrap()).await.unwrap();
        let restored = library
            .facade
            .next_fsrs_card(deck)
            .await
            .unwrap()
            .active_attempt
            .unwrap();
        assert_ne!(restored.revealed.session_id, session_id);
        assert_eq!(restored.evaluation.verdict, PracticeVerdict::Error);
        assert_eq!(
            library
                .facade
                .study_overview()
                .await
                .unwrap()
                .activity
                .checked_7d,
            0
        );
        library.close().await;
    }

    #[tokio::test]
    async fn learning_summary_computes_fsrs_retention_streak_and_upcoming_7d() {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let deck = library
            .facade
            .create_deck("Retention Deck".into())
            .await
            .unwrap();
        // Keep the three reviews on the same local date even when the test
        // runs in the first half hour after midnight.
        let now = crate::learning::daily::local_day_start() + Duration::hours(12);

        store
            .write(move |tx| -> DomainResult<()> {
                let make_card = |sig: &str, due_at: DateTime<Utc>, reviews: i64| -> Uuid {
                    let id = Uuid::new_v4();
                    tx.execute(
                        "INSERT INTO learning_cards
                         (id, signature, payload, stability, difficulty, last_review, due_at,
                          review_count, created_at, updated_at, tags)
                         VALUES (?1, ?2, ?3, 5.0, 4.5, ?4, ?5, ?6, ?4, ?4, '[]')",
                        params![
                            Id(id),
                            sig,
                            sample_checker_payload(sig),
                            Micros(now - Duration::days(2)),
                            Micros(due_at),
                            reviews,
                        ],
                    )
                    .unwrap();
                    tx.execute(
                        "INSERT INTO deck_cards (deck_id, card_id) VALUES (?1, ?2)",
                        params![Id(deck.id), Id(id)],
                    )
                    .unwrap();
                    id
                };

                let c_today = make_card("due-today", now - Duration::minutes(5), 2);
                let _c_d1 = make_card("due-d1", now + Duration::days(1), 2);
                let _c_d3 = make_card("due-d3", now + Duration::days(3), 2);
                let _c_d10 = make_card("due-d10", now + Duration::days(10), 2);

                let add_review = |rating: &str, at: DateTime<Utc>| {
                    let sess = Uuid::new_v4();
                    let req = Uuid::new_v4();
                    tx.execute(
                        "INSERT INTO review_sessions (id, card_id, card_version, expires_at)
                         VALUES (?1, ?2, 0, ?3)",
                        params![Id(sess), Id(c_today), Micros(at + Duration::hours(1))],
                    )
                    .unwrap();
                    tx.execute(
                        "INSERT INTO card_reviews
                         (card_id, request_id, session_id, rating, result, reviewed_at)
                         VALUES (?1, ?2, ?3, ?4, '{}', ?5)",
                        params![Id(c_today), Id(req), Id(sess), rating, Micros(at)],
                    )
                    .unwrap();
                };

                // 3 reviews today (2 good, 1 again), 1 yesterday (hard), 1 two days ago (easy),
                // and 1 ten days ago (outside 7-day window).
                add_review("good", now - Duration::minutes(30));
                add_review("good", now - Duration::minutes(20));
                add_review("again", now - Duration::minutes(10));
                add_review("hard", now - Duration::days(1));
                add_review("easy", now - Duration::days(2));
                add_review("again", now - Duration::days(10));
                Ok(())
            })
            .await
            .unwrap();

        let sum = library.facade.study_overview().await.unwrap();
        assert_eq!(sum.reviews_today, 3);
        assert_eq!(&sum.activity.ratings[25..], &[1, 1, 3]);
        assert_eq!(sum.streak_days, 3);
        let retention = sum.retention_7d.expect("7d retention present");
        assert!(
            (retention - 0.8).abs() < 1e-9,
            "expected 4/5 = 0.8, got {retention}"
        );
        assert_eq!(sum.activity.upcoming.iter().sum::<u64>(), 4);
        assert_eq!(sum.activity.ratings.iter().sum::<u64>(), 6);
        assert_eq!(sum.activity.checked_7d, 0);
        let difficult = CardQuery {
            status: Some(crate::learning::CardReviewState::Difficult),
            ..Default::default()
        };
        assert_eq!(library.facade.count_cards(difficult).await.unwrap(), 1);
        assert_eq!(sum.upcoming_7d[0], 1, "1 due today");
        assert_eq!(sum.upcoming_7d.iter().sum::<u64>(), 3, "today + d1 + d3");
        library.close().await;
    }

    #[tokio::test]
    async fn card_search_sorted_supports_due_review_count_and_created_at_and_exposes_fsrs_fields() {
        let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        let store = library.store();
        let deck = library
            .facade
            .create_deck("Sort Deck".into())
            .await
            .unwrap();
        let now = Utc::now();

        let (id_a, id_b, id_c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        store
            .write(move |tx| -> DomainResult<()> {
                let rows = [
                    (
                        id_a,
                        "card-a",
                        5_i64,
                        now + Duration::days(5),
                        now - Duration::days(3),
                        Some(12.5_f64),
                        Some(4.2_f64),
                    ),
                    (
                        id_b,
                        "card-b",
                        1_i64,
                        now - Duration::hours(1),
                        now - Duration::days(1),
                        Some(2.0_f64),
                        Some(6.1_f64),
                    ),
                    (
                        id_c,
                        "card-c",
                        9_i64,
                        now + Duration::days(1),
                        now - Duration::days(2),
                        Some(20.0_f64),
                        Some(3.4_f64),
                    ),
                ];
                for (id, sig, rev, due, created, stab, diff) in rows {
                    tx.execute(
                        "INSERT INTO learning_cards
                         (id, signature, payload, stability, difficulty, last_review, due_at,
                          review_count, created_at, updated_at, tags)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, '[\"blitz\"]')",
                        params![
                            Id(id),
                            sig,
                            sample_checker_payload(sig),
                            stab,
                            diff,
                            Micros(created),
                            Micros(due),
                            rev,
                            Micros(created),
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO deck_cards (deck_id, card_id) VALUES (?1, ?2)",
                        params![Id(deck.id), Id(id)],
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();

        let by_due = library
            .facade
            .card_window(
                CardQuery {
                    deck_id: Some(deck.id),
                    ..Default::default()
                },
                Some((CardTableSort::DueAt, false)),
            )
            .await
            .unwrap();
        let due_ids: Vec<Uuid> = by_due.items.iter().map(|i| i.card.id).collect();
        assert_eq!(due_ids, vec![id_b, id_c, id_a]);

        // Verify FSRS metadata + classified game_plan are exposed on CardQuestion
        let first = &by_due.items[0].card;
        assert_eq!(first.stability, Some(2.0));
        assert_eq!(first.difficulty, Some(6.1));
        assert!(first.last_review.is_some());
        assert_eq!(first.game_plan, Some(GamePlan::Opening));

        let by_reviews = library
            .facade
            .card_window(
                CardQuery {
                    deck_id: Some(deck.id),
                    ..Default::default()
                },
                Some((CardTableSort::ReviewCount, true)),
            )
            .await
            .unwrap();
        let rev_ids: Vec<Uuid> = by_reviews.items.iter().map(|i| i.card.id).collect();
        assert_eq!(rev_ids, vec![id_c, id_a, id_b]);

        let by_created = library
            .facade
            .card_window(
                CardQuery {
                    deck_id: Some(deck.id),
                    ..Default::default()
                },
                Some((CardTableSort::CreatedAt, true)),
            )
            .await
            .unwrap();
        let created_ids: Vec<Uuid> = by_created.items.iter().map(|i| i.card.id).collect();
        assert_eq!(created_ids, vec![id_b, id_c, id_a]);

        library.close().await;
    }
}
