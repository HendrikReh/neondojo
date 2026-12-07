//! Compare a package imported through the desktop facade with a developer-side
//! Anki reference snapshot. Each run owns a fresh, disposable main-app library.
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
}

#[derive(Deserialize)]
struct FaceDigests {
    front: String,
    back: String,
    css: Option<String>,
}

async fn compare_rendering(runtime: &CoreRuntime, library: &Path, reference: &Path) -> Result<()> {
    let mut expected: RenderReference = serde_json::from_reader(std::fs::File::open(reference)?)?;
    let db =
        rusqlite::Connection::open_with_flags(library, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut stmt = db.prepare(
        "SELECT c.id,c.signature,f.front,f.back,f.css FROM learning_cards c
                               JOIN anki_card_faces f ON c.id=f.card_id ORDER BY c.signature",
    )?;
    let mut rows = stmt.query([])?;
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
        for (index, side, template, review) in [
            (2, Side::Front, raw.front, display.front),
            (3, Side::Back, raw.back, display.back),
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
            ensure!(Some(digest(&face.css)) == raw.css, "{key} CSS differs");
        }
        count += 1;
    }
    ensure!(
        expected.faces.is_empty() && expected.reviewer.is_empty(),
        "missing rendered cards"
    );
    println!("Matched both template and reviewer faces and CSS for {count} cards");
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (package, reference, mode) = match args.as_slice() {
        [package, reference] => (package, reference, "all"),
        [flag, package, reference] if flag == "--notes-only" => (package, reference, "notes"),
        [flag, package, reference] if flag == "--rendered" => (package, reference, "render"),
        [flag, package, reference] if flag == "--stored-model" => (package, reference, "source"),
        _ => anyhow::bail!(
            "usage: verify_anki_fidelity [--notes-only|--stored-model|--rendered] PACKAGE REFERENCE.json"
        ),
    };
    compare_notes(Path::new(package), Path::new(reference))?;
    if mode == "notes" {
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let library = directory.path().join("library.sqlite");
    let runtime = CoreRuntime::start(CoreConfig::on_library(library.clone())).await?;
    let result = runtime
        .facade()
        .import_anki_package_from_path(Path::new(package))
        .await;
    result.context("importing reference package through BackendFacade")?;
    if mode == "render" || mode == "all" {
        compare_rendering(&runtime, &library, Path::new(reference)).await?;
    }
    runtime.shutdown().await?;
    let checker = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/anki_fidelity.py");
    for check in ["compare-source", "compare-library"] {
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
        if mode != "all" {
            break;
        }
    }
    Ok(())
}
