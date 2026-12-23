//! Play sessions and their library matches on the SQLite library.
//!
//! Each write holds the library's single write lock, so PostgreSQL's
//! database and match locks and the "Library match moved" retry have no
//! counterpart. The rows PostgreSQL derives in triggers are written by
//! [`crate::library::derived`] in the same write.

use super::{
    PlayCheckpoint, PlaySession, Saved, StoredPlaySession, StoredPlaySessionRef,
    library::{
        self, ArchiveTarget, BOT_DATABASE_ID, MATCH_ADVANCED_JOB_ERROR, PAUSED_MATCHES_DATABASE_ID,
        PreparedSync, SyncMode, SyncOutcome,
    },
    reports::{self, Pruned},
};
use crate::{
    domain_error::DomainError,
    library::derived,
    sqlite_store::{
        Store, WriteTx,
        codec::{Board, Flag, Id, Ids, Json, Micros},
    },
    store::matches_sqlite,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, ffi, params};
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

/// The stored session `state` with its relational library link and pause
/// projected into it, as PostgreSQL's `SAVED_STATE` does.
fn stored_session(
    state: Json<StoredPlaySession>,
    library_match_id: Option<Id>,
    paused: bool,
) -> (PlaySession, Vec<PlayCheckpoint>) {
    let StoredPlaySession {
        mut session,
        undo_stack,
    } = state.0;
    session.library_match_id = library_match_id.map(Uuid::from);
    session.paused = paused;
    (session, undo_stack)
}

/// [`saved`](super::saved) on the library.
pub(super) async fn saved(library: &Store, id: Uuid) -> Result<Saved, DomainError> {
    library
        .read(move |db| {
            let row = db
                .query_row(
                    "SELECT state, library_match_id, gnubg_path, sgf, native_id,
                         paused_from_database_id
                     FROM play_sessions WHERE id = ?1",
                    [Id(id)],
                    |row| {
                        let paused = row.get::<_, Option<Id>>(5)?;
                        Ok((
                            stored_session(row.get(0)?, row.get(1)?, paused.is_some()),
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            paused.map(Uuid::from),
                        ))
                    },
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            let ((mut session, undo_stack), gnubg_path, sgf, native_id, paused_from) = row;
            session.project_take_back(undo_stack.len());
            Ok(Saved {
                state: session,
                undo_stack,
                gnubg_path,
                sgf,
                native_id,
                paused_from_database_id: paused_from,
            })
        })
        .await
}

/// [`recent_sessions`](super::recent_sessions) on the library.
pub(super) async fn recent_sessions(
    library: &Store,
) -> Result<Vec<(PlaySession, String)>, DomainError> {
    library
        .read(move |db| {
            let rows = db
                .prepare(
                    "SELECT state, library_match_id, paused_from_database_id IS NOT NULL, sgf
                     FROM play_sessions ORDER BY updated_at DESC, id DESC LIMIT 100",
                )?
                .query_map([], |row| {
                    let (mut session, undo_stack) =
                        stored_session(row.get(0)?, row.get(1)?, row.get::<_, Flag>(2)?.0);
                    session.project_take_back(undo_stack.len());
                    Ok((session, row.get(3)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok::<_, DomainError>(rows)
        })
        .await
}

/// The collection a new session's library match goes to: the default one
/// for Human vs Human, Bot Matches otherwise.
fn archive_database_id(db: &Connection, session: &PlaySession) -> Result<Uuid> {
    if session.is_human_vs_human() {
        matches_sqlite::default_database_id(db)
    } else {
        Ok(BOT_DATABASE_ID)
    }
}

/// [`insert_saved_session`](super::insert_saved_session) on the library:
/// the session and its new library match. Returns the match.
pub(super) async fn insert_saved_session(
    library: &Store,
    session: PlaySession,
    pinned_path: String,
    prepared: PreparedSync,
) -> Result<Uuid, DomainError> {
    library
        .write(move |tx| {
            let mut session = session;
            let now = Micros(tx.now());
            let target = archive_database_id(tx, &session)?;
            tx.execute(
                "INSERT INTO play_sessions (id, state, gnubg_path, sgf, native_id, created_at,
                     updated_at)
                 VALUES (?1, ?2, ?3, '', '', ?4, ?4)",
                params![Id(session.id), Json(&session), pinned_path, now],
            )?;
            let outcome = sync(
                tx,
                &session,
                prepared,
                ArchiveTarget::NewIn(target),
                SyncMode::AppendOnly,
            )?;
            session.library_match_id = Some(outcome.match_id);
            tx.execute(
                "UPDATE play_sessions SET state = ?2 WHERE id = ?1",
                params![Id(session.id), Json(&session)],
            )?;
            Ok(outcome.match_id)
        })
        .await
}

/// The library match a session links to, with its collection.
fn linked_match(db: &Connection, session_id: Uuid) -> Result<Option<(Uuid, Uuid)>> {
    Ok(db
        .query_row(
            "SELECT m.id, m.database_id FROM matches m
             JOIN play_sessions s ON s.library_match_id = m.id WHERE s.id = ?1",
            [Id(session_id)],
            |row| Ok((row.get::<_, Id>(0)?.0, row.get::<_, Id>(1)?.0)),
        )
        .optional()?)
}

/// What a session write did: the presented session before its results, its
/// library match and the match jobs it failed.
pub(super) struct Persisted {
    pub(super) session: PlaySession,
    pub(super) invalidated_jobs: Vec<Uuid>,
}

/// The session write of
/// [`persist_session_with_prepared`](super::repo) on the library.
#[allow(clippy::too_many_arguments)]
pub(super) async fn persist(
    library: &Store,
    session: PlaySession,
    undo_stack: Vec<PlayCheckpoint>,
    sgf: String,
    native_id: String,
    version: i64,
    prepared: Option<(PreparedSync, SyncMode)>,
    completed_report: Option<PlaySession>,
) -> Result<Persisted, DomainError> {
    library
        .write(move |tx| {
            let linked = linked_match(tx, session.id)?.map(|(id, _)| id);
            let mut current = session;
            current.library_match_id = linked;
            current.project_take_back(undo_stack.len());
            if let Some(mut captured) = completed_report {
                captured.library_match_id = linked;
                archive_report(tx, &captured, &sgf)?;
            }
            if current.review.is_some()
                && (matches!(current.phase, super::PlayPhase::MatchOver)
                    || reports::money_finished(&current))
            {
                let (report_id, report_version) = archive_report(tx, &current, &sgf)?;
                current.study_report_id = Some(report_id);
                current.study_report_version = Some(report_version);
                current.review_game_no = (current.match_length == 0).then_some(current.game_no);
            }
            let stored = StoredPlaySessionRef {
                session: &current,
                undo_stack: &undo_stack,
            };
            let updated = tx.execute(
                "UPDATE play_sessions SET state = ?1, sgf = ?2, native_id = ?3,
                     version = version + 1, updated_at = ?4
                 WHERE id = ?5 AND version = ?6",
                params![
                    Json(&stored),
                    sgf,
                    native_id,
                    Micros(tx.now()),
                    Id(current.id),
                    version
                ],
            )?;
            if updated != 1 {
                return Err(DomainError::conflict(
                    "Session changed; reload before playing",
                ));
            }
            let rewind = prepared
                .as_ref()
                .is_some_and(|(_, mode)| *mode == SyncMode::Rewind);
            if rewind {
                prune_after_rewind(tx, &current)?;
            }
            let mut invalidated_jobs = Vec::new();
            if let Some(match_id) = linked {
                if let Some((prepared, mode)) = prepared {
                    invalidated_jobs = sync(
                        tx,
                        &current,
                        prepared,
                        ArchiveTarget::Existing(match_id),
                        mode,
                    )?
                    .invalidated_jobs;
                } else {
                    update_mode_metadata(tx, &current, match_id)?;
                }
            }
            Ok(Persisted {
                session: current,
                invalidated_jobs,
            })
        })
        .await
}

/// What a pause or resume did: the library match and the match jobs it
/// failed.
pub(super) struct Transitioned {
    pub(super) match_id: Uuid,
    pub(super) invalidated_jobs: Vec<Uuid>,
}

/// The write of [`transition`](super::pause::transition) on the library.
pub(super) async fn transition(
    library: &Store,
    session: PlaySession,
    paused_from: Option<Uuid>,
    pausing: bool,
    prepared: Option<PreparedSync>,
) -> Result<Transitioned, DomainError> {
    library
        .write(move |tx| {
            let paused_db = PAUSED_MATCHES_DATABASE_ID;
            let linked = linked_match(tx, session.id)?;
            let (destination, origin) = if pausing {
                let origin = match linked {
                    Some((_, db)) => db,
                    None => archive_database_id(tx, &session)?,
                };
                (paused_db, Some(origin))
            } else {
                let (id, _) = linked
                    .ok_or_else(|| DomainError::conflict("The paused library match is missing"))?;
                let destinations = match paused_from {
                    Some(origin) => {
                        let unsorted = matches_sqlite::default_database_id(tx)?;
                        if session.is_human_vs_human() {
                            vec![origin, unsorted]
                        } else {
                            vec![origin, BOT_DATABASE_ID, unsorted]
                        }
                    }
                    None => Vec::new(),
                };
                let destination = tx
                    .query_row(
                        "SELECT db.id
                         FROM json_each(?2) candidate
                         JOIN databases db ON db.id = unhex(candidate.value)
                             AND NOT db.collection_only
                         JOIN matches source ON source.id = ?1
                         WHERE NOT EXISTS (
                             SELECT 1 FROM matches copy
                             WHERE copy.database_id = db.id AND copy.sha256 = source.sha256
                         )
                         ORDER BY candidate.key LIMIT 1",
                        params![Id(id), Ids(&destinations)],
                        |row| row.get::<_, Id>(0),
                    )
                    .optional()?
                    .ok_or_else(|| {
                        DomainError::conflict(
                            "Move an independent copy out of the previous database, Bot Matches or Unsorted before resuming",
                        )
                    })?
                    .0;
                (destination, None)
            };

            let updated = tx.execute(
                "UPDATE play_sessions SET paused_from_database_id = ?3,
                     state = json_set(state, '$.version', version + 1),
                     version = version + 1, updated_at = ?4
                 WHERE id = ?1 AND version = ?2",
                params![
                    Id(session.id),
                    session.version,
                    origin.map(Id),
                    Micros(tx.now())
                ],
            )?;
            if updated != 1 {
                return Err(DomainError::conflict(
                    "Session changed; reload before pausing or resuming",
                ));
            }

            if let Some((id, _)) = linked {
                tx.execute(
                    "UPDATE matches SET database_id = ?2 WHERE id = ?1",
                    params![Id(id), Id(destination)],
                )
                .map_err(|error| {
                    if matches!(&error, rusqlite::Error::SqliteFailure(failure, _)
                        if failure.extended_code == ffi::SQLITE_CONSTRAINT_UNIQUE)
                    {
                        DomainError::conflict(
                            "The destination database already contains a copy of this match",
                        )
                    } else {
                        error.into()
                    }
                })?;
                derived::catalog_match_players(tx, id)?;
                Ok(Transitioned {
                    match_id: id,
                    invalidated_jobs: Vec::new(),
                })
            } else if let Some(prepared) = prepared {
                let outcome = sync(
                    tx,
                    &session,
                    prepared,
                    ArchiveTarget::NewIn(paused_db),
                    SyncMode::AppendOnly,
                )?;
                Ok(Transitioned {
                    match_id: outcome.match_id,
                    invalidated_jobs: outcome.invalidated_jobs,
                })
            } else {
                Err(DomainError::conflict("The paused library match is missing"))
            }
        })
        .await
}

fn archive_report(tx: &WriteTx<'_>, session: &PlaySession, sgf: &str) -> Result<(Uuid, i64)> {
    let (id, game, snapshot) = reports::snapshot(session);
    let now = Micros(tx.now());
    tx.execute(
        "INSERT INTO study_report_snapshots (id, session_id, game_no, library_match_id, state,
             sgf, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT (session_id, game_no) DO NOTHING",
        params![
            Id(id),
            Id(session.id),
            game,
            session.library_match_id.map(Id),
            Json(&snapshot),
            sgf,
            now
        ],
    )?;
    Ok(tx.query_row(
        "SELECT id, CAST(state ->> 'version' AS INTEGER) FROM study_report_snapshots
         WHERE session_id = ?1 AND game_no = ?2",
        params![Id(session.id), game],
        |row| Ok((row.get::<_, Id>(0)?.0, row.get(1)?)),
    )?)
}

fn prune_after_rewind(tx: &WriteTx<'_>, session: &PlaySession) -> Result<()> {
    let (condition, game) = match reports::pruned(session) {
        Pruned::Nothing => return Ok(()),
        Pruned::MatchReport => ("game_no = 0", None),
        Pruned::After(game) => ("game_no > ?2", Some(game)),
        Pruned::From(game) => ("game_no >= ?2", Some(game)),
    };
    let sql = format!("DELETE FROM study_report_snapshots WHERE session_id = ?1 AND {condition}");
    match game {
        Some(game) => tx.execute(&sql, params![Id(session.id), game])?,
        None => tx.execute(&sql, [Id(session.id)])?,
    };
    Ok(())
}

/// Rebuild the player catalog when a bot match changes its play mode.
///
/// A match stays assisted once it was, except while it is still unplayed.
fn update_mode_metadata(tx: &WriteTx<'_>, session: &PlaySession, id: Uuid) -> Result<()> {
    let assisted = library::assisted(session);
    let keep = !session.is_unplayed();
    if session.is_human_vs_human() {
        tx.execute(
            "UPDATE matches SET play_assisted = play_assisted OR ?2 WHERE id = ?1",
            params![Id(id), assisted],
        )?;
    } else {
        let mode = play_mode_text(session.play_mode)?;
        let changed = tx.execute(
            "UPDATE matches SET play_mode = ?2, play_assisted = (play_assisted AND ?4) OR ?3
             WHERE id = ?1 AND play_mode IS NOT ?2",
            params![Id(id), mode, assisted, keep],
        )?;
        if changed > 0 {
            derived::catalog_match_players(tx, id)?;
        } else {
            tx.execute(
                "UPDATE matches SET play_assisted = play_assisted OR ?2 WHERE id = ?1",
                params![Id(id), assisted],
            )?;
        }
    }
    Ok(())
}

/// The stored text of a play mode: its serde name.
fn play_mode_text(mode: super::PlayMode) -> Result<String> {
    serde_json::to_value(mode)?
        .as_str()
        .map(str::to_owned)
        .context("Play mode is not a string")
}

/// Fail the queued and running analyses of match `id`, whose source moved
/// on: what PostgreSQL's job update and its `jobs_revision_update` and
/// `jobs_prune_finished_progress` triggers do.
fn fail_match_jobs(tx: &WriteTx<'_>, id: Uuid) -> Result<Vec<Uuid>> {
    let failed = tx
        .prepare(
            "UPDATE jobs SET status = 'failed', error = ?2, lease_token = NULL,
                 lease_until = NULL, updated_at = ?3
             WHERE match_uuid = ?1 AND kind = 'match' AND status IN ('queued', 'running')
             RETURNING id, progress, total_games, completed_games",
        )?
        .query_map(
            params![Id(id), MATCH_ADVANCED_JOB_ERROR, Micros(tx.now())],
            |row| {
                Ok((
                    row.get::<_, Id>(0)?.0,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ids = failed.iter().map(|(id, ..)| *id).collect::<Vec<_>>();
    for (job, progress, total_games, completed_games) in failed {
        tx.execute(
            "DELETE FROM job_events WHERE job_id = ?1 AND event = 'progress'",
            [Id(job)],
        )?;
        crate::jobs::sqlite::insert_event(
            tx,
            job,
            "failed",
            &json!({
                "status": "failed",
                "progress": progress,
                "error": MATCH_ADVANCED_JOB_ERROR,
                "total_games": total_games,
                "completed_games": completed_games,
            }),
        )?;
    }
    if !ids.is_empty() {
        derived::mark_native_analysis_rows(tx, &ids)?;
        tx.execute(
            "UPDATE match_analysis_timing SET active_started_at = NULL, active_elapsed_ms = 0
             WHERE job_id IN (SELECT unhex(value) FROM json_each(?1))",
            [Ids(&ids)],
        )?;
    }
    Ok(ids)
}

pub(super) fn sync(
    tx: &WriteTx<'_>,
    session: &PlaySession,
    prepared: PreparedSync,
    target: ArchiveTarget,
    mode: SyncMode,
) -> Result<SyncOutcome> {
    let PreparedSync {
        sgf,
        imported,
        source_moves,
        hash,
        fingerprint,
    } = prepared;
    let id = match target {
        ArchiveTarget::Existing(id) => id,
        ArchiveTarget::NewIn(_) => Uuid::new_v4(),
    };
    let result = library::result_state(session);
    if let ArchiveTarget::NewIn(database) = target {
        let (play_mode, play_human_side) = library::play_side(session)?;
        let match_no: i64 = tx.query_row(
            "UPDATE counters SET value = value + 1 WHERE name = 'matches.match_no'
             RETURNING value",
            [],
            |row| row.get(0),
        )?;
        // PostgreSQL's `created_at::date` on a server in UTC.
        let inserted = tx.execute(
            "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                 position_count, original, sgf, database_id, created_at, played_on, result_state,
                 white_score, black_score, play_mode, play_human_side, match_no,
                 player_source_platform)
             SELECT ?1, ?2, 'sgf', ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, created_at,
                 date(created_at / 1000000, 'unixepoch'), ?10, ?11, ?12, ?14, ?15, ?16, ?17
             FROM play_sessions WHERE id = ?13",
            params![
                Id(id),
                library::filename(session),
                hash,
                imported.players[0],
                imported.players[1],
                session.match_length,
                sgf.as_bytes(),
                sgf,
                Id(database),
                result,
                session.scores[0],
                session.scores[1],
                Id(session.id),
                play_mode.map(play_mode_text).transpose()?,
                play_human_side,
                match_no,
                derived::player_platform(None, None),
            ],
        )?;
        anyhow::ensure!(inserted == 1, "Play session not found");
        derived::catalog_match_players(tx, id)?;
    }
    update_mode_metadata(tx, session, id)?;
    let (changed, old_white, old_black): (Flag, String, String) = tx.query_row(
        "SELECT sgf <> ?2, white, black FROM matches WHERE id = ?1",
        params![Id(id), sgf],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let invalidated_jobs = if changed.0 {
        // A worker must not append checkpoints for a superseded source.
        // Preserve completed history and position analyses, fence in-flight
        // match jobs.
        fail_match_jobs(tx, id)?
    } else {
        Vec::new()
    };
    let stored = checked_positions(tx, id, &imported.positions, mode)?;
    let kept = imported.positions.len() as i64;
    if mode == SyncMode::Rewind && imported.positions.len() < stored.len() {
        // Delete only tail positions so surviving position UUIDs, notes and
        // analyses stay intact.
        let jobs = tx
            .prepare(
                "SELECT DISTINCT a.job_id FROM move_analyses a JOIN positions p
                     ON p.id = a.position_uuid
                 WHERE p.match_uuid = ?1 AND p.ordinal >= ?2",
            )?
            .query_map(params![Id(id), kept], |row| row.get::<_, Id>(0))?
            .map(|id| id.map(Uuid::from))
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let imported_rows: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM imported_analyses a JOIN positions p
                 ON p.id = a.position_uuid WHERE p.match_uuid = ?1 AND p.ordinal >= ?2)",
            params![Id(id), kept],
            |row| row.get(0),
        )?;
        tx.execute(
            "DELETE FROM positions WHERE match_uuid = ?1 AND ordinal >= ?2",
            params![Id(id), kept],
        )?;
        // The cascade deletes the jobs' analysed decisions and detaches
        // imported analyses from their positions: PostgreSQL's revision
        // triggers fire on both, and its review-hit trigger on the update.
        derived::mark_native_analysis_rows(tx, &jobs)?;
        if imported_rows {
            derived::mark_imported_analysis_rows(tx, &[id])?;
            derived::drop_review_hits(tx, &[id])?;
        }
    }
    let positions = matches_sqlite::append_positions(tx, id, &imported, &stored)?;
    if mode == SyncMode::Rewind {
        let max_game = imported.games.iter().map(|game| game.game_no).max();
        let imported_rows: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM imported_analyses
                 WHERE match_uuid = ?1 AND (?2 IS NULL OR game_no > ?2))",
            params![Id(id), max_game],
            |row| row.get(0),
        )?;
        tx.execute(
            "DELETE FROM match_games WHERE match_uuid = ?1 AND (?2 IS NULL OR game_no > ?2)",
            params![Id(id), max_game],
        )?;
        // The cascade deletes the games' imported analyses: PostgreSQL's
        // revision trigger fires, its review-hit trigger does not.
        if imported_rows {
            derived::mark_imported_analysis_rows(tx, &[id])?;
        }
        trim_moves(tx, id, &imported.games, &source_moves)?;
    }
    let previous = if mode == SyncMode::AppendOnly && matches!(target, ArchiveTarget::Existing(_)) {
        saved_games(tx, id)?
    } else {
        HashMap::new()
    };
    sync_games(tx, id, &imported.games, &previous)?;
    tx.execute(
        "UPDATE matches SET sha256 = ?2, original = ?3, sgf = ?4, white = ?5, black = ?6,
             position_count = ?7, played_record_fingerprint = ?11,
             metadata_version = metadata_version + CASE WHEN result_state IS NOT ?8
                 OR white_score IS NOT ?9 OR black_score IS NOT ?10 THEN 1 ELSE 0 END,
             result_state = ?8, white_score = ?9, black_score = ?10,
             source_revision = source_revision + CASE WHEN sgf <> ?4 THEN 1 ELSE 0 END
         WHERE id = ?1",
        params![
            Id(id),
            hash,
            sgf.as_bytes(),
            sgf,
            imported.players[0],
            imported.players[1],
            kept,
            result,
            session.scores[0],
            session.scores[1],
            fingerprint,
        ],
    )?;
    if old_white != imported.players[0] || old_black != imported.players[1] {
        derived::catalog_match_players(tx, id)?;
        derived::forget_decision_index_match(tx, id)?;
    }
    // Replay emits consecutive, one-based event numbers within each game.
    let pending = source_moves
        .chunk_by(|a, b| a.game_no == b.game_no)
        .flat_map(|events| {
            let skip = previous.get(&events[0].game_no).map_or(0, |old| old.prefix);
            &events[skip.min(events.len())..]
        });
    matches_sqlite::insert_moves(tx, id, &positions, pending)?;
    if matches!(target, ArchiveTarget::NewIn(_)) {
        tx.execute(
            "UPDATE play_sessions SET library_match_id = ?2, library_archived = 1 WHERE id = ?1",
            params![Id(session.id), Id(id)],
        )?;
    }
    Ok(SyncOutcome {
        match_id: id,
        invalidated_jobs,
    })
}

/// Check the replay against every surviving occurrence in ordinal order.
/// Borrow the stored text and keep only UUIDs, including the tail length
/// needed to prune a rewind. An append must never replace a past decision.
fn checked_positions(
    tx: &WriteTx<'_>,
    id: Uuid,
    imported: &[crate::import::ImportedPosition],
    mode: SyncMode,
) -> Result<Vec<Uuid>> {
    let mut statement = tx.prepare_cached(
        "SELECT id, ordinal, game_no, ply, player, die1, die2, board, position_id, gnubg_match_id, notation
         FROM positions WHERE match_uuid = ?1 ORDER BY ordinal",
    )?;
    let mut rows = statement.query([Id(id)])?;
    let mut ids = Vec::with_capacity(imported.len());
    while let Some(row) = rows.next()? {
        let ordinal = ids.len();
        if let Some(new) = imported.get(ordinal) {
            anyhow::ensure!(
                row.get::<_, usize>(1)? == ordinal
                    && row.get::<_, i32>(2)? == new.game_no
                    && row.get::<_, i32>(3)? == new.ply
                    && row.get::<_, i32>(4)? == new.player
                    && [row.get::<_, i32>(5)?, row.get::<_, i32>(6)?] == new.dice
                    && row
                        .get::<_, Board>(7)?
                        .0
                        .into_iter()
                        .map(i32::from)
                        .eq(new.board.iter().copied())
                    && row.get_ref(8)?.as_str()? == new.position_id
                    && row.get_ref(9)?.as_str()? == new.match_id
                    && row.get_ref(10)?.as_str()? == new.notation,
                "Native play source rewrote an existing decision"
            );
        } else {
            anyhow::ensure!(
                mode == SyncMode::Rewind,
                "Native play source removed existing decisions"
            );
        }
        ids.push(row.get::<_, Id>(0)?.0);
    }
    anyhow::ensure!(
        mode != SyncMode::Rewind || imported.len() <= ids.len(),
        "Native play rewind added unexpected decisions"
    );
    Ok(ids)
}

struct SavedGame {
    position_count: i32,
    scores: [i32; 2],
    crawford: bool,
    cube_enabled: Option<bool>,
    prefix: usize,
}

// Source event numbers start at one and are unique within each game.
// If a move is missing, replay that game's catalog through the conflict-safe
// insert. Cube and resignation events do not have a checker position.
const SAVED_GAMES: &str =
    "SELECT g.game_no, g.position_count, g.white_score, g.black_score, g.crawford, g.cube_enabled,
            CASE WHEN count(e.move_no) = max(e.move_no) THEN count(e.move_no) ELSE 0 END
     FROM match_games g LEFT JOIN match_moves e
       ON e.match_uuid = g.match_uuid AND e.game_no = g.game_no
     WHERE g.match_uuid = ?1 GROUP BY g.game_no";

fn saved_games(tx: &WriteTx<'_>, id: Uuid) -> Result<HashMap<i32, SavedGame>> {
    Ok(tx
        .prepare_cached(SAVED_GAMES)?
        .query_map([Id(id)], |row| {
            Ok((
                row.get(0)?,
                SavedGame {
                    position_count: row.get(1)?,
                    scores: [row.get(2)?, row.get(3)?],
                    crawford: row.get::<_, Flag>(4)?.0,
                    cube_enabled: row.get::<_, Option<Flag>>(5)?.map(|f| f.0),
                    prefix: row.get(6)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn sync_games(
    tx: &WriteTx<'_>,
    id: Uuid,
    imported: &[crate::model::MatchGame],
    previous: &HashMap<i32, SavedGame>,
) -> Result<()> {
    let mut games = tx.prepare_cached(
        "INSERT INTO match_games (id, match_uuid, game_no, position_count, white_score,
             black_score, crawford, cube_enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (match_uuid, game_no) DO UPDATE SET
             position_count = excluded.position_count, white_score = excluded.white_score,
             black_score = excluded.black_score, crawford = excluded.crawford,
             cube_enabled = excluded.cube_enabled",
    )?;
    for game in imported {
        if let Some(old) = previous.get(&game.game_no)
            && old.position_count == game.position_count
            && old.scores == [game.white_score, game.black_score]
            && old.crawford == game.crawford
            && old.cube_enabled == game.cube_enabled
        {
            continue;
        }
        games.execute(params![
            Id(Uuid::new_v4()),
            Id(id),
            game.game_no,
            game.position_count,
            game.white_score,
            game.black_score,
            Flag(game.crawford),
            game.cube_enabled.map(Flag),
        ])?;
    }
    Ok(())
}

fn trim_moves(
    tx: &WriteTx<'_>,
    id: Uuid,
    games: &[crate::model::MatchGame],
    moves: &[crate::import::sgf::SourceMove],
) -> Result<()> {
    for game in games {
        let last = moves
            .iter()
            .filter(|event| event.game_no == game.game_no)
            .map(|event| event.move_no)
            .max()
            .unwrap_or(0);
        tx.execute(
            "DELETE FROM match_moves WHERE match_uuid = ?1 AND game_no = ?2 AND move_no > ?3",
            params![Id(id), game.game_no, last],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod append_tests;
