use neondojo::learning::anki_flashcards::import_rendered_package;
use sqlx::PgPool;
use std::io::Write;

#[sqlx::test(migrations = "./migrations")]
async fn oversized_rendered_card_rolls_back_the_package(pool: PgPool) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    std::fs::create_dir(path.join("media")).unwrap();
    let write_manifest = |package: &str, deck: &str, count: usize| {
        let manifest = serde_json::json!({
            "package": package, "decks": [{"name": deck, "cards": count}]
        });
        std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
    };
    let card = |deck: &str, guid: &str, front: &str| {
        serde_json::json!({
            "deck": deck, "guid": guid, "template_number": 1, "prompt": "prompt",
            "tags": [], "css": "", "front": front, "back": "answer"
        })
        .to_string()
    };
    write_manifest(&"a".repeat(64), "Original", 1);
    std::fs::write(path.join("media/old.gif"), b"GIF89a-old").unwrap();
    std::fs::write(
        path.join("cards.jsonl"),
        card("Original", "shared", "original"),
    )
    .unwrap();
    import_rendered_package(&pool, path).await.unwrap();
    sqlx::query("UPDATE learning_cards SET review_count=7, due_at='2030-01-01' WHERE signature='anki:shared:1'")
        .execute(&pool).await.unwrap();

    write_manifest(&"b".repeat(64), "Replacement", 2);
    std::fs::write(path.join("media/new.gif"), b"GIF89a-new").unwrap();
    let mut file = std::fs::File::create(path.join("cards.jsonl")).unwrap();
    writeln!(file, "{}", card("Replacement", "shared", "changed")).unwrap();
    write!(
        file,
        "{}{}",
        " ".repeat(32 * 1024 * 1024),
        card("Replacement", "new", "new")
    )
    .unwrap();
    drop(file);
    let error = import_rendered_package(&pool, path).await.unwrap_err();
    assert_eq!(error.to_string(), "Anki card record is too large");

    let rows: Vec<(String, String, i32, bool)> = sqlx::query_as(
        "SELECT d.name, f.front, c.review_count, c.due_at='2030-01-01'
         FROM decks d JOIN deck_cards dc ON dc.deck_id=d.id
         JOIN learning_cards c ON c.id=dc.card_id JOIN anki_card_faces f ON f.card_id=c.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(rows, vec![("Original".into(), "original".into(), 7, true)]);
    let decks: Vec<String> = sqlx::query_scalar("SELECT source_name FROM anki_source_decks")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(decks, ["Original"]);
    let images: Vec<(String, Vec<u8>)> = sqlx::query_as("SELECT name,content FROM anki_media")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(images, vec![("old.gif".into(), b"GIF89a-old".to_vec())]);
}

#[sqlx::test(migrations = "./migrations")]
async fn imported_faces_share_media_and_preserve_http_documents(pool: PgPool) {
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use neondojo::{api, engine::Engine, facade::BackendFacade, learning::Side};
    use tower::ServiceExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let package = "a".repeat(64);
    let image = b"GIF89a-board";
    let css = ".card { background-image: url(board.gif); }";
    let front = r#"<img src="board.gif" alt="Board">"#;
    let back = "<p>Answer</p>";
    let manifest = serde_json::json!({"package": package, "decks": [{"name":"Demo","cards":1}]});
    let card = serde_json::json!({
        "guid":"example", "template_number":2, "deck":"Demo", "prompt":"Question", "tags":[],
        "css":css, "front":front, "back":back
    });
    std::fs::create_dir(path.join("media")).unwrap();
    std::fs::write(path.join("media/board.gif"), image).unwrap();
    std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(path.join("cards.jsonl"), card.to_string()).unwrap();
    import_rendered_package(&pool, path).await.unwrap();
    let id: uuid::Uuid = sqlx::query_scalar("SELECT card_id FROM anki_card_faces")
        .fetch_one(&pool)
        .await
        .unwrap();
    let state = api::AppState::new(pool, Engine::new("unused".into()));
    let facade = BackendFacade::new(state.clone());
    let router = api::router(state);
    for (side, expected) in [(Side::Front, front), (Side::Back, back)] {
        let face = facade.get_anki_card_face_parts(id, side).await.unwrap();
        assert_eq!(face.package, package);
        assert_eq!(face.template_number, 2);
        assert_eq!(face.css, css);
        assert_eq!(face.content, expected);

        let request = Request::builder()
            .uri(format!("/api/cards/{id}/anki/{}", side.as_str()))
            .body(Body::empty())
            .unwrap();
        let response = router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers()["content-type"],
            "text/html; charset=utf-8"
        );
        assert!(
            response.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("base-uri 'self'")
        );
        let doc = response.into_body().collect().await.unwrap().to_bytes();
        let html = std::str::from_utf8(&doc).unwrap();
        assert!(html.contains(&format!(
            r#"<base href="/api/anki-media/{package}/" target="_blank">"#
        )));
        assert!(html.contains(&format!("<style>{css}</style>")));
        assert!(html.contains(&format!(
            r#"<body class="card card2 mac">{expected}</body>"#
        )));
    }
    let media = facade
        .get_anki_media_blob(&package, "board.gif")
        .await
        .unwrap();
    assert_eq!(media.content_type, "image/gif");
    assert_eq!(media.bytes, image);
    assert_eq!(
        facade
            .get_anki_media_blob(&package.to_ascii_uppercase(), "board.gif")
            .await
            .unwrap()
            .bytes,
        image
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn oversized_manifests_and_too_many_decks_are_refused_before_writing(pool: PgPool) {
    let count_decks = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT (SELECT count(*) FROM anki_source_decks) + (SELECT count(*) FROM decks)",
        )
        .fetch_one(&pool)
    };
    let before = count_decks().await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path();
    std::fs::create_dir(path.join("media")).unwrap();
    std::fs::write(path.join("cards.jsonl"), "").unwrap();
    let decks = |count: usize| {
        (0..count)
            .map(|n| serde_json::json!({"name": format!("Deck {n}"), "cards": 1}))
            .collect::<Vec<_>>()
    };

    let manifest = serde_json::json!({"package": "a".repeat(64), "decks": decks(201)});
    std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
    let error = import_rendered_package(&pool, path).await.unwrap_err();
    assert_eq!(error.to_string(), "Anki package has more than 200 decks");

    let mut manifest = serde_json::json!({"package": "a".repeat(64), "decks": decks(1)});
    manifest["padding"] = " ".repeat(1024 * 1024).into();
    std::fs::write(path.join("manifest.json"), manifest.to_string()).unwrap();
    let error = import_rendered_package(&pool, path).await.unwrap_err();
    assert_eq!(error.to_string(), "Anki package manifest is too large");

    assert_eq!(count_decks().await.unwrap(), before);
}
