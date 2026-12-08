use super::{archive, merge, tables};
use crate::sqlite_store::{Store, codec::Id};
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::json;
use std::{io::Write, path::Path};
use uuid::Uuid;

const SOURCE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const DECK: Uuid = Uuid::from_u128(101);
const OTHER: Uuid = Uuid::from_u128(102);
const CARD: Uuid = Uuid::from_u128(201);
const NATIVE: Uuid = Uuid::from_u128(202);
const SIBLING: Uuid = Uuid::from_u128(203);
const REQUEST: Uuid = Uuid::from_u128(301);
const SESSION: Uuid = Uuid::from_u128(302);

fn seed(db: &Connection) -> Result<()> {
    for (id, name) in [(DECK, "Positions"), (OTHER, "Other deck")] {
        db.execute(
            "INSERT INTO decks(id,name,created_at) VALUES(?,?,12)",
            params![Id(id), name],
        )?;
    }
    let note = json!({"kind":"anki","prompt":"Prompt"});
    let link = Uuid::from_u128(900);
    let pos = crate::import::parse_sgf("(;GM[6];W[31hefe])")
        .unwrap()
        .positions
        .remove(0);
    let sig = format!("{}:{}:checker", pos.position_id, pos.match_id);
    let native = json!({"kind":"checker","players":["White","Black"],"prompt":"Which move?","played":"8/5 6/5",
        "source":{"kind":"analysis","job_id":link,"match_id":link,"position_id":link,"game_no":1,"decision_no":1},
        "position":{"id":link,"match_uuid":link,"ordinal":0,"game_no":1,"ply":1,"player":pos.player,"dice":pos.dice,"board":pos.board,"position_id":pos.position_id,"gnubg_match_id":pos.match_id,"notation":""},
        "solution":{"engine":"GNUbg","plies":1,"candidates":[{"rank":1,"notation":"8/5 6/5","equity":0.2,"probabilities":[]}],"decision":null},
        "ndeck_annotations":[[["source tag"],"Reason for the move"]]});
    for (id, signature, payload, did) in [
        (CARD, "anki:guid:1", note.clone(), DECK),
        (NATIVE, &sig, native, DECK),
        (SIBLING, "anki:other:1", note, OTHER),
    ] {
        db.execute("INSERT INTO learning_cards(id,signature,payload,created_at,updated_at,due_at,tags) VALUES(?,?,?,10,11,101,'[\"tag\"]')",params![Id(id),signature,payload.to_string()])?;
        db.execute(
            "INSERT INTO deck_cards VALUES(?,?)",
            params![Id(did), Id(id)],
        )?;
    }
    db.execute("UPDATE learning_cards SET review_count=1,version=2,last_review=50,due_at=100,stability=2.2,difficulty=5 WHERE id=?",[Id(CARD)])?;
    db.execute(
        "INSERT INTO review_sessions(id,card_id,card_version,expires_at) VALUES(?,?,1,0)",
        params![Id(SESSION), Id(CARD)],
    )?;
    let result = json!({"card_id":CARD,"version":2,"due_at":"2026-01-01T04:00:00Z","interval_seconds":86400,"stability":2.2,"difficulty":5,"review_count":1});
    db.execute(
        "INSERT INTO card_reviews VALUES(?,?,?,'good',?,50)",
        params![Id(CARD), Id(REQUEST), Id(SESSION), result.to_string()],
    )?;
    db.execute("INSERT INTO anki_source_packages VALUES(?)", [SOURCE])?;
    db.execute("INSERT INTO anki_note_types VALUES(?,7,'{\"name\":\"Basic\",\"tmpls\":[{\"qfmt\":\"<script>console.log(1)</script>\"}]}')",[SOURCE])?;
    db.execute(
        "INSERT INTO anki_note_type_configs VALUES(?,7,'field',0,'Question',NULL,NULL,x'0203')",
        [SOURCE],
    )?;
    for (id, guid, nid, file) in [
        (CARD, "guid", 50, "diagram.png"),
        (SIBLING, "other", 51, "private.png"),
    ] {
        db.execute(
            "INSERT INTO anki_notes VALUES(?,?,?,7,10,-1,12,0,17,'',' tag ',?)",
            params![SOURCE, guid, nid, file],
        )?;
        db.execute(
            "INSERT INTO anki_card_notes(card_id,package,guid,audio) VALUES(?,?,?,NULL)",
            params![Id(id), SOURCE, guid],
        )?;
        db.execute(
            "INSERT INTO anki_card_faces VALUES(?,?,'body{}',?,'Back',1)",
            params![Id(id), SOURCE, format!("<img src='{file}'>")],
        )?;
        db.execute(
            "INSERT INTO anki_media VALUES(?,?,'image/png',?)",
            params![SOURCE, file, b"\x89PNG\r\n\x1a\nXXX".as_slice()],
        )?;
    }
    db.execute(
        "UPDATE anki_notes SET tags=' root::leaf ' WHERE package=? AND guid='guid'",
        [SOURCE],
    )?;
    for name in ["root", "root::leaf", "unrelated"] {
        db.execute(
            "INSERT INTO anki_package_tags VALUES(?,?,-1,1,x'0210')",
            params![SOURCE, name],
        )?;
    }
    db.execute("INSERT INTO anki_deck_presets VALUES(?,9,'Preset',12,-1,'{\"learn_steps\":[1,6]}',x'0406')",[SOURCE])?;
    db.execute("INSERT INTO anki_package_decks(package,source_id,name,preset_id,new_today_date,new_today_count) VALUES(?,8,'Positions',9,'2026-01-01',2)",[SOURCE])?;
    db.execute(
        "INSERT INTO anki_source_decks VALUES('Positions',?)",
        [Id(DECK)],
    )?;
    db.execute(
        "INSERT INTO anki_deck_preset_sources VALUES(?,?,8)",
        params![Id(DECK), SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_card_homes(card_id,package,source_id,source_card_id,source_new_position)
         VALUES(?,?,8,30,17)",
        params![Id(CARD), SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_scheduler_collections VALUES(?,1,1,1,4)",
        [SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_collection_timing VALUES(?,0,0,4)",
        [SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_card_schedules VALUES(?,30,50,8,0,40,-1,2,2,50,4,2500,3,1,0,0,0,0,'{}')",
        [SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_package_revlog VALUES(?,120,30,-1,3,4,3,2500,30,1)",
        [SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_imported_progress VALUES(?,?,30,NULL)",
        params![Id(CARD), SOURCE],
    )?;
    db.execute(
        "INSERT INTO anki_local_card_schedules VALUES(?,3,1,5,2.1)",
        [Id(CARD)],
    )?;
    db.execute(
        "INSERT INTO anki_deck_answers VALUES(?,?,'Positions','2026-01-01',2)",
        params![Id(CARD), Id(REQUEST)],
    )?;
    Ok(())
}

async fn export(store: &Store, path: &Path, progress: bool, all: bool) -> Result<()> {
    let mut pkg = store
        .read(move |db| archive::build(db, DECK, progress, all))
        .await?;
    std::io::copy(&mut pkg, &mut std::fs::File::create(path)?)?;
    Ok(())
}
async fn import(store: &Store, path: &Path, progress: bool) -> Result<Uuid> {
    let opened = archive::open(path)?;
    store
        .write(move |tx| merge::restore(tx, opened, progress, 42))
        .await
}

#[tokio::test]
async fn selected_deck_round_trip_merges_media_notes_presets_and_both_histories() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = crate::library::open(temp.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = temp.path().join("test.ndeck");
    export(&source, &path, true, false).await?;
    let package = archive::open(&path)?;
    assert_eq!(
        package.db.query_row(
            "SELECT group_concat(name,',') FROM (SELECT name FROM anki_package_tags ORDER BY name)",
            [],
            |r| r.get::<_, String>(0)
        )?,
        "root,root::leaf"
    );
    assert_eq!(package.media.len(), 1);
    assert_eq!(package.media[0].1, "diagram.png");
    assert_eq!(
        package
            .db
            .query_row("SELECT count(*) FROM anki_notes", [], |r| r
                .get::<_, usize>(0))?,
        1
    );
    let target = crate::library::open(temp.path().join("target.sqlite")).await?;
    assert_eq!(import(&target, &path, true).await?, DECK);
    target
        .read(|db| -> Result<()> {
            for tab in [
                "anki_note_type_configs",
                "anki_notes",
                "anki_deck_presets",
                "anki_scheduler_collections",
                "anki_card_homes",
                "anki_local_card_schedules",
                "card_reviews",
                "review_sessions",
                "anki_package_revlog",
                "anki_deck_answers",
                "anki_media",
            ] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {tab}"), [], |r| r
                        .get::<_, usize>(0))?,
                    1,
                    "{tab}"
                );
            }
            assert_eq!(
                db.query_row(
                    "SELECT source_new_position FROM anki_card_homes WHERE card_id=?",
                    [Id(CARD)],
                    |r| r.get::<_, i64>(0)
                )?,
                17
            );
            let native: String = db.query_row(
                "SELECT payload FROM learning_cards WHERE id=?",
                [Id(NATIVE)],
                |r| r.get(0),
            )?;
            let native: serde_json::Value = serde_json::from_str(&native)?;
            assert_eq!(native["solution"]["candidates"][0]["notation"], "8/5 6/5");
            assert_eq!(native["source"]["kind"], "ndeck");
            assert_eq!(native["ndeck_original_source"]["kind"], "analysis");
            assert_eq!(native["ndeck_annotations"][0][1], "Reason for the move");
            assert_eq!(
                db.query_row("SELECT count(*) FROM decks", [], |r| r.get::<_, usize>(0))?,
                1
            );
            assert_eq!(
                db.query_row("SELECT ivl FROM anki_card_schedules", [], |r| r
                    .get::<_, i64>(0))?,
                4
            );
            assert_eq!(
                db.query_row("SELECT config FROM anki_note_type_configs", [], |r| r
                    .get::<_, Vec<u8>>(0))?,
                [2, 3]
            );
            Ok(())
        })
        .await?;
    target
        .write(|tx| -> Result<()> {
            tx.execute(
                "UPDATE learning_cards SET tags='[\"mine\"]',due_at=999 WHERE id=?",
                [Id(CARD)],
            )?;
            tx.execute(
                "UPDATE decks SET name='My renamed deck' WHERE id=?",
                [Id(DECK)],
            )?;
            Ok(())
        })
        .await?;
    assert_eq!(import(&target, &path, true).await?, DECK);
    target.read(|db|->Result<()>{assert_eq!(db.query_row("SELECT name,(SELECT tags FROM learning_cards WHERE id=?),(SELECT due_at FROM learning_cards WHERE id=?),(SELECT count(*) FROM card_reviews) FROM decks",params![Id(CARD),Id(CARD)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,i32>(3)?)))?,("My renamed deck".into(),"[\"mine\"]".into(),999,1));Ok(())}).await?;
    let fresh = crate::library::open(temp.path().join("fresh.sqlite")).await?;
    export(&source, &path, false, true).await?;
    let package = archive::open(&path)?;
    assert_eq!(package.media.len(), 2);
    assert!(!package.manifest.progress);
    import(&fresh, &path, true).await?;
    fresh.read(|db|->Result<()>{assert_eq!(db.query_row("SELECT review_count,due_at,(SELECT count(*) FROM card_reviews),(SELECT count(*) FROM anki_card_homes),(SELECT new_today_count FROM anki_package_decks) FROM learning_cards WHERE id=?",[Id(CARD)],|r|Ok((r.get::<_,i32>(0)?,r.get::<_,i64>(1)?,r.get::<_,usize>(2)?,r.get::<_,usize>(3)?,r.get::<_,usize>(4)?)))?,(0,42,0,1,0));Ok(())}).await?;
    export(&source, &path, true, false).await?;
    import(&fresh, &path, true).await?;
    fresh
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row("SELECT count(*) FROM card_reviews", [], |r| r
                    .get::<_, usize>(0))?,
                1
            );
            Ok(())
        })
        .await?;
    export(&fresh, &path, true, false).await?;
    let reopened = archive::open(&path)?;
    assert_eq!(
        reopened
            .db
            .query_row("SELECT count(*) FROM anki_notes", [], |r| r
                .get::<_, usize>(0))?,
        2
    );
    Ok(())
}

#[tokio::test]
async fn portable_reimport_respects_a_move_and_explicit_readdition() -> Result<()> {
    use crate::learning::{AddDeckCards, MoveCards, sqlite};
    let temp = tempfile::tempdir()?;
    let source = crate::library::open(temp.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = temp.path().join("deck.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(temp.path().join("target.sqlite")).await?;
    import(&target, &path, true).await?;
    let (version, other_version) = target
        .write(|tx| -> Result<_> {
            tx.execute(
                "INSERT INTO decks(id,name,created_at) VALUES(?,'My study deck',0)",
                [Id(OTHER)],
            )?;
            Ok(tx.query_row(
                "SELECT version,(SELECT version FROM decks WHERE id=?2) FROM decks WHERE id=?1",
                params![Id(DECK), Id(OTHER)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .await?;
    sqlite::move_cards(
        &target,
        DECK,
        MoveCards {
            source_version: version,
            target_id: OTHER,
            target_version: other_version,
            card_ids: vec![CARD],
        },
    )
    .await
    .unwrap();
    import(&target, &path, true).await?;
    let version = target
        .read(|db| -> Result<_> {
            let (count, deck): (usize, Id) = db.query_row(
                "SELECT count(*),deck_id FROM deck_cards WHERE card_id=?",
                [Id(CARD)],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            assert_eq!((count, deck.0), (1, OTHER));
            assert_eq!(
                db.query_row(
                    "SELECT source_id FROM anki_card_homes WHERE card_id=?",
                    [Id(CARD)],
                    |r| r.get::<_, i64>(0)
                )?,
                8
            );
            Ok(
                db.query_row("SELECT version FROM decks WHERE id=?", [Id(DECK)], |r| {
                    r.get(0)
                })?,
            )
        })
        .await?;
    sqlite::add_deck_cards(
        &target,
        DECK,
        AddDeckCards {
            expected_version: version,
            card_ids: vec![CARD],
        },
    )
    .await
    .unwrap();
    import(&target, &path, true).await?;
    target
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM deck_cards WHERE card_id=?",
                    [Id(CARD)],
                    |r| r.get::<_, usize>(0)
                )?,
                2
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM removed_deck_memberships", [], |r| {
                    r.get::<_, usize>(0)
                })?,
                0
            );
            Ok(())
        })
        .await?;
    target.close().await?;
    source.close().await
}

#[tokio::test]
async fn uuid_collision_rolls_back_whole_package() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = crate::library::open(temp.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = temp.path().join("p.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(temp.path().join("target.sqlite")).await?;
    target.write(|tx|->Result<()>{tx.execute("INSERT INTO learning_cards(id,signature,payload,created_at,updated_at,due_at) VALUES(?,'other identity','{}',0,0,1)",[Id(CARD)])?;Ok(())}).await?;
    assert!(
        import(&target, &path, true)
            .await
            .unwrap_err()
            .to_string()
            .contains("different local card")
    );
    target
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row("SELECT count(*) FROM decks", [], |r| r.get::<_, usize>(0))?,
                0
            );
            Ok(())
        })
        .await?;
    Ok(())
}
#[tokio::test]
async fn existing_card_signature_merges_distinct_reviews_preserving_local_schedule() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = crate::library::open(temp.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = temp.path().join("shared.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(temp.path().join("target.sqlite")).await?;
    let local = Uuid::from_u128(5001);
    let local_session = Uuid::from_u128(5002);
    let local_request = Uuid::from_u128(5003);
    target.write(move|tx|->Result<()>{
        tx.execute(r#"INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at,review_count,tags) VALUES(?,'anki:guid:1','{"kind":"anki","prompt":"My wording"}',555,12,30,1,'["local"]')"#,[Id(local)])?;
        tx.execute("INSERT INTO review_sessions(id,card_id,card_version,expires_at) VALUES(?,?,0,0)",params![Id(local_session),Id(local)])?;
        tx.execute("INSERT INTO card_reviews VALUES(?,?,?,'good','{}',21)",params![Id(local),Id(local_request),Id(local_session)])?;
        Ok(())
    }).await?;
    for _ in 0..2 {
        import(&target, &path, true).await?;
    }
    target.read(move|db|->Result<()>{
        let row=db.query_row("SELECT due_at,review_count,tags,payload->>'$.prompt' FROM learning_cards WHERE id=?",[Id(local)],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?)))?;
        assert_eq!(row,(555,2,r#"["local"]"#.into(),"My wording".into()));
        assert_eq!(db.query_row("SELECT count(*) FROM card_reviews WHERE card_id=?",[Id(local)],|r|r.get::<_,usize>(0))?,2);
        assert_eq!(db.query_row("SELECT result->>'$.card_id' FROM card_reviews WHERE request_id=?",[Id(REQUEST)],|r|r.get::<_,String>(0))?,local.to_string());
        assert_eq!(db.query_row("SELECT count(*) FROM review_sessions WHERE card_id=?",[Id(local)],|r|r.get::<_,usize>(0))?,2);
        Ok(())
    }).await?;
    Ok(())
}

#[test]
fn rejects_changed_database_schema_and_newer_manifest() -> Result<()> {
    let file = tempfile::NamedTempFile::new()?;
    let db = Connection::open(file.path())?;
    tables::schema(&db)?;
    db.execute_batch(
        "ALTER TABLE decks RENAME TO originals;CREATE VIEW decks AS SELECT * FROM originals;",
    )?;
    assert!(tables::validate_schema(&db).is_err());
    let zip_file = tempfile::NamedTempFile::new()?;
    let mut zip = zip::ZipWriter::new(zip_file.reopen()?);
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())?;
    write!(
        zip,
        "{}",
        json!({"format":"NeonDojo deck","version":2,"deck":DECK,"progress":true})
    )?;
    zip.finish()?;
    assert!(
        archive::open(zip_file.path())
            .err()
            .unwrap()
            .to_string()
            .contains("Unsupported")
    );
    Ok(())
}

#[tokio::test]
async fn merged_note_fields_and_media_stay_studyable_after_a_portable_round_trip() -> Result<()> {
    use crate::learning::anki::{flashcards::Side, sqlite};
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir()?;
    let source = crate::library::open(temp.path().join("source.sqlite")).await?;
    source.write(|tx|->Result<()> {
        seed(tx)?;
        let model=serde_json::json!({"name":"Merged","type":0,"css":"",
            "flds":[{"ord":0,"name":"Original"},{"ord":1,"name":"Local"}],
            "tmpls":[{"ord":0,"name":"Card","qfmt":"{{Original}}","afmt":"{{type:Local}}"}]}).to_string();
        let digest=format!("{:x}",Sha256::digest(model.as_bytes()));
        tx.execute("INSERT INTO anki_merged_models VALUES(?,?)",params![digest,model])?;
        tx.execute("INSERT INTO anki_merged_cards VALUES(?,?,?,' source ',20,1,'Positions',0)",params![Id(CARD),digest,"source\x1fmy retained answer"])?;
        let old="b".repeat(64);
        let namespace="c".repeat(64);
        tx.execute("INSERT INTO anki_media VALUES(?,'local.png','image/png',?)",params![old,b"\x89PNG\r\n\x1a\nlocal".as_slice()])?;
        tx.execute("INSERT INTO anki_media_layers VALUES(?,0,?),(?,1,?)",params![namespace,SOURCE,namespace,old])?;
        tx.execute("UPDATE anki_card_faces SET package=?,front='<img src=diagram.png><img src=local.png>',back='[[type:Local]]' WHERE card_id=?",params![namespace,Id(CARD)])?;
        Ok(())
    }).await?;
    let path = temp.path().join("merged.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(temp.path().join("target.sqlite")).await?;
    import(&target, &path, true).await?;
    let face = sqlite::card_face(&target, CARD, Side::Back).await?.unwrap();
    assert_eq!(
        face.content,
        "<div class=\"typeGood\">my retained answer</div>"
    );
    assert!(
        sqlite::media(&target, face.package.clone(), "diagram.png".into())
            .await?
            .is_some()
    );
    assert!(
        sqlite::media(&target, face.package, "local.png".into())
            .await?
            .is_some()
    );
    let local = crate::library::open(temp.path().join("local.sqlite")).await?;
    local.write(|tx| seed(tx)).await?;
    import(&local, &path, true).await?;
    let local_face = sqlite::card_face(&local, CARD, Side::Back).await?.unwrap();
    assert_eq!(local_face.content, "Back");
    local
        .read(|db| -> Result<()> {
            let count: usize = db.query_row(
                "SELECT count(*) FROM anki_merged_cards WHERE card_id=?",
                [Id(CARD)],
                |r| r.get(0),
            )?;
            assert_eq!(count, 0);
            Ok(())
        })
        .await?;
    local.close().await?;
    source.close().await?;
    target.close().await
}

#[tokio::test]
async fn portable_import_checks_destination_capacity_and_rolls_back() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = crate::library::open(dir.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = dir.path().join("capacity.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(dir.path().join("target.sqlite")).await?;
    target.write(|tx| -> Result<()> {
        tx.execute("INSERT INTO decks(id,name,created_at) VALUES(?,'Local deck',0)", [Id(DECK)])?;
        tx.execute_batch(
            r#"WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<999)
               INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at)
               SELECT unhex(printf('%032x',n+1000)),printf('anki:local:%d',n),'{"kind":"anki","prompt":"Local"}',0,0,0 FROM seq;"#,
        )?;
        tx.execute("INSERT INTO deck_cards SELECT ?,id FROM learning_cards", [Id(DECK)])?;
        Ok(())
    }).await?;
    let err = import(&target, &path, true).await.unwrap_err();
    assert!(err.to_string().contains("Deck exceeds 1000 cards"));
    target
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row("SELECT count(*) FROM deck_cards", [], |r| r
                    .get::<_, i64>(0))?,
                999
            );
            for table in [
                "anki_card_faces",
                "anki_source_packages",
                "card_reviews",
                "anki_media",
            ] {
                assert_eq!(
                    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))?,
                    0
                );
            }
            Ok(())
        })
        .await?;
    target.close().await?;
    source.close().await
}

#[tokio::test]
async fn portable_sources_and_media_are_isolated_from_original_packages() -> Result<()> {
    use crate::learning::anki::{flashcards::Side, sqlite};
    let dir = tempfile::tempdir()?;
    let source = crate::library::open(dir.path().join("source.sqlite")).await?;
    source.write(|tx| seed(tx)).await?;
    let path = dir.path().join("snapshot.ndeck");
    export(&source, &path, true, false).await?;
    let target = crate::library::open(dir.path().join("target.sqlite")).await?;
    import(&target, &path, true).await?;
    import(&target, &path, true).await?;
    let face = sqlite::card_face(&target, CARD, Side::Front)
        .await?
        .unwrap();
    target
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM anki_source_packages WHERE package=?",
                    [SOURCE],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM anki_media WHERE package=?",
                    [SOURCE],
                    |r| r.get::<_, i64>(0)
                )?,
                0
            );
            assert_eq!(
                db.query_row("SELECT count(*) FROM anki_media", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            Ok(())
        })
        .await?;
    assert!(
        sqlite::media(&target, face.package, "diagram.png".into())
            .await?
            .is_some()
    );

    let copied = dir.path().join("copied.ndeck");
    export(&target, &copied, true, false).await?;
    let recipient = crate::library::open(dir.path().join("recipient.sqlite")).await?;
    import(&recipient, &copied, true).await?;
    let face = sqlite::card_face(&recipient, CARD, Side::Front)
        .await?
        .unwrap();
    assert!(
        sqlite::media(&recipient, face.package, "diagram.png".into())
            .await?
            .is_some()
    );
    recipient.close().await?;
    target.close().await?;
    source.close().await
}
