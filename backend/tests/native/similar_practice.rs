use super::open_library;
use neondojo::{
    api::PositionQuery,
    domain_error::ErrorKind,
    sqlite_store::codec::{Id, Json, Micros},
};
use rusqlite::params;
use serde_json::json;
use std::path::Path;
use uuid::Uuid;

#[tokio::test]
async fn checker_practice_reveals_the_saved_library_answer() {
    let (_directory, library, facade) = open_library().await;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game-results-match.sgf");
    let id = facade
        .import_match_path(&path, None)
        .await
        .unwrap()
        .r#match
        .id;
    let position = facade
        .list_positions(PositionQuery {
            match_id: Some(id),
            game_no: Some(1),
            limit: Some(1),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .remove(0);
    let absent = facade
        .reveal_similar_practice_answer(position.id)
        .await
        .unwrap_err();
    assert_eq!(absent.kind, ErrorKind::UnprocessableEntity);
    assert!(absent.body.error.contains("no supported checker answer"));
    let position_id = position.id;
    let best = position.notation;
    let result = json!({"engine":"Saved checker hint","plies":2,"candidates":[{
        "rank":1,"notation":best,"equity":0.2,"probabilities":[]
    }]});
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO jobs(id, position_uuid, kind, plies, status, engine_config,
                    engine_snapshot, created_at, updated_at, source_revision, result)
                    SELECT ?1, ?2, 'analysis', 2, 'completed', 'gnubg:2',
                    ?3, ?4, ?4, source_revision, ?5 FROM matches WHERE id = ?6",
                params![
                    Id(Uuid::new_v4()),
                    Id(position_id),
                    Json(json!({"engine_id":"gnubg","gnubg_path":"gnubg","engine_version":null})),
                    Micros(tx.now()),
                    Json(result),
                    Id(id)
                ],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    let answer = facade
        .reveal_similar_practice_answer(position_id)
        .await
        .unwrap();
    assert_eq!(answer.best, best);
    assert_eq!(answer.engine, "Saved checker hint");
}
