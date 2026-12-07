//! Compare a package imported through the desktop facade with a developer-side
//! Anki reference snapshot. Each run owns a fresh, disposable main-app library.
use anyhow::{Context, Result, ensure};
use neondojo::{
    learning::visit_package_notes,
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

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (package, reference, mode) = match args.as_slice() {
        [package, reference] => (package, reference, "all"),
        [flag, package, reference] if flag == "--notes-only" => (package, reference, "notes"),
        [flag, package, reference] if flag == "--stored-model" => (package, reference, "source"),
        _ => anyhow::bail!(
            "usage: verify_anki_fidelity [--notes-only|--stored-model] PACKAGE REFERENCE.json"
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
    runtime.shutdown().await?;
    result.context("importing reference package through BackendFacade")?;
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
        if mode == "source" {
            break;
        }
    }
    Ok(())
}
