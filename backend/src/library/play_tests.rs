//! Play sessions and their library matches on PostgreSQL and on a new
//! library: the answers of every call and the rows they leave behind.
//!
//! Nothing here starts an engine. The scenario saves sessions and the SGF
//! their native engine would have written at the store level, and calls the
//! facade for everything that needs no engine: listing, reading, exporting,
//! changing the playing mode, pausing and resuming, forfeiting and the
//! review of a forfeited match. A bot match grows, has its running and
//! queued analyses failed by a new source, and rewinds over analysed
//! decisions; a detached match is archived again on pause; a money session
//! keeps and prunes its game reports; copies block a resume.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    api::AppState,
    facade::BackendFacade,
    play::{
        BOT_DATABASE_ID, PlayAction, PlayActionRequest, PlayMode, PlayModeRequest, PlayReview,
        PlayReviewRequest, PlaySession, testing,
    },
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::collections::HashMap;
use uuid::Uuid;

const BOT: Uuid = Uuid::from_u128(0x91a1);
const HUMAN: Uuid = Uuid::from_u128(0x91a2);
const MONEY: Uuid = Uuid::from_u128(0x91a3);
/// The bot match's running, completed and queued analyses.
const RUNNING: Uuid = Uuid::from_u128(0x10b1);
const COMPLETED: Uuid = Uuid::from_u128(0x10b2);
const QUEUED: Uuid = Uuid::from_u128(0x10b3);
/// A queued rollout of the bot match, which a new source leaves alone.
const ROLLOUT: Uuid = Uuid::from_u128(0x10b4);
const LEASE: Uuid = Uuid::from_u128(0x1ea5);

/// The engine snapshot every seeded job keeps.
const SNAPSHOT: &str =
    r#"{"engine_id":"gnubg","gnubg_path":"/missing/gnubg","engine_version":null}"#;

const ROOT: &str = "(;GM[6]FF[4]PW[Human]PB[GNUbg]MI[length:5][game:0][ws:0][bs:0]";

/// The bot match's native SGF after `moves` source events.
fn bot_sgf(moves: usize) -> String {
    let events = [";W[31hefe]", ";B[double]", ";W[take]", ";B[42qusu]"];
    format!("{ROOT}{})", events[..moves].concat())
}

fn session(id: Uuid, human: bool, length: i32) -> PlaySession {
    serde_json::from_value(crate::play::test_session_json(
        id,
        json!({
            "version": 0,
            "human_name": if human { "Alice" } else { "Human" },
            "opponent": if human { "human" } else { "bot" },
            "opponent_name": if human { Some("Bob") } else { None },
            "match_length": length,
            "position": {
                "id": id, "match_uuid": id, "ordinal": 0, "game_no": 1, "ply": 0,
                "player": 0, "dice": [3, 1], "board": vec![0; 26],
                "position_id": "", "gnubg_match_id": "", "notation": ""
            },
        }),
    ))
    .unwrap()
}

fn pg(id: Uuid) -> String {
    format!("'{id}'")
}

fn lib(id: Uuid) -> String {
    format!("x'{}'", id.simple())
}

/// Run the statements `postgres` or `library` on the store `state` uses.
pub(super) async fn exec(state: &AppState, postgres: String, library: String) {
    match state.library() {
        Some(store) => store
            .write(move |tx| -> anyhow::Result<()> { Ok(tx.execute_batch(&library)?) })
            .await
            .unwrap_or_else(|error| panic!("{error}")),
        None => {
            sqlx::raw_sql(&postgres)
                .execute(state.reference_pool())
                .await
                .unwrap_or_else(|error| panic!("{postgres}: {error}"));
        }
    }
}

/// The rows of `postgres` or `library`, each a JSON array as text.
pub(super) async fn rows(state: &AppState, postgres: &str, library: &'static str) -> Vec<Value> {
    match state.library() {
        Some(store) => store
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, library)?) })
            .await
            .unwrap_or_else(|error| panic!("{library}: {error}")),
        None => rows_on_postgres(state.reference_pool(), postgres).await,
    }
}

/// Record under `name` which jobs' and matches' analysis revisions changed since
/// `seen`, and remember the current ones: each store writes its own tokens.
/// Without a name only remember them: raw seed rows leave revisions on
/// PostgreSQL alone.
async fn revisions(
    state: &AppState,
    t: &mut Transcript,
    name: Option<&str>,
    seen: &mut HashMap<String, String>,
) {
    let mut current = rows(
        state,
        "SELECT json_build_array('job ' || job_id::text, revision)::text
         FROM native_analysis_revisions ORDER BY job_id",
        "SELECT json_array('job ' || nd_uuid(job_id), revision) FROM native_analysis_revisions
         ORDER BY job_id",
    )
    .await;
    current.extend(
        rows(
            state,
            "SELECT json_build_array('match ' || m.filename, r.revision)::text
             FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id
             ORDER BY m.filename COLLATE \"C\"",
            "SELECT json_array('match ' || m.filename, r.revision)
             FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id
             ORDER BY m.filename",
        )
        .await,
    );
    let mut changed = Vec::new();
    for row in current {
        let key = row[0].as_str().unwrap().to_owned();
        let revision = row[1].as_str().unwrap().to_owned();
        if seen.get(&key) != Some(&revision) {
            changed.push(key.clone());
        }
        seen.insert(key, revision);
    }
    if let Some(name) = name {
        t.step::<Vec<String>>(name, Ok(changed)).unwrap();
    }
}

/// The tables a play write leaves behind, on PostgreSQL and on a library.
const TABLES: [(&str, &str, &str); 14] = [
    (
        "sessions",
        "SELECT json_build_array(s.id::text, s.version, s.library_match_id::text,
             s.library_archived, s.paused_from_database_id::text, s.native_id, s.sgf,
             s.state->>'phase', (s.state->>'version')::bigint, s.state->>'library_match_id',
             s.state->>'study_report_id')::text
         FROM play_sessions s ORDER BY s.id",
        "SELECT json_array(nd_uuid(s.id), s.version, nd_uuid(s.library_match_id),
             json(iif(s.library_archived, 'true', 'false')), nd_uuid(s.paused_from_database_id),
             s.native_id, s.sgf, s.state ->> 'phase', CAST(s.state ->> 'version' AS INTEGER),
             s.state ->> 'library_match_id', s.state ->> 'study_report_id')
         FROM play_sessions s ORDER BY s.id",
    ),
    (
        "matches",
        "SELECT json_build_array(m.filename, m.format, m.sha256, m.white, m.black,
             m.match_length, m.position_count, m.database_id::text, m.result_state,
             m.white_score, m.black_score, m.metadata_version, m.source_revision, m.play_mode,
             m.play_assisted, m.play_human_side, m.player_source_platform,
             m.played_on = m.created_at::date, encode(m.played_record_fingerprint, 'hex'),
             convert_from(m.original, 'UTF8') = m.sgf, m.sgf)::text
         FROM matches m ORDER BY m.filename COLLATE \"C\"",
        "SELECT json_array(m.filename, m.format, m.sha256, m.white, m.black,
             m.match_length, m.position_count, nd_uuid(m.database_id), m.result_state,
             m.white_score, m.black_score, m.metadata_version, m.source_revision, m.play_mode,
             json(iif(m.play_assisted, 'true', 'false')), m.play_human_side,
             m.player_source_platform,
             json(iif(m.played_on = date(m.created_at / 1000000, 'unixepoch'), 'true', 'false')),
             iif(m.played_record_fingerprint IS NULL, NULL,
                 lower(hex(m.played_record_fingerprint))),
             json(iif(CAST(m.original AS TEXT) = m.sgf, 'true', 'false')), m.sgf)
         FROM matches m ORDER BY m.filename",
    ),
    (
        "positions",
        "SELECT json_build_array(m.filename, p.id::text, p.ordinal, p.game_no, p.ply, p.player, p.dice,
             p.position_id, p.gnubg_match_id, p.notation)::text
         FROM positions p JOIN matches m ON m.id = p.match_uuid
         ORDER BY m.filename COLLATE \"C\", p.ordinal",
        "SELECT json_array(m.filename, nd_uuid(p.id), p.ordinal, p.game_no, p.ply, p.player,
             json_array(p.die1, p.die2), p.position_id, p.gnubg_match_id, p.notation)
         FROM positions p JOIN matches m ON m.id = p.match_uuid ORDER BY m.filename, p.ordinal",
    ),
    (
        "games",
        "SELECT json_build_array(m.filename, g.game_no, g.position_count, g.white_score,
             g.black_score, g.crawford, g.cube_enabled)::text
         FROM match_games g JOIN matches m ON m.id = g.match_uuid
         ORDER BY m.filename COLLATE \"C\", g.game_no",
        "SELECT json_array(m.filename, g.game_no, g.position_count, g.white_score,
             g.black_score, json(iif(g.crawford, 'true', 'false')),
             json(CASE g.cube_enabled WHEN 1 THEN 'true' WHEN 0 THEN 'false' END))
         FROM match_games g JOIN matches m ON m.id = g.match_uuid ORDER BY m.filename, g.game_no",
    ),
    (
        "moves",
        "SELECT json_build_array(m.filename, e.id::text, e.game_no, e.move_no, e.kind, e.player,
             e.notation, (SELECT ordinal FROM positions WHERE id = e.position_uuid), e.dice,
             e.position_id, e.gnubg_match_id)::text
         FROM match_moves e JOIN matches m ON m.id = e.match_uuid
         ORDER BY m.filename COLLATE \"C\", e.game_no, e.move_no",
        "SELECT json_array(m.filename, nd_uuid(e.id), e.game_no, e.move_no, e.kind, e.player,
             e.notation,
             (SELECT ordinal FROM positions WHERE id = e.position_uuid),
             json_array(e.die1, e.die2), e.position_id, e.gnubg_match_id)
         FROM match_moves e JOIN matches m ON m.id = e.match_uuid
         ORDER BY m.filename, e.game_no, e.move_no",
    ),
    (
        "players",
        "SELECT json_build_array(m.filename, p.side, a.platform, a.name)::text
         FROM match_players p JOIN matches m ON m.id = p.match_id
         JOIN player_aliases a ON a.id = p.alias_id ORDER BY m.filename COLLATE \"C\", p.side",
        "SELECT json_array(m.filename, p.side, a.platform, a.name)
         FROM match_players p JOIN matches m ON m.id = p.match_id
         JOIN player_aliases a ON a.id = p.alias_id ORDER BY m.filename, p.side",
    ),
    (
        "jobs",
        "SELECT json_build_array(j.id::text, j.status, j.error, j.progress,
             j.lease_token IS NULL, j.total_games, j.completed_games)::text
         FROM jobs j ORDER BY j.id",
        "SELECT json_array(nd_uuid(j.id), j.status, j.error, j.progress,
             json(iif(j.lease_token IS NULL, 'true', 'false')), j.total_games,
             j.completed_games)
         FROM jobs j ORDER BY j.id",
    ),
    (
        "job events",
        "SELECT json_build_array(e.job_id::text, e.event, e.data)::text
         FROM job_events e ORDER BY e.job_id, e.id",
        "SELECT json_array(nd_uuid(e.job_id), e.event, json(e.data))
         FROM job_events e ORDER BY e.job_id, e.id",
    ),
    (
        "timing",
        "SELECT json_build_array(t.job_id::text, t.active_started_at IS NULL,
             t.active_elapsed_ms::bigint)::text
         FROM match_analysis_timing t ORDER BY t.job_id",
        "SELECT json_array(nd_uuid(t.job_id),
             json(iif(t.active_started_at IS NULL, 'true', 'false')),
             CAST(t.active_elapsed_ms AS INTEGER))
         FROM match_analysis_timing t ORDER BY t.job_id",
    ),
    (
        "analyses",
        "SELECT json_build_array(a.job_id::text, a.decision_no,
             (SELECT ordinal FROM positions WHERE id = a.position_uuid))::text
         FROM move_analyses a ORDER BY a.job_id, a.decision_no",
        "SELECT json_array(nd_uuid(a.job_id), a.decision_no,
             (SELECT ordinal FROM positions WHERE id = a.position_uuid))
         FROM move_analyses a ORDER BY a.job_id, a.decision_no",
    ),
    (
        "reports",
        "SELECT json_build_array(r.session_id::text, r.game_no, r.library_match_id::text,
             r.id = r.session_id, (r.state->>'version')::bigint, r.state->>'phase',
             r.state->'review_game_no', r.state->>'study_report_id' = r.id::text,
             r.state->'review' IS NOT NULL, r.sgf)::text
         FROM study_report_snapshots r ORDER BY r.session_id, r.game_no",
        "SELECT json_array(nd_uuid(r.session_id), r.game_no, nd_uuid(r.library_match_id),
             json(iif(r.id = r.session_id, 'true', 'false')),
             CAST(r.state ->> 'version' AS INTEGER), r.state ->> 'phase',
             json(r.state -> 'review_game_no'),
             json(iif(r.state ->> 'study_report_id' = nd_uuid(r.id), 'true', 'false')),
             json(iif(r.state -> 'review' IS NOT NULL, 'true', 'false')), r.sgf)
         FROM study_report_snapshots r ORDER BY r.session_id, r.game_no",
    ),
    (
        "imported analyses",
        "SELECT json_build_array(m.filename, a.source_ordinal, a.game_no,
             (SELECT ordinal FROM positions WHERE id = a.position_uuid))::text
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.filename COLLATE \"C\", a.source_ordinal",
        "SELECT json_array(m.filename, a.source_ordinal, a.game_no,
             (SELECT ordinal FROM positions WHERE id = a.position_uuid))
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.filename, a.source_ordinal",
    ),
    (
        "review hits",
        "SELECT json_build_array(m.filename, h.analysis_id)::text
         FROM review_hit_sets h JOIN matches m ON m.id = h.match_id
         ORDER BY m.filename COLLATE \"C\", h.analysis_id",
        "SELECT json_array(m.filename, h.analysis_id)
         FROM review_hit_sets h JOIN matches m ON m.id = h.match_id
         ORDER BY m.filename, h.analysis_id",
    ),
    (
        "decision index",
        "SELECT json_build_array(m.filename)::text
         FROM decision_index_matches d JOIN matches m ON m.id = d.match_id
         ORDER BY m.filename COLLATE \"C\"",
        "SELECT json_array(m.filename)
         FROM decision_index_matches d JOIN matches m ON m.id = d.match_id ORDER BY m.filename",
    ),
];

async fn tables(state: &AppState, t: &mut Transcript, label: &str) {
    for (name, postgres, library) in TABLES {
        let found = rows(state, postgres, library).await;
        t.step::<Vec<Value>>(&format!("{name} {label}"), Ok(found))
            .unwrap();
    }
}

/// The session and match rows alone.
async fn sessions_and_matches(state: &AppState, t: &mut Transcript, label: &str) {
    for (name, postgres, library) in &TABLES[..2] {
        let found = rows(state, postgres, library).await;
        t.step::<Vec<Value>>(&format!("{name} {label}"), Ok(found))
            .unwrap();
    }
}

/// [`tables`] for sessions with new ids each run: the ids inside file names
/// and sources, and the hashes of those sources, are blanked.
async fn scrubbed_tables(state: &AppState, t: &mut Transcript, label: &str) {
    let ids =
        regex::Regex::new(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap();
    let hash = regex::Regex::new(r"^[0-9a-f]{64}$").unwrap();
    fn scrub(value: &mut Value, ids: &regex::Regex, hash: &regex::Regex) {
        match value {
            Value::String(text) if text.len() > 36 && ids.is_match(text) => {
                *text = ids.replace_all(text, "<session>").into_owned();
            }
            Value::String(text) if hash.is_match(text) => *text = "<hash>".into(),
            Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, ids, hash)),
            _ => {}
        }
    }
    for (name, postgres, library) in TABLES {
        let mut found = rows(state, postgres, library).await;
        found.iter_mut().for_each(|row| scrub(row, &ids, &hash));
        // Random ids order the rows differently on each store: order them
        // by everything else.
        found.sort_by_cached_key(|row| ids.replace_all(&row.to_string(), "").into_owned());
        t.step::<Vec<Value>>(&format!("{name} {label}"), Ok(found))
            .unwrap();
    }
}

/// Seed the bot match's analyses: a running one with progress and active
/// timing, a completed one with a decision on every position, a queued
/// one, and a queued rollout.
async fn seed_analyses(state: &AppState) {
    let jobs = [
        (RUNNING, "match", "running", 40, 0),
        (COMPLETED, "match", "completed", 100, 1),
        (QUEUED, "match", "queued", 0, 0),
        (ROLLOUT, "rollout", "queued", 0, 0),
    ];
    let mut postgres = String::new();
    let mut library = String::new();
    for (job, kind, status, progress, completed) in jobs {
        postgres += &format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, progress, total_games,
                 completed_games, engine_config, engine_snapshot)
             SELECT {}, library_match_id, '{kind}', 2, '{status}', {progress}, 1, {completed},
                 '{status}', '{SNAPSHOT}'::jsonb FROM play_sessions WHERE id = {};",
            pg(job),
            pg(BOT)
        );
        library += &format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, progress, total_games,
                 completed_games, engine_config, engine_snapshot, created_at, updated_at,
                 source_revision)
             SELECT {}, library_match_id, '{kind}', 2, '{status}', {progress}, 1, {completed},
                 '{status}', '{SNAPSHOT}', 0, 0,
                 (SELECT source_revision FROM matches WHERE id = library_match_id)
             FROM play_sessions WHERE id = {};",
            lib(job),
            lib(BOT)
        );
    }
    postgres += &format!(
        "UPDATE jobs SET lease_token = {lease} WHERE id = {running};
         INSERT INTO job_events (job_id, event, data)
         VALUES ({running}, 'running', '{{\"status\": \"running\"}}'),
                ({running}, 'progress', '{{\"progress\": 40}}');
         INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves, lease_token,
             attempt, active_elapsed_ms, active_started_at)
         VALUES ({running}, 10, 4, {lease}, 1, 1500, now());
         INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
             equity_loss, data)
         SELECT {completed}, p.id, 1, p.ordinal + 1, p.player, 'checker', 0.1, '{{}}'
         FROM positions p JOIN play_sessions s ON s.library_match_id = p.match_uuid
         WHERE s.id = {bot};",
        lease = pg(LEASE),
        running = pg(RUNNING),
        completed = pg(COMPLETED),
        bot = pg(BOT),
    );
    library += &format!(
        "UPDATE jobs SET lease_token = {lease} WHERE id = {running};
         INSERT INTO job_events (job_id, event, data, created_at)
         VALUES ({running}, 'running', '{{\"status\": \"running\"}}', 0),
                ({running}, 'progress', '{{\"progress\": 40}}', 0);
         INSERT INTO match_analysis_timing (job_id, total_moves, completed_moves, lease_token,
             attempt, active_elapsed_ms, active_started_at)
         VALUES ({running}, 10, 4, {lease}, 1, 1500, 1767225600000000);
         INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
             equity_loss, data)
         SELECT {completed}, p.id, 1, p.ordinal + 1, p.player, 'checker', 0.1, '{{}}'
         FROM positions p JOIN play_sessions s ON s.library_match_id = p.match_uuid
         WHERE s.id = {bot};",
        lease = lib(LEASE),
        running = lib(RUNNING),
        completed = lib(COMPLETED),
        bot = lib(BOT),
    );
    exec(state, postgres, library).await;
}

/// Seed what a rewind of the bot match to one event drops or detaches: an
/// analysed and an imported decision at its second position, and the
/// match's review hits and decision index rows.
async fn seed_tail(state: &AppState) {
    let sql = |id: fn(Uuid) -> String, uuid: &str, indexed: &str| {
        let position = format!(
            "FROM positions p JOIN play_sessions s ON s.library_match_id = p.match_uuid
             WHERE s.id = {} AND p.ordinal = 1",
            id(BOT)
        );
        format!(
            "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player,
                 kind, equity_loss, data)
             SELECT {completed}, p.id, 1, 2, p.player, 'checker', 0.2, '{{}}' {position};
             INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal,
                 game_no, source_move_no, kind, data)
             SELECT {uuid}, p.match_uuid, p.id, 0, 1, 3, 'checker', '{{}}' {position};
             INSERT INTO review_hit_sets (match_id, analysis_id, fingerprint{indexed_column})
             SELECT library_match_id, 'imported', 'f'{indexed} FROM play_sessions WHERE id = {bot};
             INSERT INTO decision_index_matches (match_id, fingerprint{indexed_column})
             SELECT library_match_id, 'f'{indexed} FROM play_sessions WHERE id = {bot};",
            completed = id(COMPLETED),
            bot = id(BOT),
            indexed_column = if indexed.is_empty() {
                ""
            } else {
                ", indexed_at"
            },
        )
    };
    exec(
        state,
        sql(pg, "gen_random_uuid()", ""),
        sql(lib, "randomblob(16)", ", 0"),
    )
    .await;
}

/// Seed a second game of the money session's match, with an imported
/// analysis, and review hits of the match.
async fn seed_second_game(state: &AppState) {
    let sql = |id: fn(Uuid) -> String, uuid: &str, indexed: &str| {
        let indexed_column = if indexed.is_empty() {
            ""
        } else {
            ", indexed_at"
        };
        format!(
            "INSERT INTO match_games (id, match_uuid, game_no, position_count, white_score,
                 black_score, crawford, cube_enabled)
             SELECT {uuid}, library_match_id, 2, 0, 1, 0, false, true
             FROM play_sessions WHERE id = {money};
             INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal,
                 game_no, source_move_no, kind, data)
             SELECT {uuid}, library_match_id, NULL, 0, 2, 1, 'cube', '{{}}'
             FROM play_sessions WHERE id = {money};
             INSERT INTO review_hit_sets (match_id, analysis_id, fingerprint{indexed_column})
             SELECT library_match_id, 'imported', 'f'{indexed}
             FROM play_sessions WHERE id = {money};",
            money = id(MONEY),
        )
    };
    exec(
        state,
        sql(pg, "gen_random_uuid()", ""),
        sql(lib, "randomblob(16)", ", 0"),
    )
    .await;
}

/// Delete the library match of `session`.
async fn detach(state: &AppState, session: Uuid) {
    exec(
        state,
        format!(
            "DELETE FROM matches WHERE id =
                 (SELECT library_match_id FROM play_sessions WHERE id = {})",
            pg(session)
        ),
        format!(
            "DELETE FROM matches WHERE id =
                 (SELECT library_match_id FROM play_sessions WHERE id = {})",
            lib(session)
        ),
    )
    .await;
}

/// Copy the library match of `session` into the collection `database`, or
/// the default collection, under `filename`.
async fn copy(state: &AppState, session: Uuid, database: Option<Uuid>, filename: &str) {
    let into = |id: fn(Uuid) -> String| {
        database.map_or("(SELECT id FROM databases WHERE is_default)".into(), id)
    };
    exec(
        state,
        format!(
            "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                 position_count, original, sgf, database_id)
             SELECT gen_random_uuid(), '{filename}', 'sgf', m.sha256, m.white, m.black,
                 m.match_length, 0, m.original, m.sgf, {}
             FROM matches m JOIN play_sessions s ON s.library_match_id = m.id WHERE s.id = {}",
            into(pg),
            pg(session)
        ),
        format!(
            "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                 position_count, original, sgf, database_id, created_at, match_no)
             SELECT randomblob(16), '{filename}', 'sgf', m.sha256, m.white, m.black,
                 m.match_length, 0, m.original, m.sgf, {}, 0,
                 (SELECT max(match_no) + 1 FROM matches)
             FROM matches m JOIN play_sessions s ON s.library_match_id = m.id WHERE s.id = {}",
            into(lib),
            lib(session)
        ),
    )
    .await;
}

async fn delete_copy(state: &AppState, filename: &str) {
    exec(
        state,
        format!("DELETE FROM matches WHERE filename = '{filename}'"),
        format!("DELETE FROM matches WHERE filename = '{filename}'"),
    )
    .await;
}

fn action(action: PlayAction, version: i64) -> PlayActionRequest {
    PlayActionRequest {
        decision_id: None,
        version,
        action,
        move_index: None,
        resign_level: None,
        dice: None,
    }
}

/// The session `id` as saved, at its current version.
async fn current(facade: &BackendFacade, id: Uuid) -> PlaySession {
    facade.get_play_session(id).await.unwrap()
}

async fn bot_match(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let mut seen = HashMap::new();
    let mut bot = session(BOT, false, 5);
    t.step("insert bot", testing::insert(state, bot.clone()).await)
        .unwrap();
    for moves in 1..=2 {
        bot.version = moves as i64;
        t.step(
            &format!("bot after {moves} events"),
            testing::persist(state, &bot, &bot_sgf(moves), moves as i64 - 1, true, None).await,
        )
        .unwrap();
    }
    seed_analyses(state).await;
    revisions(state, t, None, &mut seen).await;
    tables(state, t, "seeded").await;

    // A new source fails the running and queued analyses.
    bot.version = 3;
    t.step(
        "bot after 4 events",
        testing::persist(state, &bot, &bot_sgf(4), 2, true, None).await,
    )
    .unwrap();
    revisions(state, t, Some("revisions after the new source"), &mut seen).await;
    // The same source again changes nothing.
    bot.version = 4;
    t.step(
        "bot unchanged",
        testing::persist(state, &bot, &bot_sgf(4), 3, true, None).await,
    )
    .unwrap();
    revisions(state, t, Some("revisions after the same source"), &mut seen).await;
    t.step(
        "stale version",
        testing::persist(state, &bot, &bot_sgf(4), 3, true, None).await,
    )
    .ok();
    t.step(
        "rewritten decision",
        testing::persist(
            state,
            &bot,
            &format!("{ROOT};W[42hdfd];B[double];W[take];B[42qusu])"),
            4,
            true,
            None,
        )
        .await,
    )
    .ok();
    t.step(
        "removed decision",
        testing::persist(state, &bot, &bot_sgf(1), 4, true, None).await,
    )
    .ok();
    seed_tail(state).await;
    revisions(state, t, None, &mut seen).await;
    tables(state, t, "after the new source").await;

    // A rewind drops the analysed tail decisions.
    bot.version = 5;
    t.step(
        "rewind grows",
        testing::rewind(
            state,
            &bot,
            &format!("{ROOT};W[31hefe];B[double];W[take];B[42qusu];W[42hdfd])"),
            4,
        )
        .await,
    )
    .ok();
    t.step(
        "rewind to one event",
        testing::rewind(state, &bot, &bot_sgf(1), 4).await,
    )
    .unwrap();
    revisions(state, t, Some("revisions after the rewind"), &mut seen).await;
    tables(state, t, "after the rewind").await;

    // A new name rebuilds the player catalog and drops the decision index.
    bot.human_name = "Hugo".into();
    bot.version = 6;
    t.step(
        "renamed",
        testing::persist(state, &bot, &bot_sgf(1), 5, true, None).await,
    )
    .unwrap();
    tables(state, t, "after the rename").await;

    // Playing mode, pause and resume.
    t.step(
        "coach",
        facade
            .change_play_mode(
                BOT,
                PlayModeRequest {
                    version: 6,
                    play_mode: PlayMode::Coach,
                    tutor_threshold: None,
                },
            )
            .await,
    )
    .unwrap();
    let version = current(facade, BOT).await.version;
    t.step(
        "resume an active match",
        facade.resume_play_session(BOT, version).await,
    )
    .ok();
    t.step("pause", facade.pause_play_session(BOT, version).await)
        .unwrap();
    t.step(
        "pause a paused match",
        facade.pause_play_session(BOT, version + 1).await,
    )
    .ok();
    tables(state, t, "while paused").await;
    t.step("resume", facade.resume_play_session(BOT, version + 1).await)
        .unwrap();
    tables(state, t, "after the resume").await;

    // A detached match is archived again on pause, and a resume without it
    // is refused.
    detach(state, BOT).await;
    t.step("detached", facade.get_play_session(BOT).await)
        .unwrap();
    t.step(
        "pause detached",
        facade.pause_play_session(BOT, version + 2).await,
    )
    .unwrap();
    tables(state, t, "archived on pause").await;
    detach(state, BOT).await;
    t.step(
        "resume without a match",
        facade.resume_play_session(BOT, version + 3).await,
    )
    .ok();
}

async fn human_match(facade: &BackendFacade, t: &mut Transcript) -> Option<PlayReview> {
    let state = facade.state();
    t.step(
        "insert human",
        testing::insert(state, session(HUMAN, true, 3)).await,
    )
    .unwrap();
    sessions_and_matches(state, t, "after the human insert").await;
    t.step(
        "review before the end",
        facade
            .review_play_session(HUMAN, PlayReviewRequest { version: 0 })
            .await,
    )
    .ok();
    // A match moved to Bot Matches pauses from there and returns there.
    exec(
        state,
        format!(
            "UPDATE matches SET database_id = {} WHERE id =
                 (SELECT library_match_id FROM play_sessions WHERE id = {})",
            pg(BOT_DATABASE_ID),
            pg(HUMAN)
        ),
        format!(
            "UPDATE matches SET database_id = {} WHERE id =
                 (SELECT library_match_id FROM play_sessions WHERE id = {})",
            lib(BOT_DATABASE_ID),
            lib(HUMAN)
        ),
    )
    .await;
    t.step(
        "tutor",
        facade
            .change_play_mode(
                HUMAN,
                PlayModeRequest {
                    version: 0,
                    play_mode: PlayMode::Tutor,
                    tutor_threshold: None,
                },
            )
            .await,
    )
    .unwrap();
    let version = current(facade, HUMAN).await.version;
    t.step(
        "pause human",
        facade.pause_play_session(HUMAN, version).await,
    )
    .unwrap();
    tables(state, t, "while the human match is paused").await;
    t.step(
        "resume human",
        facade.resume_play_session(HUMAN, version + 1).await,
    )
    .unwrap();
    t.step(
        "forfeit",
        facade
            .act_in_play_session(HUMAN, action(PlayAction::ForfeitMatch, version + 2))
            .await,
    )
    .unwrap();
    t.step("forfeited", facade.get_play_session(HUMAN).await)
        .unwrap();
    t.step(
        "pause a finished match",
        facade.pause_play_session(HUMAN, version + 3).await,
    )
    .ok();
    t.step(
        "review",
        facade
            .review_play_session(
                HUMAN,
                PlayReviewRequest {
                    version: version + 3,
                },
            )
            .await,
    )
    .unwrap();
    t.step("human sgf", facade.play_session_sgf(HUMAN).await)
        .unwrap();
    tables(state, t, "after the review").await;

    // Rewinding out of the finished match drops its report.
    let mut rewound = current(facade, HUMAN).await;
    let review = rewound.review.clone();
    rewound.phase = serde_json::from_value(json!("move")).unwrap();
    rewound.review = None;
    rewound.match_forfeited = false;
    rewound.winner = None;
    rewound.scores = [0, 0];
    rewound.version += 1;
    t.step(
        "rewind out of the end",
        testing::rewind(state, &rewound, "", rewound.version - 1).await,
    )
    .unwrap();
    review
}

async fn money_session(facade: &BackendFacade, t: &mut Transcript, review: Option<PlayReview>) {
    let state = facade.state();
    let mut money = session(MONEY, false, 0);
    t.step("insert money", testing::insert(state, money.clone()).await)
        .unwrap();
    // The reports of three finished games.
    for game in 1..=3 {
        let mut finished = money.clone();
        finished.game_no = game;
        finished.review = review.clone();
        finished.phase = serde_json::from_value(json!("game_over")).unwrap();
        money.game_no = game;
        money.version = game as i64;
        t.step(
            &format!("report of game {game}"),
            testing::persist(state, &money, "", game as i64 - 1, false, Some(&finished)).await,
        )
        .unwrap();
    }
    // A reviewed money game archives its own report, which game 3 already
    // has.
    money.review = review;
    money.phase = serde_json::from_value(json!("game_over")).unwrap();
    money.version = 4;
    t.step(
        "money game 3 reviewed",
        testing::persist(state, &money, "", 3, false, None).await,
    )
    .unwrap();
    money.review = None;
    // Back to the end of game 2, then into game 2; the match's second game
    // goes.
    seed_second_game(state).await;
    let mut seen = HashMap::new();
    revisions(state, t, None, &mut seen).await;
    for (phase, version) in [("game_over", 4), ("move", 5)] {
        money.game_no = 2;
        money.phase = serde_json::from_value(json!(phase)).unwrap();
        money.version = version + 1;
        t.step(
            &format!("rewind to game 2 {phase}"),
            testing::rewind(state, &money, "", version).await,
        )
        .unwrap();
        revisions(
            state,
            t,
            Some(&format!("revisions after the rewind to {phase}")),
            &mut seen,
        )
        .await;
        tables(state, t, &format!("after the rewind to {phase}")).await;
    }

    // Copies in every destination block the resume.
    t.step("pause money", facade.pause_play_session(MONEY, 6).await)
        .unwrap();
    copy(
        state,
        MONEY,
        Some(BOT_DATABASE_ID),
        "copy in bot matches.sgf",
    )
    .await;
    copy(state, MONEY, None, "copy in unsorted.sgf").await;
    t.step("resume blocked", facade.resume_play_session(MONEY, 7).await)
        .ok();
    delete_copy(state, "copy in bot matches.sgf").await;
    t.step(
        "resume into bot matches",
        facade.resume_play_session(MONEY, 7).await,
    )
    .unwrap();
    delete_copy(state, "copy in unsorted.sgf").await;

    // A bot match paused from another collection falls back to Bot Matches
    // when a copy blocks its origin.
    let to_unsorted = |id: fn(Uuid) -> String| {
        format!(
            "UPDATE matches SET database_id = (SELECT id FROM databases WHERE is_default)
             WHERE id = (SELECT library_match_id FROM play_sessions WHERE id = {})",
            id(MONEY)
        )
    };
    exec(state, to_unsorted(pg), to_unsorted(lib)).await;
    t.step(
        "pause money from unsorted",
        facade.pause_play_session(MONEY, 8).await,
    )
    .unwrap();
    copy(state, MONEY, None, "copy in unsorted.sgf").await;
    t.step(
        "resume from unsorted into bot matches",
        facade.resume_play_session(MONEY, 9).await,
    )
    .unwrap();
    delete_copy(state, "copy in unsorted.sgf").await;
    sessions_and_matches(state, t, "after the resume into bot matches").await;
}

/// A benchmark run that holds a live lease refuses a new session on both
/// stores; the run is removed afterwards.
async fn measuring_benchmark(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let run = Uuid::from_u128(0xbe4c);
    let token = Uuid::from_u128(0xbe4d);
    let columns = "id, queue_no, status, created_at, started_at, machine, engine_id, \
                   engine_name, engine_version, engine_path, plies, play_reference, \
                   worker_token, lease_until";
    exec(
        state,
        format!(
            "INSERT INTO benchmark_runs ({columns}) VALUES ({}, 900, 'running', now(), now(), \
             '{{}}', 'neongammon', 'NeonGammon', 'test', 'unused', 1, \
             '{{\"total_turns\": 1}}', {}, now() + interval '1 hour')",
            pg(run),
            pg(token)
        ),
        format!(
            "INSERT INTO benchmark_runs ({columns}) VALUES ({}, 900, 'running', \
             CAST(unixepoch('subsec') * 1000000 AS INTEGER), \
             CAST(unixepoch('subsec') * 1000000 AS INTEGER), '{{}}', 'neongammon', \
             'NeonGammon', 'test', 'unused', 1, '{{\"total_turns\": 1}}', {}, \
             CAST((unixepoch('subsec') + 3600) * 1000000 AS INTEGER))",
            lib(run),
            lib(token)
        ),
    )
    .await;
    let request = serde_json::from_value(json!({"human_player": 0, "match_length": 1})).unwrap();
    t.step(
        "start while a benchmark measures",
        facade.create_play_session(request).await,
    )
    .ok();
    exec(
        state,
        format!("DELETE FROM benchmark_runs WHERE id = {}", pg(run)),
        format!("DELETE FROM benchmark_runs WHERE id = {}", lib(run)),
    )
    .await;
}

async fn scenario(facade: &BackendFacade, t: &mut Transcript) {
    bot_match(facade, t).await;
    let review = human_match(facade, t).await;
    money_session(facade, t, review).await;
    t.step("list", facade.list_play_sessions().await).unwrap();
    for id in [BOT, HUMAN, MONEY] {
        t.step(&format!("sgf of {id}"), facade.play_session_sgf(id).await)
            .unwrap();
    }
    t.step(
        "missing",
        facade.get_play_session(Uuid::from_u128(0xdead)).await,
    )
    .ok();
    measuring_benchmark(facade, t).await;
    tables(facade.state(), t, "at the end").await;

    // Each refusal the scenario provokes, and only those.
    let refused = t
        .steps()
        .iter()
        .filter(|step| step["answer"].get("error").is_some())
        .map(|step| {
            format!(
                "{}: {}",
                step["step"].as_str().unwrap(),
                step["answer"]["body"]["error"].as_str().unwrap()
            )
        })
        .collect::<Vec<_>>();
    let internal = "Internal server error; see backend log";
    assert_eq!(
        refused,
        [
            "stale version: Session changed; reload before playing".to_owned(),
            format!("rewritten decision: {internal}"),
            format!("removed decision: {internal}"),
            format!("rewind grows: {internal}"),
            "resume an active match: This match is not paused".into(),
            "pause a paused match: Resume the paused match before playing".into(),
            "resume without a match: The paused library match is missing".into(),
            "review before the end: Complete the match or money game before reviewing".into(),
            "pause a finished match: This match has already finished".into(),
            "resume blocked: Move an independent copy out of the previous database, \
             Bot Matches or Unsorted before resuming"
                .into(),
            "missing: Not found".into(),
            "start while a benchmark measures: A benchmark is using the engines; \
             retry after it finishes"
                .into(),
        ]
    );
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn play_sessions_match_postgres(pool: PgPool) {
    parity::compare(pool, MISSING_GNUBG, |state| state, scenario).await;
}

#[tokio::test]
async fn play_sessions_sqlite_facade_scenario() {
    parity::on_library(MISSING_GNUBG, |state| state, scenario).await;
}

/// Play `actions` in session `id`, each at the version the last answer
/// carries, and record every answer.
async fn play(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    mut session: PlaySession,
    actions: &[Value],
) {
    for (step, action) in actions.iter().enumerate() {
        let mut request = action.clone();
        request["version"] = json!(session.version);
        let label = format!("{name} {step}: {}", action["action"]);
        let answer = match action["action"].as_str().unwrap() {
            "pause" => facade.pause_play_session(session.id, session.version).await,
            "resume" => {
                facade
                    .resume_play_session(session.id, session.version)
                    .await
            }
            "review" => {
                facade
                    .review_play_session(
                        session.id,
                        PlayReviewRequest {
                            version: session.version,
                        },
                    )
                    .await
            }
            _ => {
                facade
                    .act_in_play_session(session.id, serde_json::from_value(request).unwrap())
                    .await
            }
        };
        if let Ok(next) = t.step(&label, answer) {
            session = next;
        }
    }
}

/// Real play with GNU Backgammon on both stores: manual dice keep the two
/// runs alike. A Human vs Human match moves, doubles, takes back, pauses,
/// resigns and starts its next game; a bot match plays, pauses, is forfeited
/// and reviewed.
async fn engine_scenario(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let mut seen = HashMap::new();
    let human = t
        .step(
            "create human",
            facade
                .create_play_session(
                    serde_json::from_value(json!({
                        "opponent": "human", "manual_dice": true, "human_player": 0,
                        "match_length": 5, "human_name": "Alice", "opponent_name": "Bob",
                        "play_mode": "competition"
                    }))
                    .unwrap(),
                )
                .await,
        )
        .unwrap();
    play(
        facade,
        t,
        "human",
        human,
        &[
            json!({"action": "opening_roll", "dice": [5, 3]}),
            json!({"action": "start_opening_move"}),
            json!({"action": "move", "move": 0}),
            json!({"action": "double"}),
            json!({"action": "take"}),
            json!({"action": "roll", "dice": [4, 4]}),
            json!({"action": "move", "move": 0}),
            json!({"action": "take_back"}),
            json!({"action": "pause"}),
            json!({"action": "resume"}),
            json!({"action": "move", "move": 0}),
            json!({"action": "resign", "resign_level": 1}),
            json!({"action": "next_game"}),
            json!({"action": "take_back"}),
            json!({"action": "take_back"}),
        ],
    )
    .await;
    revisions(state, t, None, &mut seen).await;
    scrubbed_tables(state, t, "after the human match").await;

    let bot = t
        .step(
            "create bot",
            facade
                .create_play_session(
                    serde_json::from_value(json!({
                        "manual_dice": true, "human_player": 0, "match_length": 3,
                        "play_mode": "competition"
                    }))
                    .unwrap(),
                )
                .await,
        )
        .unwrap();
    play(
        facade,
        t,
        "bot",
        bot,
        &[
            json!({"action": "opening_roll", "dice": [3, 5]}),
            json!({"action": "start_opening_move"}),
            json!({"action": "roll", "dice": [6, 1]}),
            json!({"action": "move", "move": 0}),
            json!({"action": "roll", "dice": [4, 2]}),
            json!({"action": "pause"}),
            json!({"action": "resume"}),
            json!({"action": "forfeit_match"}),
            json!({"action": "review"}),
        ],
    )
    .await;
    t.step("list", facade.list_play_sessions().await).unwrap();
    revisions(state, t, Some("revisions after play"), &mut seen).await;
    scrubbed_tables(state, t, "after the bot match").await;

    let refused = t
        .steps()
        .iter()
        .filter(|step| step["answer"].get("error").is_some())
        .collect::<Vec<_>>();
    assert!(refused.is_empty(), "{refused:#?}");
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[ignore = "requires native GNUbg in GNUBG_BIN"]
async fn play_with_gnubg_matches_postgres(pool: PgPool) {
    let gnubg = std::env::var("GNUBG_BIN").unwrap_or("gnubg".into());
    parity::compare(pool, &gnubg, |state| state, engine_scenario).await;
}
