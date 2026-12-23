use super::test_support::MISSING_GNUBG;
use crate::{
    databases::{DatabaseWrite, ExportFormat, LibraryAction},
    duplicate_matches::DuplicateMatchQuery,
    engine_matches::ENGINE_DUELS_DATABASE_ID,
    facade::BackendFacade,
    play::PAUSED_MATCHES_DATABASE_ID,
};
use serde_json::Value;
use uuid::Uuid;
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

pub(super) fn rows_on_library(
    db: &rusqlite::Connection,
    sql: &str,
) -> rusqlite::Result<Vec<Value>> {
    db.prepare(sql)?
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|row| row.map(|row| serde_json::from_str(&row).unwrap()))
        .collect()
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
        crate::match_assessment::AssessmentProvider::unavailable(),
        None,
    )
    .await
    .unwrap();
    (folder, library, BackendFacade::new(state))
}

/// Times the library actions on a clone of a real library ([`library_clone`]).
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
        facade.apply_library_action(action("copy", vec![largest], Some(copies.id))),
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
        facade.apply_library_action(action("copy", twenty.clone(), Some(batch.id))),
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
}
