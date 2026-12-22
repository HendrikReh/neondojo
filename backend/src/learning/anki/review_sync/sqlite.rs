//! Review sync on the SQLite library.
//!
//! The reconciliation runs in one write, which holds the library's single
//! write lock: PostgreSQL's deck, card and link locks and the advisory lock
//! on export ids have no counterpart.

use super::*;
use crate::{
    learning::sqlite::{CARD, card_row},
    sqlite_store::{
        Store, WriteTx,
        codec::{Id, Ids, Micros},
    },
};
use rusqlite::params;

/// [`deck_card_rows`](super::cards) on the library.
pub(super) async fn deck_card_rows(library: &Store, id: Uuid) -> DomainResult<Vec<CardRow>> {
    library
        .read(move |db| {
            let exists: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM decks WHERE id = ?1)",
                [Id(id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            Ok(db
                .prepare(&format!(
                    "SELECT {CARD} FROM learning_cards c JOIN deck_cards dc ON dc.card_id = c.id
                     WHERE dc.deck_id = ?1 LIMIT ?2"
                ))?
                .query_map(params![Id(id), MAX_CARDS + 1], card_row)?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
}

/// Whether `link` still links the deck `id` to Anki.
pub(super) async fn linked(library: &Store, id: Uuid, link: Uuid) -> DomainResult<bool> {
    library
        .read(move |db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM anki_auto_sync WHERE deck_id = ?1 AND link_id = ?2)",
                params![Id(id), Id(link)],
                |row| row.get(0),
            )?)
        })
        .await
}

/// Count `sent` reviews towards the link `link` of the deck `id`.
pub(super) async fn count_sent(
    library: &Store,
    id: Uuid,
    link: Uuid,
    sent: i64,
) -> DomainResult<()> {
    library
        .write_background(move |tx| {
            tx.execute(
                "UPDATE anki_auto_sync SET sent_reviews = sent_reviews + ?3
                 WHERE deck_id = ?1 AND link_id = ?2",
                params![Id(id), Id(link), sent],
            )?;
            Ok(())
        })
        .await
}

fn local_review(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalReview> {
    Ok(LocalReview {
        card_id: row.get::<_, Id>(0)?.0,
        request_id: row.get::<_, Id>(1)?.0,
        rating: row.get(2)?,
        reviewed_at: row.get::<_, Micros>(3)?.0,
        interval: row.get(4)?,
        difficulty: row.get(5)?,
        previous_interval: row.get(6)?,
        export_id: row.get(7)?,
    })
}

pub(super) async fn reconcile(
    library: &Store,
    deck_id: Uuid,
    matched: HashMap<Uuid, String>,
    remote: HashMap<i64, RemoteReview>,
    auto_link: Option<Uuid>,
) -> DomainResult<(usize, Vec<OutgoingReview>)> {
    library
        .write_background(move |tx| {
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM decks WHERE id = ?1)",
                [Id(deck_id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::missing());
            }
            if let Some(link) = auto_link {
                let linked: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM anki_auto_sync
                         WHERE deck_id = ?1 AND link_id = ?2)",
                    params![Id(deck_id), Id(link)],
                    |row| row.get(0),
                )?;
                if !linked {
                    return Err(conflict(
                        "The automatic Anki link changed during synchronization",
                    ));
                }
            }
            let ids = matched.keys().copied().collect::<Vec<_>>();
            let members: usize = tx.query_row(
                "SELECT count(*) FROM deck_cards
                 WHERE deck_id = ?1 AND card_id IN (SELECT unhex(value) FROM json_each(?2))",
                params![Id(deck_id), Ids(&ids)],
                |row| row.get(0),
            )?;
            if members != ids.len() {
                return Err(conflict("The NeonDojo deck changed during synchronization"));
            }

            let local = tx
                .prepare(
                    "WITH reviews AS (
                         SELECT r.card_id, r.request_id, r.rating, r.reviewed_at,
                             CAST(r.result ->> 'interval_seconds' AS INTEGER) AS interval,
                             CAST(r.result ->> 'difficulty' AS REAL) AS difficulty
                         FROM card_reviews r
                         WHERE r.card_id IN (SELECT unhex(value) FROM json_each(?1))
                     )
                     SELECT r.card_id, r.request_id, r.rating, r.reviewed_at, r.interval,
                         r.difficulty,
                         lag(r.interval, 1, 0) OVER (PARTITION BY r.card_id
                             ORDER BY r.reviewed_at, r.request_id),
                         e.review_id
                     FROM reviews r LEFT JOIN anki_review_exports e
                         ON e.card_id = r.card_id AND e.request_id = r.request_id
                     ORDER BY r.reviewed_at, r.request_id LIMIT ?2",
                )?
                .query_map(params![Ids(&ids), MAX_REVIEWS + 1], local_review)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if local.len() > MAX_REVIEWS {
                return Err(DomainError::invalid(
                    "The selected deck has more than 100000 NeonDojo reviews",
                ));
            }

            let mut occupied = remote.keys().copied().collect::<BTreeSet<_>>();
            if let Some((first, last)) = export_range(&local) {
                let mut existing = tx.prepare(
                    "SELECT review_id FROM anki_review_exports WHERE review_id BETWEEN ?1 AND ?2",
                )?;
                for id in existing.query_map([first, last], |row| row.get(0))? {
                    occupied.insert(id?);
                }
            }
            let Plan {
                outgoing,
                reserved,
                incoming,
            } = plan(&local, occupied, &matched, &remote)?;
            for (card, request, id) in reserved {
                tx.prepare_cached(
                    "INSERT INTO anki_review_exports (card_id, request_id, review_id)
                     VALUES (?1, ?2, ?3)",
                )?
                .execute(params![Id(card), Id(request), id])?;
            }

            let mut added = BTreeMap::<Uuid, i64>::new();
            for (card, id, rating) in incoming {
                let received = tx
                    .prepare_cached(
                        "INSERT INTO anki_received_reviews (card_id, review_id, rating)
                         VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                    )?
                    .execute(params![Id(card), id, rating.as_str()])?;
                if received == 1 {
                    *added.entry(card).or_default() += 1;
                }
            }
            for (card, count) in &added {
                tx.prepare_cached(
                    "UPDATE learning_cards SET anki_review_count = anki_review_count + ?2
                     WHERE id = ?1",
                )?
                .execute(params![Id(*card), count])?;
            }
            let received = added.values().sum::<i64>() as usize;
            seed_unrated(tx, &ids, &added.keys().copied().collect::<Vec<_>>())?;
            if received > 0 && auto_link.is_some() {
                tx.execute(
                    "UPDATE anki_auto_sync SET last_received_at = ?2,
                         received_reviews = received_reviews + ?3
                     WHERE deck_id = ?1",
                    params![Id(deck_id), Micros(tx.now()), received as i64],
                )?;
            }
            Ok((received, outgoing))
        })
        .await
}

fn seed_unrated(tx: &WriteTx<'_>, cards: &[Uuid], arrived: &[Uuid]) -> DomainResult<()> {
    let reviews = tx
        .prepare(
            "SELECT a.card_id, a.review_id, a.rating FROM anki_received_reviews a
             JOIN learning_cards c ON c.id = a.card_id
             WHERE a.card_id IN (SELECT unhex(value) FROM json_each(?1))
               AND c.review_count = 0
               AND (c.stability IS NULL
                    OR a.card_id IN (SELECT unhex(value) FROM json_each(?2)))
             ORDER BY a.card_id, a.review_id",
        )?
        .query_map(params![Ids(cards), Ids(arrived)], |row| {
            Ok((row.get::<_, Id>(0)?.0, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for seed in anki_seeds(reviews)? {
        tx.prepare_cached(
            "UPDATE learning_cards SET stability = ?2, difficulty = ?3, last_review = ?4
             WHERE id = ?1 AND review_count = 0",
        )?
        .execute(params![
            Id(seed.card),
            seed.stability,
            seed.difficulty,
            Micros(seed.last_review)
        ])?;
    }
    Ok(())
}
