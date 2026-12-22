use super::*;
use crate::library::{
    derived::mark_imported_analysis_rows,
    test_support::{MISSING_GNUBG, OnLibrary},
};
use serde_json::json;
use std::path::Path;

#[tokio::test]
async fn decision_search_rebuilds_after_revisions_and_rejects_a_stale_candidate() {
    let app = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/WC2014.xg");
    let summary = app
        .facade
        .import_match_path(&fixture, None)
        .await
        .unwrap()
        .r#match;
    let id = summary.id;
    let db = app.store();
    let results = async || {
        app.facade
            .search_decisions(
                serde_json::from_value(json!({"player": summary.white, "limit": 1})).unwrap(),
            )
            .await
            .unwrap()
    };
    let current = async || {
        db.read(move |db| candidate_on(db, id))
            .await
            .unwrap()
            .unwrap()
    };
    let first = results().await;
    assert!(first.total > 1);
    let imported: Uuid =
        serde_json::from_value(first.items[0]["reference"]["imported_analysis_id"].clone())
            .unwrap();
    let original = current().await;
    assert!(original.is_current());

    db.write(move |tx| -> DomainResult<()> {
        // Simulate an existing index missing a decision. A source revision
        // change must rebuild it before a search reads the stale count.
        assert_eq!(
            tx.execute(
                "DELETE FROM decision_index WHERE match_id = ?1
                 AND hit ->> '$.reference.imported_analysis_id' = nd_uuid(?2)",
                params![Id(id), Id(imported)],
            )?,
            1
        );
        tx.execute(
            "UPDATE matches SET source_revision = source_revision + 1 WHERE id = ?1",
            [Id(id)],
        )?;
        Ok(())
    })
    .await
    .unwrap();
    let rebuilt = results().await;
    assert_eq!(rebuilt.total, first.total);
    assert_eq!(rebuilt.items, first.items);
    let source_revision = current().await;
    assert!(source_revision.is_current());
    assert_ne!(source_revision.fingerprint, original.fingerprint);

    // Take the same read snapshot as publish, then let a second write revise
    // the analysis after we project it and before we try to store the rows.
    db.write(move |tx| mark_imported_analysis_rows(tx, &[id]))
        .await
        .unwrap();
    let (candidate, saved) = db
        .read(move |db| -> DomainResult<_> {
            Ok((
                candidate_on(db, id)?.unwrap(),
                read_saved_decisions(db, None, Some(id), None)?,
            ))
        })
        .await
        .unwrap();
    assert!(!candidate.is_current());
    let rows = index::index_rows(saved.project().await.unwrap()).unwrap();
    assert!(!rows.is_empty());
    db.write(move |tx| -> DomainResult<()> {
        assert!(
            tx.execute(
                "DELETE FROM imported_analyses
                 WHERE (match_uuid, game_no, source_move_no, kind) = (
                     SELECT match_uuid, game_no, source_move_no, kind
                     FROM imported_analyses WHERE id = ?1
                 )",
                [Id(imported)],
            )? > 0
        );
        mark_imported_analysis_rows(tx, &[id])?;
        Ok(())
    })
    .await
    .unwrap();
    let revised = current().await;
    assert_ne!(revised.fingerprint, candidate.fingerprint);
    let rejected = db
        .write(move |tx| store(tx, &candidate, &rows))
        .await
        .unwrap();
    assert!(matches!(rejected, Published::Outdated));
    assert_eq!(
        current().await.stored.as_deref(),
        Some(source_revision.fingerprint.as_str())
    );

    let rebuilt = results().await;
    assert_eq!(rebuilt.total, first.total - 1);
    assert_ne!(
        rebuilt.items[0]["reference"]["imported_analysis_id"],
        json!(imported)
    );
    let indexed = current().await;
    assert!(indexed.is_current());
    assert_eq!(indexed.fingerprint, revised.fingerprint);
    app.close().await;
}
