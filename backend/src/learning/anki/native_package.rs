//! Card identities and media used by the SQLite importer. The note model and
//! values supply candidate faces that the writer checks against its conflict decisions.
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
    pub home_id: i64,
    pub source_id: i64,
    pub new_position: Option<i64>,
}

pub(super) fn read(path: &Path, with_progress: bool) -> Result<(RenderedPackage, SourceModel)> {
    let (source, decks, cards) =
        collection_file::with_notes_table_limit(File::open(path)?, MAX_UNCOMPRESSED, |db| {
            let mut source = SourceModel::from_db(db)?;
            if with_progress {
                source.scheduling = Some(super::scheduling::PackageScheduling::read(db)?);
            }
            let options = super::deck_options::DeckOptions::read(db)?;
            let (decks, cards) = card_records(db, &options, with_progress)?;
            source.deck_options = Some(options);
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

fn card_records(
    db: &Connection,
    options: &super::deck_options::DeckOptions,
    with_progress: bool,
) -> Result<(BTreeMap<String, usize>, Vec<PackageCard>)> {
    ensure!(
        crate::untrusted_sqlite::is_regular_table(db, "cards")?,
        "Missing Anki cards table"
    );
    let mut decks = BTreeMap::new();
    for deck in options.decks.values() {
        super::super::deck_name(&deck.name).map_err(|e| anyhow::anyhow!("{}", e.body.error))?;
        ensure!(
            decks.insert(deck.name.clone(), 0).is_none(),
            "Duplicate Anki deck name"
        );
    }
    let mut cards = Vec::new();
    let mut identities = HashSet::new();
    let mut ids = HashSet::new();
    let mut stmt = db.prepare(
        "SELECT c.did,n.guid,c.ord,c.flags,c.odid,c.id,
            CASE WHEN c.type=0 THEN CASE WHEN c.odid=0 THEN c.due WHEN c.odue>0 THEN c.odue END END
         FROM cards c LEFT JOIN notes n ON n.id=c.nid ORDER BY c.id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let current_id = row.get::<_, i64>(0)?;
        let original_id = row.get::<_, i64>(4)?;
        let home_id = if original_id != 0 && options.decks.contains_key(&original_id) {
            original_id
        } else {
            current_id
        };
        // Starting fresh also returns a filtered card to its known home deck.
        let deck_id = if with_progress { current_id } else { home_id };
        let deck = &options
            .decks
            .get(&deck_id)
            .context("Card refers to missing Anki deck")?
            .name;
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
        let source_id = row.get(5)?;
        ensure!(ids.insert(source_id), "Duplicate Anki card ID");
        let count = decks.entry(deck.clone()).or_insert(0);
        *count += 1;
        ensure!(
            *count <= super::super::MAX_CARDS as usize,
            "Invalid size for {deck}"
        );
        cards.push(PackageCard::Source(SourceCard {
            deck: deck.clone(),
            guid: guid.into(),
            number,
            flags: row.get(3)?,
            home_id,
            source_id,
            new_position: row.get::<_, Option<i64>>(6)?.filter(|&value| value >= 0),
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
    let mut remaining = MAX_PACKAGE_BYTES;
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
        let content_type = attachment_type(&name, &bytes);
        media.push((name, content_type, bytes));
    }
    Ok(media)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::anki::deck_options::DeckOptions;
    use std::io::Write;

    fn cards_db() -> Result<(Connection, DeckOptions)> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(
            r#"CREATE TABLE col(ver,crt,conf,dconf,decks);
               INSERT INTO col VALUES(11,0,'{}','{}',
                 '{"1":{"name":"Home"},"2":{"name":"Filtered","dyn":1}}');
               CREATE TABLE notes(id,guid);
               CREATE TABLE cards(id,nid,did,ord,flags,odid,type DEFAULT 0,due DEFAULT 0,odue DEFAULT 0);
               INSERT INTO notes VALUES(10,'note'),(20,'other');"#,
        )?;
        let options = DeckOptions::read(&db)?;
        Ok((db, options))
    }

    fn media_package(names: &[&str]) -> Result<tempfile::NamedTempFile> {
        let file = tempfile::NamedTempFile::new()?;
        let mut zip = zip::ZipWriter::new(file.reopen()?);
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("collection.anki2", options)?;
        zip.start_file("media", options)?;
        let manifest: BTreeMap<_, _> = names.iter().enumerate().collect();
        serde_json::to_writer(&mut zip, &manifest)?;
        for index in 0..names.len() {
            zip.start_file(index.to_string(), options)?;
            zip.write_all(b"\x89PNG\r\n\x1a\n")?;
        }
        zip.finish()?;
        Ok(file)
    }

    #[test]
    fn native_media_validates_names_and_preserves_bytes() -> Result<()> {
        let good = media_package(&["diagram ü.png"])?;
        assert_eq!(
            package_media(good.path())?,
            vec![(
                "diagram ü.png".into(),
                "image/png",
                b"\x89PNG\r\n\x1a\n".to_vec()
            )]
        );
        let invalid = media_package(&["folder/diagram.png"])?;
        assert!(
            package_media(invalid.path())
                .err()
                .unwrap()
                .to_string()
                .contains("Invalid Anki media filename")
        );
        let duplicate = media_package(&["diagram.png", "diagram.png"])?;
        assert!(
            package_media(duplicate.path())
                .err()
                .unwrap()
                .to_string()
                .contains("Duplicate Anki media name")
        );
        Ok(())
    }

    #[test]
    fn card_source_ids_and_guid_template_pairs_are_unique() -> Result<()> {
        let (db, options) = cards_db()?;
        db.execute_batch(
            "INSERT INTO cards(id,nid,did,ord,flags,odid) VALUES(500,10,1,0,0,0),(501,10,2,0,0,0)",
        )?;
        assert!(
            card_records(&db, &options, false)
                .err()
                .unwrap()
                .to_string()
                .contains("Duplicate Anki card")
        );
        db.execute("UPDATE cards SET nid=20,id=500 WHERE id=501", [])?;
        assert!(
            card_records(&db, &options, false)
                .err()
                .unwrap()
                .to_string()
                .contains("Duplicate Anki card ID")
        );
        Ok(())
    }

    #[test]
    fn filtered_memberships_keep_progress_or_return_to_the_known_home() -> Result<()> {
        let (db, options) = cards_db()?;
        db.execute_batch(
            "INSERT INTO cards(id,nid,did,ord,flags,odid) VALUES(500,10,2,0,0,1),(501,20,2,0,0,99)",
        )?;
        for (progress, expected) in [
            (false, [(1, "Home"), (2, "Filtered")]),
            (true, [(1, "Filtered"), (2, "Filtered")]),
        ] {
            let (decks, cards) = card_records(&db, &options, progress)?;
            let actual = cards
                .iter()
                .map(|card| match card {
                    PackageCard::Source(card) => (card.home_id, card.deck.as_str()),
                    PackageCard::Prepared(_) => panic!("Expected an original Anki card"),
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
            assert_eq!(decks.values().sum::<usize>(), 2);
        }
        Ok(())
    }

    #[test]
    fn source_new_positions_keep_the_home_queue_order() -> Result<()> {
        let (db, options) = cards_db()?;
        db.execute_batch(
            "INSERT INTO cards VALUES(500,10,1,0,0,0,0,18,0),
                                     (501,20,2,0,0,1,0,-100000,7),
                                     (502,20,1,1,0,0,2,500,0);",
        )?;
        let (_, cards) = card_records(&db, &options, false)?;
        let positions = cards
            .iter()
            .map(|card| match card {
                PackageCard::Source(card) => card.new_position,
                PackageCard::Prepared(_) => panic!("Expected an original Anki card"),
            })
            .collect::<Vec<_>>();
        assert_eq!(positions, [Some(18), Some(7), None]);
        Ok(())
    }

    #[test]
    fn limit_counts_cards_per_destination_deck() -> Result<()> {
        let (db, options) = cards_db()?;
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<1000)
             INSERT INTO cards(id,nid,did,ord,flags,odid) SELECT n,10,1,n,0,0 FROM seq;
             INSERT INTO cards(id,nid,did,ord,flags,odid) VALUES(1001,20,2,0,0,0);",
        )?;
        let (decks, _) = card_records(&db, &options, false)?;
        assert_eq!((decks["Home"], decks["Filtered"]), (1000, 1));
        db.execute("UPDATE cards SET did=1 WHERE id=1001", [])?;
        assert!(
            card_records(&db, &options, false)
                .err()
                .unwrap()
                .to_string()
                .contains("Invalid size for Home")
        );
        Ok(())
    }
}
