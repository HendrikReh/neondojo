//! The player directory on the SQLite library.
//!
//! The same rules as PostgreSQL: listed profiles, search by name or alias,
//! numbered pages and the name cursor, ratings from each match's latest
//! complete whole-match analysis per rating profile, and versioned edits,
//! merges and aliases. Names sort by `nd_lower` and then by code point, where
//! PostgreSQL uses its database collation. The library has one writer, so
//! the row locks PostgreSQL takes during a merge are not needed.

use super::{
    ListPlan, PlayerAlias, PlayerDetails, PlayerMerge, PlayerNameWrite, PlayerPage, PlayerProfile,
    PlayerProfileWrite, PlayerQuery, PlayerSearchHit, PlayerSort, RatingHistory, VirtualPlayerRef,
    alias_taken, stale,
};
use crate::{
    api::ApiError,
    domain_error::DomainError,
    sqlite_store::{
        Store,
        codec::{Id, Ids, Json},
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

/// The played date a match counts on: its played date, or the local date it
/// was imported, as the decision index stores it.
pub(crate) const PLAYED: &str =
    "coalesce(m.played_on, date(m.created_at / 1000000, 'unixepoch', 'localtime'))";

/// A profile's display name: first and last name, or the name it was
/// catalogued under.
pub(crate) const DISPLAY_NAME: &str = "coalesce(nullif(concat_ws(' ', nullif(p.first_name, ''),
    nullif(p.last_name, '')), ''), p.source_name)";
/// Keep edited profiles discoverable even after their last match is removed.
const LISTED: &str = "(EXISTS (SELECT 1 FROM player_aliases a
        JOIN match_players mp ON mp.alias_id = a.id WHERE a.profile_id = p.id)
    OR p.first_name <> '' OR p.last_name <> ''
    OR p.country_code IS NOT NULL OR p.birth_year IS NOT NULL OR p.profile_pr IS NOT NULL
    OR p.comment <> '' OR p.tags <> '[]')";
const MATCHING_ALIAS: &str = "FROM player_aliases a
    WHERE a.profile_id = p.id AND nd_lower(a.name) LIKE ?2 ESCAPE '\\'";
pub(super) const MATCH_COUNT: &str = "(SELECT count(DISTINCT mp.match_id) FROM player_aliases a
    JOIN match_players mp ON mp.alias_id = a.id WHERE a.profile_id = p.id)";
/// The games of the profile's matches, looked up by match: PostgreSQL's
/// `EXISTS` form scans every game once per profile here.
pub(crate) const GAME_COUNT: &str = "(SELECT count(*) FROM match_games g WHERE g.match_uuid IN (
    SELECT mp.match_id FROM player_aliases a JOIN match_players mp ON mp.alias_id = a.id
    WHERE a.profile_id = p.id))";
/// The virtual profile of `p`, as two columns.
const VIRTUAL_PROFILE: &str = "vp.id, vp.name";
const VIRTUAL_PROFILE_JOINS: &str = "LEFT JOIN virtual_player_members v ON v.profile_id = p.id
    LEFT JOIN virtual_player_profiles vp ON vp.id = v.virtual_id";

/// A profile from ten columns starting at `at`.
fn profile(row: &Row<'_>, at: usize) -> rusqlite::Result<PlayerProfile> {
    let virtual_id = row.get::<_, Option<Id>>(at + 7)?;
    Ok(PlayerProfile {
        id: row.get::<_, Id>(at)?.0,
        display_name: row.get(at + 1)?,
        first_name: row.get(at + 2)?,
        last_name: row.get(at + 3)?,
        version: row.get(at + 4)?,
        match_count: row.get(at + 5)?,
        game_count: row.get(at + 6)?,
        country_code: row.get(at + 9)?,
        virtual_profile: virtual_id
            .map(|id| {
                Ok::<_, rusqlite::Error>(VirtualPlayerRef {
                    id: id.0,
                    name: row.get(at + 8)?,
                })
            })
            .transpose()?,
    })
}

pub(super) async fn list(
    library: &Store,
    params: PlayerQuery,
    plan: ListPlan,
) -> Result<PlayerPage, DomainError> {
    library
        .read(move |db| {
            let direction = if plan.descending { "DESC" } else { "ASC" };
            // The page is chosen from the profiles, the final order from its rows.
            let (page_order, row_order) = match params.sort {
                PlayerSort::Name => (
                    format!("nd_lower({DISPLAY_NAME}) {direction}, p.id"),
                    format!("nd_lower(p.display_name) {direction}, p.id"),
                ),
                PlayerSort::Matches => (
                    format!("{MATCH_COUNT} {direction}, nd_lower({DISPLAY_NAME}), p.id"),
                    format!("match_count {direction}, nd_lower(p.display_name), p.id"),
                ),
                PlayerSort::Games => (
                    format!("{GAME_COUNT} {direction}, nd_lower({DISPLAY_NAME}), p.id"),
                    format!("game_count {direction}, nd_lower(p.display_name), p.id"),
                ),
            };
            let filters = format!(
                "{LISTED} AND (?3 IS NULL OR p.id <> ?3)
                 AND (?1 = '' OR nd_lower({DISPLAY_NAME}) LIKE ?2 ESCAPE '\\'
                     OR EXISTS (SELECT 1 {MATCHING_ALIAS}))"
            );
            let exclude = params.exclude_id.map(Id);
            let total = plan
                .offset
                .map(|_| {
                    db.query_row(
                        &format!("SELECT count(*) FROM player_profiles p WHERE {filters}"),
                        params![plan.search, plan.pattern, exclude],
                        |row| row.get(0),
                    )
                })
                .transpose()?;
            let sql = format!(
                "WITH page AS MATERIALIZED (
                     SELECT p.id, p.first_name, p.last_name, p.version,
                         {DISPLAY_NAME} AS display_name, p.country_code
                     FROM player_profiles p
                     WHERE {filters}
                         AND (?4 IS NULL OR (nd_lower({DISPLAY_NAME}), p.id) >
                             (SELECT nd_lower({DISPLAY_NAME}), p.id FROM player_profiles p
                                 WHERE p.id = ?4))
                     ORDER BY {page_order} LIMIT ?6 OFFSET ?5),
                 -- Display names on this page that another listed profile shares.
                 shared AS MATERIALIZED (
                     SELECT nd_lower({DISPLAY_NAME}) AS name_key FROM player_profiles p
                     WHERE {LISTED} AND nd_lower({DISPLAY_NAME}) IN
                         (SELECT nd_lower(display_name) FROM page)
                     GROUP BY 1 HAVING count(*) > 1)
                 SELECT p.id, p.display_name, p.first_name, p.last_name, p.version,
                     {MATCH_COUNT} AS match_count, {GAME_COUNT} AS game_count, {VIRTUAL_PROFILE}, p.country_code,
                     CASE WHEN ?1 <> '' AND nd_lower(p.display_name) NOT LIKE ?2 ESCAPE '\\' THEN (
                         SELECT json_object('name', a.name, 'platform', a.platform)
                         {MATCHING_ALIAS} ORDER BY a.name, a.platform LIMIT 1) END,
                     CASE WHEN nd_lower(p.display_name) IN (SELECT name_key FROM shared) THEN (
                         SELECT json_group_array(platform ORDER BY platform)
                         FROM (SELECT DISTINCT a.platform FROM player_aliases a
                             WHERE a.profile_id = p.id AND a.platform <> ''))
                     ELSE '[]' END
                 FROM page p {VIRTUAL_PROFILE_JOINS} ORDER BY {row_order}"
            );
            let items = db
                .prepare(&sql)?
                .query_map(
                    params![
                        plan.search,
                        plan.pattern,
                        exclude,
                        params.after.map(Id),
                        plan.offset.unwrap_or(0),
                        plan.limit + 1,
                    ],
                    |row| {
                        Ok(PlayerSearchHit {
                            profile: profile(row, 0)?,
                            matching_alias: row
                                .get::<_, Option<Json<PlayerAlias>>>(10)?
                                .map(|alias| alias.0),
                            name_platforms: row.get::<_, Json<Vec<String>>>(11)?.0,
                        })
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(plan.page(items, total))
        })
        .await
}

pub(crate) fn directory_entries(
    db: &Connection,
    ids: &[Uuid],
) -> Result<Vec<super::DirectoryEntry>, DomainError> {
    let sql = format!(
        "SELECT p.id, {DISPLAY_NAME}, p.profile_pr,
                (SELECT max({PLAYED})
                 FROM player_aliases a JOIN match_players mp ON mp.alias_id = a.id
                 JOIN matches m ON m.id = mp.match_id WHERE a.profile_id = p.id),
                (SELECT json_group_array(DISTINCT a.platform ORDER BY a.platform)
                 FROM player_aliases a WHERE a.profile_id = p.id)
         FROM json_each(?1) i CROSS JOIN player_profiles p ON p.id = unhex(i.value)
         WHERE {LISTED} ORDER BY i.key"
    );
    let entries = db
        .prepare(&sql)?
        .query_map([Ids(ids)], |row| {
            Ok(super::DirectoryEntry {
                id: row.get::<_, Id>(0)?.0,
                name: row.get(1)?,
                profile_pr: row.get(2)?,
                last_active: row.get(3)?,
                platforms: row.get::<_, Json<Vec<String>>>(4)?.0,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(entries)
}

pub(crate) fn merge_preview(
    db: &Connection,
    target: Uuid,
    source: Uuid,
) -> Result<super::PlayerMergePreview, DomainError> {
    if target == source {
        return Err(DomainError::invalid("Choose a different player"));
    }
    let distinct_matches = db.query_row(
        "SELECT count(DISTINCT mp.match_id) FROM player_aliases a
         JOIN match_players mp ON mp.alias_id = a.id WHERE a.profile_id IN (?1, ?2)",
        params![Id(target), Id(source)],
        |row| row.get(0),
    )?;
    let target = identity(db, target)?;
    let source = identity(db, source)?;
    let combined_tags = crate::annotations::normalize_tag_list(
        target.tags.iter().chain(&source.tags).cloned().collect(),
    )?;
    Ok(super::PlayerMergePreview {
        target,
        source,
        distinct_matches,
        combined_tags,
    })
}

fn identity(db: &Connection, id: Uuid) -> Result<super::MergeProfile, DomainError> {
    let (profile, birth_year, profile_pr, comment, tags) = db
        .query_row(
            &format!(
                "SELECT p.id, {DISPLAY_NAME}, p.first_name, p.last_name, p.version,
                     {MATCH_COUNT}, {GAME_COUNT}, {VIRTUAL_PROFILE}, p.country_code,
                     p.birth_year, p.profile_pr, p.comment, p.tags
                 FROM player_profiles p {VIRTUAL_PROFILE_JOINS} WHERE p.id = ?1"
            ),
            [Id(id)],
            |row| {
                Ok((
                    profile(row, 0)?,
                    row.get(10)?,
                    row.get(11)?,
                    row.get(12)?,
                    row.get::<_, Json<Vec<String>>>(13)?.0,
                ))
            },
        )
        .optional()?
        .ok_or_else(ApiError::missing)?;
    let aliases = db
        .prepare(
            "SELECT platform, name FROM player_aliases WHERE profile_id = ?1
             ORDER BY platform, name",
        )?
        .query_map([Id(id)], |row| {
            Ok(PlayerAlias {
                platform: row.get(0)?,
                name: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(super::MergeProfile {
        profile,
        birth_year,
        profile_pr,
        comment,
        tags,
        aliases,
    })
}

/// A profile with its aliases and ratings.
pub(super) fn details(db: &Connection, id: Uuid) -> Result<PlayerDetails, DomainError> {
    let super::MergeProfile {
        profile,
        birth_year,
        profile_pr,
        comment,
        tags,
        aliases,
    } = identity(db, id)?;
    let rateable_match_count = db.query_row(
        "SELECT count(DISTINCT s.match_id) FROM player_match_sides s
         WHERE s.profile_id = ?1 AND s.rated",
        [Id(id)],
        |row| row.get(0),
    )?;
    let (ratings, rating_history) = ratings(db, id, false)?;
    Ok(PlayerDetails {
        profile,
        birth_year,
        profile_pr,
        comment,
        tags,
        rateable_match_count,
        aliases,
        ratings,
        rating_history,
    })
}

/// A whole-match analysis that can rate the match `m`: complete, of the
/// match's current source, with a rating profile.
fn rated_job(job: &str) -> String {
    format!(
        "{job}.match_uuid = m.id AND {job}.source_revision = m.source_revision
         AND {job}.kind = 'match' AND {job}.game_no IS NULL AND {job}.status = 'completed'
         AND {job}.total_games > 0 AND {job}.completed_games = {job}.total_games
         AND {job}.result ->> '$.performance_rating.profile' IS NOT NULL"
    )
}

// The index on (job_id, player, id) streams losses in the original order.
// Keep this subquery ordered so PR splits remain bit-for-bit reproducible.
const CHECKER_LOSS: &str = "(SELECT nd_checker_loss(equity_loss) FROM (
             SELECT a.equity_loss FROM move_analyses a
             WHERE a.job_id = c.job_id AND a.player = p.side AND a.kind = 'checker'
             ORDER BY a.id))";

/// Ratings of a real profile, or of a virtual profile when `virtual_profile`:
/// for every rated side, the latest such analysis of each rating profile.
pub(super) fn ratings(
    db: &Connection,
    id: Uuid,
    virtual_profile: bool,
) -> rusqlite::Result<(Vec<super::PlayerRating>, Vec<super::PlayerRatingPoint>)> {
    let sides = crate::player_scope::sqlite::sides(virtual_profile, true);
    let rated_result = crate::match_analysis::xg::sqlite::rated_result();
    let sql = format!(
        "WITH participants AS ({sides}),
         candidates AS MATERIALIZED (
             SELECT j.match_uuid, {rated_result} AS result, j.id AS job_id,
                 {PLAYED} AS played
             FROM (SELECT DISTINCT match_id FROM participants) x
             CROSS JOIN matches m ON m.id = x.match_id
             JOIN jobs j ON {}
             WHERE NOT EXISTS (SELECT 1 FROM jobs newer WHERE {}
                 AND newer.result ->> '$.performance_rating.profile'
                     = j.result ->> '$.performance_rating.profile'
                 AND (newer.created_at, newer.id) > (j.created_at, j.id)))
         SELECT c.match_uuid, p.side, c.result, c.played, {CHECKER_LOSS}, c.job_id
         FROM candidates c JOIN participants p ON p.match_id = c.match_uuid
         WHERE c.result IS NOT NULL ORDER BY c.match_uuid",
        rated_job("j"),
        rated_job("newer"),
    );
    let mut statement = db.prepare(&sql)?;
    let mut rows = statement.query([Id(id)])?;
    let mut ratings = RatingHistory::default();
    while let Some(row) = rows.next()? {
        let result = row.get::<_, Json<serde_json::Value>>(2)?.0;
        ratings.add(
            row.get::<_, Id>(5)?.0,
            row.get::<_, Id>(0)?.0,
            row.get(1)?,
            &result,
            row.get(3)?,
            row.get(4)?,
        );
    }
    Ok(ratings.finish())
}

pub(super) async fn update(
    library: &Store,
    id: Uuid,
    name: PlayerNameWrite,
    profile: Option<PlayerProfileWrite>,
) -> Result<PlayerDetails, DomainError> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "UPDATE player_profiles SET first_name = ?2, last_name = ?3, version = version + 1
                 WHERE id = ?1 AND version = ?4",
                params![Id(id), name.first_name, name.last_name, name.version],
            )?;
            if changed == 0 {
                return Err(if exists(tx, id)? {
                    stale().into()
                } else {
                    DomainError::missing()
                });
            }
            if let Some(profile) = profile {
                tx.execute(
                    "UPDATE player_profiles
                     SET country_code = ?2, birth_year = ?3, profile_pr = ?4, comment = ?5, tags = ?6
                     WHERE id = ?1",
                    params![
                        Id(id),
                        profile.country_code,
                        profile.birth_year,
                        profile.profile_pr,
                        profile.comment,
                        Json(profile.tags),
                    ],
                )?;
            }
            details(tx, id)
        })
        .await
}

fn exists(db: &Connection, id: Uuid) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM player_profiles WHERE id = ?1)",
        [Id(id)],
        |row| row.get(0),
    )
}

pub(crate) async fn merge(
    library: &Store,
    id: Uuid,
    body: PlayerMerge,
    preview: Option<super::PlayerMergePreview>,
) -> Result<PlayerDetails, DomainError> {
    library
        .write(move |tx| {
            let found = tx
                .prepare("SELECT id, version FROM player_profiles WHERE id IN (?1, ?2)")?
                .query_map(params![Id(id), Id(body.source_id)], |row| {
                    Ok((row.get::<_, Id>(0)?.0, row.get::<_, i64>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if !found.contains(&(id, body.version))
                || !found.contains(&(body.source_id, body.source_version))
            {
                return Err(stale().into());
            }
            // Imports and virtual membership changes need not change profile
            // versions. Validate what the dialog showed inside the same write.
            if let Some(expected) = preview
                && merge_preview(tx, id, body.source_id)? != expected
            {
                return Err(stale().into());
            }
            let (target, source) = (Id(id), Id(body.source_id));
            tx.execute(
                "UPDATE player_aliases SET profile_id = ?1 WHERE profile_id = ?2",
                params![target, source],
            )?;
            // The destination keeps its own virtual profile; without one it
            // takes the source's, so the merged matches stay in the same group.
            tx.execute(
                "INSERT INTO virtual_player_members (profile_id, virtual_id)
                 SELECT ?1, virtual_id FROM virtual_player_members WHERE profile_id = ?2
                 ON CONFLICT (profile_id) DO NOTHING",
                params![target, source],
            )?;
            tx.execute(
                "UPDATE virtual_player_profiles SET version = version + 1
                 WHERE id IN (SELECT virtual_id FROM virtual_player_members WHERE profile_id = ?1)",
                [source],
            )?;
            let tags = tx
                .prepare(
                    "SELECT tag.value FROM player_profiles p, json_each(p.tags) tag
                     WHERE p.id IN (?1, ?2)",
                )?
                .query_map(params![target, source], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<_>>()?;
            let tags = crate::annotations::normalize_tag_list(tags)?;
            tx.execute(
                "UPDATE player_profiles AS target SET
                     country_code = coalesce(target.country_code, source.country_code),
                     birth_year = coalesce(target.birth_year, source.birth_year),
                     profile_pr = coalesce(target.profile_pr, source.profile_pr),
                     comment = coalesce(nullif(target.comment, ''), source.comment),
                     tags = ?3,
                     version = target.version + 1
                 FROM player_profiles AS source WHERE target.id = ?1 AND source.id = ?2",
                params![target, source, Json(tags)],
            )?;
            tx.execute("DELETE FROM player_profiles WHERE id = ?1", [source])?;
            details(tx, id)
        })
        .await
}

pub(super) async fn add_alias(
    library: &Store,
    id: Uuid,
    platform: String,
    name: String,
    version: i64,
) -> Result<PlayerDetails, DomainError> {
    library
        .write(move |tx| {
            let changed = tx.execute(
                "UPDATE player_profiles SET version = version + 1 WHERE id = ?1 AND version = ?2",
                params![Id(id), version],
            )?;
            if changed == 0 {
                return Err(stale().into());
            }
            let added = tx.execute(
                "INSERT INTO player_aliases (id, platform, name, profile_id)
                 VALUES (?1, ?2, ?3, ?4) ON CONFLICT (platform, name) DO NOTHING",
                params![Id(Uuid::new_v4()), platform, name, Id(id)],
            )?;
            if added == 0 {
                return Err(alias_taken().into());
            }
            details(tx, id)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checker_losses_preserve_id_order_missing_and_side() -> rusqlite::Result<()> {
        let db = Connection::open_in_memory()?;
        crate::library::functions::register(&db)?;
        db.execute_batch("CREATE TABLE move_analyses(job_id INTEGER,player INTEGER,kind TEXT,id INTEGER,equity_loss REAL);
            CREATE INDEX move_analyses_player ON move_analyses(job_id,player,id);
            INSERT INTO move_analyses VALUES(1,0,'checker',3,1e-16),(1,0,'checker',2,1e-16),(1,0,'checker',1,1.0),
                (1,0,'cube',4,0.2),(1,1,'checker',5,0.0),(2,1,'cube',6,0.1);")?;
        let sql = format!(
            "SELECT {CHECKER_LOSS} FROM (SELECT ?1 AS job_id) c CROSS JOIN (SELECT ?2 AS side) p"
        );
        let loss = |job, side| db.query_row(&sql, [job, side], |row| row.get::<_, Option<f64>>(0));
        assert_eq!(loss(1, 0)?, Some(1.0));
        assert_eq!(loss(1, 1)?, Some(0.0));
        assert_eq!(loss(2, 1)?, None);
        Ok(())
    }
}
