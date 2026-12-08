use super::super::super::search;
use super::super::{flashcards, template, valid_media_name};
use super::tables::{self, TABLES};
use crate::sqlite_store::codec::Id;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params, types::Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
use tempfile::NamedTempFile;
use uuid::Uuid;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

// Indexed media names are content hashes. Package-supplied filenames are never
// used as local paths, and distinct source namespaces may reuse a filename.
const MAX_ARCHIVE: u64 = 512 << 20;
const MAX_DATA: u64 = 256 << 20;
const MAX_ENTRIES: usize = 20002;
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    format: String,
    version: u32,
    pub deck: Uuid,
    pub progress: bool,
}

pub(super) struct Opened {
    pub db: Connection,
    _file: NamedTempFile,
    pub manifest: Manifest,
    pub snapshot: [u8; 32],
    pub source_positions: bool,
    pub media: Vec<(String, String, String, Vec<u8>)>,
}

fn filename(name: &str, digest: &str) -> Result<()> {
    ensure!(
        valid_media_name(name)
            && digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "Invalid .ndeck media index"
    );
    Ok(())
}

pub(super) fn open(path: &Path) -> Result<Opened> {
    let file = File::open(path)?;
    ensure!(
        file.metadata()?.len() <= MAX_ARCHIVE,
        "Deck package exceeds 512 MiB"
    );
    let mut zip = ZipArchive::new(file)?;
    ensure!(zip.len() <= MAX_ENTRIES, "Too many deck package members");
    let mut names = BTreeSet::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let member = zip.by_index(i)?;
        ensure!(
            names.insert(member.name().to_owned()),
            "Duplicate deck package member"
        );
        total = total
            .checked_add(member.size())
            .context("Deck package size overflow")?;
    }
    ensure!(
        total <= MAX_ARCHIVE,
        "Expanded deck package exceeds 512 MiB"
    );
    let mut manifest = Vec::new();
    zip.by_name("manifest.json")?
        .take(4097)
        .read_to_end(&mut manifest)?;
    ensure!(manifest.len() <= 4096, "Deck package manifest is too large");
    let mut snapshot = Sha256::new();
    snapshot.update(Sha256::digest(&manifest));
    let manifest: Manifest = serde_json::from_slice(&manifest)?;
    ensure!(
        manifest.format == "NeonDojo deck" && manifest.version == 1,
        "Unsupported .ndeck format version"
    );
    let mut dbfile = NamedTempFile::new()?;
    let size = std::io::copy(
        &mut zip.by_name("deck.sqlite")?.take(MAX_DATA + 1),
        &mut dbfile,
    )?;
    ensure!(size <= MAX_DATA, "Deck database exceeds 256 MiB");
    dbfile.flush()?;
    // The database includes the checksums of the validated media members.
    std::io::copy(&mut dbfile.reopen()?, &mut snapshot)?;
    let db = crate::untrusted_sqlite::open(dbfile.path())?;
    let source_positions = tables::validate_schema(&db)?;
    ensure!(
        !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "Deck package has missing related records"
    );
    let records = db
        .prepare("SELECT package,name,content_type,sha256 FROM media_files")?
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(records.len() <= MAX_ENTRIES, "Too many media records");
    let mut media = Vec::new();
    let mut read_bytes = size;
    let mut expected = BTreeSet::from(["manifest.json".to_string(), "deck.sqlite".to_string()]);
    for (pkg, name, ct, digest) in records {
        filename(&name, &digest)?;
        ensure!(
            flashcards::is_valid_media_namespace(&pkg),
            "Invalid source package identifier"
        );
        let path = format!("media/{digest}");
        expected.insert(path.clone());
        let mut bytes = Vec::new();
        zip.by_name(&path)?
            .take(flashcards::MAX_MEDIA_FILE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        read_bytes += bytes.len() as u64;
        ensure!(
            bytes.len() as u64 <= flashcards::MAX_MEDIA_FILE_BYTES && read_bytes <= MAX_ARCHIVE,
            "Too much deck media"
        );
        ensure!(
            format!("{:x}", Sha256::digest(&bytes)) == digest
                && flashcards::attachment_type(&name, &bytes) == ct,
            "Deck media checksum or type mismatch"
        );
        ensure!(
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM anki_card_faces WHERE package=?1)",
                [&pkg],
                |r| r.get::<_, bool>(0)
            )?,
            "Media has no source card"
        );
        media.push((pkg, name, ct, bytes));
    }
    ensure!(names == expected, "Unexpected deck package member");
    // All relationships on the input side are restricted to the selected deck.
    for t in TABLES {
        if !tables::present(&db, t)? {
            continue;
        }
        let n = db.query_row(&format!("SELECT count(*) FROM {}", t.name), [], |r| {
            r.get::<_, usize>(0)
        })?;
        ensure!(
            n <= 250000 && (manifest.progress || !t.progress || n == 0),
            "Unexpected {} data",
            t.name
        );
        let scoped = db.query_row(
            &format!(
                "SELECT count(*) FROM ({})",
                tables::scoped_sql(t, source_positions)
            ),
            params![Id(manifest.deck), manifest.progress],
            |r| r.get::<_, usize>(0),
        )?;
        ensure!(scoped == n, "Unrelated {} rows in deck package", t.name);
    }
    ensure!(
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM decks WHERE id=?1)",
            [Id(manifest.deck)],
            |r| r.get::<_, bool>(0)
        )?,
        "Missing root deck"
    );
    Ok(Opened {
        db,
        _file: dbfile,
        manifest,
        snapshot: snapshot.finalize().into(),
        source_positions,
        media,
    })
}

// Source fields and templates can embed filenames as text, HTML entities or
// percent-encoded URLs. A whole source carries its script-selected media too.
fn references(db: &Connection, pkg: &str) -> Result<String> {
    let mut text = String::new();
    for sql in [
        "SELECT front||char(10)||back||char(10)||css FROM anki_card_faces WHERE package=?",
        "SELECT fields FROM anki_notes WHERE package=?",
        "SELECT definition FROM anki_note_types WHERE package=?",
        "SELECT coalesce(audio,'') FROM anki_card_notes WHERE package=?",
    ] {
        let mut q = db.prepare(sql)?;
        let mut rows = q.query([pkg])?;
        while let Some(row) = rows.next()? {
            let value: String = row.get(0)?;
            text.push_str(&template::decode_entities(&value));
            text.push('\n');
        }
    }
    let unescaped = url::form_urlencoded::parse(
        format!("x={}", text.replace('&', "%26").replace('+', "%2B")).as_bytes(),
    )
    .next()
    .map(|(_, x)| x.into_owned())
    .unwrap_or_default();
    Ok(unescaped)
}

fn snapshot_notes(db: &Connection, row: &mut [Value]) -> Result<()> {
    let id = match &row[0] {
        Value::Blob(b) => Uuid::from_slice(b)?,
        _ => anyhow::bail!("Invalid card ID"),
    };
    let Value::Text(payload) = &mut row[2] else {
        anyhow::bail!("Invalid card content")
    };
    let mut obj: serde_json::Value = serde_json::from_str(payload)?;
    if obj["kind"] == "anki" {
        return Ok(());
    }
    let notes=db.prepare(&format!("SELECT a.tags,a.comment FROM learning_cards c JOIN annotations a ON {} WHERE c.id=?1 ORDER BY a.target_kind,a.id",search::sqlite::NOTE_SCOPE))?
        .query_map([Id(id)],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if !notes.is_empty() {
        let notes = notes
            .into_iter()
            .map(|(tags, comment)| Ok((serde_json::from_str::<Vec<String>>(&tags)?, comment)))
            .collect::<Result<Vec<_>>>()?;
        obj["ndeck_annotations"] = serde_json::to_value(notes)?;
    }
    if let Some(source) = obj
        .as_object_mut()
        .and_then(|o| o.remove("ndeck_original_source"))
    {
        obj["source"] = source;
    }
    *payload = serde_json::to_string(&obj)?;
    Ok(())
}

pub(super) fn build(db: &Connection, deck: Uuid, progress: bool, all_media: bool) -> Result<File> {
    ensure!(
        db.query_row("SELECT 1 FROM decks WHERE id=?", [Id(deck)], |_| Ok(()))
            .optional()?
            .is_some(),
        "Deck no longer exists"
    );
    let file = NamedTempFile::new()?;
    let mut out = Connection::open(file.path())?;
    tables::schema(&out)?;
    let tx = out.transaction()?;
    tx.pragma_update(None, "defer_foreign_keys", true)?;
    for t in TABLES {
        if t.progress && !progress {
            continue;
        }
        tables::rows(db, t, deck, progress, true, |mut row| {
            if !progress {
                tables::reset_progress(t, &mut row, 0);
            }
            if t.name == "learning_cards" {
                snapshot_notes(db, &mut row)?;
            }
            tables::insert(&tx, t, &row)
        })?;
    }
    let zip_file = tempfile::tempfile()?;
    let mut zip = ZipWriter::new(zip_file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut written = BTreeSet::new();
    let mut total = 0u64;
    let source = tx
        .prepare("SELECT DISTINCT package FROM anki_card_faces")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for pkg in source {
        let whole=all_media || !db.query_row("SELECT EXISTS(SELECT 1 FROM anki_card_faces f WHERE f.package=? AND NOT EXISTS(SELECT 1 FROM deck_cards dc WHERE dc.deck_id=? AND dc.card_id=f.card_id))",params![pkg,Id(deck)],|r|r.get::<_,bool>(0))?;
        let refs = if whole {
            String::new()
        } else {
            references(&tx, &pkg)?
        };
        let mut stmt = db.prepare(super::super::sqlite::merged_media::EXPORT)?;
        let mut rows = stmt.query([&pkg])?;
        while let Some(r) = rows.next()? {
            let name: String = r.get(0)?;
            if !whole && !refs.contains(&name) {
                continue;
            }
            let ct: String = r.get(1)?;
            let bytes = r.get_ref(2)?.as_blob()?;
            let digest = format!("{:x}", Sha256::digest(bytes));
            filename(&name, &digest)?;
            ensure!(
                flashcards::attachment_type(&name, bytes) == ct,
                "Unexpected media type"
            );
            total += bytes.len() as u64;
            ensure!(
                total <= MAX_ARCHIVE && bytes.len() as u64 <= flashcards::MAX_MEDIA_FILE_BYTES,
                "Deck media exceeds package limit"
            );
            tx.execute(
                "INSERT INTO media_files VALUES(?,?,?,?)",
                params![pkg, name, ct, digest],
            )?;
            if written.insert(digest.clone()) {
                ensure!(written.len() <= MAX_ENTRIES - 2, "Too many media files");
                zip.start_file(format!("media/{digest}"), options)?;
                zip.write_all(bytes)?;
            }
        }
    }
    tx.commit()?;
    drop(out);
    let size = file.as_file().metadata()?.len();
    ensure!(
        size <= MAX_DATA && size + total + 4096 <= MAX_ARCHIVE,
        "Deck package exceeds size limit"
    );
    zip.start_file("manifest.json", options)?;
    serde_json::to_writer(
        &mut zip,
        &Manifest {
            format: "NeonDojo deck".into(),
            version: 1,
            deck,
            progress,
        },
    )?;
    zip.start_file("deck.sqlite", options)?;
    std::io::copy(&mut file.reopen()?, &mut zip)?;
    let mut result = zip.finish()?;
    ensure!(
        result.metadata()?.len() <= MAX_ARCHIVE,
        "Compressed deck package exceeds 512 MiB"
    );
    result.seek(SeekFrom::Start(0))?;
    Ok(result)
}
