//! Transfer practice on the SQLite library. The candidates come from the
//! recurring mistakes' loaders, which read a library too. The write that
//! reads the seen list also records the round's positions, so its lock from
//! `BEGIN IMMEDIATE` replaces PostgreSQL's selection lock.

use super::{TransferRequest, TransferSummary, choose};
use crate::domain_error::{DomainError, DomainResult};
use crate::{
    learning::{CardContent, card_signature, rounds::PracticeRound},
    recurring_mistakes::source::SourceDecision,
    sqlite_store::{
        Store,
        codec::{Id, Ids, Json, Micros},
    },
};
use std::collections::HashSet;
use uuid::Uuid;

/// The match names of the player choice `player`, the decisions of their
/// matches in the database `database`, and those matches that have cards.
pub(super) async fn candidates(
    library: &Store,
    player: String,
    database: Option<Uuid>,
) -> DomainResult<(Vec<String>, Vec<SourceDecision>, HashSet<Uuid>)> {
    let names = library
        .read(move |db| Ok::<_, DomainError>(crate::player_scope::sqlite::names(db, &player)?))
        .await?;
    let candidates =
        crate::recurring_mistakes::sqlite::load(library, database, None, Some(names.clone()))
            .await?;
    let matches: Vec<Uuid> = candidates
        .iter()
        .map(|row| row.question.position.match_uuid)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let trained = library
        .read(move |db| {
            Ok::<_, DomainError>(
                db.prepare(
                    "SELECT DISTINCT unhex(replace(payload ->> '$.source.match_id', '-', ''))
                     FROM learning_cards
                     WHERE unhex(replace(payload ->> '$.source.match_id', '-', ''))
                         IN (SELECT unhex(value) FROM json_each(?1))",
                )?
                .query_map([Ids(&matches)], |row| Ok(row.get::<_, Id>(0)?.0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?,
            )
        })
        .await?;
    Ok((names, candidates, trained))
}

/// [`start`](super::start) on a library, from its shuffled `questions`.
pub(super) async fn start(
    library: &Store,
    body: TransferRequest,
    questions: Vec<CardContent>,
) -> DomainResult<PracticeRound> {
    let signatures: Vec<String> = questions.iter().map(card_signature).collect();
    let metadata = serde_json::to_value(&body).map_err(anyhow::Error::from)?;
    library
        .write(move |tx| {
            let seen = tx
                .prepare(
                    "SELECT signature FROM transfer_practice_seen
                     WHERE signature IN (SELECT value FROM json_each(?1))
                     UNION SELECT signature FROM learning_cards
                     WHERE signature IN (SELECT value FROM json_each(?1))",
                )?
                .query_map([Json(&signatures)], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?;
            let selected = choose(questions, seen, body.kind)?;
            let mut insert =
                tx.prepare("INSERT INTO transfer_practice_seen (signature) VALUES (?1)")?;
            for card in &selected {
                insert.execute([card_signature(card)])?;
            }
            drop(insert);
            crate::learning::rounds::sqlite::start_transfer(
                tx,
                Micros(tx.now()),
                metadata,
                selected,
            )
        })
        .await
}

/// [`history`](super::history) on a library: the last 100 completed
/// transfer rounds. A first-pass item counts as scored when it was
/// evaluated, and as unsure when its confidence is JSON `false`.
pub(super) async fn history(library: &Store) -> DomainResult<Vec<TransferSummary>> {
    library
        .read(|db| {
            let rows = db
                .prepare(
                    "SELECT r.id, r.transfer, r.completed_at,
                         max(0, CAST(round((r.completed_at - r.started_at) / 1000000.0) AS INTEGER)),
                         count(*) FILTER (WHERE i.result ->> '$.evaluation.verdict'
                             IN ('best', 'playable', 'error')),
                         count(*) FILTER (WHERE i.result ->> '$.evaluation.verdict'
                             IN ('best', 'playable')),
                         count(*) FILTER (WHERE i.result ->> '$.evaluation' IS NULL),
                         count(*) FILTER (WHERE json_type(i.result, '$.confidence') = 'false'),
                         json_group_array(i.lesson ORDER BY i.ordinal)
                             FILTER (WHERE i.lesson IS NOT NULL),
                         avg(i.result ->> '$.evaluation.equity_loss')
                             FILTER (WHERE i.result ->> '$.evaluation.verdict'
                                 IN ('best', 'playable', 'error'))
                     FROM card_practice_rounds r
                     JOIN card_practice_items i ON i.round_id = r.id AND i.pass = 1
                     WHERE r.transfer IS NOT NULL AND r.completed_at IS NOT NULL
                     GROUP BY r.id ORDER BY r.completed_at DESC LIMIT 100",
                )?
                .query_map([], |row| {
                    Ok(TransferSummary {
                        id: row.get::<_, Id>(0)?.0,
                        scope: row.get::<_, Json<TransferRequest>>(1)?.0,
                        completed_at: row.get::<_, Micros>(2)?.0,
                        duration_seconds: row.get(3)?,
                        scored: row.get(4)?,
                        correct: row.get(5)?,
                        revealed: row.get(6)?,
                        unsure: row.get(7)?,
                        lessons: row.get::<_, Json<Vec<String>>>(8)?.0,
                        mean_loss: row.get(9)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
}
