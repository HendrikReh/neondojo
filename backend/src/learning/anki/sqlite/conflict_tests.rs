use super::super::{
    flashcards::{PackageCard, Side},
    native_package::SourceCard,
    source_model::SourceModel,
};
use super::*;
use crate::learning::AnkiReimportPolicy::{self, *};
use anyhow::Result;
use serde_json::{Value, json};

fn definition(
    modified: i64,
    fields: &[(&str, Option<i64>)],
    templates: &[(&str, Option<i64>, &str)],
) -> Value {
    json!({"id":10,"name":"My type","type":0,"mod":modified,"css":".card{}",
        "flds":fields.iter().enumerate().map(|(i,(n,id))|json!({"ord":i,"name":n,"id":id})).collect::<Vec<_>>(),
        "tmpls":templates.iter().enumerate().map(|(i,(n,id,q))|json!({"ord":i,"name":n,"id":id,"qfmt":q,"afmt":"{{FrontSide}}"})).collect::<Vec<_>>()})
}

async fn import(
    store: &Store,
    revision: &str,
    policy: AnkiReimportPolicy,
    model: Value,
    time: i64,
    fields: &[&str],
) -> Result<()> {
    let source = rusqlite::Connection::open_in_memory()?;
    source.execute_batch(
        "CREATE TABLE col(ver,models,tags);
        CREATE TABLE notes(id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds);",
    )?;
    source.execute(
        "INSERT INTO col VALUES(11,?,'{}')",
        [json!({"10":model}).to_string()],
    )?;
    source.execute(
        "INSERT INTO notes VALUES(1,'needle',10,?,-1,42,0,'','',' source ',?)",
        params![time, fields.join("\x1f")],
    )?;
    let count = model["tmpls"].as_array().unwrap().len();
    let pack = RenderedPackage {
        package: revision.to_owned(),
        decks: vec![("Words".into(), count)],
        seen: BTreeMap::from([("Words".into(), count)]),
        media: vec![],
        cards: (0..count)
            .map(|i| {
                PackageCard::Source(SourceCard {
                    guid: "needle".into(),
                    number: (i + 1) as i32,
                    deck: "Words".into(),
                    source_id: i as i64 + 1,
                    new_position: None,
                    flags: 0,
                    home_id: 1,
                })
            })
            .collect(),
    };
    save_rendered_package_with_policy(store, pack, Some(SourceModel::from_db(&source)?), policy)
        .await?;
    Ok(())
}

async fn faces(store: &Store) -> Result<Vec<(Uuid, String, i64)>> {
    store.read(|db| {
        let mut stmt=db.prepare("SELECT c.id,f.front,c.review_count FROM learning_cards c JOIN anki_card_faces f ON c.id=f.card_id ORDER BY c.signature")?;
        Ok(stmt.query_map([],|r|Ok((r.get::<_,Id>(0)?.0,r.get(1)?,r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?)
    }).await
}

#[tokio::test]
async fn timestamps_and_keep_mine_preserve_content_and_reviews() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("notes.sqlite")).await?;
    let model = definition(
        12,
        &[("Question", Some(101))],
        &[("Card", Some(23), "{{Question}}")],
    );
    import(&store, "first", Update, model.clone(), 10, &["Old"]).await?;
    let id = faces(&store).await?[0].0;
    store
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE learning_cards SET review_count=4,tags='[\"mine\"]' WHERE id=?",
                [Id(id)],
            )?;
            Ok(())
        })
        .await?;
    for (revision, mode, time, field, expected) in [
        ("updated", Update, 20, "New", "New"),
        ("first", Update, 10, "Old", "New"),
        ("tie", Update, 20, "Tie", "New"),
        ("mine", KeepMine, 30, "Ignore", "New"),
        ("updated", MergeNoteTypes, 20, "New", "New"),
    ] {
        import(&store, revision, mode, model.clone(), time, &[field]).await?;
        assert_eq!(faces(&store).await?, [(id, expected.into(), 4)]);
    }
    store
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row("SELECT tags FROM learning_cards", [], |r| r
                    .get::<_, String>(0))?,
                "[\"mine\"]"
            );
            assert_eq!(
                db.query_row(
                    "SELECT fields FROM anki_notes WHERE package='mine'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "Ignore"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn merges_preserve_field_values_and_card_ids_after_renames_and_reordering() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("notes.sqlite")).await?;
    let old = definition(
        10,
        &[("Front", Some(1)), ("Keeper", None)],
        &[
            ("Original", Some(20), "{{Front}}"),
            ("Extra", None, "{{Front}} {{type:Keeper}}"),
        ],
    );
    let new = definition(
        30,
        &[("Answer", Some(2)), ("Prompt", Some(1))],
        &[
            ("Added", Some(30), "{{Answer}}"),
            ("Renamed", Some(20), "{{Prompt}}/{{Answer}}"),
        ],
    );
    import(
        &store,
        "old",
        Update,
        old.clone(),
        10,
        &["before", "personal"],
    )
    .await?;
    let before = faces(&store).await?;
    let id = before[0].0;
    store
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE learning_cards SET review_count=2 WHERE id=?",
                [Id(id)],
            )?;
            Ok(())
        })
        .await?;
    for (revision, model, time, fields) in [
        ("new", new.clone(), 31, ["a", "after"]),
        ("new", new.clone(), 31, ["a", "after"]),
        ("old", old.clone(), 10, ["before", "personal"]),
        ("new", new, 31, ["a", "after"]),
    ] {
        import(&store, revision, MergeNoteTypes, model, time, &fields).await?;
        let current = faces(&store).await?;
        assert_eq!(current.len(), 3);
        assert_eq!(current[0], (before[0].0, "after/a".into(), 2));
        assert_eq!(current[1], (before[1].0, "after [[type:Keeper]]".into(), 0));
        assert_eq!(current[2].1, "a");
        let back = card_face(&store, before[1].0, Side::Back).await?.unwrap();
        assert_eq!(back.content, "after <div class=\"typeGood\">personal</div>");
    }
    store
        .read(|db| -> Result<()> {
            assert_eq!(
                db.query_row(
                    "SELECT fields FROM anki_notes WHERE package='old'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "before\x1fpersonal"
            );
            assert_eq!(
                db.query_row(
                    "SELECT fields FROM anki_notes WHERE package='new'",
                    [],
                    |r| r.get::<_, String>(0)
                )?,
                "a\x1fafter"
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn incompatible_cloze_and_regular_note_types_follow_the_selected_policy() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("notes.sqlite")).await?;
    let regular = definition(11, &[("Front", None)], &[("Regular", None, "{{Front}}")]);
    let mut cloze = definition(30, &[("Text", None)], &[("Cloze", None, "{{cloze:Text}}")]);
    cloze["type"] = 1.into();
    import(&store, "basic", Update, regular, 10, &["original"]).await?;
    let before = faces(&store).await?;
    for policy in [Update, KeepMine] {
        import(
            &store,
            "cloze",
            policy,
            cloze.clone(),
            30,
            &["{{c1::missing}}"],
        )
        .await?;
        assert_eq!(faces(&store).await?, before);
    }
    let error = import(
        &store,
        "cloze",
        MergeNoteTypes,
        cloze,
        30,
        &["{{c1::missing}}"],
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("Cannot merge a cloze"));
    assert_eq!(faces(&store).await?, before);
    store.close().await
}

#[tokio::test]
async fn source_updates_use_the_effective_merged_tag_baseline() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("notes.sqlite")).await?;
    let model = definition(
        12,
        &[("Question", Some(101))],
        &[("Card", Some(23), "{{Question}}")],
    );
    import(&store, "first", Update, model.clone(), 10, &["Old"]).await?;
    store.write(|tx| -> Result<()> {
        let model: String = tx.query_row("SELECT definition FROM anki_note_types", [], |r| r.get(0))?;
        tx.execute("INSERT INTO anki_merged_models VALUES('prior',?)", [model])?;
        tx.execute("INSERT INTO anki_merged_cards SELECT id,'prior','Old',' effective removed ',10,1,'Words',0 FROM learning_cards", [])?;
        tx.execute(r#"UPDATE learning_cards SET tags='["effective","local"]'"#, [])?;
        Ok(())
    }).await?;
    import(&store, "next", Update, model, 20, &["New"]).await?;
    store
        .read(|db| -> Result<()> {
            let tags: String = db.query_row("SELECT tags FROM learning_cards", [], |r| r.get(0))?;
            assert_eq!(
                serde_json::from_str::<Vec<String>>(&tags)?,
                ["local", "source"]
            );
            Ok(())
        })
        .await?;
    store.close().await
}

#[tokio::test]
async fn original_archive_refreshes_a_portable_snapshot_and_keeps_card_identity() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("notes.sqlite")).await?;
    let original = "a".repeat(64);
    let portable = format!("ndeck-{}-{original}", "b".repeat(64));
    let local_model = definition(
        30,
        &[("Prompt", None)],
        &[("Local version", Some(101), "{{Prompt}}")],
    );
    let original_model = definition(
        10,
        &[("Question", None)],
        &[("Original", Some(101), "{{Question}}")],
    );
    import(
        &store,
        &portable,
        Update,
        local_model,
        30,
        &["Portable wording"],
    )
    .await?;
    let id = faces(&store).await?[0].0;
    store
        .write(move |tx| -> Result<()> {
            tx.execute(
                "UPDATE learning_cards SET review_count=4 WHERE id=?",
                [Id(id)],
            )?;
            Ok(())
        })
        .await?;
    import(
        &store,
        &original,
        KeepMine,
        original_model.clone(),
        10,
        &["Original wording"],
    )
    .await?;
    assert_eq!(faces(&store).await?, [(id, "Portable wording".into(), 4)]);
    import(
        &store,
        &original,
        Update,
        original_model,
        10,
        &["Original wording"],
    )
    .await?;
    assert_eq!(faces(&store).await?, [(id, "Original wording".into(), 4)]);
    store.close().await
}
