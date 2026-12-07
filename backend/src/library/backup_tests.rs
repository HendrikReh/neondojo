use super::{
    Library,
    backup::{self, sibling},
    parity::{MISSING_GNUBG, OnLibrary},
};
use crate::{
    database_backup::{BackgroundWork, BackupCompatibility},
    domain_error::ErrorKind,
    jobs::RESTORE_INTERRUPTED_ERROR,
    play::BOT_DATABASE_ID,
    sqlite_store::codec::{Id, Micros},
};
use anyhow::Result;
use chrono::Utc;
use rusqlite::{Connection, params};
use std::fs;
use uuid::Uuid;

const SAMPLE_SGF: &str = "(;GM[6]FF[4]MI[length:7][ws:0][bs:0];W[31hefe];B[42qusu])";
const SECOND_SGF: &str = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe])";

async fn import_sgf_via(facade: &crate::facade::BackendFacade, filename: &str, sgf: &str) -> Uuid {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(filename);
    fs::write(&path, sgf.as_bytes()).unwrap();
    let imported = facade.import_match_path(&path, None).await.unwrap();
    imported.r#match.id
}

#[tokio::test]
async fn backup_export_enforces_restore_size_before_replacing_destination() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    let library = Library::open(root.clone()).await?;
    let dest = dir.path().join("saved.neondojo-sqlite");
    backup::export_snapshot(&library, &dest)?;
    let size = dest.metadata()?.len();
    backup::export_snapshot_with_limit(&library, &dest, size)?;
    let saved = fs::read(&dest)?;
    let error = backup::export_snapshot_with_limit(&library, &dest, size - 1).unwrap_err();
    assert_eq!(error.kind, ErrorKind::PayloadTooLarge);
    assert_eq!(fs::read(&dest)?, saved);
    library.close().await
}

#[tokio::test]
async fn renamed_backup_uses_modification_time_for_non_ascii_clock() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let library = Library::open(dir.path().join("library.sqlite3")).await?;
    let dest = dir.path().join("neondojo-2026-12-07-1é345.neondojo-sqlite");
    backup::export_snapshot(&library, &dest)?;
    let checked = backup::check_snapshot(&dest)?;
    assert_eq!(
        checked.contents.unwrap().created_at,
        Some(dest.metadata()?.modified()?.into())
    );
    library.close().await
}

#[tokio::test]
async fn backup_export_protects_library_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    let library = Library::open(root.clone()).await?;
    let alias = dir.path().join("alias");
    fs::hard_link(&root, &alias)?;
    let saved = dir.path().join("before-restore.neondojo-sqlite");
    backup::export_snapshot(&library, &saved)?;
    let mut staged = library.stage_restore(saved, MISSING_GNUBG.into()).await?;
    library.activate_restore(&mut staged, MISSING_GNUBG).await?;
    let generations = sibling(&root, ".generations");
    let linked_folder = dir.path().join("generation-alias");
    std::os::unix::fs::symlink(&generations, &linked_folder)?;
    let selector = sibling(&root, ".current");
    let selector_contents = fs::read(&selector)?;
    let mut destinations = vec![
        alias,
        root.clone(),
        library.active_path(),
        selector.clone(),
        sibling(&root, ".lock"),
        sibling(&root, "-journal"),
        sibling(&root, "-wal"),
        sibling(&root, "-shm"),
        linked_folder.join("backup.neondojo-sqlite"),
    ];
    let case_alias = dir.path().join("Library.sqlite3");
    if case_alias.exists() {
        destinations.push(case_alias);
        destinations.push(dir.path().join("LIBRARY.SQLITE3.CURRENT"));
    }
    for dest in destinations {
        let existed = dest.exists();
        let err =
            backup::export_snapshot(&library, &dest).expect_err("reserved backup destination");
        assert_eq!(
            err.kind,
            ErrorKind::UnprocessableEntity,
            "{}",
            dest.display()
        );
        assert_eq!(dest.exists(), existed);
    }
    assert_eq!(fs::read(selector)?, selector_contents);
    library.close().await
}

#[tokio::test]
async fn backup_export_check_restore_sanitizes_and_supports_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    let library = Library::open(root.clone()).await?;
    let state = crate::api::AppState::on_library(
        library.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::from_env(&[]),
        None,
        None,
    )
    .await?;
    let facade = crate::facade::BackendFacade::new(state.clone());

    // 1. Seed source state: one match, one saved position, one deck + card,
    //    source host settings, source benchmark machine, running/queued work,
    //    Anki auto-sync, score practice profile, and derived rows.
    let match_id = import_sgf_via(&facade, "first.sgf", SAMPLE_SGF).await;
    let first_pos_id: Uuid = library
        .store()
        .read(move |db| {
            db.query_row(
                "SELECT id FROM positions WHERE match_uuid = ?1 ORDER BY ordinal LIMIT 1",
                [Id(match_id)],
                |row| Ok(row.get::<_, Id>(0)?.0),
            )
            .map_err(anyhow::Error::from)
        })
        .await?;
    facade.bookmark_position(first_pos_id).await.unwrap();

    let source_machine = Uuid::new_v4();
    let queued_job = Uuid::new_v4();
    let running_job = Uuid::new_v4();
    let completed_job = Uuid::new_v4();
    let deck_id = Uuid::new_v4();
    let card_id = Uuid::new_v4();
    let assessment_id = Uuid::new_v4();
    let benchmark_id = Uuid::new_v4();
    let duel_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let profile_id = Uuid::new_v4();
    let lease_token = Uuid::new_v4();
    let now = Micros(Utc::now());

    library
        .store()
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE app_settings
                 SET gnubg_path = '/source/gnubg',
                     gnubg_version = 'source-ver',
                     gnubg_threads = 2,
                     neongammon_threads = 3,
                     gnubg_play_threads = 2,
                     neongammon_play_threads = 2,
                     parallel_analysis_jobs = 1",
                [],
            )?;
            tx.execute(
                "UPDATE opening_book_settings SET path = '/source/book.sqlite', xg_path = '/source/xg.ob'",
                [],
            )?;
            tx.execute(
                "INSERT INTO benchmark_machine (singleton, id) VALUES (1, ?1)",
                [Id(source_machine)],
            )?;
            tx.execute(
                "INSERT INTO configuration_profiles (id, name, name_key, configuration, created_at, updated_at)
                 VALUES (?1, 'SourceProfile', 'sourceprofile', '{\"opening_book\":{\"path\":\"/source/p.sqlite\",\"xg_path\":\"/source/p.ob\"}}', ?2, ?2)",
                params![Id(profile_id), now],
            )?;
            tx.execute(
                "INSERT INTO decks (id, name, created_at) VALUES (?1, 'Main Deck', ?2)",
                params![Id(deck_id), now],
            )?;
            tx.execute(
                "INSERT INTO learning_cards (id, signature, payload, due_at, created_at, updated_at)
                 VALUES (?1, 'sig-1', '{}', ?2, ?2, ?2)",
                params![Id(card_id), now],
            )?;
            tx.execute(
                "INSERT INTO anki_auto_sync (deck_id, link_id, profile, collection_key, next_attempt_at)
                 VALUES (?1, ?2, 'User 1', 'col-1', ?3)",
                params![Id(deck_id), Id(Uuid::new_v4()), now],
            )?;
            tx.execute(
                "INSERT INTO score_practice_profiles (id, card_id, card_version, plies, engine, expires_at)
                 VALUES (?1, ?2, 0, 2, '{}', ?3)",
                params![Id(Uuid::new_v4()), Id(card_id), now],
            )?;
            // Queued, running, and completed jobs.
            for (job_id, status, lease) in [
                (queued_job, "queued", None),
                (running_job, "running", Some(lease_token)),
                (completed_job, "completed", None),
            ] {
                tx.execute(
                    "INSERT INTO jobs (
                         id, match_uuid, kind, plies, status, progress, attempts,
                         lease_token, lease_until, created_at, updated_at, total_games,
                         completed_games, source_revision, engine_config, engine_snapshot
                     ) VALUES (?1, ?2, 'match', 2, ?3, 50, 1, ?4, ?5, ?6, ?6, 2, 1, 0, ?7,
                         '{\"engine_id\":\"neongammon\",\"gnubg_path\":\"\"}')",
                    params![
                        Id(job_id),
                        Id(match_id),
                        status,
                        lease.map(Id),
                        lease.map(|_| now),
                        now,
                        job_id.to_string(),
                    ],
                )?;
            }
            tx.execute(
                "INSERT INTO match_analysis_games (job_id, game_no, summary)
                 VALUES (?1, 1, '{}')",
                [Id(completed_job)],
            )?;
            tx.execute(
                "INSERT INTO match_analysis_timing (
                     job_id, total_moves, completed_moves, timed_moves, measured_elapsed_ms,
                     lease_token, attempt, active_elapsed_ms, active_started_at
                 ) VALUES (?1, 2, 1, 1, 100.0, ?2, 1, 50.0, ?3)",
                params![Id(running_job), Id(lease_token), now],
            )?;
            tx.execute(
                "INSERT INTO match_assessments (
                     id, report_id, report_version, language, prompt_version, model,
                     status, lease_token, lease_until, created_at
                 ) VALUES (?1, ?2, 1, 'en', 1, 'gpt-5', 'running', ?3, ?4, ?4)",
                params![Id(assessment_id), Id(match_id), Id(lease_token), now],
            )?;
            tx.execute(
                "INSERT INTO benchmark_runs (
                     id, queue_no, status, created_at, machine, engine_id, engine_name,
                     engine_version, engine_path, plies, reference, protocol, reference_sgf
                 ) VALUES (?1, 1, 'queued', ?2, '{}', 'gnubg', 'GNUbg', '1.0', '/source/gnubg', 2, '{}', '{}', '(;)')",
                params![Id(benchmark_id), now],
            )?;
            tx.execute(
                "INSERT INTO engine_match_runs (
                     id, configuration, engines, dice_version, status, total_matches,
                     completed_matches, attempts, lease_token, lease_until, created_at
                 ) VALUES (
                     ?1, '{}',
                     '{\"a\":{\"gnubg_path\":\"/source/a\"},\"b\":{\"gnubg_path\":\"/source/b\"}}',
                     'v1', 'running', 5, 1, 1, ?2, ?3, ?3
                 )",
                params![Id(duel_id), Id(lease_token), now],
            )?;
            tx.execute(
                "INSERT INTO engine_match_progress (
                     run_id, lease_token, unit_number, game_number, completed_games, score_a, score_b
                 ) VALUES (?1, ?2, 0, 1, 0, 0, 0)",
                params![Id(duel_id), Id(lease_token)],
            )?;
            tx.execute(
                "INSERT INTO play_sessions (
                     id, gnubg_path, native_id, created_at, updated_at, state, sgf
                 ) VALUES (
                     ?1, '/source/play-gnubg', 'nat-1', ?2, ?2,
                     '{\"engine_snapshots\":{\"rules\":{\"gnubg_path\":\"/source/r\"},\"bot\":{\"gnubg_path\":\"/source/b\",\"puretd\":{\"puretd_home\":\"/source/puretd\",\"engine_version\":\"v1\",\"weights_fingerprint\":\"pinned-p\"}},\"analysis\":{\"gnubg_path\":\"/source/a\",\"tachiai\":{\"bgblitz_home\":\"/source/bgblitz\",\"port_version\":\"v2\",\"weights_fingerprint\":\"pinned-t\"}}}}',
                     '(;)'
                 )",
                params![Id(session_id), now],
            )?;
            tx.execute(
                "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                 VALUES (?1, 'fp-old', ?2)",
                params![Id(match_id), now],
            )?;
            Ok(())
        })
        .await?;

    let counts_before = facade.backup_target_counts().await.unwrap();
    assert_eq!(counts_before.matches, 1);
    assert_eq!(counts_before.saved_positions, 1);
    assert_eq!(counts_before.learning_cards, 1);

    // 2. Export backup into a directory -> generates .neondojo-sqlite file.
    let export_dir = tempfile::tempdir()?;
    let backup_path = facade
        .export_backup_to_path(export_dir.path())
        .await
        .unwrap();
    assert_eq!(
        backup_path.extension().and_then(|s| s.to_str()),
        Some("neondojo-sqlite")
    );
    assert!(backup_path.is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&backup_path)?.permissions().mode() & 0o077, 0);
    }

    // Refuses to export directly on top of the active library file itself.
    let active_file = library.active_path();
    assert_eq!(
        facade
            .export_backup_to_path(&active_file)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // 3. Check the exported snapshot.
    let checked = facade.check_backup_path(&backup_path).await.unwrap();
    assert_eq!(checked.status, BackupCompatibility::Compatible);
    let contents = checked
        .contents
        .expect("compatible backup reports contents");
    assert!(contents.created_at.is_some());
    assert_eq!(contents.matches, 1);
    assert_eq!(contents.saved_positions, 1);
    assert_eq!(contents.learning_cards, 1);

    // 4. Mutate destination: add a second match and change host-local settings.
    let second_match = import_sgf_via(&facade, "second.sgf", SECOND_SGF).await;
    assert_ne!(second_match, match_id);

    let dest_machine = Uuid::new_v4();
    library
        .store()
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE app_settings
                 SET gnubg_path = '/dest/gnubg',
                     gnubg_version = 'dest-ver',
                     gnubg_threads = 6,
                     neongammon_threads = 8,
                     gnubg_play_threads = 4,
                     neongammon_play_threads = 4,
                     parallel_analysis_jobs = 3",
                [],
            )?;
            tx.execute(
                "UPDATE opening_book_settings SET path = '/dest/book.sqlite', xg_path = '/dest/xg.ob'",
                [],
            )?;
            tx.execute(
                "UPDATE benchmark_machine SET id = ?1",
                [Id(dest_machine)],
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(facade.backup_target_counts().await.unwrap().matches, 2);

    // 5. Restore requires explicit confirmation (`replace = true`).
    assert_eq!(
        facade
            .restore_backup_path(&backup_path, false)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // 6. Subscribe to restore notifications and restore!
    let restores = state.subscribe_database_restores();
    facade
        .restore_backup_path(&backup_path, true)
        .await
        .unwrap();
    assert!(restores.has_changed()?);

    // Target counts reflect restored backup (1 match, not 2).
    let counts_after = facade.backup_target_counts().await.unwrap();
    assert_eq!(counts_after.matches, 1);
    assert_eq!(counts_after.saved_positions, 1);
    assert_eq!(counts_after.learning_cards, 1);

    // Verify sanitization in the live restored library!
    let store = library.store();
    store
        .read(move |db| -> Result<()> {
            // Host app_settings preserved.
            let host_app = db.query_row(
                "SELECT gnubg_path, gnubg_version, gnubg_threads, neongammon_threads,
                        gnubg_play_threads, neongammon_play_threads, parallel_analysis_jobs
                 FROM app_settings LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        [
                            row.get::<_, Option<i64>>(2)?,
                            row.get::<_, Option<i64>>(3)?,
                            row.get::<_, Option<i64>>(4)?,
                            row.get::<_, Option<i64>>(5)?,
                            row.get::<_, Option<i64>>(6)?,
                        ],
                    ))
                },
            )?;
            assert_eq!(host_app.0, "/dest/gnubg");
            assert_eq!(host_app.1.as_deref(), Some("dest-ver"));
            assert_eq!(host_app.2, [Some(6), Some(8), Some(4), Some(4), Some(3)]);

            // Host opening_book_settings & profile book paths rebound.
            let (book_path, xg_path): (String, String) = db.query_row(
                "SELECT path, xg_path FROM opening_book_settings LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(book_path, "/dest/book.sqlite");
            assert_eq!(xg_path, "/dest/xg.ob");
            let (cfg_book, cfg_xg): (String, String) = db.query_row(
                "SELECT configuration ->> '$.opening_book.path', configuration ->> '$.opening_book.xg_path'
                 FROM configuration_profiles WHERE id = ?1",
                [Id(profile_id)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(cfg_book, "/dest/book.sqlite");
            assert_eq!(cfg_xg, "/dest/xg.ob");

            // Destination benchmark_machine preserved.
            let machine: Uuid = db.query_row("SELECT id FROM benchmark_machine LIMIT 1", [], |row| {
                Ok(row.get::<_, Id>(0)?.0)
            })?;
            assert_eq!(machine, dest_machine);

            // Play session & duel paths rebound to destination gnubg_path.
            let (ps_path, ps_r, ps_b, ps_a): (String, String, String, String) = db.query_row(
                "SELECT gnubg_path,
                        state ->> '$.engine_snapshots.rules.gnubg_path',
                        state ->> '$.engine_snapshots.bot.gnubg_path',
                        state ->> '$.engine_snapshots.analysis.gnubg_path'
                 FROM play_sessions WHERE id = ?1",
                [Id(session_id)],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
            assert_eq!([ps_path, ps_r, ps_b, ps_a], ["/dest/gnubg"; 4]);

            let saved: serde_json::Value = db.query_row(
                "SELECT state FROM play_sessions WHERE id = ?1", [Id(session_id)],
                |row| Ok(row.get::<_, crate::sqlite_store::codec::Json<serde_json::Value>>(0)?.0),
            )?;
            let profiles = &saved["engine_snapshots"];
            assert_eq!(profiles["bot"]["puretd"], serde_json::json!({
                "puretd_home": crate::engines::puretd_home().unwrap_or_default().to_string_lossy(),
                "engine_version": "v1", "weights_fingerprint": "pinned-p"
            }));
            assert_eq!(profiles["analysis"]["tachiai"], serde_json::json!({
                "bgblitz_home": crate::engines::bgblitz_home().to_string_lossy(),
                "port_version": "v2", "weights_fingerprint": "pinned-t"
            }));
            assert!(profiles["rules"].get("puretd").is_none());
            let (duel_a, duel_b, duel_status, duel_err): (String, String, String, Option<String>) =
                db.query_row(
                    "SELECT engines ->> '$.a.gnubg_path', engines ->> '$.b.gnubg_path', status, error
                     FROM engine_match_runs WHERE id = ?1",
                    [Id(duel_id)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )?;
            assert_eq!(duel_a, "/dest/gnubg");
            assert_eq!(duel_b, "/dest/gnubg");
            assert_eq!(duel_status, "cancelled");
            assert_eq!(duel_err.as_deref(), Some(RESTORE_INTERRUPTED_ERROR));

            // Anki auto-sync & score practice profiles cleared.
            let anki_count: i64 =
                db.query_row("SELECT count(*) FROM anki_auto_sync", [], |row| row.get(0))?;
            let score_count: i64 = db.query_row(
                "SELECT count(*) FROM score_practice_profiles",
                [],
                |row| row.get(0),
            )?;
            assert_eq!(anki_count, 0);
            assert_eq!(score_count, 0);

            // Queued and running jobs retired; completed job untouched; failed events written.
            for job_id in [queued_job, running_job] {
                let (status, error, lease): (String, Option<String>, Option<Vec<u8>>) =
                    db.query_row(
                        "SELECT status, error, lease_token FROM jobs WHERE id = ?1",
                        [Id(job_id)],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )?;
                assert_eq!(status, "failed");
                assert_eq!(error.as_deref(), Some(RESTORE_INTERRUPTED_ERROR));
                assert!(lease.is_none());
                let event_count: i64 = db.query_row(
                    "SELECT count(*) FROM job_events WHERE job_id = ?1 AND event = 'failed'",
                    [Id(job_id)],
                    |row| row.get(0),
                )?;
                assert_eq!(event_count, 1);
            }
            let completed_status: String = db.query_row(
                "SELECT status FROM jobs WHERE id = ?1",
                [Id(completed_job)],
                |row| row.get(0),
            )?;
            assert_eq!(completed_status, "completed");

            // Timing, assessment, benchmark retired.
            let (active_started, active_elapsed): (Option<i64>, f64) = db.query_row(
                "SELECT active_started_at, active_elapsed_ms FROM match_analysis_timing WHERE job_id = ?1",
                [Id(running_job)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert!(active_started.is_none());
            assert_eq!(active_elapsed, 0.0);

            let (ass_status, ass_err): (String, Option<String>) = db.query_row(
                "SELECT status, error_code FROM match_assessments WHERE id = ?1",
                [Id(assessment_id)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            assert_eq!(ass_status, "failed");
            assert_eq!(ass_err.as_deref(), Some("interrupted"));

            let (bench_status, bench_err, bench_finished): (String, Option<String>, Option<i64>) =
                db.query_row(
                    "SELECT status, error, finished_at FROM benchmark_runs WHERE id = ?1",
                    [Id(benchmark_id)],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )?;
            assert_eq!(bench_status, "failed");
            assert_eq!(bench_err.as_deref(), Some(RESTORE_INTERRUPTED_ERROR));
            assert!(bench_finished.is_some());

            // Derived tables cleared and native_analysis_revisions rebuilt for completed_job.
            let idx_count: i64 = db.query_row(
                "SELECT count(*) FROM decision_index_matches",
                [],
                |row| row.get(0),
            )?;
            let prog_count: i64 = db.query_row(
                "SELECT count(*) FROM engine_match_progress",
                [],
                |row| row.get(0),
            )?;
            let rev_count: i64 = db.query_row(
                "SELECT count(*) FROM native_analysis_revisions WHERE job_id = ?1",
                [Id(completed_job)],
                |row| row.get(0),
            )?;
            assert_eq!(idx_count, 0);
            assert_eq!(prog_count, 0);
            assert_eq!(rev_count, 1);
            Ok(())
        })
        .await?;

    // 7. Reopening after close lands on the restored generation.
    let canonical_root = library.root().to_path_buf();
    let restored_path = library.active_path();
    assert_ne!(restored_path, canonical_root);
    assert_eq!(
        library.previous_path()?.as_deref(),
        Some(canonical_root.as_path())
    );
    library.close().await?;

    let reopened = Library::open(root.clone()).await?;
    assert_eq!(reopened.active_path(), restored_path);
    let reopened_matches: i64 = reopened
        .store()
        .read(|db| {
            db.query_row(
                "SELECT count(*) FROM matches WHERE NOT collection_only",
                [],
                |row| row.get(0),
            )
            .map_err(anyhow::Error::from)
        })
        .await?;
    assert_eq!(reopened_matches, 1);

    // 8. Switching back to the previous generation recovers the pre-restore state (2 matches).
    reopened.switch_previous().await?;
    assert_eq!(reopened.active_path(), canonical_root);
    let rolled_back_matches: i64 = reopened
        .store()
        .read(|db| {
            db.query_row(
                "SELECT count(*) FROM matches WHERE NOT collection_only",
                [],
                |row| row.get(0),
            )
            .map_err(anyhow::Error::from)
        })
        .await?;
    assert_eq!(rolled_back_matches, 2);
    reopened.close().await?;
    Ok(())
}

#[tokio::test]
async fn backup_check_and_restore_reject_foreign_corrupt_wal_and_incompatible_files() -> Result<()>
{
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let dir = tempfile::tempdir()?;

    // Missing file -> NotFound.
    assert_eq!(
        app.facade
            .check_backup_path(&dir.path().join("missing.neondojo-sqlite"))
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );

    // Directory / non-SQLite garbage -> UnprocessableEntity.
    assert_eq!(
        app.facade
            .check_backup_path(dir.path())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );
    let garbage = dir.path().join("garbage.neondojo-sqlite");
    fs::write(&garbage, b"not a sqlite file")?;
    assert_eq!(
        app.facade
            .check_backup_path(&garbage)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Standalone library (NDJ1) -> rejected as foreign.
    let standalone = dir.path().join("standalone.neondojo-sqlite");
    {
        let db = Connection::open(&standalone)?;
        db.pragma_update(None, "application_id", 0x4e44_4a31)?;
        db.pragma_update(None, "user_version", 9)?;
        db.execute("CREATE TABLE dummy (id INTEGER PRIMARY KEY)", [])?;
    }
    assert_eq!(
        app.facade
            .check_backup_path(&standalone)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Export a valid snapshot to derive mutation test cases from.
    let valid = app.facade.export_backup_to_path(dir.path()).await.unwrap();

    // WAL-mode copy -> rejected (must be self-contained DELETE mode).
    let wal_copy = dir.path().join("wal.neondojo-sqlite");
    fs::copy(&valid, &wal_copy)?;
    {
        let db = Connection::open(&wal_copy)?;
        let _: String = db.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
    }
    assert_eq!(
        app.facade
            .check_backup_path(&wal_copy)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Incompatible NDJ2 schema (newer user_version) -> check reports IncompatibleSchema,
    // restore refuses without disturbing the live library.
    let newer = dir.path().join("newer.neondojo-sqlite");
    fs::copy(&valid, &newer)?;
    {
        let db = Connection::open(&newer)?;
        db.pragma_update(None, "user_version", 99)?;
    }
    let checked = app.facade.check_backup_path(&newer).await.unwrap();
    assert_eq!(checked.status, BackupCompatibility::IncompatibleSchema);
    assert_eq!(
        app.facade
            .restore_backup_path(&newer, true)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    // Missing required system database -> rejected!
    let missing_sys = dir.path().join("missing-sys.neondojo-sqlite");
    fs::copy(&valid, &missing_sys)?;
    {
        let db = Connection::open(&missing_sys)?;
        super::functions::register(&db)?;
        db.execute("DROP TRIGGER databases_protect_system_delete", [])?;
        db.execute("DELETE FROM databases WHERE id = ?1", [Id(BOT_DATABASE_ID)])?;
        // Recreate trigger so schema matches, leaving only the data check to catch it.
        db.execute(
            "CREATE TRIGGER databases_protect_system_delete
             BEFORE DELETE ON databases
             WHEN OLD.id IN (
                 x'00000000000000000000000000000002',
                 x'00000000000000000000000000000003',
                 x'00000000000000000000000000000004',
                 x'00000000000000000000000000000005'
             )
             BEGIN
                 SELECT RAISE(ABORT, 'System databases cannot be deleted');
             END",
            [],
        )?;
    }
    assert_eq!(
        app.facade
            .restore_backup_path(&missing_sys, true)
            .await
            .unwrap_err()
            .kind,
        ErrorKind::UnprocessableEntity
    );

    app.close().await;
    Ok(())
}

#[tokio::test]
async fn restore_refuses_while_unstoppable_work_runs_and_prunes_generations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    let library = Library::open(root.clone()).await?;
    let state = crate::api::AppState::on_library(
        library.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::from_env(&[]),
        None,
        None,
    )
    .await?
    .with_restore_waits(
        std::time::Duration::from_millis(50),
        std::time::Duration::from_secs(5),
    );
    let facade = crate::facade::BackendFacade::new(state.clone());

    let export_dir = tempfile::tempdir()?;
    let backup = facade
        .export_backup_to_path(export_dir.path())
        .await
        .unwrap();

    // Unstoppable background work (engine duel) blocks restore immediately with 409 Conflict.
    let duel_guard = state
        .backup
        .try_background(BackgroundWork::EngineDuel)
        .expect("admission starts open");
    let err = facade.restore_backup_path(&backup, true).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Conflict);
    assert!(err.body.error.contains("engine duel running"), "{err:?}");
    drop(duel_guard);

    // Admission reopened: run 5 restores in a row and verify generations are pruned to
    // current + previous + MAX_OLDER_GENERATIONS (2) = at most 4 generation directories.
    for _ in 0..5 {
        facade.restore_backup_path(&backup, true).await.unwrap();
    }
    let generations = sibling(&root, ".generations");
    let dirs: Vec<_> = fs::read_dir(&generations)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| e.file_name().to_str().is_some_and(|n| !n.starts_with('.')))
        .collect();
    assert!(
        dirs.len() <= 4,
        "expected at most 4 retained generations, found {}",
        dirs.len()
    );

    // Plant an abandoned staging directory + marker and verify startup reaps it.
    let abandoned_id = Uuid::new_v4().to_string();
    let markers = generations.join(".staging");
    fs::create_dir_all(&markers)?;
    fs::create_dir_all(generations.join(&abandoned_id))?;
    fs::write(markers.join(&abandoned_id), b"")?;

    library.close().await?;
    let reopened = Library::open(root.clone()).await?;
    assert!(!generations.join(&abandoned_id).exists());
    assert!(!markers.join(&abandoned_id).exists());
    reopened.close().await?;
    Ok(())
}

#[tokio::test]
async fn backup_selector_refuses_corrupt_or_missing_generation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    Library::open(root.clone()).await?.close().await?;

    // Corrupt selector (single line) -> refused cleanly.
    fs::write(sibling(&root, ".current"), "root\n")?;
    assert!(backup::read_selection(&root).is_err());

    // Selector pointing to missing generation -> refused cleanly.
    fs::write(
        sibling(&root, ".current"),
        format!("{}\nroot\n", Uuid::new_v4()),
    )?;
    assert!(backup::read_selection(&root).is_err());
    Ok(())
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn backup_target_counts_and_restore_match_postgres(pool: sqlx::PgPool) {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let pg_state = crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    );
    let pg_facade = crate::facade::BackendFacade::new(pg_state);

    // Import the same match into both stores and compare backup target counts & round-trip.
    let _ = import_sgf_via(&app.facade, "parity.sgf", SAMPLE_SGF).await;
    let _ = import_sgf_via(&pg_facade, "parity.sgf", SAMPLE_SGF).await;

    let sqlite_counts = app.facade.backup_target_counts().await.unwrap();
    let pg_counts = pg_facade.backup_target_counts().await.unwrap();
    assert_eq!(sqlite_counts.matches, pg_counts.matches);
    assert_eq!(sqlite_counts.saved_positions, pg_counts.saved_positions);
    assert_eq!(sqlite_counts.learning_cards, pg_counts.learning_cards);

    // Export & check from both stores produce identical Compatible contents counts.
    let dir = tempfile::tempdir().unwrap();
    let sqlite_backup = app
        .facade
        .export_backup_to_path(&dir.path().join("sqlite.neondojo-sqlite"))
        .await
        .unwrap();
    let pg_backup = pg_facade
        .export_backup_to_path(&dir.path().join("pg.neondojo-backup"))
        .await
        .unwrap();

    let sqlite_check = app.facade.check_backup_path(&sqlite_backup).await.unwrap();
    let pg_check = pg_facade.check_backup_path(&pg_backup).await.unwrap();
    assert_eq!(sqlite_check.status, BackupCompatibility::Compatible);
    assert_eq!(pg_check.status, BackupCompatibility::Compatible);
    let sc = sqlite_check.contents.unwrap();
    let pc = pg_check.contents.unwrap();
    assert_eq!(sc.matches, pc.matches);
    assert_eq!(sc.saved_positions, pc.saved_positions);
    assert_eq!(sc.learning_cards, pc.learning_cards);

    // Mutate both, restore both, and compare counts again.
    let _ = import_sgf_via(&app.facade, "extra.sgf", SECOND_SGF).await;
    let _ = import_sgf_via(&pg_facade, "extra.sgf", SECOND_SGF).await;
    assert_eq!(app.facade.backup_target_counts().await.unwrap().matches, 2);
    assert_eq!(pg_facade.backup_target_counts().await.unwrap().matches, 2);

    // Both reject restore when replace=false with identical error kind & message.
    let se = app
        .facade
        .restore_backup_path(&sqlite_backup, false)
        .await
        .unwrap_err();
    let pe = pg_facade
        .restore_backup_path(&pg_backup, false)
        .await
        .unwrap_err();
    assert_eq!(se.kind, pe.kind);
    assert_eq!(se.body.error, pe.body.error);

    app.facade
        .restore_backup_path(&sqlite_backup, true)
        .await
        .unwrap();
    pg_facade
        .restore_backup_path(&pg_backup, true)
        .await
        .unwrap();

    let sqlite_after = app.facade.backup_target_counts().await.unwrap();
    let pg_after = pg_facade.backup_target_counts().await.unwrap();
    assert_eq!(sqlite_after.matches, pg_after.matches);
    assert_eq!(sqlite_after.saved_positions, pg_after.saved_positions);
    assert_eq!(sqlite_after.learning_cards, pg_after.learning_cards);

    app.close().await;
}

#[tokio::test]
async fn cancelled_restore_finishes_publication_under_maintenance() -> Result<()> {
    use tokio::{
        sync::oneshot,
        time::{Duration, timeout},
    };

    let dir = tempfile::tempdir()?;
    let root = dir.path().join("library.sqlite3");
    let library = Library::open(root.clone()).await?;
    let state = crate::api::AppState::on_library(
        library.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::from_env(&[]),
        None,
        None,
    )
    .await?;
    let facade = crate::facade::BackendFacade::new(state.clone());
    import_sgf_via(&facade, "snapshot.sgf", SAMPLE_SGF).await;
    let snapshot = facade.export_backup_to_path(dir.path()).await.unwrap();
    import_sgf_via(&facade, "later.sgf", SECOND_SGF).await;

    // Pin an old-generation reader. Store::replace publishes the new store
    // and waits for this reader before activation can finish.
    let old = library.store().clone();
    let (started, ready) = oneshot::channel();
    let (release, barrier) = oneshot::channel();
    let reader = tokio::spawn(async move {
        old.read(move |_| -> Result<()> {
            let _ = started.send(());
            let _ = barrier.blocking_recv();
            Ok(())
        })
        .await
    });
    ready.await?;
    let mut completed = state.subscribe_database_restores();
    let caller = tokio::spawn(async move { facade.restore_backup_path(&snapshot, true).await });
    let old_path = library.root().to_path_buf();
    timeout(Duration::from_secs(10), async {
        while library.active_path() == old_path {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    caller.abort();
    assert!(caller.await.unwrap_err().is_cancelled());
    assert!(state.backup.try_job().is_none());
    assert_eq!(
        backup::read_selection(&old_path)?.current,
        library.active_path()
    );
    release.send(()).unwrap();
    reader.await??;
    timeout(Duration::from_secs(10), completed.changed()).await??;
    let restored = library.active_path();
    library.close().await?;
    let reopened = Library::open(root).await?;
    assert_eq!(reopened.active_path(), restored);
    assert_eq!(
        backup::read_target_counts(reopened.store()).await?.matches,
        1
    );
    reopened.close().await
}

#[tokio::test]
#[ignore = "requires installed PureTD and BGBlitz weights"]
async fn restored_play_engines_verify_the_same_weights_under_destination_paths() -> Result<()> {
    use crate::{
        engines::{PureTdEngine, PureTdSnapshot, TachiEngine, TachiSnapshot},
        sqlite_store::codec::Json,
    };
    let dir = tempfile::tempdir()?;
    let mut puretd = PureTdSnapshot::probe(1).await?;
    let mut tachi = TachiSnapshot::probe(1).await?;
    let old_puretd = dir.path().join("source-puretd");
    let old_tachi = dir.path().join("source-bgblitz");
    std::os::unix::fs::symlink(&puretd.puretd_home, &old_puretd)?;
    std::os::unix::fs::symlink(&tachi.bgblitz_home, &old_tachi)?;
    puretd.puretd_home = old_puretd.to_string_lossy().into_owned();
    tachi.bgblitz_home = old_tachi.to_string_lossy().into_owned();
    PureTdEngine::new(puretd.clone()).verify().await?;
    TachiEngine::new(tachi.clone()).verify().await?;

    let main = OnLibrary::open(MISSING_GNUBG, |s| s).await;
    let state = serde_json::json!({
        "engine_snapshots": {
            "bot": {"puretd": puretd},
            "analysis": {"tachiai": tachi}
        }
    })
    .to_string();
    main.store().write(move |tx| -> Result<()> {
        tx.execute("INSERT INTO play_sessions(id, gnubg_path, native_id, created_at, updated_at, state, sgf)
            VALUES (?1, '', 'checkpoint', 1, 1, ?2, '(;)')", params![Id(Uuid::new_v4()), state])?;
        Ok(())
    }).await?;
    let backup = main.facade.export_backup_to_path(dir.path()).await.unwrap();
    fs::remove_file(old_puretd)?;
    fs::remove_file(old_tachi)?;
    main.facade
        .restore_backup_path(&backup, true)
        .await
        .unwrap();
    let (mut restored_puretd, mut restored_tachi) = main
        .store()
        .read(|db| -> Result<_> {
            db.query_row(
                "SELECT state -> '$.engine_snapshots.bot.puretd',
                    state -> '$.engine_snapshots.analysis.tachiai'
             FROM play_sessions",
                [],
                |row| {
                    Ok((
                        row.get::<_, Json<PureTdSnapshot>>(0)?.0,
                        row.get::<_, Json<TachiSnapshot>>(1)?.0,
                    ))
                },
            )
            .map_err(Into::into)
        })
        .await?;
    assert_ne!(puretd.puretd_home, restored_puretd.puretd_home);
    assert_ne!(tachi.bgblitz_home, restored_tachi.bgblitz_home);
    PureTdEngine::new(restored_puretd.clone()).verify().await?;
    TachiEngine::new(restored_tachi.clone()).verify().await?;
    restored_puretd.engine_version.push_str("-different");
    restored_tachi.port_version.push_str("-different");
    assert!(PureTdEngine::new(restored_puretd).verify().await.is_err());
    assert!(TachiEngine::new(restored_tachi).verify().await.is_err());
    main.close().await;
    Ok(())
}
