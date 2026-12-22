//! Library actions on the SQLite library: copy, move, delete and tag matches.
//!
//! Each match is one write, as each is one transaction on PostgreSQL. The
//! library has one writer, so the duplicate check before a copy or move is
//! final and the row locks PostgreSQL takes are not needed. The rows
//! PostgreSQL derives in triggers are written by [`derived`].

use super::*;
use crate::{
    annotations::{ANNOTATION_MATCH_JOIN_SQL, ANNOTATION_MATCH_UUID_EXPR, MAX_TAGS},
    library::derived,
    sqlite_store::{
        WriteTx,
        codec::{Id, IdPairs, Ids, Json, Micros},
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;

/// The rows of an [`IdPairs`] parameter as `old` and `new` ids.
fn pairs(parameter: &str) -> String {
    format!("(SELECT unhex(key) AS old, unhex(value) AS new FROM json_each({parameter}))")
}

/// Whether a queued or running job belongs to one of the matches `ids`.
pub(crate) fn any_active(db: &Connection, ids: &[Uuid]) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT EXISTS (SELECT 1 FROM jobs j LEFT JOIN positions p ON p.id = j.position_uuid
             WHERE coalesce(j.match_uuid, p.match_uuid) IN (SELECT unhex(value) FROM json_each(?1))
               AND j.status IN ('queued', 'running'))",
        [Ids(ids)],
        |row| row.get(0),
    )
}

pub(crate) fn action_one(
    tx: &WriteTx<'_>,
    a: &LibraryAction,
    id: Uuid,
) -> DomainResult<ActionItem> {
    let source: Option<(Uuid, String)> = tx
        .query_row(
            "SELECT database_id, sha256 FROM matches WHERE id = ?1 AND NOT collection_only",
            [Id(id)],
            |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?)),
        )
        .optional()?;
    let Some((source_db, hash)) = source else {
        return Ok(action_item(id, "not_found", None, None));
    };
    if a.database_id.is_some_and(|scope| scope != source_db) {
        return Ok(action_item(id, "wrong_database", None, None));
    }
    if source_db == PAUSED_MATCHES_DATABASE_ID && a.action != "tags" {
        return Ok(ActionItem {
            error_code: Some(LibraryActionErrorCode::PausedMatch),
            error: Some("Resume the paused match before copying, moving or deleting it".into()),
            ..action_item(id, "invalid", None, None)
        });
    }
    if source_db == ENGINE_DUELS_DATABASE_ID && matches!(a.action.as_str(), "copy" | "move") {
        return Ok(ActionItem {
            error_code: Some(LibraryActionErrorCode::EngineDuelMatch),
            error: Some("Engine duel matches cannot be copied or moved out of Engine Duels".into()),
            ..action_item(id, "invalid", None, None)
        });
    }
    // A copy gets a new id and no play session, so nothing would hold it back
    // from analysis or the performance rating while the original is still
    // being played. A move keeps the id and with it the session's gate.
    if a.action == "copy" && crate::play::review_blocked(tx, id)? {
        return Ok(ActionItem {
            error_code: Some(LibraryActionErrorCode::RunningCompetitionMatch),
            error: Some("Complete the competition match before copying it".into()),
            ..action_item(id, "invalid", None, None)
        });
    }
    Ok(match a.action.as_str() {
        "copy" | "move" => {
            let target = a.required_destination()?;
            if source_db == target {
                return Ok(action_item(id, "same_database", None, Some(id)));
            }
            let existing = tx
                .query_row(
                    "SELECT id FROM matches WHERE database_id = ?1 AND sha256 = ?2",
                    params![Id(target), hash],
                    |row| row.get::<_, Id>(0),
                )
                .optional()?;
            if let Some(Id(existing)) = existing {
                return Ok(action_item(id, "duplicate", None, Some(existing)));
            }
            if a.action == "move" {
                tx.execute(
                    "UPDATE matches SET database_id = ?2 WHERE id = ?1",
                    params![Id(id), Id(target)],
                )?;
                // `catalog_match_players` runs when `database_id` changes:
                // Engine Duels keeps no player catalog.
                derived::catalog_match_players(tx, id)?;
                action_item(id, "moved", None, None)
            } else {
                let copy = copy_match(tx, id, target)?;
                action_item(id, "copied", Some(copy), None)
            }
        }
        "delete" => {
            if any_active(tx, &[id])? {
                return Ok(action_item(id, "busy", None, None));
            }
            crate::position_retention::sqlite::preserve(tx, id)?;
            tx.execute("DELETE FROM matches WHERE id = ?1", [Id(id)])?;
            action_item(id, "deleted", None, None)
        }
        "tags" => {
            if let Err(message) = update_match_tags(tx, id, &a.add_tags, &a.remove_tags)? {
                return Ok(ActionItem {
                    error_code: Some(LibraryActionErrorCode::TooManyTags),
                    error: Some(message.into()),
                    ..action_item(id, "invalid", None, None)
                });
            }
            action_item(id, "tagged", None, None)
        }
        _ => unreachable!(),
    })
}

/// A copy of match `source` in collection `target`, with everything that
/// belongs to it.
fn copy_match(tx: &WriteTx<'_>, source: Uuid, target: Uuid) -> DomainResult<Uuid> {
    let copy = Uuid::new_v4();
    let match_no: i64 = tx.query_row(
        "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no' RETURNING value",
        [],
        |row| row.get(0),
    )?;
    let (platform, place, tournament): (Option<String>, Option<String>, Option<String>) = tx
        .query_row(
            "SELECT player_source_platform, place, tournament FROM matches WHERE id = ?1",
            [Id(source)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    // `set_match_player_platform` fills a platform the source does not have.
    let platform = platform.unwrap_or_else(|| {
        derived::player_platform(place.as_deref(), tournament.as_deref()).to_owned()
    });
    tx.execute(
        "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
             position_count, original, sgf, created_at, database_id, display_name, played_on,
             tournament, round, place, result_state, white_score, black_score, metadata_version,
             source_revision, play_mode, play_assisted,
             play_human_side, player_source_platform, import_warnings, beaver_enabled,
             max_cube_value, match_no)
         SELECT ?2, filename, format, sha256, white, black, match_length, position_count,
             original, sgf, created_at, ?3, display_name, played_on, tournament, round, place,
             result_state, white_score, black_score, metadata_version,
             source_revision, play_mode, play_assisted, play_human_side, ?4, import_warnings,
             beaver_enabled, max_cube_value, ?5
         FROM matches WHERE id = ?1",
        params![Id(source), Id(copy), Id(target), platform, match_no],
    )?;
    tx.execute(
        "INSERT INTO match_pr_overrides (match_id, white_pr, black_pr)
         SELECT ?2, white_pr, black_pr FROM match_pr_overrides WHERE match_id = ?1",
        params![Id(source), Id(copy)],
    )?;
    derived::catalog_match_players(tx, copy)?;
    copy_children(tx, source, copy)?;
    Ok(copy)
}

/// A fresh id for each row `query` returns for `source`, keyed by the
/// source row's id.
fn new_ids(db: &Connection, query: &str, source: Uuid) -> rusqlite::Result<HashMap<Uuid, Uuid>> {
    db.prepare(query)?
        .query_map([Id(source)], |row| row.get::<_, Id>(0))?
        .map(|old| old.map(|Id(old)| (old, Uuid::new_v4())))
        .collect()
}

fn copy_children(tx: &WriteTx<'_>, source: Uuid, target: Uuid) -> DomainResult<()> {
    let positions = new_ids(tx, "SELECT id FROM positions WHERE match_uuid = ?1", source)?;
    tx.execute(
        &format!(
            "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player, die1, die2,
                 board, position_id, gnubg_match_id, notation)
             SELECT m.new, ?2, p.ordinal, p.game_no, p.ply, p.player, p.die1, p.die2, p.board,
                 p.position_id, p.gnubg_match_id, p.notation
             FROM {} m JOIN positions p ON p.id = m.old ORDER BY p.ordinal",
            pairs("?1")
        ),
        params![IdPairs(&positions), Id(target)],
    )?;
    derived::store_played_record_fingerprints(tx, &[target])?;
    let games = new_ids(
        tx,
        "SELECT id FROM match_games WHERE match_uuid = ?1",
        source,
    )?;
    tx.execute(
        &format!(
            "INSERT INTO match_games (id, match_uuid, game_no, position_count, white_score,
                 black_score, crawford, cube_enabled)
             SELECT m.new, ?2, g.game_no, g.position_count, g.white_score, g.black_score,
                 g.crawford, g.cube_enabled
             FROM {} m JOIN match_games g ON g.id = m.old",
            pairs("?1")
        ),
        params![IdPairs(&games), Id(target)],
    )?;
    let analyses = new_ids(
        tx,
        "SELECT id FROM imported_analyses WHERE match_uuid = ?1",
        source,
    )?;
    let copied = tx.execute(
        &format!(
            "INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal,
                 game_no, source_move_no, kind, data)
             SELECT m.new, ?2, pm.new, a.source_ordinal, a.game_no, a.source_move_no, a.kind,
                 a.data
             FROM {} m JOIN imported_analyses a ON a.id = m.old
             LEFT JOIN {} pm ON pm.old = a.position_uuid
             ORDER BY a.source_ordinal",
            pairs("?1"),
            pairs("?3")
        ),
        params![IdPairs(&analyses), Id(target), IdPairs(&positions)],
    )?;
    if copied > 0 {
        derived::mark_imported_analysis_rows(tx, &[target])?;
    }
    let moves = new_ids(
        tx,
        "SELECT id FROM match_moves WHERE match_uuid = ?1",
        source,
    )?;
    tx.execute(
        &format!(
            "INSERT INTO match_moves (id, match_uuid, game_no, move_no, kind, player, notation,
                 position_uuid, board, die1, die2, position_id, gnubg_match_id)
             SELECT m.new, ?2, mv.game_no, mv.move_no, mv.kind, mv.player, mv.notation, pm.new,
                 mv.board, mv.die1, mv.die2, mv.position_id, mv.gnubg_match_id
             FROM {} m JOIN match_moves mv ON mv.id = m.old
             LEFT JOIN {} pm ON pm.old = mv.position_uuid
             ORDER BY mv.game_no, mv.move_no",
            pairs("?1"),
            pairs("?3")
        ),
        params![IdPairs(&moves), Id(target), IdPairs(&positions)],
    )?;
    let notes = new_ids(
        tx,
        &format!(
            "SELECT a.id FROM {ANNOTATION_MATCH_JOIN_SQL} WHERE {ANNOTATION_MATCH_UUID_EXPR} = ?1"
        ),
        source,
    )?;
    tx.execute(
        &format!(
            "INSERT INTO annotations (id, match_uuid, position_uuid, game_uuid, move_uuid, tags,
                 comment, version, updated_at, search_text)
             SELECT n.new, CASE WHEN a.match_uuid IS NULL THEN NULL ELSE ?2 END, pm.new, gm.new,
                 mm.new, a.tags, a.comment, a.version, a.updated_at, {}
             FROM {} n JOIN annotations a ON a.id = n.old
             LEFT JOIN {} pm ON pm.old = a.position_uuid
             LEFT JOIN {} gm ON gm.old = a.game_uuid
             LEFT JOIN {} mm ON mm.old = a.move_uuid",
            derived::annotation_search_text("a.comment", "a.tags"),
            pairs("?1"),
            pairs("?3"),
            pairs("?4"),
            pairs("?5")
        ),
        params![
            IdPairs(&notes),
            Id(target),
            IdPairs(&positions),
            IdPairs(&games),
            IdPairs(&moves)
        ],
    )?;
    // Completed snapshots only: queued/running/failed work and learning state stay with the source.
    let jobs: Vec<CopyJob> = tx
        .prepare(
            "SELECT j.id, j.match_uuid, j.position_uuid,
                 CASE WHEN j.kind = 'rollout' THEN CAST(j.result ->> 'occurrence_id' AS TEXT) END
             FROM jobs j LEFT JOIN positions p ON p.id = j.position_uuid
             WHERE coalesce(j.match_uuid, p.match_uuid) = ?1 AND j.status = 'completed'
             ORDER BY j.created_at, j.id",
        )?
        .query_map([Id(source)], |row| {
            Ok(CopyJob {
                id: row.get::<_, Id>(0)?.0,
                match_uuid: row.get::<_, Option<Id>>(1)?.map(Uuid::from),
                position_uuid: row.get::<_, Option<Id>>(2)?.map(Uuid::from),
                rollout_occurrence: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let copy_job = copy_job_sql(tx)?;
    let mut copied_jobs = HashMap::new();
    for CopyJob {
        id: old,
        match_uuid: mat,
        position_uuid: pos,
        rollout_occurrence,
    } in jobs
    {
        let new_id = Uuid::new_v4();
        copied_jobs.insert(old, new_id);
        tx.execute(
            &copy_job,
            params![
                Id(old),
                Id(new_id),
                mat.map(|_| Id(target)),
                pos.and_then(|id| positions.get(&id).copied()).map(Id),
            ],
        )?;
        if let Some(occurrence) = rollout_occurrence {
            let occurrence = Uuid::parse_str(&occurrence)
                .map_err(|_| anyhow::anyhow!("Rollout occurrence is not a UUID"))?;
            let occurrence = positions
                .get(&occurrence)
                .or_else(|| moves.get(&occurrence))
                .copied()
                .unwrap_or(occurrence);
            tx.execute(
                "UPDATE jobs SET result = json_set(result, '$.match_uuid', ?2,
                     '$.occurrence_id', ?3) WHERE id = ?1",
                params![Id(new_id), target.to_string(), occurrence.to_string()],
            )?;
        }
        tx.execute(
            "INSERT INTO job_events (job_id, event, data, created_at)
             SELECT id, 'completed', json_object('status', 'completed', 'progress', progress,
                 'error', NULL, 'completed_games', completed_games, 'total_games', total_games),
                 ?2
             FROM jobs WHERE id = ?1",
            params![Id(new_id), Micros(tx.now())],
        )?;
        let checkpoints = tx.execute(
            "INSERT INTO match_analysis_games (job_id, game_no, summary)
             SELECT ?2, game_no, summary FROM match_analysis_games WHERE job_id = ?1",
            params![Id(old), Id(new_id)],
        )?;
        // Source order is kept: the new row ids follow the original ids.
        let decisions = tx.execute(
            &format!(
                "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player,
                     kind, equity_loss, data)
                 SELECT ?2, pm.new, a.game_no, a.decision_no, a.player, a.kind, a.equity_loss,
                     a.data
                 FROM move_analyses a LEFT JOIN {} pm ON pm.old = a.position_uuid
                 WHERE a.job_id = ?1 ORDER BY a.id",
                pairs("?3")
            ),
            params![Id(old), Id(new_id), IdPairs(&positions)],
        )?;
        if checkpoints + decisions > 0 {
            derived::mark_native_analysis_rows(tx, &[new_id])?;
        }
    }
    let selected: Option<(String, i64)> = tx
        .query_row(
            "SELECT analysis_id, source_revision FROM analysis_selections WHERE match_id = ?1",
            [Id(source)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((selected, source_revision)) = selected {
        let copied_selection = if selected == format!("imported:{source}") {
            format!("imported:{target}")
        } else {
            selected
                .strip_prefix("job:")
                .and_then(|id| Uuid::parse_str(id).ok())
                .and_then(|id| copied_jobs.get(&id))
                .map(|id| format!("job:{id}"))
                .unwrap_or(selected)
        };
        // Retain stale selection metadata too: copying cannot silently promote
        // an old imported context or switch to another completed result.
        tx.execute(
            "INSERT INTO analysis_selections (match_id, analysis_id, source_revision, updated_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                Id(target),
                copied_selection,
                source_revision,
                Micros(tx.now())
            ],
        )?;
    }
    Ok(())
}

/// A completed job of the copied match.
struct CopyJob {
    id: Uuid,
    match_uuid: Option<Uuid>,
    position_uuid: Option<Uuid>,
    rollout_occurrence: Option<String>,
}

/// Copy job `?1` as job `?2` of match `?3` or position `?4`, every other
/// column as it is except the lease. Built from the table's columns, as
/// PostgreSQL's `jsonb_populate_record` copy is.
fn copy_job_sql(db: &Connection) -> rusqlite::Result<String> {
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('jobs') ORDER BY cid")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let values: Vec<&str> = columns
        .iter()
        .map(|column| match column.as_str() {
            "id" => "?2",
            "match_uuid" => "?3",
            "position_uuid" => "?4",
            "lease_token" | "lease_until" => "NULL",
            other => other,
        })
        .collect();
    Ok(format!(
        "INSERT INTO jobs ({}) SELECT {} FROM jobs WHERE id = ?1",
        columns.join(", "),
        values.join(", ")
    ))
}

fn update_match_tags(
    tx: &WriteTx<'_>,
    match_id: Uuid,
    add_tags: &[String],
    remove_tags: &[String],
) -> DomainResult<Result<(), &'static str>> {
    let old: Option<(Uuid, Vec<String>)> = tx
        .query_row(
            "SELECT id, tags FROM annotations WHERE match_uuid = ?1",
            [Id(match_id)],
            |row| {
                Ok((
                    row.get::<_, Id>(0)?.0,
                    row.get::<_, Json<Vec<String>>>(1)?.0,
                ))
            },
        )
        .optional()?;
    let mut tags = old
        .as_ref()
        .map(|(_, tags)| tags.iter().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    for tag in remove_tags {
        tags.remove(tag);
    }
    tags.extend(add_tags.iter().cloned());
    if tags.len() > MAX_TAGS {
        return Ok(Err("At most 30 tags per match"));
    }
    let tags = tags.into_iter().collect::<Vec<_>>();
    if let Some((note_id, _)) = old {
        tx.execute(
            &format!(
                "UPDATE annotations SET tags = ?2, version = version + 1, updated_at = ?3,
                     search_text = {}
                 WHERE id = ?1",
                derived::annotation_search_text("comment", "?2")
            ),
            params![Id(note_id), Json(&tags), Micros(tx.now())],
        )?;
    } else {
        tx.execute(
            &format!(
                "INSERT INTO annotations (id, match_uuid, tags, version, updated_at, search_text)
                 VALUES (?1, ?2, ?3, 1, ?4, {})",
                derived::annotation_search_text("''", "?3")
            ),
            params![
                Id(Uuid::new_v4()),
                Id(match_id),
                Json(&tags),
                Micros(tx.now())
            ],
        )?;
    }
    Ok(Ok(()))
}
