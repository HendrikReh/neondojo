use super::open_library;
use anyhow::{Context, Result};
use neondojo::learning::{AddDeckCards, Rating, ReviewCard};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{fs::File, io::Write, path::Path};
use uuid::Uuid;
use zip::{ZipWriter, write::SimpleFileOptions};

struct Card {
    id: i64,
    template: i32,
    kind: i32,
    queue: i32,
    due: i64,
    left: i32,
}

impl Card {
    fn new(id: i64, due: i64) -> Self {
        Self {
            id,
            template: 0,
            kind: 0,
            queue: 0,
            due,
            left: 0,
        }
    }
}

// A schema-11 package travels through the same importer as an Anki export.
fn package(path: &Path, preset: Value, retention: Option<f32>, cards: &[Card]) -> Result<()> {
    let sqlite = path.with_extension("sqlite");
    let db = Connection::open(&sqlite)?;
    db.execute_batch(
        "CREATE TABLE col(ver,crt,conf,models,tags,decks,dconf);
         CREATE TABLE notes(id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds);
         CREATE TABLE cards(id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data);
         CREATE TABLE revlog(id,cid,usn,ease,ivl,lastIvl,factor,time,type);",
    )?;
    let models = json!({"10":{"id":10,"name":"Basic","type":0,"mod":1,"css":"",
        "flds":[{"ord":0,"name":"Front","id":1}],
        "tmpls":[{"ord":0,"name":"Card","id":2,"qfmt":"{{Front}}","afmt":"{{FrontSide}}"},
                  {"ord":1,"name":"Alternate","id":3,"qfmt":"{{Front}} (alternate)","afmt":"{{FrontSide}}"}]}});
    let deck = json!({"1":{"name":"Study","conf":1,"desiredRetention":retention}});
    db.execute(
        "INSERT INTO col VALUES(11,1700000000,'{}',?,'{}',?,?)",
        [
            models.to_string(),
            deck.to_string(),
            json!({"1":preset}).to_string(),
        ],
    )?;
    for Card {
        id,
        template,
        kind,
        queue,
        due,
        left,
    } in cards
    {
        db.execute(
            "INSERT INTO notes VALUES(?, ?,10,1,0,0,0,'','','',?)",
            params![id, format!("note-{id}"), format!("Card {id}")],
        )?;
        db.execute(
            "INSERT INTO cards VALUES(?1,?1,1,?2,1,0,?3,?4,?5,10,iif(?3=2,2500,0),iif(?3=0,0,2),0,?6,0,0,0,'')",
            params![id, template, kind, queue, due, left],
        )?;
    }
    drop(db);
    let mut zip = ZipWriter::new(File::create(path)?);
    zip.start_file("collection.anki2", SimpleFileOptions::default())?;
    std::io::copy(&mut File::open(sqlite)?, &mut zip)?;
    zip.start_file("media", SimpleFileOptions::default())?;
    zip.write_all(b"{}")?;
    zip.finish()?;
    Ok(())
}

#[tokio::test]
async fn anki_reimport_uses_preset_ease_for_cards_with_legacy_local_reviews() -> Result<()> {
    let (dir, library, facade) = open_library().await;
    let path = dir.path().join("study.apkg");
    let preset = json!({"name":"Study","new":{"initialFactor":2700}});
    package(&path, preset, None, &[Card::new(10, 1)])?;
    facade.import_anki_package_from_path(&path).await?;
    let deck = facade.list_decks().await?[0].id;

    // An older library could grade a card using native FSRS before the
    // importer assigned its Anki home. Replay that state through reimport.
    library
        .store()
        .write(|tx| -> Result<()> {
            tx.execute("DELETE FROM anki_card_homes", [])?;
            Ok(())
        })
        .await?;
    let card = facade
        .next_fsrs_card(deck)
        .await?
        .card
        .context("new card")?;
    let reveal = facade.reveal_fsrs_card(card.id, card.version).await?;
    let (native, _) = facade
        .grade_with_undo(
            card.id,
            ReviewCard {
                session_id: reveal.session_id,
                request_id: Uuid::new_v4(),
                rating: Rating::Easy,
            },
        )
        .await?;
    facade.import_anki_package_from_path(&path).await?;
    let reveal = facade.reveal_fsrs_card(card.id, native.version).await?;
    let (grade, _) = facade
        .grade_with_undo(
            card.id,
            ReviewCard {
                session_id: reveal.session_id,
                request_id: Uuid::new_v4(),
                rating: Rating::Good,
            },
        )
        .await?;
    assert_eq!(grade.review_count, 2);
    let ease = library
        .store()
        .read(|db| -> Result<f32> {
            Ok(
                db.query_row("SELECT ease FROM anki_local_card_schedules", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .await?;
    assert_eq!(ease, 2.7);
    Ok(())
}

#[tokio::test]
async fn anki_due_reviews_reserve_new_card_budget_in_shared_deck_and_overview() -> Result<()> {
    let (dir, library, facade) = open_library().await;
    let path = dir.path().join("study.apkg");
    package(
        &path,
        json!({"name":"Study","new":{"perDay":4},"rev":{"perDay":2}}),
        None,
        &[
            Card::new(10, 1),
            Card::new(11, 2),
            Card::new(12, 3),
            Card {
                kind: 2,
                queue: 2,
                ..Card::new(13, 10)
            },
        ],
    )?;
    facade
        .import_anki_package_with_progress(&path, true)
        .await?;
    let home = facade.list_decks().await?[0].id;
    let queue = facade.next_fsrs_card(home).await?;
    assert_eq!(
        (
            queue.counts.due,
            queue.counts.new,
            queue.counts.new_available
        ),
        (1, 3, 1)
    );
    let review = queue.card.context("due review")?;
    assert_eq!(review.review_count, 2);

    let new_cards = library
        .store()
        .read(|db| -> Result<Vec<Uuid>> {
            let mut stmt =
                db.prepare("SELECT id FROM study_card_availability WHERE study_is_new")?;
            Ok(stmt
                .query_map([], |r| Ok(Uuid::from_bytes(r.get(0)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await?;
    let shared = facade.create_deck("Shared new cards".to_owned()).await?;
    facade
        .add_deck_cards(
            shared.id,
            AddDeckCards {
                expected_version: shared.version,
                card_ids: new_cards,
            },
        )
        .await?;
    let queue = facade.next_fsrs_card(shared.id).await?;
    assert_eq!(
        (
            queue.counts.due,
            queue.counts.new,
            queue.counts.new_available
        ),
        (0, 3, 1)
    );
    let overview = facade.study_overview().await?;
    assert_eq!(
        (
            overview.review_due_count,
            overview.new_count,
            overview.new_available_today
        ),
        (1, 3, 1)
    );
    Ok(())
}

#[tokio::test]
async fn malformed_anki_schedule_metadata_keeps_cards_reviewable() -> Result<()> {
    for (kind, queue, left, retention) in [(2, 2, 0, Some(1.0)), (99, 2, 0, None), (1, 1, -3, None)]
    {
        let (dir, library, facade) = open_library().await;
        let path = dir.path().join("study.apkg");
        let due = if queue == 1 { 1_700_000_000 } else { 10 };
        package(
            &path,
            json!({"name":"Study"}),
            retention,
            &[Card {
                kind,
                queue,
                left,
                ..Card::new(10, due)
            }],
        )?;
        facade
            .import_anki_package_with_progress(&path, true)
            .await?;
        let deck = facade.list_decks().await?[0].id;
        let card = facade
            .next_fsrs_card(deck)
            .await?
            .card
            .context("due card")?;
        let reveal = facade
            .reveal_fsrs_card(card.id, card.version)
            .await
            .with_context(|| {
                format!("reveal with source type {kind}, left {left}, retention {retention:?}")
            })?;
        let (grade, _) = facade
            .grade_with_undo(
                card.id,
                ReviewCard {
                    session_id: reveal.session_id,
                    request_id: Uuid::new_v4(),
                    rating: Rating::Good,
                },
            )
            .await?;
        assert_eq!(grade.interval_seconds, reveal.intervals.good);
        assert!(grade.interval_seconds > 0);
        let raw = library
            .store()
            .read(|db| -> Result<(i32, i32, Option<f32>)> {
                Ok(db.query_row(
                    "SELECT s.type,s.left,d.desired_retention FROM anki_card_schedules s
                JOIN anki_package_decks d ON (d.package,d.source_id)=(s.package,s.did)",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?)
            })
            .await?;
        assert_eq!(raw, (kind, left, retention));
    }
    Ok(())
}

#[tokio::test]
async fn anki_new_cards_use_preset_gather_and_display_order() -> Result<()> {
    for with_progress in [false, true] {
        let (dir, library, facade) = open_library().await;
        let path = dir.path().join("study.apkg");
        // Source card ID, new position, and template order disagree.
        package(
            &path,
            json!({"name":"Study"}),
            None,
            &[
                Card::new(10, 2),
                Card {
                    template: 1,
                    ..Card::new(11, 1)
                },
            ],
        )?;
        facade
            .import_anki_package_with_progress(&path, with_progress)
            .await?;
        let deck = facade.list_decks().await?[0].id;
        for (gather, sort, limit, first_source_id) in [
            (0, 1, 2, 11), // Deck gather, then keep gathered order.
            (0, 0, 2, 10), // Template sort applies to both available cards.
            (0, 0, 1, 11), // Template sort cannot reorder cards outside the daily limit.
            (2, 0, 1, 10), // Highest-position gather reverses the selection.
        ] {
            library
                .store()
                .write(move |tx| -> Result<()> {
                    tx.execute(
                        "UPDATE anki_deck_presets SET settings=json_set(settings,
                         '$.newGatherPriority',?1,'$.newSortOrder',?2,'$.new.perDay',?3)",
                        params![gather, sort, limit],
                    )?;
                    Ok(())
                })
                .await?;
            let first = facade.next_fsrs_card(deck).await?;
            assert_eq!(first.counts.new_available, limit);
            let id = first.card.context("first new card")?.id;
            let source = library
                .store()
                .read(move |db| -> Result<i64> {
                    Ok(db.query_row(
                        "SELECT source_card_id FROM anki_card_homes WHERE card_id=?",
                        [id.as_bytes()],
                        |r| r.get(0),
                    )?)
                })
                .await?;
            assert_eq!(
                source, first_source_id,
                "progress={with_progress}, gather={gather}, sort={sort}, limit={limit}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn preview_selection_and_count_are_schedule_neutral() -> Result<()> {
    use neondojo::learning::{AnkiReimportPolicy, CardQuery, StudyHold};
    let (dir, _library, facade) = open_library().await;
    let path = dir.path().join("preview.apkg");
    let mut suspended = Card::new(12, 3);
    suspended.queue = -1;
    package(
        &path,
        json!({"name":"Study"}),
        None,
        &[Card::new(10, 1), Card::new(11, 2), suspended],
    )?;
    let preview = facade.preview_anki_package(&path, true).await?;
    assert_eq!(
        (preview.cards, preview.matches, preview.media_files),
        (3, 0, 0)
    );
    assert!(facade.list_decks().await?.is_empty());
    drop(preview);
    let preview = facade.preview_anki_package(&path, true).await?;
    facade
        .import_anki_preview(preview, AnkiReimportPolicy::Update)
        .await?;
    let preview = facade.preview_anki_package(&path, true).await?;
    assert_eq!(preview.matches, 3);
    drop(preview);
    let query = CardQuery {
        limit: Some(1),
        page: Some(1),
        ..Default::default()
    };
    let window = facade.card_window(query.clone(), None).await?;
    assert_eq!((window.items.len(), window.total), (1, 2));
    assert_eq!(facade.count_cards(query).await?, 3);
    let page = facade.card_window(CardQuery::default(), None).await?;
    assert_eq!(
        page.items
            .iter()
            .filter(|c| matches!(c.browse.hold, Some(StudyHold::Suspended)))
            .count(),
        1
    );
    let deck = facade.list_decks().await?[0].id;
    let first = facade.next_fsrs_card(deck).await?;
    assert!(first.home.is_some());
    let first_id = first.card.context("scheduled question")?.id;
    let target = page
        .items
        .iter()
        .find(|c| c.card.id != first_id && c.browse.hold.is_none())
        .context("another card")?
        .card
        .id;
    let round = facade.practice_cards(vec![target, first_id]).await?;
    assert_eq!(round.card.context("target")?.id, target);
    assert_eq!(round.total, 2);
    assert!(facade.practice_cards(vec![target, target]).await.is_err());
    assert_eq!(
        facade
            .next_fsrs_card(deck)
            .await?
            .card
            .context("unchanged queue")?
            .id,
        first_id
    );
    assert_eq!(facade.study_overview().await?.reviews_today, 0);
    Ok(())
}

#[tokio::test]
async fn undo_is_single_use_and_rejects_reserved_exports() -> Result<()> {
    let (dir, library, facade) = open_library().await;
    let path = dir.path().join("undo.apkg");
    package(&path, json!({"name":"Study"}), None, &[Card::new(10, 1)])?;
    facade.import_anki_package_from_path(&path).await?;
    let deck = facade.list_decks().await?[0].id;
    library
        .store()
        .write(|tx| -> Result<()> {
            tx.execute("DELETE FROM anki_card_homes", [])?;
            Ok(())
        })
        .await?;
    let card = facade
        .next_fsrs_card(deck)
        .await?
        .card
        .context("question")?;
    let reveal = facade.reveal_fsrs_card(card.id, card.version).await?;
    let request_id = Uuid::new_v4();
    let grade = || ReviewCard {
        session_id: reveal.session_id,
        request_id,
        rating: Rating::Good,
    };
    let (result, receipt) = facade.grade_with_undo(card.id, grade()).await?;
    assert!(facade.grade_with_undo(card.id, grade()).await?.1.is_none());
    let stats = facade.study_overview().await?;
    assert_eq!((stats.reviews_today, stats.activity.checked_7d), (1, 0));
    facade.undo_rating(receipt.context("undo")?).await?;
    assert!(facade.grade_with_undo(card.id, grade()).await.is_err());
    let restored = facade
        .next_fsrs_card(deck)
        .await?
        .card
        .context("restored question")?;
    assert!(restored.version > result.version);
    assert_eq!(restored.due_at, card.due_at);
    assert_eq!(facade.study_overview().await?.reviews_today, 0);
    let reveal = facade
        .reveal_fsrs_card(restored.id, restored.version)
        .await?;
    let (_, receipt) = facade
        .grade_with_undo(
            restored.id,
            ReviewCard {
                session_id: reveal.session_id,
                request_id: Uuid::new_v4(),
                rating: Rating::Again,
            },
        )
        .await?;
    library
        .store()
        .write(|tx| -> Result<()> {
            tx.execute(
                "INSERT INTO anki_review_exports SELECT card_id,request_id,12345 FROM card_reviews",
                [],
            )?;
            Ok(())
        })
        .await?;
    assert!(
        facade
            .undo_rating(receipt.context("second grade")?)
            .await
            .is_err()
    );
    assert_eq!(facade.study_overview().await?.reviews_today, 1);
    Ok(())
}
