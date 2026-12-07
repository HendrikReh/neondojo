use super::actions_tests::timed;
use crate::{
    annotations::{AnnotationKind, AnnotationUpdate, SearchQuery, TagQuery},
    facade::BackendFacade,
};
use uuid::Uuid;
fn update(tags: &[&str], comment: &str, expected_version: i64) -> AnnotationUpdate {
    AnnotationUpdate {
        tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
        comment: comment.into(),
        expected_version,
    }
}

async fn measure_reads(facade: &BackendFacade, game: (Uuid, i32)) {
    let search = |q: Option<&str>, tag: Option<&str>| SearchQuery {
        q: q.map(str::to_owned),
        tag: tag.map(str::to_owned),
        ..Default::default()
    };
    for (name, query) in [
        (
            "search notes for text, first page",
            search(Some("note"), None),
        ),
        (
            "search notes for a tag, first page",
            search(None, Some("tag7")),
        ),
        (
            "search notes for text, page 3 with total",
            SearchQuery {
                page: Some(3),
                ..search(Some("note"), None)
            },
        ),
        (
            "search notes for text that is absent",
            search(Some("zzzz"), None),
        ),
    ] {
        let page = timed(name, facade.search_annotations(query)).await.unwrap();
        println!("    {} notes, total {:?}", page.items.len(), page.total);
    }
    let tags = timed("all tags", facade.list_tags(TagQuery::default()))
        .await
        .unwrap();
    println!("    {} tags", tags.len());
    timed(
        "notes of the longest game",
        facade.game_move_annotations(game.0, game.1),
    )
    .await
    .unwrap();
    timed("saved filters", facade.list_saved_searches())
        .await
        .unwrap();
}

/// Times notes, bookmarks and saved filters on a clone of a real library
/// ([`library_clone`](super::actions_tests::library_clone)), once as it is
/// and once with 5,000 more notes.
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::notes_tests::notes_timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn notes_timings_on_a_library_file() {
    use crate::sqlite_store::codec::Id;
    let (_folder, library, facade) = super::actions_tests::library_clone().await;
    let (game, analysed, plain) = library
        .store()
        .read(|db| -> anyhow::Result<_> {
            let game = db.query_row(
                "SELECT match_uuid, game_no FROM match_games ORDER BY position_count DESC LIMIT 1",
                [],
                |row| Ok((row.get::<_, Id>(0)?.0, row.get::<_, i32>(1)?)),
            )?;
            let analysed = db.query_row(
                "SELECT a.position_uuid FROM imported_analyses a
                 WHERE a.kind = 'checker' AND a.position_uuid IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM saved_positions s
                         WHERE s.position_uuid = a.position_uuid)
                 ORDER BY a.id LIMIT 1",
                [],
                |row| row.get::<_, Id>(0),
            )?;
            let plain = db.query_row(
                "SELECT p.id FROM positions p WHERE NOT EXISTS (SELECT 1 FROM saved_positions s
                     WHERE s.position_uuid = p.id) ORDER BY p.id DESC LIMIT 1",
                [],
                |row| row.get::<_, Id>(0),
            )?;
            for line in db
                .prepare(&format!(
                    "EXPLAIN QUERY PLAN {}",
                    crate::imported_analysis::projections::sqlite::sources("?2")
                ))?
                .query_map(
                    rusqlite::params![crate::imported_analysis::projections::REVISION, analysed],
                    |row| row.get::<_, String>(3),
                )?
            {
                println!("  plan: {}", line?);
            }
            Ok((game, analysed.0, plain.0))
        })
        .await
        .unwrap();
    println!("SQLite library:");
    measure_reads(&facade, game).await;
    timed(
        "bookmark a position with an imported checker analysis",
        facade.bookmark_position(analysed),
    )
    .await
    .unwrap();
    timed(
        "bookmark a position without one",
        facade.bookmark_position(plain),
    )
    .await
    .unwrap();
    timed(
        "save a new position note",
        facade.save_annotations(
            AnnotationKind::Position,
            plain,
            update(&["timing"], "Timed note", 0),
        ),
    )
    .await
    .unwrap();
    timed(
        "read it",
        facade.get_annotations(AnnotationKind::Position, plain),
    )
    .await
    .unwrap();
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            tx.execute(
                &format!(
                    "INSERT INTO annotations (id, position_uuid, tags, comment, version,
                         updated_at, search_text)
                     SELECT randomblob(16), p.id, json_array('tag' || (p.ordinal % 50)),
                         'Synthetic note ' || p.ordinal, 1, 0, {}
                     FROM positions p WHERE NOT EXISTS (SELECT 1 FROM annotations a
                         WHERE a.position_uuid = p.id)
                     ORDER BY p.id LIMIT 5000",
                    crate::library::derived::annotation_search_text(
                        "'Synthetic note ' || p.ordinal",
                        "json_array('tag' || (p.ordinal % 50))"
                    )
                ),
                [],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    println!("SQLite library with 5,000 more notes:");
    measure_reads(&facade, game).await;
    library.close().await.unwrap();
}
