//! Library actions on a library transferred from PostgreSQL, compared with
//! PostgreSQL: the answers of every action and every row they leave behind.
//!
//! The seed adds to the browse seed what the actions carry or retain: saved
//! positions, notes on every target, rollouts of retained and dropped
//! occurrences, an analysis choice of a job and of imported analyses, a match
//! without a game catalog or rollout rules, and matches in Paused Matches and
//! Engine Duels.

use super::{
    browse_tests::{SOURCES, Seeded, job, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    databases::{DatabaseWrite, ExportFormat, LibraryAction, LibraryQuery},
    domain_error::DomainError,
    duplicate_matches::DuplicateMatchQuery,
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    facade::{BackendFacade, LibraryJobScope},
    play::PAUSED_MATCHES_DATABASE_ID,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::HashSet;
use uuid::Uuid;

const GNUBG: &str = "WC2014.gnubg.sgf";
const XG: &str = "WC2014.xg";
const TUTORIAL: &str = "tutorial.bgf";

/// What the actions need beyond the browse seed.
async fn seed_actions(pool: &PgPool) {
    let by_name = |name: &str| format!("(SELECT id FROM matches WHERE filename = '{name}')");
    let position = |name: &str, ordinal: i32| {
        format!(
            "(SELECT id FROM positions WHERE match_uuid = {} AND ordinal = {ordinal})",
            by_name(name)
        )
    };
    let rollout = |n: u128, occurrence: &str, minute: i32| {
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, result, engine_config,
                 engine_snapshot, created_at)
             SELECT '{}', m.id, 'rollout', 2, 'completed',
                 jsonb_build_object('occurrence_id', ({occurrence})::text, 'match_uuid',
                     m.id::text, 'equity', 0.25),
                 'r{n}',
                 '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-05 08:00:00+00' + interval '{minute} minutes'
             FROM matches m WHERE m.filename = '{GNUBG}'",
            job(n)
        )
    };
    let checker_move = format!(
        "SELECT mv.id FROM match_moves mv WHERE mv.position_uuid = {}",
        position(GNUBG, 5)
    );
    let statements = [
        format!(
            "UPDATE matches SET database_id = '{ENGINE_DUELS_DATABASE_ID}'
             WHERE filename = 'rollout-54.sgf'"
        ),
        format!(
            "UPDATE matches SET database_id = '{PAUSED_MATCHES_DATABASE_ID}'
             WHERE filename = 'analysis-game1.sgf'"
        ),
        // Saved positions in a match with native decisions and rollouts, in
        // one with imported analyses, in one without a game catalog and in
        // Engine Duels.
        format!(
            "INSERT INTO saved_positions (position_uuid, saved_at)
             SELECT id, timestamptz '2026-03-01 08:00:00+00' + ordinal * interval '1 minute'
             FROM positions WHERE (match_uuid = {} AND ordinal IN (2, 5))
                 OR id IN (SELECT position_uuid FROM imported_analyses
                     WHERE match_uuid = {} AND position_uuid IS NOT NULL
                     ORDER BY source_ordinal LIMIT 2)
                 OR (match_uuid = {} AND ordinal = 1)
                 OR (match_uuid = {} AND ordinal = 0)",
            by_name(GNUBG),
            by_name(XG),
            by_name(TUTORIAL),
            by_name("rollout-54.sgf"),
        ),
        // Without a game catalog or rollout rules: deletion recovers them.
        format!(
            "DELETE FROM match_games WHERE match_uuid = {}",
            by_name(TUTORIAL)
        ),
        format!(
            "UPDATE matches SET games_cataloged = false, moves_cataloged = false,
                 beaver_enabled = NULL, max_cube_value = NULL WHERE filename = '{TUTORIAL}'"
        ),
        // A source platform the retained host fills in from the place.
        format!("UPDATE matches SET place = 'BackgammonGalaxy' WHERE filename = '{TUTORIAL}'"),
        // A whole-match analysis hidden while its match is a running
        // competition.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 engine_config, engine_snapshot, created_at)
             SELECT '{}', id, 'match', 2, 'completed', 1, 1, 'a11',
                 '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-06 08:00:00+00'
             FROM matches WHERE filename = 'WC2014.xg'",
            job(11)
        ),
        // Rollouts of a retained position, of a retained move and of a
        // position that is not retained.
        rollout(8, &position(GNUBG, 2), 0),
        rollout(9, &format!("{checker_move} LIMIT 1"), 1),
        rollout(10, &position(GNUBG, 6), 2),
        // Notes on every target, retained and not.
        format!(
            "INSERT INTO annotations (id, match_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), {}, ARRAY['final'], 'Game one swings', 2)",
            by_name(GNUBG)
        ),
        format!(
            "INSERT INTO annotations (id, position_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), {}, ARRAY['kept'], 'Saved one', 1),
                    (gen_random_uuid(), {}, ARRAY[]::text[], 'Dropped one', 1)",
            position(GNUBG, 2),
            position(GNUBG, 6),
        ),
        format!(
            "INSERT INTO annotations (id, game_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['game'], 'Opening game', 1 FROM match_games
             WHERE match_uuid = {} AND game_no = 1",
            by_name(GNUBG)
        ),
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), ({checker_move} LIMIT 1), ARRAY['Move'], 'ÜBER', 1)"
        ),
        // Choices of a job and of imported analyses.
        format!(
            "INSERT INTO analysis_selections (match_id, source_revision, analysis_id)
             SELECT id, source_revision, 'job:{}' FROM matches WHERE filename = '{GNUBG}'
             UNION ALL
             SELECT id, source_revision, 'imported:' || id FROM matches WHERE filename = '{XG}'",
            job(1),
        ),
    ];
    for statement in statements {
        sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
}

async fn match_id(facade: &BackendFacade, name: &str) -> Uuid {
    let page = facade
        .search_matches(LibraryQuery {
            q: Some(name.into()),
            limit: Some(100),
            ..Default::default()
        })
        .await
        .unwrap();
    page.items
        .iter()
        .find(|item| item.filename == name)
        .unwrap_or_else(|| panic!("{name} is not in the library"))
        .id
}

fn action(name: &str, ids: Vec<Uuid>, target: Option<Uuid>) -> LibraryAction {
    LibraryAction {
        action: name.into(),
        match_ids: ids,
        database_id: None,
        target_database_id: target,
        add_tags: Vec::new(),
        remove_tags: Vec::new(),
    }
}

fn statuses(response: &crate::databases::ActionResponse) -> Vec<&str> {
    response
        .results
        .iter()
        .map(|item| item.status.as_str())
        .collect()
}

/// The file an export wrote, without its bytes.
fn exported(path: &std::path::Path) -> Value {
    let bytes = std::fs::read(path).unwrap();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    if name.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let entries: Vec<Value> = (0..archive.len())
            .map(|n| {
                let entry = archive.by_index(n).unwrap();
                json!([entry.name(), entry.size(), entry.crc32()])
            })
            .collect();
        json!({ "name": name, "entries": entries })
    } else {
        json!({ "name": name, "sha256": format!("{:x}", Sha256::digest(&bytes)) })
    }
}

async fn actions(facade: &BackendFacade, t: &mut Transcript, seeded: &Seeded) {
    let gnubg = match_id(facade, GNUBG).await;
    let xg = match_id(facade, XG).await;
    let tutorial = match_id(facade, TUTORIAL).await;
    let rollout = match_id(facade, "xg-rollout.xg").await;
    let busy = match_id(facade, "game-results-match.sgf").await;
    let hedgehog = match_id(facade, "hedgehog-cdf-analyzed.ogxm").await;
    let paused = match_id(facade, "analysis-game1.sgf").await;
    let duel = match_id(facade, "rollout-54.sgf").await;
    let unknown = Uuid::from_u128(0xdead);

    let copies = t
        .step(
            "create",
            facade
                .create_database(DatabaseWrite {
                    name: "Copies".into(),
                    description: String::new(),
                    version: None,
                })
                .await,
        )
        .unwrap();

    // Tags.
    let mut tags = action("tags", vec![xg, tutorial, paused, unknown, xg], None);
    tags.add_tags = vec!["Final".into(), " rückspiel ".into()];
    tags.remove_tags = vec!["opening".into()];
    let tagged = t
        .step("tags", facade.apply_library_action(tags).await)
        .unwrap();
    assert_eq!(
        statuses(&tagged),
        [
            "tagged",
            "tagged",
            "tagged",
            "not_found",
            "duplicate_request"
        ]
    );
    let mut many = action("tags", vec![rollout], None);
    many.add_tags = (0..31).map(|n| format!("tag {n}")).collect();
    t.step("too many tags", facade.apply_library_action(many).await)
        .unwrap();
    let mut bad = action("tags", vec![rollout], None);
    bad.add_tags = vec!["x".repeat(200)];
    t.step("invalid tag", facade.apply_library_action(bad).await)
        .err()
        .expect("refused");

    // Copies and moves.
    let copy = action(
        "copy",
        vec![gnubg, xg, rollout, tutorial, paused, duel, unknown, gnubg],
        Some(copies.id),
    );
    let copied = t
        .step("copy", facade.apply_library_action(copy).await)
        .unwrap();
    assert_eq!(
        statuses(&copied),
        [
            "copied",
            "copied",
            "copied",
            "copied",
            "invalid",
            "invalid",
            "not_found",
            "duplicate_request"
        ]
    );
    t.step(
        "copy again",
        facade
            .copy_matches(vec![xg, hedgehog], None, copies.id)
            .await,
    )
    .unwrap();
    t.step(
        "copy to its own collection",
        facade.copy_matches(vec![gnubg], None, seeded.events).await,
    )
    .unwrap();
    t.step(
        "copy from another collection",
        facade
            .copy_matches(vec![rollout], Some(seeded.events), copies.id)
            .await,
    )
    .unwrap();
    for (name, target) in [
        ("copy to Paused Matches", PAUSED_MATCHES_DATABASE_ID),
        ("copy to Engine Duels", ENGINE_DUELS_DATABASE_ID),
        ("copy to a missing collection", unknown),
    ] {
        t.step(name, facade.copy_matches(vec![rollout], None, target).await)
            .err()
            .expect("refused");
    }
    let moved = t
        .step(
            "create a collection to move to",
            facade
                .create_database(DatabaseWrite {
                    name: "Moved".into(),
                    description: String::new(),
                    version: None,
                })
                .await,
        )
        .unwrap();
    let moves = t
        .step(
            "move",
            facade
                .move_matches(vec![hedgehog, xg], None, moved.id)
                .await,
        )
        .unwrap();
    assert_eq!(statuses(&moves), ["moved", "moved"]);
    t.step(
        "move onto a copy",
        facade.move_matches(vec![rollout], None, copies.id).await,
    )
    .unwrap();
    t.step(
        "move without a target",
        facade
            .apply_library_action(action("move", vec![xg], None))
            .await,
    )
    .err()
    .expect("refused");
    t.step(
        "unknown action",
        facade
            .apply_library_action(action("burn", vec![xg], None))
            .await,
    )
    .err()
    .expect("refused");
    t.step(
        "no matches",
        facade
            .apply_library_action(action("delete", vec![], None))
            .await,
    )
    .err()
    .expect("refused");

    // Duplicates, statuses and exports.
    let mut after = None;
    for page in 0..20 {
        let found = t
            .step(
                &format!("duplicates page {page}"),
                facade
                    .find_duplicates(DuplicateMatchQuery {
                        after: after.clone(),
                        limit: Some(2),
                        ..Default::default()
                    })
                    .await,
            )
            .unwrap();
        after = found.next_cursor;
        if after.is_none() {
            break;
        }
    }
    assert!(after.is_none());
    t.step(
        "duplicates in a collection",
        facade
            .find_duplicates(DuplicateMatchQuery {
                database_id: Some(copies.id),
                ..Default::default()
            })
            .await,
    )
    .unwrap();
    for (name, query) in [
        (
            "duplicates in a missing collection",
            DuplicateMatchQuery {
                database_id: Some(unknown),
                ..Default::default()
            },
        ),
        (
            "duplicates after a bad cursor",
            DuplicateMatchQuery {
                after: Some("x".into()),
                ..Default::default()
            },
        ),
        (
            "duplicates without a page",
            DuplicateMatchQuery {
                limit: Some(0),
                ..Default::default()
            },
        ),
    ] {
        t.step(name, facade.find_duplicates(query).await)
            .expect_err("refused");
    }
    let jobs: Vec<Uuid> = (1..=11).map(job).chain([unknown]).collect();
    let job_statuses = facade.library_bulk_job_statuses(&jobs).await.map(|rows| {
        rows.iter()
            .map(|row| {
                json!([
                    row.id,
                    row.match_id,
                    row.status,
                    row.progress,
                    row.completed_games,
                    row.total_games
                ])
            })
            .collect::<Vec<_>>()
    });
    t.step("bulk job statuses", job_statuses).unwrap();
    t.step(
        "followed rows and bulk jobs",
        first_job_snapshot(facade, seeded.matches.clone(), jobs.clone()).await,
    )
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    for (name, ids, format) in [
        ("export original", vec![rollout], ExportFormat::Original),
        ("export SGF", vec![gnubg, tutorial], ExportFormat::Sgf),
        ("export XG", vec![gnubg], ExportFormat::Xg),
        ("export a missing match", vec![unknown], ExportFormat::Sgf),
    ] {
        let written = facade
            .export_matches_to_path(ids, format, folder.path())
            .await
            .map(|path| exported(&path));
        t.step(name, written).ok();
    }

    // Deletions: busy, retained context, no game catalog, paused.
    let deleted = t
        .step(
            "delete",
            facade
                .delete_matches(vec![busy, gnubg, tutorial, xg, paused, unknown], None)
                .await,
        )
        .unwrap();
    assert_eq!(
        statuses(&deleted),
        [
            "busy",
            "deleted",
            "deleted",
            "deleted",
            "invalid",
            "not_found"
        ]
    );
    let databases = facade.list_databases().await.unwrap();
    let version = |id: Uuid| databases.iter().find(|d| d.id == id).unwrap().version;
    t.step(
        "delete a collection that holds matches",
        facade
            .delete_database(seeded.events, version(seeded.events), false)
            .await,
    )
    .expect_err("refused");
    t.step(
        "delete a collection with a queued analysis",
        facade
            .delete_database(seeded.events, version(seeded.events), true)
            .await,
    )
    .expect_err("refused");
    t.step(
        "empty Engine Duels",
        facade
            .empty_database(ENGINE_DUELS_DATABASE_ID, version(ENGINE_DUELS_DATABASE_ID))
            .await,
    )
    .unwrap();
    let doomed = t
        .step(
            "create a collection to delete",
            facade
                .create_database(DatabaseWrite {
                    name: "Doomed".into(),
                    description: String::new(),
                    version: None,
                })
                .await,
        )
        .unwrap();
    t.step(
        "copy to it",
        facade.copy_matches(vec![rollout], None, doomed.id).await,
    )
    .unwrap();
    t.step(
        "delete it with its matches",
        facade
            .delete_database(doomed.id, doomed.version, true)
            .await,
    )
    .unwrap();
    t.step("collections", facade.list_databases().await)
        .unwrap();
    t.step(
        "library",
        // A copy keeps the import instant of its source; the match number
        // orders the two without their new ids.
        facade
            .search_matches(LibraryQuery {
                limit: Some(100),
                sort: Some("match_no".into()),
                ..Default::default()
            })
            .await,
    )
    .unwrap();
}

/// One stored table as PostgreSQL and the library hold it: each query
/// returns one JSON array per row, in an order that does not depend on new
/// ids.
const TABLES: [(&str, &str, &str); 17] = [
    (
        "collections",
        "SELECT json_build_array(d.name, d.version, d.is_system::int, d.is_default::int,
             (SELECT count(*) FROM matches m WHERE m.database_id = d.id))::text
         FROM databases d ORDER BY d.name COLLATE \"C\"",
        "SELECT json_array(d.name, d.version, d.is_system, d.is_default,
             (SELECT count(*) FROM matches m WHERE m.database_id = d.id))
         FROM databases d ORDER BY d.name",
    ),
    (
        "matches",
        "SELECT json_build_array(m.match_no, d.name, m.id::text, m.filename, m.format,
             m.collection_only::int,
             CASE WHEN m.sha256 LIKE 'saved:%' THEN 'saved' ELSE m.sha256 END,
             m.source_match_id::text, m.source_match_no, m.source_database_id::text,
             m.source_database_name, m.white, m.black, m.match_length, m.display_name,
             m.played_on::text, m.tournament, m.round, m.place, m.result_state, m.white_score,
             m.black_score, m.metadata_version, m.source_metadata_loaded::int,
             m.moves_cataloged::int, m.imported_analysis_loaded::int, m.games_cataloged::int,
             m.native_match_context_pending::int, encode(m.played_record_fingerprint, 'hex'),
             m.player_source_platform, m.beaver_enabled::int, m.max_cube_value,
             (extract(epoch FROM m.created_at) * 1000000)::bigint, m.position_count,
             m.play_mode, m.play_assisted::int, m.play_human_side, m.source_revision,
             octet_length(m.original), octet_length(m.sgf), m.import_warnings)::text
         FROM matches m JOIN databases d ON d.id = m.database_id ORDER BY m.match_no",
        "SELECT json_array(m.match_no, d.name, nd_uuid(m.id), m.filename, m.format,
             m.collection_only,
             CASE WHEN m.sha256 LIKE 'saved:%' THEN 'saved' ELSE m.sha256 END,
             nd_uuid(m.source_match_id), m.source_match_no, nd_uuid(m.source_database_id),
             m.source_database_name, m.white, m.black, m.match_length, m.display_name,
             m.played_on, m.tournament, m.round, m.place, m.result_state, m.white_score,
             m.black_score, m.metadata_version, m.source_metadata_loaded, m.moves_cataloged,
             m.imported_analysis_loaded, m.games_cataloged, m.native_match_context_pending,
             CASE WHEN m.played_record_fingerprint IS NOT NULL
                 THEN lower(hex(m.played_record_fingerprint)) END,
             m.player_source_platform, m.beaver_enabled, m.max_cube_value, m.created_at,
             m.position_count, m.play_mode, m.play_assisted, m.play_human_side,
             m.source_revision, length(m.original), length(CAST(m.sgf AS BLOB)),
             json(m.import_warnings))
         FROM matches m JOIN databases d ON d.id = m.database_id ORDER BY m.match_no",
    ),
    (
        "match players",
        "SELECT json_build_array(m.match_no, mp.side, a.platform, a.name, p.source_name)::text
         FROM match_players mp JOIN matches m ON m.id = mp.match_id
         JOIN player_aliases a ON a.id = mp.alias_id JOIN player_profiles p ON p.id = a.profile_id
         ORDER BY m.match_no, mp.side",
        "SELECT json_array(m.match_no, mp.side, a.platform, a.name, p.source_name)
         FROM match_players mp JOIN matches m ON m.id = mp.match_id
         JOIN player_aliases a ON a.id = mp.alias_id JOIN player_profiles p ON p.id = a.profile_id
         ORDER BY m.match_no, mp.side",
    ),
    (
        "positions",
        "SELECT json_build_array(m.match_no, p.ordinal, p.id::text, p.game_no, p.ply, p.player,
             p.dice[1], p.dice[2], p.position_id, p.gnubg_match_id, p.notation)::text
         FROM positions p JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
        "SELECT json_array(m.match_no, p.ordinal, nd_uuid(p.id), p.game_no, p.ply, p.player,
             p.die1, p.die2, p.position_id, p.gnubg_match_id, p.notation)
         FROM positions p JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
    ),
    (
        "games",
        "SELECT json_build_array(m.match_no, g.game_no, g.id::text, g.position_count,
             g.white_score, g.black_score, g.crawford::int, g.cube_enabled::int)::text
         FROM match_games g JOIN matches m ON m.id = g.match_uuid ORDER BY m.match_no, g.game_no",
        "SELECT json_array(m.match_no, g.game_no, nd_uuid(g.id), g.position_count,
             g.white_score, g.black_score, g.crawford, g.cube_enabled)
         FROM match_games g JOIN matches m ON m.id = g.match_uuid ORDER BY m.match_no, g.game_no",
    ),
    (
        "moves",
        "SELECT json_build_array(m.match_no, mv.game_no, mv.move_no, mv.id::text, mv.kind,
             mv.player, mv.notation, mv.position_uuid::text, mv.dice[1], mv.dice[2],
             mv.position_id, mv.gnubg_match_id)::text
         FROM match_moves mv JOIN matches m ON m.id = mv.match_uuid
         ORDER BY m.match_no, mv.game_no, mv.move_no",
        "SELECT json_array(m.match_no, mv.game_no, mv.move_no, nd_uuid(mv.id), mv.kind,
             mv.player, mv.notation, nd_uuid(mv.position_uuid), mv.die1, mv.die2,
             mv.position_id, mv.gnubg_match_id)
         FROM match_moves mv JOIN matches m ON m.id = mv.match_uuid
         ORDER BY m.match_no, mv.game_no, mv.move_no",
    ),
    (
        "imported analyses",
        "SELECT json_build_array(m.match_no, a.source_ordinal, a.id::text, a.position_uuid::text,
             a.game_no, a.source_move_no, a.kind, a.data)::text
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.match_no, a.source_ordinal, a.game_no, a.source_move_no, a.kind",
        "SELECT json_array(m.match_no, a.source_ordinal, nd_uuid(a.id), nd_uuid(a.position_uuid),
             a.game_no, a.source_move_no, a.kind, json(a.data))
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.match_no, a.source_ordinal, a.game_no, a.source_move_no, a.kind",
    ),
    (
        "imported analysis revisions",
        "SELECT json_build_array(m.match_no, r.revision)::text
         FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id
         ORDER BY m.match_no",
        "SELECT json_array(m.match_no, r.revision)
         FROM imported_analysis_revisions r JOIN matches m ON m.id = r.match_id
         ORDER BY m.match_no",
    ),
    (
        "jobs",
        "SELECT json_build_array(o.match_no, j.engine_config,
             (extract(epoch FROM j.created_at) * 1000000)::bigint, j.id::text, j.kind, j.status,
             j.plies, j.game_no, j.match_uuid::text, j.position_uuid::text, j.progress,
             j.total_games, j.completed_games, j.error, j.attempts, j.lease_token::text,
             j.lease_until, (extract(epoch FROM j.updated_at) * 1000000)::bigint,
             j.engine_snapshot, j.source_revision, j.result)::text
         FROM jobs j LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config",
        "SELECT json_array(o.match_no, j.engine_config, j.created_at, nd_uuid(j.id), j.kind,
             j.status, j.plies, j.game_no, nd_uuid(j.match_uuid), nd_uuid(j.position_uuid),
             j.progress, j.total_games, j.completed_games, j.error, j.attempts,
             nd_uuid(j.lease_token), j.lease_until, j.updated_at, json(j.engine_snapshot),
             j.source_revision, json(j.result))
         FROM jobs j LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config",
    ),
    (
        "job events",
        "SELECT json_build_array(o.match_no, j.engine_config, e.event, e.data)::text
         FROM job_events e JOIN jobs j ON j.id = e.job_id
         LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config, e.id",
        "SELECT json_array(o.match_no, j.engine_config, e.event, json(e.data))
         FROM job_events e JOIN jobs j ON j.id = e.job_id
         LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config, e.id",
    ),
    (
        "checkpoints",
        "SELECT json_build_array(o.match_no, j.engine_config, c.game_no, c.summary)::text
         FROM match_analysis_games c JOIN jobs j ON j.id = c.job_id
         JOIN matches o ON o.id = j.match_uuid
         ORDER BY o.match_no, j.created_at, j.engine_config, c.game_no",
        "SELECT json_array(o.match_no, j.engine_config, c.game_no, json(c.summary))
         FROM match_analysis_games c JOIN jobs j ON j.id = c.job_id
         JOIN matches o ON o.id = j.match_uuid
         ORDER BY o.match_no, j.created_at, j.engine_config, c.game_no",
    ),
    (
        "move analyses",
        "SELECT json_build_array(o.match_no, j.engine_config, a.game_no, a.decision_no,
             a.position_uuid::text, a.player, a.kind, a.equity_loss, a.data)::text
         FROM move_analyses a JOIN jobs j ON j.id = a.job_id
         JOIN matches o ON o.id = j.match_uuid
         ORDER BY o.match_no, j.created_at, j.engine_config, a.game_no, a.decision_no",
        "SELECT json_array(o.match_no, j.engine_config, a.game_no, a.decision_no,
             nd_uuid(a.position_uuid), a.player, a.kind, a.equity_loss, json(a.data))
         FROM move_analyses a JOIN jobs j ON j.id = a.job_id
         JOIN matches o ON o.id = j.match_uuid
         ORDER BY o.match_no, j.created_at, j.engine_config, a.game_no, a.decision_no",
    ),
    (
        "native analysis revisions",
        "SELECT json_build_array(o.match_no, j.engine_config, r.revision)::text
         FROM native_analysis_revisions r JOIN jobs j ON j.id = r.job_id
         LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config",
        "SELECT json_array(o.match_no, j.engine_config, r.revision)
         FROM native_analysis_revisions r JOIN jobs j ON j.id = r.job_id
         LEFT JOIN positions p ON p.id = j.position_uuid
         JOIN matches o ON o.id = coalesce(j.match_uuid, p.match_uuid)
         ORDER BY o.match_no, j.created_at, j.engine_config",
    ),
    (
        "notes",
        "SELECT json_build_array(o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1), a.id::text,
             a.target_id::text, to_json(a.tags), a.comment, a.version, a.search_text)::text
         FROM annotations a LEFT JOIN positions p ON p.id = a.position_uuid
         LEFT JOIN match_games g ON g.id = a.game_uuid LEFT JOIN match_moves mv ON mv.id = a.move_uuid
         JOIN matches o ON o.id = coalesce(a.match_uuid, p.match_uuid, g.match_uuid, mv.match_uuid)
         ORDER BY o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1)",
        "SELECT json_array(o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1), nd_uuid(a.id),
             nd_uuid(a.target_id), json(a.tags), a.comment, a.version, a.search_text)
         FROM annotations a LEFT JOIN positions p ON p.id = a.position_uuid
         LEFT JOIN match_games g ON g.id = a.game_uuid LEFT JOIN match_moves mv ON mv.id = a.move_uuid
         JOIN matches o ON o.id = coalesce(a.match_uuid, p.match_uuid, g.match_uuid, mv.match_uuid)
         ORDER BY o.match_no, a.target_kind,
             coalesce(p.ordinal, g.game_no, mv.game_no * 1000 + mv.move_no, -1)",
    ),
    (
        "analysis choices",
        "SELECT json_build_array(m.match_no, split_part(s.analysis_id, ':', 1),
             split_part(s.analysis_id, ':', 2), s.source_revision)::text
         FROM analysis_selections s JOIN matches m ON m.id = s.match_id ORDER BY m.match_no",
        "SELECT json_array(m.match_no, substr(s.analysis_id, 1, instr(s.analysis_id, ':') - 1),
             substr(s.analysis_id, instr(s.analysis_id, ':') + 1), s.source_revision)
         FROM analysis_selections s JOIN matches m ON m.id = s.match_id ORDER BY m.match_no",
    ),
    (
        "saved positions",
        "SELECT json_build_array(m.match_no, p.ordinal, s.position_uuid::text,
             (extract(epoch FROM s.saved_at) * 1000000)::bigint)::text
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
        "SELECT json_array(m.match_no, p.ordinal, nd_uuid(s.position_uuid), s.saved_at)
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN matches m ON m.id = p.match_uuid ORDER BY m.match_no, p.ordinal",
    ),
    (
        "play sessions",
        "SELECT json_build_array(m.match_no, s.state->>'phase', s.id::text)::text
         FROM play_sessions s LEFT JOIN matches m ON m.id = s.library_match_id
         ORDER BY coalesce(m.match_no, 0), s.state->>'phase', s.state->>'match_length'",
        "SELECT json_array(m.match_no, s.state->>'phase', nd_uuid(s.id))
         FROM play_sessions s LEFT JOIN matches m ON m.id = s.library_match_id
         ORDER BY coalesce(m.match_no, 0), s.state->>'phase',
             CAST(s.state->>'match_length' AS TEXT)",
    ),
];

/// Revision tokens the scenario did not write.
pub(super) const REVISIONS: (&str, &str) = (
    "SELECT revision FROM imported_analysis_revisions
     UNION ALL SELECT revision FROM native_analysis_revisions",
    "SELECT revision FROM imported_analysis_revisions
     UNION ALL SELECT revision FROM native_analysis_revisions",
);

/// The first snapshot [`BackendFacade::follow_library_jobs`] sends for the
/// Library rows and bulk jobs, read together.
async fn first_job_snapshot(
    facade: &BackendFacade,
    rows: Vec<Uuid>,
    bulk: Vec<Uuid>,
) -> Result<Value, DomainError> {
    let scope = LibraryJobScope {
        rows,
        bulk,
        pending: false,
    };
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    // A failed read only logs and waits for the next hint, so it sends nothing.
    let snapshot = tokio::select! {
        () = facade.follow_library_jobs(&scope, tx) => None,
        snapshot = rx.recv() => snapshot,
        () = tokio::time::sleep(std::time::Duration::from_secs(10)) => None,
    }
    .ok_or_else(|| DomainError::invalid("No Library job snapshot"))?;
    // Neither store promises an order for the rows.
    let mut rows = snapshot.rows;
    rows.sort();
    Ok(json!({
        "rows": rows,
        "missing_row": snapshot.missing_row,
        "bulk": snapshot.bulk.iter().map(|row| json!([
            row.id,
            row.match_id,
            row.status,
            row.progress,
            row.completed_games,
            row.total_games
        ])).collect::<Vec<_>>(),
    }))
}

pub(super) async fn rows_on_postgres(pool: &PgPool, sql: &str) -> Vec<Value> {
    let rows: Vec<String> = sqlx::query_scalar(sql)
        .fetch_all(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
    rows.iter()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect()
}

pub(super) fn rows_on_library(
    db: &rusqlite::Connection,
    sql: &str,
) -> rusqlite::Result<Vec<Value>> {
    db.prepare(sql)?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|row| row.map(|row| serde_json::from_str(&row).unwrap()))
        .collect()
}

/// Name a revision token `kept` or `new` instead of by its value: each
/// store writes its own tokens.
pub(super) fn revisions(rows: &mut [Value], before: &HashSet<String>) {
    for row in rows {
        let last = row.as_array_mut().unwrap().last_mut().unwrap();
        let token = last.as_str().unwrap().to_owned();
        *last = json!(if before.contains(&token) {
            "kept"
        } else {
            "new"
        });
    }
}

async fn stored_on_postgres(pool: &PgPool, t: &mut Transcript, before: &HashSet<String>) {
    for (name, postgres, _) in TABLES {
        let mut rows = rows_on_postgres(pool, postgres).await;
        if name.ends_with("revisions") {
            revisions(&mut rows, before);
        }
        t.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
}

async fn stored_on_library(
    library: &crate::sqlite_store::Store,
    t: &mut Transcript,
    before: &HashSet<String>,
) {
    for (name, _, sqlite) in TABLES {
        let mut rows = library
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sqlite)?) })
            .await
            .unwrap_or_else(|error| panic!("{sqlite}: {error}"));
        if name.ends_with("revisions") {
            revisions(&mut rows, before);
        }
        covered(name, &rows);
        t.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
}

/// The scenario left rows of each kind it is meant to compare.
fn covered(name: &str, rows: &[Value]) {
    assert!(!rows.is_empty(), "{name} holds no rows");
    if name.ends_with("revisions") {
        assert!(
            rows.iter()
                .any(|row| row.as_array().unwrap().last() == Some(&json!("new"))),
            "{name}"
        );
    }
    if name == "matches" {
        let hosts: Vec<&Value> = rows.iter().filter(|row| row[5] == json!(1)).collect();
        assert_eq!(hosts.len(), 4, "saved-position hosts: {hosts:#?}");
    }
}

#[sqlx::test]
async fn library_actions_match_postgres(pool: PgPool) {
    assert_eq!(SOURCES.len(), 8);
    let seeded = seed(&pool).await;
    seed_actions(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let before: HashSet<String> = sqlx::query_scalar(REVISIONS.0)
        .fetch_all(&pool)
        .await
        .unwrap()
        .into_iter()
        .collect();
    let library_before: HashSet<String> = library
        .store()
        .read(|db| -> anyhow::Result<_> {
            Ok(db
                .prepare(REVISIONS.1)?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap();
    assert_eq!(library_before, before);

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(actions(&postgres, &mut expected, &seeded)).await;
    stored_on_postgres(&pool, &mut expected, &before).await;

    let mut found = Transcript::default();
    Box::pin(actions(&library.facade, &mut found, &seeded)).await;
    stored_on_library(library.store(), &mut found, &before).await;
    library.close().await;
    parity::require_same(&found, &expected);
}

/// Time `work` and print the time under `name`.
pub(super) async fn timed<T>(name: &str, work: impl std::future::Future<Output = T>) -> T {
    let started = std::time::Instant::now();
    let result = work.await;
    println!("  {name}: {:?}", started.elapsed());
    result
}

/// The read-only cases of [`action_timings_on_a_library_file`].
async fn measure_reads(facade: &BackendFacade, jobs: &[Uuid], exports: &[Uuid]) {
    let page = timed(
        "duplicates, first page of 50 groups",
        facade.find_duplicates(DuplicateMatchQuery::default()),
    )
    .await
    .unwrap();
    println!(
        "    {} groups, {} matches",
        page.total_groups, page.total_matches
    );
    timed(
        "progress of 50 whole-match jobs",
        facade.library_bulk_job_statuses(jobs),
    )
    .await
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    timed(
        "export 10 matches as SGF (zip)",
        facade.export_matches_to_path(exports.to_vec(), ExportFormat::Sgf, folder.path()),
    )
    .await
    .unwrap();
}

/// A clone of `NEONDOJO_LIBRARY` in a new folder beside it, with the indexes
/// of this build, and a facade on it. Timings change only the clone.
pub(super) async fn library_clone() -> (tempfile::TempDir, super::Library, BackendFacade) {
    let source = std::path::PathBuf::from(std::env::var("NEONDOJO_LIBRARY").unwrap());
    let folder = tempfile::tempdir_in(source.parent().unwrap()).unwrap();
    let path = folder.path().join("library.neondojo-sqlite");
    std::fs::copy(&source, &path).unwrap();
    let library = super::Library::open(path).await.unwrap();
    // Measure the indexes and views of this build, not those the file was
    // created with.
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            for index in include_str!("schema_v1.sql")
                .lines()
                .filter(|line| line.starts_with("CREATE INDEX "))
            {
                tx.execute_batch(&index.replacen(
                    "CREATE INDEX ",
                    "CREATE INDEX IF NOT EXISTS ",
                    1,
                ))?;
            }
            super::browse_tests::recreate_views(tx)
        })
        .await
        .unwrap();
    let state = crate::api::AppState::on_library(
        library.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::from_env(&[]),
        None,
        None,
    )
    .await
    .unwrap();
    (folder, library, BackendFacade::new(state))
}

/// Times the library actions on a clone of a real library ([`library_clone`]).
/// With `NEONDOJO_POSTGRES`, the database the file was transferred from, it
/// also times the read-only cases there; that database is only read. Opt-in:
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::actions_tests::action_timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn action_timings_on_a_library_file() {
    let (_folder, library, facade) = library_clone().await;
    let library_ids = format!(
        "SELECT m.id FROM matches m WHERE NOT m.collection_only
             AND m.database_id NOT IN (x'{}', x'{}')",
        PAUSED_MATCHES_DATABASE_ID.simple(),
        ENGINE_DUELS_DATABASE_ID.simple()
    );
    let ids = |db: &rusqlite::Connection, sql: &str| -> anyhow::Result<Vec<Uuid>> {
        Ok(db
            .prepare(sql)?
            .query_map([], |row| row.get::<_, crate::sqlite_store::codec::Id>(0))?
            .map(|id| id.map(Uuid::from))
            .collect::<rusqlite::Result<_>>()?)
    };
    let (largest, twenty, jobs) = library
        .store()
        .read(move |db| -> anyhow::Result<_> {
            let largest = ids(
                db,
                &format!("{library_ids} ORDER BY m.position_count DESC LIMIT 1"),
            )?;
            let twenty = ids(db, &format!("{library_ids} ORDER BY m.match_no LIMIT 20"))?;
            let jobs = ids(
                db,
                "SELECT id FROM jobs WHERE kind = 'match' AND game_no IS NULL
                 ORDER BY created_at DESC LIMIT 50",
            )?;
            Ok((largest[0], twenty, jobs))
        })
        .await
        .unwrap();
    let exports: Vec<Uuid> = twenty.iter().take(10).copied().collect();
    println!("SQLite library:");
    measure_reads(&facade, &jobs, &exports).await;
    let collection = |name: &str| DatabaseWrite {
        name: name.into(),
        description: String::new(),
        version: None,
    };
    let mut tags = action("tags", twenty.clone(), None);
    tags.add_tags = vec!["timing".into()];
    timed("tag 20 matches", facade.apply_library_action(tags))
        .await
        .unwrap();
    let copies = facade
        .create_database(collection("Timing copies"))
        .await
        .unwrap();
    let copied = timed(
        "copy the largest match",
        facade.copy_matches(vec![largest], None, copies.id),
    )
    .await
    .unwrap();
    let copy = copied.results[0].created_id.unwrap();
    let batch = facade
        .create_database(collection("Timing batch"))
        .await
        .unwrap();
    timed(
        "copy 20 matches",
        facade.copy_matches(twenty.clone(), None, batch.id),
    )
    .await
    .unwrap();
    timed(
        "delete the copy of the largest match",
        facade.delete_matches(vec![copy], None),
    )
    .await
    .unwrap();
    let batch_version = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.id == batch.id)
        .unwrap()
        .version;
    timed(
        "delete a collection with its 20 matches",
        facade.delete_database(batch.id, batch_version, true),
    )
    .await
    .unwrap();
    // Save 100 positions spread over the largest match, then delete it: the
    // deletion moves them to a saved-position host first.
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            let now = tx.now();
            tx.execute(
                "INSERT OR IGNORE INTO saved_positions (position_uuid, saved_at)
                 SELECT id, ?2 FROM positions WHERE match_uuid = ?1
                     AND ordinal % (max(1, (SELECT position_count FROM matches WHERE id = ?1) / 100)) = 0
                 ORDER BY ordinal LIMIT 100",
                rusqlite::params![crate::sqlite_store::codec::Id(largest), crate::sqlite_store::codec::Micros(now)],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let deleted = timed(
        "delete the largest match, retaining 100 saved positions",
        facade.delete_matches(vec![largest], None),
    )
    .await
    .unwrap();
    assert_eq!(deleted.results[0].status, "deleted");
    library.close().await.unwrap();
    if let Ok(url) = std::env::var("NEONDOJO_POSTGRES") {
        let pool = PgPool::connect(&url).await.unwrap();
        let postgres = BackendFacade::new(crate::api::AppState::new(
            pool,
            crate::engine::Engine::new(MISSING_GNUBG.into()),
        ));
        println!("PostgreSQL:");
        measure_reads(&postgres, &jobs, &exports).await;
    }
}
