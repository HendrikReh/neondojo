//! The duplicate finder on the SQLite library.

use super::*;
use crate::sqlite_store::{
    Store,
    codec::{Flag, Id},
};
use rusqlite::params;

/// [`GROUPS`] on a library. `matches_played_record_idx` delivers the library
/// matches in group order; the query states its condition so SQLite uses it.
/// The listed members of a group are the hyphenated ids of its first rows.
const GROUPS: &str = "WITH members AS (
        SELECT m.id, m.match_no, m.sha256, m.match_length, m.played_record_fingerprint,
               row_number() OVER (PARTITION BY m.match_length, m.played_record_fingerprint
                   ORDER BY m.match_no) AS n
        FROM matches m JOIN databases d ON d.id = m.database_id
        WHERE m.played_record_fingerprint IS NOT NULL AND NOT m.collection_only
          AND NOT d.collection_only AND m.database_id <> ?1
          AND (?2 IS NULL OR m.database_id = ?2)
    ), grouped AS (
        SELECT min(match_no) AS first_match_no,
               group_concat(CASE WHEN n <= ?3 THEN nd_uuid(id) END, ',' ORDER BY match_no)
                   AS ids,
               count(*) AS match_count,
               count(DISTINCT sha256) = 1 AS identical_files
        FROM members
        GROUP BY match_length, played_record_fingerprint
        HAVING count(*) > 1
    ), counted AS (
        SELECT *, count(*) OVER () AS total_groups, sum(match_count) OVER () AS total_matches
        FROM grouped
    )
    SELECT first_match_no, ids, match_count, identical_files, total_groups, total_matches
    FROM counted
    WHERE ?4 IS NULL OR first_match_no > ?4
    ORDER BY first_match_no
    LIMIT ?5";

pub(super) async fn find(
    library: &Store,
    q: DuplicateMatchQuery,
) -> DomainResult<DuplicateMatchPage> {
    let (limit, after) = page_request(&q)?;
    library
        .read(move |db| -> DomainResult<_> {
            if let Some(id) = q.database_id {
                let exists: bool = db.query_row(
                    "SELECT EXISTS (SELECT 1 FROM databases WHERE id = ?1 AND NOT collection_only)",
                    [Id(id)],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(DomainError::missing());
                }
            }
            let rows = db
                .prepare(GROUPS)?
                .query_map(
                    params![
                        Id(PAUSED_MATCHES_DATABASE_ID),
                        q.database_id.map(Id),
                        MAX_GROUP_ITEMS,
                        after,
                        limit + 1
                    ],
                    |row| {
                        let ids: String = row.get(1)?;
                        Ok(GroupRow {
                            first_match_no: row.get(0)?,
                            ids: ids
                                .split(',')
                                .map(|id| {
                                    Uuid::parse_str(id).map_err(|error| {
                                        rusqlite::Error::FromSqlConversionFailure(
                                            1,
                                            rusqlite::types::Type::Text,
                                            Box::new(error),
                                        )
                                    })
                                })
                                .collect::<rusqlite::Result<_>>()?,
                            match_count: row.get(2)?,
                            identical_files: row.get::<_, Flag>(3)?.0,
                            total_groups: row.get(4)?,
                            total_matches: row.get(5)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let ids: Vec<Uuid> = rows
                .iter()
                .take(limit as usize)
                .flat_map(|row| row.ids.iter().copied())
                .collect();
            let members = crate::databases::library_matches(db, &ids)?;
            Ok(page(rows, limit, members))
        })
        .await
}
