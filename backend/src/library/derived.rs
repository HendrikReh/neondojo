//! Rows PostgreSQL derives in triggers, written here by the write that
//! changes their source inside the same transaction.
//!
//! | PostgreSQL trigger | Function |
//! | --- | --- |
//! | `set_match_player_platform` | [`player_platform`], when a match is inserted |
//! | `catalog_match_players` and `resolve_imported_player` | [`catalog_match_players`] |
//! | `positions_played_record_*` | [`store_played_record_fingerprints`] |
//! | `imported_analyses_revision_*` | [`mark_imported_analysis_rows`] |
//! | `matches_invalidate_decision_index` | [`forget_decision_index_match`] |
//! | `move_analyses_revision_*`, `match_analysis_games_revision_*` | [`mark_native_analysis_rows`] |
//! | `imported_analyses_drop_review_hits` | [`drop_review_hits`] |
//! | `annotations_search_text` | [`annotation_search_text`] |
//!
//! Each caller runs the function after every statement that would have fired
//! the trigger, so a library holds the same derived rows as PostgreSQL.

use crate::{
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    sqlite_store::codec::{Flag, Id, Ids},
};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// The player source platform of a newly imported match, read from where the
/// source file says it was played. An empty string for any other source.
pub(crate) fn player_platform(place: Option<&str>, tournament: Option<&str>) -> &'static str {
    let normalized = |value: Option<&str>| value.unwrap_or("").trim_matches(' ').to_lowercase();
    let (place, tournament) = (normalized(place), normalized(tournament));
    if ["backgammongalaxy", "backgammongalaxy.com"].contains(&place.as_str())
        || ["backgammongalaxy.com", "https://www.backgammongalaxy.com/"]
            .contains(&tournament.as_str())
    {
        "backgammongalaxy.com"
    } else if ["opengammon", "opengammon.com"].contains(&place.as_str())
        || ["opengammon.com", "https://opengammon.com/"].contains(&tournament.as_str())
    {
        "opengammon.com"
    } else {
        ""
    }
}

/// Rebuild the player catalog of one match: one `match_players` row for each
/// named side, each pointing at the alias of that name on the match's source
/// platform. A new name gets a new alias and a new player profile.
///
/// Saved-position context, Engine Duels and bot matches without a human side
/// are not catalogued. Bot matches catalogue only the human side, under the
/// platform `neondojo`.
pub(crate) fn catalog_match_players(db: &Connection, match_id: Uuid) -> Result<()> {
    db.execute(
        "DELETE FROM match_players WHERE match_id = ?1",
        [Id(match_id)],
    )?;
    let Some(source) = db
        .query_row(
            "SELECT white, black, collection_only, database_id, play_mode, play_human_side,
                    player_source_platform
             FROM matches WHERE id = ?1",
            [Id(match_id)],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Flag>(2)?.0,
                    row.get::<_, Id>(3)?.0,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()?
    else {
        return Ok(());
    };
    let (white, black, collection_only, database_id, play_mode, human_side, platform) = source;
    if collection_only
        || database_id == ENGINE_DUELS_DATABASE_ID
        || (play_mode.is_some() && human_side.is_none())
    {
        return Ok(());
    }
    let site = match play_mode {
        Some(_) => "neondojo".to_owned(),
        None => platform.unwrap_or_default(),
    };
    // PostgreSQL's btrim removes spaces only.
    let mut sides = [(0, white.trim_matches(' ')), (1, black.trim_matches(' '))]
        .into_iter()
        .filter(|(side, name)| {
            !name.is_empty() && (play_mode.is_none() || human_side == Some(*side))
        })
        .collect::<Vec<_>>();
    // The order PostgreSQL resolves the names in: by bytes, then by side.
    sides.sort_by(|a, b| a.1.as_bytes().cmp(b.1.as_bytes()).then(a.0.cmp(&b.0)));
    for (side, name) in sides {
        let alias = resolve_imported_player(db, &site, name)?;
        db.execute(
            "INSERT INTO match_players (match_id, side, alias_id) VALUES (?1, ?2, ?3)",
            params![Id(match_id), side, Id(alias)],
        )?;
    }
    Ok(())
}

/// The alias of `name` on `site`, created together with a new player profile
/// when the name is new there.
fn resolve_imported_player(db: &Connection, site: &str, name: &str) -> Result<Uuid> {
    let existing = db
        .query_row(
            "SELECT id FROM player_aliases WHERE platform = ?1 AND name = ?2",
            params![site, name],
            |row| row.get::<_, Id>(0),
        )
        .optional()?;
    if let Some(Id(alias)) = existing {
        return Ok(alias);
    }
    let (profile, alias) = (Uuid::new_v4(), Uuid::new_v4());
    db.execute(
        "INSERT INTO player_profiles (id, source_name) VALUES (?1, ?2)",
        params![Id(profile), name],
    )?;
    db.execute(
        "INSERT INTO player_aliases (id, platform, name, profile_id) VALUES (?1, ?2, ?3, ?4)",
        params![Id(alias), site, name, Id(profile)],
    )?;
    Ok(alias)
}

/// The played record of a match: every checker decision of every game in
/// order, described independently of which side a source calls White and of
/// the order of the dice. `None` for a match without positions.
///
/// The text hashed is the one PostgreSQL's `played_record_fingerprints`
/// aggregates, so both stores find the same duplicates.
pub(crate) fn played_record_fingerprint(
    db: &Connection,
    match_id: Uuid,
) -> Result<Option<Vec<u8>>> {
    let mut statement = db.prepare_cached(
        "SELECT game_no, position_id, gnubg_match_id, player, die1, die2, source_cube_value,
                source_cube_owner, source_crawford, source_white_score, source_black_score
         FROM positions WHERE match_uuid = ?1 ORDER BY ordinal",
    )?;
    let mut rows = statement.query([Id(match_id)])?;
    let mut record = PlayedRecord::default();
    while let Some(row) = rows.next()? {
        let context = match row.get::<_, Option<i64>>(6)? {
            Some(cube) => Some([row.get(9)?, row.get(10)?, row.get(8)?, cube, row.get(7)?]),
            None => None,
        };
        record.push(
            row.get(0)?,
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
            row.get(3)?,
            [row.get(4)?, row.get(5)?],
            context,
        );
    }
    Ok(record.finish())
}

/// A validated replay already contains all the fields stored in positions.
/// Decode context with the same function as the generated SQLite columns.
pub(crate) fn replay_fingerprint(positions: &[crate::import::ImportedPosition]) -> Option<Vec<u8>> {
    let mut record = PlayedRecord::default();
    for p in positions {
        record.push(
            p.game_no.into(),
            &p.position_id,
            &p.match_id,
            p.player.into(),
            p.dice.map(i64::from),
            super::functions::match_context(&p.match_id),
        );
    }
    record.finish()
}

#[derive(Default)]
struct PlayedRecord(String);

impl PlayedRecord {
    fn push(
        &mut self,
        game: i64,
        position: &str,
        match_id: &str,
        player: i64,
        [a, b]: [i64; 2],
        context: Option<[i64; 5]>,
    ) {
        use std::fmt::Write;
        if !self.0.is_empty() {
            self.0.push(',');
        }
        write!(self.0, "{game} {position} ").expect("writing to a string cannot fail");
        let Some([white, black, crawford, cube, owner]) = context else {
            self.0.push_str(match_id);
            return;
        };
        let owner = match owner {
            -1 => 'c',
            owner if owner == player => 'r',
            _ => 'o',
        };
        let (own, opposing) = if player == 0 {
            (white, black)
        } else {
            (black, white)
        };
        write!(
            self.0,
            "{}{} {cube} {owner} {crawford} {own} {opposing}",
            a.min(b),
            a.max(b)
        )
        .expect("writing to a string cannot fail");
    }

    fn finish(self) -> Option<Vec<u8>> {
        (!self.0.is_empty()).then(|| Sha256::digest(self.0.as_bytes()).to_vec())
    }
}

/// Store the played record of the given library matches, writing only
/// changed values. Saved-position context keeps none.
pub(crate) fn store_played_record_fingerprints(db: &Connection, match_ids: &[Uuid]) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for &match_id in match_ids.iter().filter(|id| seen.insert(**id)) {
        let fingerprint = played_record_fingerprint(db, match_id)?;
        db.execute(
            "UPDATE matches SET played_record_fingerprint = ?2
             WHERE id = ?1 AND NOT collection_only AND played_record_fingerprint IS NOT ?2",
            params![Id(match_id), fingerprint],
        )?;
    }
    Ok(())
}

/// Give each match whose imported analyses changed a new revision, so
/// derived review data built from the old rows is recognized as stale.
pub(crate) fn mark_imported_analysis_rows(db: &Connection, match_ids: &[Uuid]) -> Result<()> {
    // PostgreSQL writes the id of the transaction; any token that differs
    // from every earlier one serves.
    let revision = format!("tx:{}", Uuid::new_v4().simple());
    db.execute(
        "INSERT INTO imported_analysis_revisions (match_id, revision)
         SELECT id, ?2 FROM matches WHERE id IN (SELECT unhex(value) FROM json_each(?1))
         ON CONFLICT (match_id) DO UPDATE SET revision = excluded.revision",
        params![Ids(match_ids), revision],
    )?;
    Ok(())
}

/// Give each job whose saved decisions or checkpoints changed a new
/// revision, so study data built from the old rows is recognized as stale.
/// Jobs that no longer exist are skipped.
pub(crate) fn mark_native_analysis_rows(db: &Connection, job_ids: &[Uuid]) -> Result<()> {
    let revision = format!("tx:{}", Uuid::new_v4().simple());
    db.execute(
        "INSERT INTO native_analysis_revisions (job_id, revision)
         SELECT id, ?2 FROM jobs WHERE id IN (SELECT unhex(value) FROM json_each(?1))
         ON CONFLICT (job_id) DO UPDATE SET revision = excluded.revision",
        params![Ids(job_ids), revision],
    )?;
    Ok(())
}

/// Drop the stored review hits of matches whose imported analyses changed.
pub(crate) fn drop_review_hits(db: &Connection, match_ids: &[Uuid]) -> Result<()> {
    db.execute(
        "DELETE FROM review_hit_sets
         WHERE match_id IN (SELECT unhex(value) FROM json_each(?1))",
        [Ids(match_ids)],
    )?;
    Ok(())
}

/// The search text of a note with the comment `comment` and the JSON tag
/// array `tags`, as SQL: `annotations_search_text` on a library.
pub(crate) fn annotation_search_text(comment: &str, tags: &str) -> String {
    format!(
        "nd_lower({comment} || ' ' || coalesce((SELECT group_concat(t.value, ' ' ORDER BY t.key)
             FROM json_each({tags}) t), ''))"
    )
}

/// Drop the decision search's cached rows of a match whose players, played
/// date or import instant changed; a search rebuilds them.
pub(crate) fn forget_decision_index_match(db: &Connection, match_id: Uuid) -> Result<()> {
    db.execute(
        "DELETE FROM decision_index_matches WHERE match_id = ?1",
        [Id(match_id)],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::test_support::{MISSING_GNUBG, OnLibrary};

    #[tokio::test]
    async fn changed_rows_get_one_new_revision_and_lose_their_review_hits() -> Result<()> {
        let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
        app.store()
            .write(|tx| -> Result<()> {
                let [a, b, other, missing] = [1, 2, 3, 4].map(Uuid::from_u128);
                for (no, id) in [a, b, other].into_iter().enumerate() {
                    tx.execute(
                        "INSERT INTO matches (id, filename, format, sha256, white, black,
                             match_length, position_count, created_at, match_no, original, sgf)
                         VALUES (?1, '', 'sgf', ?2, 'W', 'B', 0, 0, 0, ?2, x'', '')",
                        params![Id(id), 1000 + no as i64],
                    )?;
                    tx.execute(
                        "INSERT INTO jobs (id, kind, plies, status, created_at, updated_at,
                             match_uuid, engine_config, engine_snapshot, source_revision)
                         VALUES (?1, 'match', 1, 'completed', 0, 0, ?1, '', '{}', 0)",
                        [Id(id)],
                    )?;
                    tx.execute(
                        "INSERT INTO review_hit_sets VALUES (?1, 'analysis', '', 0)",
                        [Id(id)],
                    )?;
                }
                let read = |sql: &str| -> Result<Vec<(Uuid, String)>> {
                    Ok(tx
                        .prepare(sql)?
                        .query_map([], |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?)))?
                        .collect::<rusqlite::Result<_>>()?)
                };
                type Mark = fn(&Connection, &[Uuid]) -> Result<()>;
                let marks: [(Mark, _); 2] = [
                    (
                        mark_imported_analysis_rows,
                        "SELECT match_id, revision FROM imported_analysis_revisions ORDER BY 1",
                    ),
                    (
                        mark_native_analysis_rows,
                        "SELECT job_id, revision FROM native_analysis_revisions ORDER BY 1",
                    ),
                ];
                for (mark, rows) in marks {
                    mark(tx, &[])?;
                    assert!(read(rows)?.is_empty());
                    mark(tx, &[b, missing, a, b])?;
                    let first = read(rows)?;
                    assert_eq!([first[0].0, first[1].0], [a, b]);
                    assert_eq!((first.len(), &first[0].1), (2, &first[1].1));
                    mark(tx, &[b])?;
                    let second = read(rows)?;
                    assert_eq!(second[0], first[0]);
                    assert_ne!(second[1].1, first[1].1);
                }
                let hits = "SELECT match_id, analysis_id FROM review_hit_sets ORDER BY 1";
                drop_review_hits(tx, &[])?;
                assert_eq!(read(hits)?.len(), 3);
                drop_review_hits(tx, &[b, missing, a, b])?;
                assert_eq!(read(hits)?, [(other, "analysis".to_owned())]);
                Ok(())
            })
            .await?;
        app.close().await;
        Ok(())
    }
}
