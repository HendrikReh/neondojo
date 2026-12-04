//! The player scope on the SQLite library: the same sides and names as
//! [`player_scope`](super). Names compare after `nd_lower(trim(...))`, where
//! PostgreSQL uses `lower(btrim(...))`; both fold with Unicode case rules and
//! trim spaces only.
//!
//! The names, choices and "me" resolve as on PostgreSQL. Their callers, the
//! mistake statistics, the decision search and transfer practice, move to
//! the library with the analysis and study ports; until then only the parity
//! tests call them.

use crate::{
    player_directory::sqlite::DISPLAY_NAME,
    sqlite_store::codec::{Id, Json},
};
use rusqlite::{Connection, OptionalExtension};
use uuid::Uuid;

/// Match sides `(match_id, side)` of one player scope. Bind the profile or
/// virtual profile id as `?1`; `rated_only` keeps the sides that count for a
/// performance rating.
pub(crate) fn sides(virtual_profile: bool, rated_only: bool) -> &'static str {
    match (virtual_profile, rated_only) {
        (false, false) => {
            "SELECT mp.match_id, mp.side FROM player_aliases a
             JOIN match_players mp ON mp.alias_id = a.id WHERE a.profile_id = ?1"
        }
        (false, true) => {
            "SELECT s.match_id, s.side FROM player_match_sides s WHERE s.profile_id = ?1 AND s.rated"
        }
        (true, false) => {
            "SELECT s.match_id, s.side FROM virtual_player_sides s WHERE s.virtual_id = ?1"
        }
        (true, true) => {
            "SELECT s.match_id, s.side FROM virtual_player_sides s
             WHERE s.virtual_id = ?1 AND s.rated"
        }
    }
}

/// The lowercase match names that belong to the chosen player; see
/// [`names`](super::names).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once the mistake statistics port")
)]
pub(crate) fn names(db: &Connection, player: &str) -> rusqlite::Result<Vec<String>> {
    let player = player.trim().to_lowercase();
    let virtual_id: Option<Id> = db
        .query_row(
            "SELECT id FROM virtual_player_profiles WHERE nd_lower(name) = ?1",
            [&player],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = virtual_id {
        let mut names = db
            .prepare(
                "SELECT DISTINCT nd_lower(trim(a.name)) FROM virtual_player_members v
                 JOIN player_aliases a ON a.profile_id = v.profile_id WHERE v.virtual_id = ?1",
            )?
            .query_map([id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        names.sort();
        return Ok(names);
    }
    let mut names = db
        .prepare(&format!(
            // A match name decides first. The display name only identifies a
            // profile when no alias carries it, such as an edited first and
            // last name; a merged-away profile keeps its old name but has no
            // aliases.
            "WITH by_alias AS (
                 SELECT DISTINCT a.profile_id AS id FROM player_aliases a
                 WHERE nd_lower(trim(a.name)) = ?1
             ), hit AS (
                 SELECT id FROM by_alias
                 UNION ALL
                 SELECT p.id FROM player_profiles p
                 WHERE NOT EXISTS (SELECT 1 FROM by_alias) AND nd_lower({DISPLAY_NAME}) = ?1
                     AND EXISTS (SELECT 1 FROM player_aliases a WHERE a.profile_id = p.id)
             )
             SELECT DISTINCT nd_lower(trim(a.name)) FROM player_aliases a
             WHERE a.profile_id IN (SELECT id FROM hit) AND (SELECT count(*) FROM hit) = 1"
        ))?
        .query_map([&player], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !names.contains(&player) {
        names.push(player);
    }
    names.sort();
    Ok(names)
}

/// Each match name replaced by its profile's display name, in name order;
/// see [`display_names`](super::display_names).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once the mistake statistics port")
)]
pub(crate) fn display_names(db: &Connection, names: &[String]) -> rusqlite::Result<Vec<String>> {
    db.prepare(&format!(
        "WITH aliases AS MATERIALIZED (
             SELECT DISTINCT nd_lower(trim(a.name)) AS name_key, a.profile_id
             FROM player_aliases a)
         SELECT DISTINCT coalesce((SELECT CASE WHEN count(*) = 1 THEN min({DISPLAY_NAME}) END
                 FROM player_profiles p WHERE p.id IN (SELECT x.profile_id FROM aliases x
                     WHERE x.name_key = nd_lower(n.value))), n.value) AS shown
         FROM json_each(?1) n ORDER BY shown"
    ))?
    .query_map([Json(names)], |row| row.get(0))?
    .collect()
}

/// The player choices for match names that occur in the chosen matches;
/// see [`choices`](super::choices).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once the mistake statistics port")
)]
pub(crate) fn choices(db: &Connection, names: &[String]) -> rusqlite::Result<Vec<String>> {
    let lowercase: Vec<String> = names
        .iter()
        .map(|name| name.trim().to_lowercase())
        .collect();
    let mut shown = display_names(db, names)?;
    let virtual_names = db
        .prepare(
            "SELECT vp.name FROM virtual_player_profiles vp
             WHERE EXISTS (SELECT 1 FROM virtual_player_members v
                 JOIN player_aliases a ON a.profile_id = v.profile_id
                 WHERE v.virtual_id = vp.id
                     AND nd_lower(trim(a.name)) IN (SELECT value FROM json_each(?1)))
             ORDER BY vp.name",
        )?
        .query_map([Json(&lowercase)], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    shown.extend(virtual_names);
    Ok(shown)
}

/// The choice that stands for "me"; see [`my_choice`](super::my_choice).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "called once the mistake statistics port")
)]
pub(crate) fn my_choice(
    db: &Connection,
    configured: Option<String>,
) -> rusqlite::Result<Option<String>> {
    if let Some((_, name)) = my_virtual_profile(db)? {
        return Ok(Some(name));
    }
    let Some(configured) = configured else {
        return Ok(None);
    };
    Ok(display_names(db, &[configured])?.into_iter().next())
}

/// The virtual profile chosen as "My player profile", if any.
pub(crate) fn my_virtual_profile(db: &Connection) -> rusqlite::Result<Option<(Uuid, String)>> {
    db.query_row(
        "SELECT id, name FROM virtual_player_profiles WHERE is_me",
        [],
        |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?)),
    )
    .optional()
}
