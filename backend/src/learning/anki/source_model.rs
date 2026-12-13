//! Original note data from a package, read independently of Anki's rendered
//! output. IDs are local to the package. GUIDs connect the source notes to
//! the learning cards that share schedules across imports.
use anyhow::{Context, Result, ensure};
use prost::Message;
use rusqlite::{
    Connection, Row, params,
    types::{Value as SqlValue, ValueRef},
};
use serde_json::json;
use std::collections::BTreeMap;

pub(super) struct Note {
    id: i64,
    pub(super) guid: String,
    pub(super) model: i64,
    modified: i64,
    usn: i64,
    checksum: i64,
    flags: i64,
    sort_value: SqlValue,
    data: String,
    pub(super) tags: String,
    pub(super) fields: String,
}

struct Config {
    model: i64,
    name: String,
    modified: Option<i64>,
    usn: Option<i64>,
    part: &'static str,
    ordinal: i64,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Tag {
    usn: Option<i64>,
    collapsed: Option<bool>,
    config: Option<Vec<u8>>,
}

pub(super) struct SourceModel {
    tags: BTreeMap<String, Tag>,
    pub(super) deck_options: Option<super::deck_options::DeckOptions>,
    pub(super) scheduling: Option<super::scheduling::PackageScheduling>,
    pub(super) models: BTreeMap<i64, String>,
    configs: Vec<Config>,
    pub(super) notes: Vec<Note>,
}

impl SourceModel {
    pub(super) fn from_db(db: &Connection) -> Result<Self> {
        require_table(db, "col")?;
        let version: i64 = db.query_row("SELECT ver FROM col", [], |row| row.get(0))?;
        let mut remaining = super::flashcards::MAX_UNCOMPRESSED;
        let mut configs = Vec::new();
        let models = if version == 11 {
            legacy_models(db, &mut remaining)?
        } else {
            modern_models(db, &mut configs, &mut remaining)?
        };
        let mut stmt =
            db.prepare("SELECT id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds FROM notes")?;
        let mut rows = stmt.query([])?;
        let mut notes = Vec::new();
        while let Some(row) = rows.next()? {
            charge_row(&mut remaining, row)?;
            let model = row.get(2)?;
            ensure!(
                models.contains_key(&model),
                "Note refers to missing Anki note type {model}"
            );
            notes.push(Note {
                id: row.get(0)?,
                guid: row.get(1)?,
                model,
                modified: row.get(3)?,
                usn: row.get(4)?,
                checksum: row.get(5)?,
                flags: row.get(6)?,
                sort_value: row.get(7)?,
                data: row.get(8)?,
                tags: row.get(9)?,
                fields: row.get(10)?,
            });
        }
        let sql = if version == 11 {
            "SELECT key,value,NULL,NULL FROM col,json_each(col.tags)"
        } else {
            require_table(db, "tags")?;
            "SELECT tag,usn,collapsed,config FROM tags"
        };
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query([])?;
        let mut tags = BTreeMap::new();
        while let Some(row) = rows.next()? {
            charge_row(&mut remaining, row)?;
            tags.insert(
                row.get(0)?,
                Tag {
                    usn: row.get(1)?,
                    collapsed: row.get(2)?,
                    config: row.get(3)?,
                },
            );
        }
        for note in &notes {
            for name in note.tags.split_ascii_whitespace() {
                if !tags.contains_key(name) {
                    remaining = remaining
                        .checked_sub((name.len() + std::mem::size_of::<Tag>()) as u64)
                        .context("Anki tag directory exceeds the package limit")?;
                    tags.insert(name.to_owned(), Tag::default());
                }
            }
        }
        Ok(Self {
            tags,
            deck_options: None,
            scheduling: None,
            models,
            configs,
            notes,
        })
    }

    pub(super) fn save(&self, tx: &crate::sqlite_store::WriteTx<'_>, package: &str) -> Result<()> {
        // Keep original package revisions immutable across repeated imports.
        tx.execute(
            "INSERT INTO anki_source_packages(package) VALUES(?1) ON CONFLICT DO NOTHING",
            [package],
        )?;
        let mut tag_row = tx.prepare(
            "INSERT INTO anki_package_tags(package,name,usn,collapsed,config)
            VALUES(?1,?2,?3,?4,?5) ON CONFLICT DO NOTHING",
        )?;
        for (name, tag) in &self.tags {
            tag_row.execute(params![package, name, tag.usn, tag.collapsed, tag.config])?;
        }
        let mut model_row = tx.prepare(
            "INSERT INTO anki_note_types(package,source_id,definition) VALUES(?1,?2,?3) ON CONFLICT(package,source_id) DO NOTHING",
        )?;
        for (id, definition) in &self.models {
            model_row.execute(params![package, id, definition])?;
        }
        let mut config_row = tx.prepare(
            "INSERT INTO anki_note_type_configs(package,model_id,part,ordinal,name,modified_secs,usn,config)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(package,model_id,part,ordinal) DO NOTHING"
        )?;
        for config in &self.configs {
            config_row.execute(params![
                package,
                config.model,
                config.part,
                config.ordinal,
                config.name,
                config.modified,
                config.usn,
                config.bytes
            ])?;
        }
        let mut note_row = tx.prepare("INSERT INTO anki_notes(package,guid,source_id,model_id,modified_secs,usn,checksum,flags,sort_value,data,tags,fields)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(package,guid) DO NOTHING")?;
        for n in &self.notes {
            note_row.execute(params![
                package,
                n.guid,
                n.id,
                n.model,
                n.modified,
                n.usn,
                n.checksum,
                n.flags,
                n.sort_value,
                n.data,
                n.tags,
                n.fields
            ])?;
        }
        Ok(())
    }
}

// Bound the total source payload and the number of short records before
// copying values out of the untrusted database. A small database file does
// not by itself bound the memory occupied by millions of decoded records.
pub(super) fn charge_row(remaining: &mut u64, row: &Row<'_>) -> Result<()> {
    let mut bytes = std::mem::size_of::<Note>() as u64;
    for column in 0..row.as_ref().column_count() {
        if let ValueRef::Text(value) | ValueRef::Blob(value) = row.get_ref(column)? {
            bytes += value.len() as u64;
        }
    }
    *remaining = remaining
        .checked_sub(bytes)
        .context("Anki source records exceed the package limit")?;
    Ok(())
}

pub(super) fn require_table(db: &Connection, name: &str) -> Result<()> {
    ensure!(
        crate::untrusted_sqlite::is_regular_table(db, name)?,
        "Expected a standard Anki {name} table"
    );
    Ok(())
}

fn legacy_models(db: &Connection, remaining: &mut u64) -> Result<BTreeMap<i64, String>> {
    // Keep the entire definition, including nonstandard keys and unused
    // templates. Do not feed it through a struct with a fixed set of fields.
    let mut stmt = db.prepare("SELECT m.key,m.value FROM col,json_each(col.models) m")?;
    let mut rows = stmt.query([])?;
    let mut models = BTreeMap::new();
    while let Some(row) = rows.next()? {
        charge_row(remaining, row)?;
        let id = row.get_ref(0)?.as_str()?.parse()?;
        let definition: String = row.get(1)?;
        let previous = models.insert(id, definition);
        ensure!(previous.is_none(), "Duplicate Anki note type {id}");
    }
    Ok(models)
}

// The columns below are the common, directly usable model projection. The
// original protobuf for each part is saved verbatim, including unknown tags.
#[derive(Message)]
struct TypeConfig {
    #[prost(int32, tag = "1")]
    kind: i32,
    #[prost(uint32, tag = "2")]
    sort_field: u32,
    #[prost(string, tag = "3")]
    css: String,
    #[prost(string, tag = "5")]
    latex_pre: String,
    #[prost(string, tag = "6")]
    latex_post: String,
    #[prost(bool, tag = "7")]
    latex_svg: bool,
}

#[derive(Message)]
struct FieldConfig {
    #[prost(bool, tag = "1")]
    sticky: bool,
    #[prost(bool, tag = "2")]
    rtl: bool,
    #[prost(string, tag = "3")]
    font: String,
    #[prost(uint32, tag = "4")]
    size: u32,
    #[prost(string, tag = "5")]
    description: String,
    #[prost(bool, tag = "6")]
    plain_text: bool,
    #[prost(bool, tag = "7")]
    collapsed: bool,
    #[prost(bool, tag = "8")]
    exclude_from_search: bool,
    #[prost(int64, optional, tag = "9")]
    id: Option<i64>,
    #[prost(uint32, optional, tag = "10")]
    tag: Option<u32>,
    #[prost(bool, tag = "11")]
    prevent_deletion: bool,
}

#[derive(Message)]
struct TemplateConfig {
    #[prost(string, tag = "1")]
    question: String,
    #[prost(string, tag = "2")]
    answer: String,
    #[prost(string, tag = "3")]
    browser_question: String,
    #[prost(string, tag = "4")]
    browser_answer: String,
    #[prost(int64, tag = "5")]
    deck: i64,
    #[prost(string, tag = "6")]
    browser_font: String,
    #[prost(uint32, tag = "7")]
    browser_size: u32,
    #[prost(int64, optional, tag = "8")]
    id: Option<i64>,
}

fn modern_models(
    db: &Connection,
    configs: &mut Vec<Config>,
    remaining: &mut u64,
) -> Result<BTreeMap<i64, String>> {
    for name in ["notetypes", "fields", "templates"] {
        require_table(db, name)?;
    }
    let mut parts = BTreeMap::new();
    let mut stmt = db.prepare("SELECT id,name,mtime_secs,usn,config FROM notetypes")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        charge_row(remaining, row)?;
        let id: i64 = row.get(0)?;
        let bytes: Vec<u8> = row.get(4)?;
        let config = TypeConfig::decode(bytes.as_slice())?;
        let name: String = row.get(1)?;
        let modified: i64 = row.get(2)?;
        let usn: i64 = row.get(3)?;
        let model = json!({
            "id": id, "name": name, "mod": modified, "usn": usn,
            "type": config.kind, "sortf": config.sort_field, "css": config.css,
            "latexPre": config.latex_pre, "latexPost": config.latex_post,
            "latexsvg": config.latex_svg, "flds": [], "tmpls": [],
        });
        ensure!(
            parts.insert(id, model).is_none(),
            "Duplicate Anki note type {id}"
        );
        configs.push(Config {
            model: id,
            part: "model",
            ordinal: 0,
            name,
            modified: Some(modified),
            usn: Some(usn),
            bytes,
        });
    }
    for (part, key, sql) in [
        (
            "field",
            "flds",
            "SELECT ntid,ord,name,config,NULL,NULL FROM fields ORDER BY ntid,ord",
        ),
        (
            "template",
            "tmpls",
            "SELECT ntid,ord,name,config,mtime_secs,usn FROM templates ORDER BY ntid,ord",
        ),
    ] {
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            charge_row(remaining, row)?;
            let id: i64 = row.get(0)?;
            let ordinal: i64 = row.get(1)?;
            let name: String = row.get(2)?;
            let bytes: Vec<u8> = row.get(3)?;
            let modified: Option<i64> = row.get(4)?;
            let usn: Option<i64> = row.get(5)?;
            configs.push(Config {
                model: id,
                part,
                ordinal,
                name: name.clone(),
                modified,
                usn,
                bytes,
            });
            // Deck exports can include field/template rows from stock models
            // outside the export. Keep the source rows without inventing a model.
            let Some(model) = parts.get_mut(&id) else {
                continue;
            };
            let bytes = row.get_ref(3)?.as_blob()?;
            let value = if part == "field" {
                let f = FieldConfig::decode(bytes)?;
                json!({
                    "name": name, "ord": ordinal, "id": f.id, "sticky": f.sticky,
                    "rtl": f.rtl, "font": f.font, "size": f.size, "description": f.description,
                    "plainText": f.plain_text, "collapsed": f.collapsed,
                    "excludeFromSearch": f.exclude_from_search, "tag": f.tag,
                    "preventDeletion": f.prevent_deletion,
                })
            } else {
                let t = TemplateConfig::decode(bytes)?;
                json!({
                    "name": name, "ord": ordinal, "id": t.id, "mod": modified, "usn": usn,
                    "qfmt": t.question, "afmt": t.answer, "bqfmt": t.browser_question,
                    "bafmt": t.browser_answer, "did": (t.deck != 0).then_some(t.deck),
                    "bfont": t.browser_font, "bsize": t.browser_size,
                })
            };
            model[key]
                .as_array_mut()
                .context("Expected model part array")?
                .push(value);
        }
    }
    Ok(parts
        .into_iter()
        .map(|(id, model)| (id, model.to_string()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::anki::{
        flashcards::{PreparedCard, RenderedPackage},
        sqlite::save_rendered_package,
    };

    fn source(value: &str) -> Result<SourceModel> {
        let db = Connection::open_in_memory()?;
        db.execute_batch(r#"CREATE TABLE col(ver, models, tags);
            INSERT INTO col VALUES(11,'{"10":{"id":10,"name":"Custom","css":".card{}","flds":[],"tmpls":[],"extra":"kept"}}','{}');
            CREATE TABLE notes(id,guid,mid,mod,usn,csum,flags,sfld,data,tags,flds);"#)?;
        db.execute(
            "INSERT INTO notes VALUES(1,'word',10,3,-1,42,0,17,'metadata',' Mixed::CASE,A ',?1)",
            [value],
        )?;
        SourceModel::from_db(&db)
    }

    fn rendered(package: &str, count: usize) -> RenderedPackage {
        let deck = "Words".to_owned();
        RenderedPackage {
            package: package.into(),
            decks: vec![(deck.clone(), count)],
            media: vec![],
            seen: BTreeMap::from([(deck.clone(), 1)]),
            cards: vec![super::super::flashcards::PackageCard::Prepared(
                PreparedCard {
                    audio: None,
                    deck,
                    signature: "anki:word:1".into(),
                    guid: "word".into(),
                    payload: json!({"kind":"anki","prompt":"Word"}),
                    tags: vec!["initial".into()],
                    css: "".into(),
                    front: "q".into(),
                    back: "a".into(),
                    template_number: 1,
                },
            )],
        }
    }

    #[tokio::test]
    async fn native_faces_use_the_persisted_model_and_render_errors_roll_back() -> Result<()> {
        use super::super::{
            flashcards::{PackageCard, Side},
            native_package::SourceCard,
            sqlite::card_face,
        };
        let dir = tempfile::tempdir()?;
        let store = crate::library::open(dir.path().join("library.sqlite")).await?;
        let mut model = source("Question\x1f<b>42 &amp; 1</b>")?;
        model.models.insert(10,json!({
            "name":"Math","type":0,"css":".card {color:red}",
            "flds":[{"ord":0,"name":"Front"},{"ord":1,"name":"Back"}],
            "tmpls":[{"ord":0,"name":"Typed","qfmt":"{{Front}} {{CardID}} {{type:Back}}","afmt":"{{FrontSide}}"}]
        }).to_string());
        let package = |hash| {
            let mut p = rendered(hash, 1);
            p.cards = vec![PackageCard::Source(SourceCard {
                home_id: 1,
                source_id: 1,
                new_position: None,
                deck: "Words".into(),
                guid: "word".into(),
                number: 1,
                flags: 0,
            })];
            p
        };
        save_rendered_package(&store, package("first"), Some(model)).await?;
        let bad = source("unrenderable")?;
        assert!(
            save_rendered_package(&store, package("broken"), Some(bad))
                .await
                .is_err()
        );
        let id = store
            .read(|db| -> Result<_> {
                assert_eq!(
                    db.query_row("SELECT count(*) FROM anki_source_packages", [], |r| r
                        .get::<_, i64>(0))?,
                    1
                );
                Ok(db
                    .query_row("SELECT card_id FROM anki_card_notes", [], |r| {
                        r.get::<_, crate::sqlite_store::codec::Id>(0)
                    })?
                    .0)
            })
            .await?;
        let back = card_face(&store, id, Side::Back).await?.unwrap();
        assert_eq!(
            back.content,
            "Question 1 <div class=\"typeGood\">42 &amp; 1</div>"
        );
        assert_eq!(back.css, ".card {color:red}");
        store.close().await
    }

    #[tokio::test]
    async fn whole_collection_fills_a_partial_source_and_merges_local_tag_edits() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = crate::library::open(dir.path().join("library.sqlite")).await?;
        store
            .write(|tx| -> Result<()> {
                tx.execute("INSERT INTO anki_source_packages VALUES('first')", [])?;
                Ok(())
            })
            .await?;
        for (hash, names) in [
            ("first", "keep removed obsolete"),
            ("updated", "keep removed incoming"),
            ("updated", "keep removed incoming"),
        ] {
            let mut model = source(hash)?;
            model.notes[0].tags = names.to_owned();
            let mut pack = rendered(hash, 1);
            let super::super::flashcards::PackageCard::Prepared(ref mut card) = pack.cards[0]
            else {
                unreachable!()
            };
            card.tags = names.split_whitespace().map(str::to_owned).collect();
            save_rendered_package(&store, pack, Some(model)).await?;
            if hash == "first" {
                store.write(|tx| -> Result<()> {
                    tx.execute("UPDATE learning_cards SET tags='[\"keep\",\"mine\",\"obsolete\"]',tags_version=1,review_count=3",[])?;
                    Ok(())
                }).await?;
                use crate::{
                    learning::{RemoveCards, sqlite},
                    sqlite_store::codec::Id,
                };
                let (deck, version, card) = store.read(|db| -> Result<_> {
                    Ok(db.query_row("SELECT d.id,d.version,dc.card_id FROM decks d JOIN deck_cards dc ON dc.deck_id=d.id",
                        [], |r| Ok((r.get::<_,Id>(0)?.0,r.get(1)?,r.get::<_,Id>(2)?.0)))?)
                }).await?;
                sqlite::remove_cards(
                    &store,
                    deck,
                    RemoveCards {
                        expected_version: version,
                        card_ids: vec![card],
                    },
                )
                .await
                .unwrap();
            }
        }
        store
            .read(|db| -> Result<()> {
                assert_eq!(
                    db.query_row("SELECT count(*) FROM deck_cards", [], |r| r
                        .get::<_, usize>(0))?,
                    0
                );
                let (tags, version, reviews, fields): (String, i64, i64, String) = db.query_row(
                    "SELECT c.tags,c.tags_version,c.review_count,n.fields FROM learning_cards c
                 JOIN anki_card_notes l ON c.id=l.card_id JOIN anki_notes n USING(package,guid)",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )?;
                assert_eq!(
                    serde_json::from_str::<Vec<String>>(&tags)?,
                    ["incoming", "keep", "mine"]
                );
                assert_eq!((version, reviews, fields.as_str()), (2, 3, "updated"));
                Ok(())
            })
            .await?;
        store.close().await
    }

    #[tokio::test]
    async fn reimport_links_existing_card_and_failure_rolls_back_source_and_faces() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = crate::library::open(dir.path().join("library.sqlite")).await?;
        save_rendered_package(&store, rendered("first", 1), Some(source("old")?)).await?;
        store
            .write(|tx| -> Result<()> {
                tx.execute(
                    "UPDATE learning_cards SET review_count=8,tags='[\"mine\"]'",
                    [],
                )?;
                // A card transferred from the rendered-only schema has no source link.
                tx.execute("DELETE FROM anki_card_notes", [])?;
                Ok(())
            })
            .await?;
        for package in ["second", "second"] {
            save_rendered_package(
                &store,
                rendered(package, 1),
                Some(source(" <b>new</b>\x1f\x1f")?),
            )
            .await?;
        }
        let failure =
            save_rendered_package(&store, rendered("incomplete", 2), Some(source("invalid")?))
                .await;
        assert!(failure.unwrap_err().to_string().contains("Incomplete deck"));
        store
            .read(|db| -> Result<()> {
                let row = db.query_row(
                    "SELECT f.package,l.package,n.fields,n.tags,n.sort_value,c.review_count,c.tags
                FROM learning_cards c JOIN anki_card_notes l ON l.card_id=c.id
                JOIN anki_notes n ON (n.package,n.guid)=(l.package,l.guid)
                JOIN anki_card_faces f ON f.card_id=c.id",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                            r.get::<_, i64>(4)?,
                            r.get::<_, i64>(5)?,
                            r.get::<_, String>(6)?,
                        ))
                    },
                )?;
                assert_eq!(
                    row,
                    (
                        "second".into(),
                        "second".into(),
                        " <b>new</b>\x1f\x1f".into(),
                        " Mixed::CASE,A ".into(),
                        17,
                        8,
                        "[\"mine\"]".into()
                    )
                );
                for table in ["anki_source_packages", "anki_note_types", "anki_notes"] {
                    assert_eq!(
                        db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                            .get::<_, i64>(0))?,
                        2
                    );
                }
                Ok(())
            })
            .await?;
        store.close().await
    }
}
