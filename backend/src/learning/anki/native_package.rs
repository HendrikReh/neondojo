//! Card identities and media used by the SQLite importer. The note model and
//! values are written first; the template renderer reads them in that transaction.
use super::{collection_file, flashcards::*, source_model::SourceModel};
use anyhow::{Context, Result, ensure};
use prost::Message;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::Read,
    path::Path,
};
use zip::ZipArchive;

pub(super) struct SourceCard {
    pub deck: String,
    pub guid: String,
    pub number: i32,
    pub flags: i64,
}

pub(super) fn read(path: &Path, with_progress: bool) -> Result<(RenderedPackage, SourceModel)> {
    let (source, decks, cards) =
        collection_file::with_notes_table_limit(File::open(path)?, MAX_UNCOMPRESSED, |db| {
            let mut source = SourceModel::from_db(db)?;
            if with_progress {
                source.scheduling = Some(super::scheduling::PackageScheduling::read(db)?);
            }
            let (decks, cards) = card_records(db)?;
            Ok((source, decks, cards))
        })?;
    let mut hash = Sha256::new();
    std::io::copy(&mut File::open(path)?, &mut hash)?;
    let package = format!("{:x}", hash.finalize());
    let media = package_media(path)?;
    Ok((
        RenderedPackage {
            package,
            decks: decks.iter().map(|(k, v)| (k.clone(), *v)).collect(),
            seen: decks,
            cards,
            media,
        },
        source,
    ))
}

fn card_records(db: &Connection) -> Result<(BTreeMap<String, usize>, Vec<PackageCard>)> {
    ensure!(
        crate::untrusted_sqlite::is_regular_table(db, "cards")?,
        "Missing Anki cards table"
    );
    let version: i64 = db.query_row("SELECT ver FROM col", [], |r| r.get(0))?;
    let sql = if version == 11 {
        "SELECT CAST(d.key AS INTEGER), json_extract(d.value,'$.name') FROM col,json_each(col.decks) d"
    } else {
        ensure!(
            crate::untrusted_sqlite::is_regular_table(db, "decks")?,
            "Missing Anki decks table"
        );
        "SELECT id,replace(name,char(31),'::') FROM decks"
    };
    let mut names = BTreeMap::new();
    let mut stmt = db.prepare(sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let name = row.get_ref(1)?.as_str()?;
        ensure!(
            name.len() <= 1024 && names.len() < 20_000,
            "Anki deck directory is too large"
        );
        names.insert(id, name.to_owned());
    }
    let mut decks = BTreeMap::new();
    let mut cards = Vec::new();
    let mut identities = HashSet::new();
    let mut stmt=db.prepare("SELECT c.did,n.guid,c.ord,c.flags FROM cards c LEFT JOIN notes n ON n.id=c.nid ORDER BY c.id")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let deck = names
            .get(&row.get::<_, i64>(0)?)
            .context("Card refers to missing Anki deck")?;
        super::super::deck_name(deck).map_err(|e| anyhow::anyhow!("{}", e.1.error))?;
        let guid = row.get_ref(1)?.as_str()?;
        ensure!(
            !guid.is_empty() && guid.len() <= 64,
            "Invalid Anki card GUID"
        );
        let number = row
            .get::<_, i32>(2)?
            .checked_add(1)
            .filter(|n| *n > 0)
            .context("Invalid Anki template number")?;
        ensure!(
            identities.insert((guid.to_owned(), number)),
            "Duplicate Anki card"
        );
        let count = decks.entry(deck.clone()).or_insert(0);
        *count += 1;
        ensure!(
            *count <= super::super::MAX_CARDS as usize,
            "Invalid size for {deck}"
        );
        ensure!(decks.len() <= MAX_PACKAGE_DECKS, "Too many Anki decks");
        cards.push(PackageCard::Source(SourceCard {
            deck: deck.clone(),
            guid: guid.into(),
            number,
            flags: row.get(3)?,
        }));
    }
    ensure!(!decks.is_empty(), "No Anki decks");
    Ok((decks, cards))
}

#[derive(Message)]
struct MediaMap {
    #[prost(message, repeated, tag = "1")]
    entries: Vec<MediaEntry>,
}
#[derive(Message)]
struct MediaEntry {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(uint32, tag = "2")]
    size: u32,
}

fn member(
    archive: &mut ZipArchive<File>,
    key: &str,
    compressed: bool,
    limit: u64,
) -> Result<Vec<u8>> {
    let file = archive.by_name(key)?;
    let mut bytes = Vec::new();
    if compressed {
        let mut decoder = zstd::stream::read::Decoder::new(file)?;
        decoder.window_log_max(25)?;
        decoder.take(limit + 1).read_to_end(&mut bytes)?;
    } else {
        file.take(limit + 1).read_to_end(&mut bytes)?;
    }
    ensure!(bytes.len() as u64 <= limit, "Anki media is too large");
    Ok(bytes)
}

type Media = Vec<(String, &'static str, Vec<u8>)>;
fn package_media(path: &Path) -> Result<Media> {
    let mut zip = ZipArchive::new(File::open(path)?)?;
    let modern = collection_file::version(&mut zip)? == 3;
    let manifest = member(&mut zip, "media", modern, 4 * 1024 * 1024)?;
    let files: Vec<_> = if modern {
        MediaMap::decode(&*manifest)?
            .entries
            .into_iter()
            .enumerate()
            .map(|(i, e)| (i.to_string(), e.name, Some(e.size)))
            .collect()
    } else {
        serde_json::from_slice::<BTreeMap<String, String>>(&manifest)?
            .into_iter()
            .map(|(i, n)| (i, n, None))
            .collect()
    };
    ensure!(files.len() <= 20_000, "Too many Anki media files");
    let mut seen = HashSet::new();
    let mut remaining = MAX_UNCOMPRESSED;
    let mut media = Vec::new();
    for (key, name, size) in files {
        ensure!(
            !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()),
            "Invalid Anki media index"
        );
        ensure!(
            super::valid_media_name(&name),
            "Invalid Anki media filename"
        );
        ensure!(seen.insert(name.clone()), "Duplicate Anki media name");
        let bytes = member(&mut zip, &key, modern, remaining.min(MAX_MEDIA_FILE_BYTES))?;
        if let Some(size) = size {
            ensure!(size as usize == bytes.len(), "Anki media size mismatch");
        }
        remaining -= bytes.len() as u64;
        let content_type = match super::audio::mime(&bytes) {
            Some(mime) => mime,
            None => media_type(&name, &bytes)?,
        };
        media.push((name, content_type, bytes));
    }
    Ok(media)
}
