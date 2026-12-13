use super::super::{
    flashcards::PackageCard, native_package::SourceCard, source_model::SourceModel,
};
use super::*;
use crate::library::query_tests::benchmark;
use anyhow::Result;
use rusqlite::{
    StatementStatus,
    trace::{TraceEvent, TraceEventCodes},
};
use std::{cell::Cell, sync::Mutex, time::Instant};

// Each library has its own writer thread. Measure only work done on that thread.
thread_local! {
    pub(super) static RENDERS: Cell<usize> = const { Cell::new(0) };
    static RUNS: Cell<i32> = const { Cell::new(0) };
}

fn trace(event: TraceEvent<'_>) {
    if let TraceEvent::Profile(stmt, _) = event
        && stmt.sql().starts_with("INSERT INTO learning_cards ")
    {
        RUNS.set(stmt.get_status(StatementStatus::Run));
    }
}

fn fixture(count: usize, revision: &str, question: &str) -> Result<(RenderedPackage, SourceModel)> {
    let source = rusqlite::Connection::open_in_memory()?;
    source.execute_batch(
        r#"CREATE TABLE col(ver,models,tags);
           INSERT INTO col VALUES(11,'{"10":{"id":10,"name":"Vocabulary","type":0,"mod":1,
             "css":".card{}","flds":[{"ord":0,"name":"Word"},{"ord":1,"name":"Answer"}],
             "tmpls":[{"ord":0,"name":"One","qfmt":"<b>{{Word}}</b>","afmt":"{{FrontSide}} / {{Answer}}"}]}}','{}');
           CREATE TABLE notes(id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds);"#,
    )?;
    let mut cards = Vec::new();
    for i in 1..=count {
        let guid = format!("word-{i}");
        source
            .prepare_cached("INSERT INTO notes VALUES(?1,?2,10,1,-1,42,0,'','',' source ',?3)")?
            .execute(params![i, guid, format!("{question} {i}\x1fanswer")])?;
        cards.push(PackageCard::Source(SourceCard {
            guid,
            number: 1,
            deck: "Words".into(),
            source_id: i as i64,
            new_position: None,
            flags: 0,
            home_id: 1,
        }));
    }
    let package = RenderedPackage {
        package: revision.into(),
        decks: vec![("Words".into(), count)],
        seen: BTreeMap::from([("Words".into(), count)]),
        media: vec![],
        cards,
    };
    Ok((package, SourceModel::from_db(&source)?))
}

#[tokio::test]
async fn phase4_anki_renders_before_writing_and_reuses_statements() -> Result<()> {
    let count = if benchmark() { 1000 } else { 5 };
    let mut totals = Vec::new();
    let mut writes = Vec::new();
    let mut work = (0, 0);
    for run in 0..if benchmark() { 9 } else { 1 } {
        let dir = tempfile::tempdir()?;
        let store = crate::library::open(dir.path().join("cards.sqlite")).await?;
        let (package, source) = fixture(count, "first", "word")?;
        if run == 0 {
            store
                .write(|tx| {
                    tx.trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(trace));
                    anyhow::Ok(())
                })
                .await?;
        }
        let output = tempfile::NamedTempFile::new()?;
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(Mutex::new(output.reopen()?))
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        let start = Instant::now();
        let report = save_rendered_package(&store, package, Some(source)).await?;
        let elapsed = start.elapsed();
        drop(guard);
        assert_eq!(report.counts.cards, count);
        assert_eq!(report.counts.notes, count);
        if run == 0 {
            work = store
                .write(|tx| {
                    tx.trace_v2(TraceEventCodes::empty(), None);
                    anyhow::Ok((RENDERS.take(), RUNS.take()))
                })
                .await?;
            let first = store
                .read(|db| -> Result<String> {
                    Ok(db.query_row(
                        "SELECT f.back FROM anki_card_faces f JOIN learning_cards c
                    ON f.card_id=c.id WHERE c.signature='anki:word-1:1'",
                        [],
                        |r| r.get(0),
                    )?)
                })
                .await?;
            assert_eq!(first, "<b>word 1</b> / answer");
        } else if run > 1 {
            let log = std::fs::read_to_string(output.path())?;
            let transaction = log
                .lines()
                .find(|line| line.contains("Background"))
                .and_then(|line| {
                    line.split_whitespace()
                        .find_map(|s| s.strip_prefix("transaction_us="))
                })
                .context("missing import timing")?
                .parse::<u64>()?;
            writes.push(std::time::Duration::from_micros(transaction));
            totals.push(elapsed);
        }
        store.close().await?;
    }
    if benchmark() {
        writes.sort();
        totals.sort();
        println!(
            "Anki {count} notes: median writer {:?}, total {:?}, writer renders / statement runs {work:?}",
            writes[3], totals[3]
        );
    }
    assert_eq!(work, (0, count as i32));
    Ok(())
}

#[tokio::test]
async fn phase4_anki_persisted_revision_wins_over_different_input() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("cards.sqlite")).await?;
    for text in ["original", "changed"] {
        let (package, source) = fixture(1, "same", text)?;
        save_rendered_package(&store, package, Some(source)).await?;
    }
    let face = store
        .read(|db| -> Result<String> {
            Ok(db.query_row("SELECT front FROM anki_card_faces", [], |r| r.get(0))?)
        })
        .await?;
    assert_eq!(face, "<b>original 1</b>");
    store.close().await
}

#[tokio::test]
async fn phase4_anki_only_selected_render_errors_abort_the_package() -> Result<()> {
    use crate::learning::AnkiReimportPolicy::KeepMine;
    let dir = tempfile::tempdir()?;
    let store = crate::library::open(dir.path().join("cards.sqlite")).await?;
    let (package, source) = fixture(1, "original", "local")?;
    save_rendered_package(&store, package, Some(source)).await?;

    // An unsupported incoming face must not break Keep Mine.
    let (package, source) = fixture(1, "kept", "[anki:tts")?;
    save_rendered_package_with_policy(&store, package, Some(source), KeepMine).await?;

    // The second new card fails after the first has been written. The
    // transaction must also roll back its package source and media.
    let (mut package, mut source) = fixture(2, "rejected", "valid")?;
    package
        .media
        .push(("clip.mp3".into(), "audio/mpeg", vec![1]));
    for (i, card) in package.cards.iter_mut().enumerate() {
        let PackageCard::Source(card) = card else {
            unreachable!()
        };
        card.guid = format!("new-{i}");
        source.notes[i].guid = card.guid.clone();
    }
    source.notes[1].fields = "[anki:tts".into();
    let error = save_rendered_package(&store, package, Some(source))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("text-to-speech"));
    store
        .read(|db| -> Result<()> {
            let counts: (usize, usize, usize, String) = db.query_row(
                "SELECT (SELECT count(*) FROM anki_source_packages),
                    (SELECT count(*) FROM learning_cards),
                    (SELECT count(*) FROM anki_media), front FROM anki_card_faces",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            assert_eq!(counts, (2, 1, 0, "<b>local 1</b>".to_owned()));
            Ok(())
        })
        .await?;
    store.close().await
}
