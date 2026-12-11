//! Virtual player profiles on the SQLite library.
//!
//! The same rules and refusals as PostgreSQL. The library has one writer, so
//! the row locks and the advisory lock PostgreSQL takes against concurrent
//! edits, merges and choices of "me" are not needed; the version check
//! stays. Names sort by `nd_lower` and then by code point, where PostgreSQL
//! uses its database collation.

use super::{
    GAME_COUNT, MATCH_COUNT, MAX_VIRTUAL_PROFILES, MEMBER_COUNT, MyPlayerProfile,
    RATEABLE_MATCH_COUNT, VirtualPlayerDetails, VirtualPlayerList, VirtualPlayerMember,
    VirtualPlayerProfile, VirtualPlayerRef, already_member, changed, taken,
};
use crate::{
    api::ApiError,
    domain_error::DomainError,
    player_directory::{
        PlayerAlias,
        sqlite::{DISPLAY_NAME, ratings},
    },
    sqlite_store::{
        Store,
        codec::{Flag, Id, Json},
    },
};
use rusqlite::{Connection, OptionalExtension, Row, ffi, params};
use uuid::Uuid;

fn profile_select() -> String {
    format!(
        "SELECT vp.id, vp.name, vp.is_me, vp.version, {MEMBER_COUNT}, {MATCH_COUNT},
             {RATEABLE_MATCH_COUNT}, {GAME_COUNT}
         FROM virtual_player_profiles vp"
    )
}

fn profile(row: &Row<'_>) -> rusqlite::Result<VirtualPlayerProfile> {
    Ok(VirtualPlayerProfile {
        id: row.get::<_, Id>(0)?.0,
        name: row.get(1)?,
        is_me: row.get::<_, Flag>(2)?.0,
        version: row.get(3)?,
        member_count: row.get(4)?,
        match_count: row.get(5)?,
        rateable_match_count: row.get(6)?,
        game_count: row.get(7)?,
    })
}

pub(super) fn list(db: &Connection) -> Result<VirtualPlayerList, DomainError> {
    let items = db
        .prepare(&format!(
            "{} ORDER BY vp.is_me DESC, nd_lower(vp.name), vp.id LIMIT ?1",
            profile_select()
        ))?
        .query_map([MAX_VIRTUAL_PROFILES], profile)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(VirtualPlayerList { items })
}

/// A virtual profile with its members and ratings.
pub(super) fn details(db: &Connection, id: Uuid) -> Result<VirtualPlayerDetails, DomainError> {
    let profile = db
        .query_row(
            &format!("{} WHERE vp.id = ?1", profile_select()),
            [Id(id)],
            profile,
        )
        .optional()?
        .ok_or_else(ApiError::missing)?;
    let members = members(db, id)?;
    let (ratings, rating_history) = ratings(db, id, true)?;
    Ok(VirtualPlayerDetails {
        profile,
        members,
        ratings,
        rating_history,
    })
}

pub(super) fn list_members(
    db: &Connection,
    id: Uuid,
) -> Result<Vec<VirtualPlayerMember>, DomainError> {
    let members = members(db, id)?;
    if members.is_empty()
        && !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM virtual_player_profiles WHERE id = ?1)",
            [Id(id)],
            |row| row.get::<_, bool>(0),
        )?
    {
        return Err(ApiError::missing().into());
    }
    Ok(members)
}

fn members(db: &Connection, id: Uuid) -> Result<Vec<VirtualPlayerMember>, DomainError> {
    Ok(db
        .prepare(&format!(
            "SELECT p.id, {DISPLAY_NAME},
                 (SELECT json_group_array(json_object('platform', a.platform, 'name', a.name)
                         ORDER BY a.platform, a.name)
                     FROM player_aliases a WHERE a.profile_id = p.id),
                 (SELECT count(DISTINCT mp.match_id) FROM player_aliases a
                     JOIN match_players mp ON mp.alias_id = a.id WHERE a.profile_id = p.id)
             FROM virtual_player_members v JOIN player_profiles p ON p.id = v.profile_id
             WHERE v.virtual_id = ?1 ORDER BY nd_lower({DISPLAY_NAME}), p.id"
        ))?
        .query_map([Id(id)], |row| {
            Ok(VirtualPlayerMember {
                id: row.get::<_, Id>(0)?.0,
                display_name: row.get(1)?,
                aliases: row.get::<_, Json<Vec<PlayerAlias>>>(2)?.0,
                match_count: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// A name another virtual profile has without regard to case is taken, as
/// PostgreSQL's unique violation is.
fn write_error(error: rusqlite::Error) -> DomainError {
    if matches!(&error, rusqlite::Error::SqliteFailure(failure, _)
        if failure.extended_code == ffi::SQLITE_CONSTRAINT_UNIQUE)
    {
        taken().into()
    } else {
        error.into()
    }
}

/// Require the virtual profile at the expected revision.
fn check(db: &Connection, id: Uuid, version: i64) -> Result<(), DomainError> {
    let current: Option<i64> = db
        .query_row(
            "SELECT version FROM virtual_player_profiles WHERE id = ?1",
            [Id(id)],
            |row| row.get(0),
        )
        .optional()?;
    match current {
        None => Err(DomainError::missing()),
        Some(current) if current != version => Err(changed().into()),
        Some(_) => Ok(()),
    }
}

fn bump(db: &Connection, id: Uuid) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE virtual_player_profiles SET version = version + 1 WHERE id = ?1",
        [Id(id)],
    )?;
    Ok(())
}

pub(super) async fn create(
    library: &Store,
    name: String,
) -> Result<VirtualPlayerDetails, DomainError> {
    library
        .write(move |tx| {
            let id = Uuid::new_v4();
            let added = tx.execute(
                "INSERT INTO virtual_player_profiles (id, name) VALUES (?1, ?2)
                 ON CONFLICT DO NOTHING",
                params![Id(id), name],
            )?;
            if added == 0 {
                return Err(taken().into());
            }
            details(tx, id)
        })
        .await
}

pub(super) async fn rename(
    library: &Store,
    id: Uuid,
    name: String,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    library
        .write(move |tx| {
            check(tx, id, version)?;
            tx.execute(
                "UPDATE virtual_player_profiles SET name = ?2, version = version + 1 WHERE id = ?1",
                params![Id(id), name],
            )
            .map_err(write_error)?;
            details(tx, id)
        })
        .await
}

pub(super) async fn delete(library: &Store, id: Uuid, version: i64) -> Result<(), DomainError> {
    library
        .write(move |tx| {
            check(tx, id, version)?;
            // Members cascade; the real profiles stay untouched.
            tx.execute(
                "DELETE FROM virtual_player_profiles WHERE id = ?1",
                [Id(id)],
            )?;
            Ok(())
        })
        .await
}

pub(super) async fn add_member(
    library: &Store,
    id: Uuid,
    profile_id: Uuid,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    library
        .write(move |tx| {
            check(tx, id, version)?;
            let exists: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM player_profiles WHERE id = ?1)",
                [Id(profile_id)],
                |row| row.get(0),
            )?;
            if !exists {
                return Err(DomainError::invalid("Choose an existing player profile"));
            }
            let current: Option<Uuid> = tx
                .query_row(
                    "SELECT virtual_id FROM virtual_player_members WHERE profile_id = ?1",
                    [Id(profile_id)],
                    |row| row.get::<_, Id>(0),
                )
                .optional()?
                .map(|id| id.0);
            match current {
                Some(current) if current == id => {}
                Some(_) => return Err(already_member().into()),
                None => {
                    tx.execute(
                        "INSERT INTO virtual_player_members (profile_id, virtual_id)
                         VALUES (?1, ?2)",
                        params![Id(profile_id), Id(id)],
                    )?;
                    bump(tx, id)?;
                }
            }
            details(tx, id)
        })
        .await
}

pub(super) async fn remove_member(
    library: &Store,
    id: Uuid,
    profile_id: Uuid,
    version: i64,
) -> Result<VirtualPlayerDetails, DomainError> {
    library
        .write(move |tx| {
            check(tx, id, version)?;
            let removed = tx.execute(
                "DELETE FROM virtual_player_members WHERE profile_id = ?1 AND virtual_id = ?2",
                params![Id(profile_id), Id(id)],
            )?;
            if removed > 0 {
                bump(tx, id)?;
            }
            details(tx, id)
        })
        .await
}

pub(super) fn me(db: &Connection) -> Result<MyPlayerProfile, DomainError> {
    let profile = crate::player_scope::sqlite::my_virtual_profile(db)?
        .map(|(id, name)| VirtualPlayerRef { id, name });
    Ok(MyPlayerProfile { profile })
}

pub(super) async fn set_me(
    library: &Store,
    id: Option<Uuid>,
) -> Result<MyPlayerProfile, DomainError> {
    library
        .write(move |tx| {
            let id = id.map(Id);
            if let Some(id) = &id {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM virtual_player_profiles WHERE id = ?1)",
                    [id],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Err(DomainError::invalid(
                        "Choose an existing virtual player profile",
                    ));
                }
            }
            // Clear first: the unique index is checked row by row.
            tx.execute(
                "UPDATE virtual_player_profiles SET is_me = 0, version = version + 1
                 WHERE is_me AND id IS NOT ?1",
                [&id],
            )?;
            tx.execute(
                "UPDATE virtual_player_profiles SET is_me = 1, version = version + 1
                 WHERE id = ?1 AND NOT is_me",
                [&id],
            )?;
            me(tx)
        })
        .await
}
