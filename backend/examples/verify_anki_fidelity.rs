//! Compare a package imported through the desktop facade with a developer-side
//! Anki reference snapshot. Each run owns a fresh, disposable main-app library.
#[path = "anki_fidelity/review.rs"]
mod review;
#[path = "anki_fidelity/xg2anki.rs"]
mod xg2anki;

use anyhow::{Context, Result, ensure};
use neondojo::{
    learning::{Side, visit_package_notes},
    runtime::{CoreConfig, CoreRuntime},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::{path::Path, process::Command};

#[derive(Deserialize)]
struct Reference {
    notes: BTreeMap<i64, ReferenceNote>,
}

#[derive(Deserialize)]
struct ReferenceNote {
    guid: String,
    model: i64,
    modified: i64,
    tags: Vec<String>,
    fields: Vec<String>,
}

fn compare_notes(package: &Path, reference: &Path) -> Result<()> {
    let Reference { mut notes } = serde_json::from_reader(std::fs::File::open(reference)?)?;
    let count = notes.len();
    visit_package_notes(package, |note| {
        let expected = notes
            .remove(&note.id)
            .with_context(|| format!("unexpected note {}", note.id))?;
        let mut tags: Vec<_> = note.tags.split_ascii_whitespace().collect();
        tags.sort_unstable();
        ensure!(
            note.guid == expected.guid
                && note.model == expected.model
                && note.modified == expected.modified
                && tags == expected.tags,
            "metadata differs on note {}",
            note.id
        );
        let mut fields = note.fields.split('\x1f');
        for (index, digest) in expected.fields.iter().enumerate() {
            let field = fields
                .next()
                .with_context(|| format!("missing field {index} on note {}", note.id))?;
            ensure!(
                &format!("{:x}", Sha256::digest(field.as_bytes())) == digest,
                "field {index} differs on note {}",
                note.id
            );
        }
        ensure!(fields.next().is_none(), "extra fields on note {}", note.id);
        Ok(())
    })?;
    ensure!(notes.is_empty(), "{} reference notes missing", notes.len());
    println!("Matched {count} source notes and their fields");
    Ok(())
}

#[derive(Deserialize)]
struct RenderReference {
    faces: BTreeMap<String, FaceDigests>,
    reviewer: BTreeMap<String, FaceDigests>,
    media: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct FaceDigests {
    front: String,
    back: String,
    css: Option<String>,
    front_audio: Option<Vec<Sound>>,
    back_audio: Option<Vec<Sound>>,
}

#[derive(Deserialize)]
struct Sound {
    filename: String,
}

async fn compare_rendering(
    runtime: &CoreRuntime,
    library: &Path,
    reference: &Path,
    playback: bool,
) -> Result<()> {
    let mut expected: RenderReference = serde_json::from_reader(std::fs::File::open(reference)?)?;
    let db =
        rusqlite::Connection::open_with_flags(library, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = db.prepare(
        "SELECT c.id,c.signature,f.front,f.back,f.css FROM learning_cards c
                               JOIN anki_card_faces f ON c.id=f.card_id ORDER BY c.signature",
    )?;
    let mut rows = stmt.query([])?;
    let mut pages = Vec::new();
    let mut media = BTreeMap::new();
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let id = uuid::Uuid::from_slice(row.get_ref(0)?.as_blob()?)?;
        let key = row.get_ref(1)?.as_str()?;
        let raw = expected
            .faces
            .remove(key)
            .with_context(|| format!("unexpected card {key}"))?;
        let display = expected
            .reviewer
            .remove(key)
            .with_context(|| format!("missing reviewer reference {key}"))?;
        let digest = |text: &str| format!("{:x}", Sha256::digest(text.as_bytes()));
        let question: Vec<_> = raw
            .front_audio
            .context("missing front_audio")?
            .into_iter()
            .map(|s| s.filename)
            .collect();
        let answer: Vec<_> = raw
            .back_audio
            .context("missing back_audio")?
            .into_iter()
            .map(|s| s.filename)
            .collect();
        for (index, side, template, review, queue) in [
            (2, Side::Front, raw.front, display.front, &question),
            (3, Side::Back, raw.back, display.back, &answer),
        ] {
            ensure!(
                digest(row.get_ref(index)?.as_str()?) == template,
                "{key} {side:?} template differs"
            );
            let face = runtime.facade().get_anki_card_face_parts(id, side).await?;
            ensure!(
                digest(&face.content) == review,
                "{key} {side:?} reviewer differs"
            );
            let actual = face
                .audio
                .as_ref()
                .map(|audio| audio.autoplay())
                .unwrap_or_default();
            ensure!(
                actual == queue.as_slice(),
                "{key} {side:?} autoplay differs: {actual:?} vs {queue:?}"
            );
            if playback {
                use base64::Engine;
                for name in queue {
                    if media.contains_key(name) {
                        continue;
                    }
                    let blob = runtime
                        .facade()
                        .get_anki_media_blob(&face.package, name)
                        .await?;
                    ensure!(
                        blob.content_type.starts_with("audio/")
                            && expected.media.get(name)
                                == Some(&format!("{:x}", Sha256::digest(&blob.bytes))),
                        "{key} audio file {name} differs"
                    );
                    media.insert(
                        name.clone(),
                        serde_json::json!({"mime":blob.content_type,
                        "bytes":base64::engine::general_purpose::STANDARD.encode(blob.bytes)}),
                    );
                }
                let inherited = side == Side::Back && face.content.contains("[anki:play:q:0]");
                let replay = if inherited { question.first() } else { None };
                pages.push(
                    serde_json::json!({"body":face.reviewer_body(),"package":face.package,
                    "key":format!("{key} {side:?}"),"queue":queue,"replay":replay}),
                );
            }
            ensure!(Some(digest(&face.css)) == raw.css, "{key} CSS differs");
        }
        count += 1;
    }
    ensure!(
        expected.faces.is_empty() && expected.reviewer.is_empty(),
        "missing rendered cards"
    );
    if playback {
        ensure!(
            !media.is_empty(),
            "playback verification needs a reference package with sounds"
        );
        let fixture = tempfile::NamedTempFile::new()?;
        serde_json::to_writer(
            fixture.as_file(),
            &serde_json::json!({"pages":pages,"media":media}),
        )?;
        let test = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/verify_anki_audio.swift");
        ensure!(
            Command::new("swift")
                .arg(test)
                .arg(fixture.path())
                .status()?
                .success(),
            "WebKit playback differs from Anki"
        );
    }
    println!("Matched both template and reviewer faces and CSS for {count} cards");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let [flag, package, output] = args.as_slice()
        && flag == "--xg2anki-display"
    {
        return xg2anki::display_faces(Path::new(package), Path::new(output)).await;
    }
    if let [flag, database, mode, package] = args.as_slice()
        && flag == "--reimport"
    {
        use neondojo::learning::AnkiReimportPolicy;
        let policy = match mode.to_str() {
            Some("update") => AnkiReimportPolicy::Update,
            Some("keep") => AnkiReimportPolicy::KeepMine,
            Some("merge") => AnkiReimportPolicy::MergeNoteTypes,
            _ => anyhow::bail!("Expected update, keep or merge"),
        };
        let runtime =
            CoreRuntime::start(CoreConfig::on_library(Path::new(database).into())).await?;
        runtime
            .facade()
            .import_anki_package_with_policy(Path::new(package), false, policy)
            .await?;
        return runtime.shutdown().await;
    }
    let (package, reference, mode) = match args.as_slice() {
        [package, reference] => (package, reference, "all"),
        [flag, package, reference] if flag == "--notes-only" => (package, reference, "notes"),
        [flag, package, reference] if flag == "--playback" => (package, reference, "playback"),
        [flag, package, reference] if flag == "--xg2anki-play" => (package, reference, "xg2anki"),
        [flag, package, reference] if flag == "--review" => (package, reference, "review"),
        [flag, package, reference] if flag == "--presets" => (package, reference, "presets"),
        [flag, package, reference] if flag == "--scheduling" => (package, reference, "scheduling"),
        [flag, package, reference] if flag == "--rendered" => (package, reference, "render"),
        [flag, package, reference] if flag == "--stored-model" => (package, reference, "source"),
        _ => anyhow::bail!(
            "usage: verify_anki_fidelity [--notes-only|--stored-model|--rendered|--playback|--scheduling|--presets|--review|--xg2anki-play] PACKAGE REFERENCE.json"
        ),
    };
    compare_notes(Path::new(package), Path::new(reference))?;
    if mode == "notes" {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let library = directory.path().join("library.sqlite");
    let runtime = CoreRuntime::start(CoreConfig::on_library(library.clone())).await?;
    let path = Path::new(package);
    if mode == "scheduling" {
        runtime.facade().import_anki_package_from_path(path).await?;
        let db = rusqlite::Connection::open(&library)?;
        let advanced: i64 = db.query_row(
            "SELECT count(*) FROM learning_cards WHERE due_at!=created_at OR review_count+anki_review_count!=0", [], |r| r.get(0))?;
        let logs: i64 =
            db.query_row("SELECT count(*) FROM anki_package_revlog", [], |r| r.get(0))?;
        ensure!(
            advanced == 0 && logs == 0,
            "content-only import included progress"
        );
    }
    let progress = matches!(mode, "all" | "scheduling" | "review");
    let report = runtime
        .facade()
        .import_anki_package_report(path, progress)
        .await
        .context("importing reference package through BackendFacade")?;
    let reference_data: serde_json::Value =
        serde_json::from_reader(std::fs::File::open(reference)?)?;
    let expected = reference_data["counts"]
        .as_object()
        .context("missing import counts")?;
    ensure!(
        serde_json::to_value(&report.counts)? == serde_json::Value::Object(expected.clone()),
        "import counts differ: {:?} vs {expected:?}",
        report.counts
    );
    if mode == "xg2anki" {
        xg2anki::play(&runtime).await?;
    }
    if mode == "review" {
        review::compare(&runtime, &library, Path::new(reference)).await?;
        runtime.shutdown().await?;
        return Ok(());
    }
    if matches!(mode, "scheduling" | "presets") {
        runtime
            .facade()
            .import_anki_package_with_progress(path, progress)
            .await?;
    }
    if matches!(mode, "render" | "playback" | "all") {
        compare_rendering(&runtime, &library, Path::new(reference), mode == "playback").await?;
    }
    runtime.shutdown().await?;
    let checker = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/anki_fidelity.py");
    let checks: &[&str] = match mode {
        "presets" => &["compare-presets"],
        "scheduling" => &["compare-scheduling", "compare-presets"],
        "source" => &["compare-source"],
        "render" | "xg2anki" => &["compare-source", "compare-xg2anki"],
        "playback" => &["compare-source", "compare-library"],
        _ => &[
            "compare-source",
            "compare-library",
            "compare-xg2anki",
            "compare-scheduling",
            "compare-presets",
        ],
    };
    for check in checks {
        let status = Command::new("python3")
            .arg(&checker)
            .arg(check)
            .arg(reference)
            .arg(&library)
            .status()?;
        ensure!(
            status.success(),
            "{check}: stored Anki data differs from reference"
        );
    }
    Ok(())
}
