//! Parity of Anki packages on PostgreSQL and on a library transferred from
//! it: deck exports and their imports, rendered Anki packages, and the
//! faces and media of their cards. The answers of every call and the rows
//! they leave behind are compared.
//!
//! The seed is the card search seed: decision decks, and an Anki card in
//! Zeta. A stand-in renderer copies a prepared rendered package where the
//! PostgreSQL importer reads it. SQLite consumes the same staged fixture to
//! compare persistence. The fidelity corpus exercises the native SQLite import path.
//! Nothing here talks to AnkiConnect.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::seed,
    parity::{self, MISSING_GNUBG, Transcript},
    positions_tests::seed_positions,
    study_tests::{MISSING, record, seed_study},
};
use crate::{
    configuration::ConfigurationLocale,
    domain_error::DomainError,
    facade::BackendFacade,
    learning::{CardKind, CardQuery, EditCardTags, Side, TagCard},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The fingerprint of the rendered packages.
const PACKAGE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfirst";
const GIF: &[u8] = b"GIF89a-first";

/// Folders the scenario writes to, the same for both stores.
struct Folders {
    /// Exported packages.
    exports: PathBuf,
    /// The rendered package the stand-in renderer copies.
    rendered: PathBuf,
    /// An Anki package for the renderer: only a collection.
    package: PathBuf,
}

/// The notes of the package at `path`, with their modification times.
fn notes(path: &Path) -> BTreeMap<String, (i64, Value)> {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut collection = Vec::new();
    archive
        .by_name("collection.anki2")
        .unwrap()
        .read_to_end(&mut collection)
        .unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), collection).unwrap();
    let db = rusqlite::Connection::open(file.path()).unwrap();
    let mut notes = BTreeMap::new();
    let mut statement = db
        .prepare("SELECT guid, mod, tags, flds FROM notes ORDER BY guid")
        .unwrap();
    let mut rows = statement.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        let guid: String = row.get(0).unwrap();
        let fields: String = row.get(3).unwrap();
        notes.insert(
            guid,
            (
                row.get(1).unwrap(),
                json!({"tags": row.get::<_, String>(2).unwrap(), "fields": fields.split('\x1f').collect::<Vec<_>>()}),
            ),
        );
    }
    let images = (0..archive.len())
        .map(|index| {
            let file = archive.by_index(index).unwrap();
            json!([file.name(), file.size()])
        })
        .collect::<Vec<_>>();
    notes.insert(String::new(), (0, json!(images)));
    notes
}

/// Export `deck` to `name`.apkg and record its notes without their times.
async fn export(
    facade: &BackendFacade,
    t: &mut Transcript,
    folders: &Folders,
    name: &str,
    deck: Uuid,
) -> Option<BTreeMap<String, (i64, Value)>> {
    let path = folders.exports.join(format!("{name}.apkg"));
    let exported = record(
        t,
        &format!("export {name}"),
        facade
            .export_deck_apkg_to_path(deck, Some(ConfigurationLocale::En), &path)
            .await
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned()),
    );
    exported.ok()?;
    let notes = notes(&path);
    let shown = notes
        .iter()
        .map(|(guid, (_, note))| (guid.clone(), note.clone()))
        .collect::<BTreeMap<_, _>>();
    t.step::<Value>(&format!("notes of {name}"), Ok(json!(shown)))
        .unwrap();
    Some(notes)
}

/// Which notes of `after` kept their modification time from `before`, and
/// which moved on.
fn kept(before: &BTreeMap<String, (i64, Value)>, after: &BTreeMap<String, (i64, Value)>) -> Value {
    json!(
        after
            .iter()
            .filter(|(guid, _)| !guid.is_empty())
            .map(|(guid, (modified, _))| {
                let previous = before[guid].0;
                let change = match modified.cmp(&previous) {
                    std::cmp::Ordering::Equal => "kept",
                    std::cmp::Ordering::Greater => "later",
                    std::cmp::Ordering::Less => "earlier",
                };
                (guid.clone(), change)
            })
            .collect::<BTreeMap<_, _>>()
    )
}

/// A refused package: its name, decks, media and cards.
type Refusal<'a> = (&'a str, Value, Vec<(&'a str, &'a [u8])>, Vec<Value>);

fn card(deck: &str, guid: &str, template: i32, front: &str, tags: &[&str]) -> Value {
    json!({
        "deck": deck, "guid": guid, "template_number": template, "prompt": format!("{guid} prompt"),
        "tags": tags, "css": ".card { color: navy; }", "front": front, "back": format!("{front} answer")
    })
}

/// Make the rendered package hold `decks`, the `media` files and `cards`.
fn render(
    folders: &Folders,
    package: &str,
    decks: Value,
    media: &[(&str, &[u8])],
    cards: &[Value],
) {
    let _ = std::fs::remove_dir_all(&folders.rendered);
    std::fs::create_dir_all(folders.rendered.join("media")).unwrap();
    std::fs::write(
        folders.rendered.join("manifest.json"),
        json!({"package": package, "decks": decks}).to_string(),
    )
    .unwrap();
    for (name, bytes) in media {
        std::fs::write(folders.rendered.join("media").join(name), bytes).unwrap();
    }
    let mut file = std::fs::File::create(folders.rendered.join("cards.jsonl")).unwrap();
    for card in cards {
        writeln!(file, "{card}").unwrap();
    }
}

async fn import_rendered(
    facade: &BackendFacade,
    t: &mut Transcript,
    folders: &Folders,
    name: &str,
) {
    let result = if facade.state().library().is_some() {
        crate::learning::anki_flashcards::import_staged_fixture(
            facade.state(),
            &folders.rendered,
            &folders.package,
        )
        .await
    } else {
        facade.import_anki_package_from_path(&folders.package).await
    };
    record(t, name, result).ok();
}

fn face(
    outcome: Result<crate::learning::AnkiCardFaceParts, DomainError>,
) -> Result<Value, DomainError> {
    outcome.map(|face| {
        json!({
            "package": face.package, "css": face.css, "content": face.content,
            "template_number": face.template_number
        })
    })
}

fn deck_id(decks: &[crate::learning::Deck], name: &str) -> Uuid {
    decks
        .iter()
        .find(|deck| deck.name == name)
        .unwrap_or_else(|| panic!("deck {name}"))
        .id
}

async fn decks(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
) -> Vec<crate::learning::Deck> {
    // Decks one import creates share their creation time: their order
    // follows their random ids.
    let decks = facade.list_decks().await.map(|mut decks| {
        decks.sort_by(|a, b| a.name.cmp(&b.name));
        decks
    });
    record(t, name, decks).unwrap()
}

async fn anki(facade: &BackendFacade, t: &mut Transcript, folders: &Folders) {
    let listed = decks(facade, t, "decks").await;
    let zeta = deck_id(&listed, "Zeta");
    let alpha = deck_id(&listed, "alpha");

    // Exports. Alpha holds a card and a separately stored copy of the same
    // decision: its package holds one note for the pair.
    let rollouts = deck_id(&listed, "Rollouts");
    let alpha_cards = record(
        t,
        "cards of alpha",
        facade
            .search_cards(
                Some(alpha),
                CardQuery {
                    limit: Some(100),
                    ..CardQuery::default()
                },
            )
            .await,
    )
    .unwrap();
    let alpha_notes = export(facade, t, folders, "alpha", alpha)
        .await
        .expect("alpha exports");
    // The copy shares its card's note; the media list is the extra entry.
    let decisions = alpha_cards.items.len() - 1;
    assert_eq!(alpha_notes.len(), decisions + 1);
    let first = export(facade, t, folders, "Rollouts", rollouts)
        .await
        .unwrap();
    export(
        facade,
        t,
        folders,
        "Rollout copies",
        deck_id(&listed, "Rollout copies"),
    )
    .await;
    export(facade, t, folders, "Zeta", zeta).await;
    export(facade, t, folders, "missing", MISSING).await;
    let empty = record(t, "create Empty", facade.create_deck("Empty".into()).await)
        .unwrap()
        .id;
    export(facade, t, folders, "Empty", empty).await;
    let again = export(facade, t, folders, "Rollouts", rollouts)
        .await
        .unwrap();
    t.step::<Value>("Rollouts exported again", Ok(kept(&first, &again)))
        .unwrap();
    // A changed card's note moves on; the others keep their time.
    let page = record(
        t,
        "a card of Rollouts",
        facade
            .search_cards(
                Some(rollouts),
                CardQuery {
                    limit: Some(1),
                    ..CardQuery::default()
                },
            )
            .await,
    )
    .unwrap();
    let changed = &page.items[0].card;
    record(
        t,
        "tag a card of Rollouts",
        facade
            .update_card_tags(EditCardTags {
                cards: vec![TagCard {
                    id: changed.id,
                    tags_version: changed.tags_version,
                }],
                add: vec!["exported::again".into()],
                remove: vec![],
            })
            .await,
    )
    .unwrap();
    // Anki's modification times are seconds.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let tagged = export(facade, t, folders, "Rollouts", rollouts)
        .await
        .unwrap();
    t.step::<Value>("Rollouts exported after a tag", Ok(kept(&again, &tagged)))
        .unwrap();

    // Imports of exported decks.
    let imported = record(
        t,
        "create Imported",
        facade.create_deck("Imported".into()).await,
    )
    .unwrap()
    .id;
    for (name, deck) in [
        ("Rollouts", imported),
        ("Rollout copies", imported),
        ("Rollouts", imported),
        ("Rollout copies", empty),
        ("Rollouts", MISSING),
        ("Empty", imported),
        ("alpha", imported),
    ] {
        let path = folders.exports.join(format!("{name}.apkg"));
        record(
            t,
            &format!("import {name}"),
            facade.import_deck_apkg_from_path(deck, &path).await,
        )
        .ok();
    }
    let not_a_package = folders.exports.join("notes.txt");
    std::fs::write(&not_a_package, "not a package").unwrap();
    for (name, path) in [
        ("a text file", not_a_package),
        ("a missing file", folders.exports.join("missing.apkg")),
        ("a folder", folders.exports.clone()),
    ] {
        record(
            t,
            &format!("import {name}"),
            facade.import_deck_apkg_from_path(imported, &path).await,
        )
        .ok();
    }

    // Rendered Anki packages.
    let vocabulary = [
        card(
            "Vocabulary::Basics",
            "word-1",
            1,
            "<p>Hund</p><img src=\"a.png\">",
            &["Lang,German", "noun"],
        ),
        card(
            "Vocabulary::Basics",
            "word-1",
            2,
            "<p>dog</p>",
            &["Lang::German"],
        ),
        card("Kanji", "kanji-1", 1, "<p>犬</p><img src=\"b.gif\">", &[]),
    ];
    render(
        folders,
        PACKAGE,
        json!([{"name": "Vocabulary::Basics", "cards": 2}, {"name": "Kanji", "cards": 1}]),
        &[("a.png", PNG), ("b.gif", GIF)],
        &vocabulary,
    );
    import_rendered(facade, t, folders, "import vocabulary").await;
    decks(facade, t, "decks after the vocabulary").await;
    // Cards one import creates share their due time: their order follows
    // their random ids.
    let found = facade
        .search_cards(
            None,
            CardQuery {
                kind: Some(CardKind::Anki),
                limit: Some(100),
                ..CardQuery::default()
            },
        )
        .await
        .map(|mut page| {
            page.items.sort_by(|a, b| {
                (&a.card.prompt, &a.browse.card_tags).cmp(&(&b.card.prompt, &b.browse.card_tags))
            });
            page
        });
    let cards = record(t, "Anki cards", found).unwrap();
    for item in &cards.items {
        for side in [Side::Front, Side::Back] {
            t.step(
                &format!("{side:?} face"),
                face(facade.get_anki_card_face_parts(item.card.id, side).await),
            )
            .ok();
        }
        record(
            t,
            "front face document",
            facade.get_anki_card_face_html(item.card.id, "front").await,
        )
        .ok();
    }
    t.step(
        "face of a decision card",
        face(
            facade
                .get_anki_card_face_parts(changed.id, Side::Front)
                .await,
        ),
    )
    .ok();
    t.step(
        "face of a missing card",
        face(facade.get_anki_card_face_parts(MISSING, Side::Back).await),
    )
    .ok();
    record(
        t,
        "a face's side",
        facade
            .get_anki_card_face_html(cards.items[0].card.id, "sideways")
            .await,
    )
    .ok();
    for (package, name) in [
        (PACKAGE.to_owned(), "a.png"),
        (PACKAGE.to_uppercase(), "b.gif"),
        (PACKAGE.to_owned(), "missing.png"),
        ("f".repeat(64), "a.png"),
    ] {
        t.step(
            &format!("media {name}"),
            facade
                .get_anki_media_blob(&package, name)
                .await
                .map(|blob| json!([blob.content_type, blob.bytes])),
        )
        .ok();
    }

    // Again, with a changed prompt, a changed back, new and changed media,
    // and a new card in Kanji from a second package.
    let mut changed_vocabulary = vocabulary.clone();
    changed_vocabulary[0]["prompt"] = json!("word-1 prompt, reworded");
    changed_vocabulary[1]["back"] = json!("<p>the dog</p>");
    render(
        folders,
        PACKAGE,
        json!([{"name": "Vocabulary::Basics", "cards": 2}, {"name": "Kanji", "cards": 1}]),
        &[
            ("a.png", b"\x89PNG\r\n\x1a\nchanged"),
            ("c.webp", b"RIFF0000WEBPmore"),
        ],
        &changed_vocabulary,
    );
    import_rendered(facade, t, folders, "import vocabulary again").await;
    let second = "f".repeat(64);
    render(
        folders,
        &second,
        json!([{"name": "Kanji", "cards": 2}, {"name": "Radicals", "cards": 1}]),
        &[("a.png", PNG)],
        &[
            // Unchanged but for its package.
            card("Kanji", "kanji-1", 1, "<p>犬</p><img src=\"b.gif\">", &[]),
            card("Kanji", "kanji-2", 1, "<p>猫</p>", &["animals"]),
            card("Radicals", "radical-1", 1, "<p>⺨</p>", &[]),
        ],
    );
    import_rendered(facade, t, folders, "import kanji").await;
    // The same package changes nothing.
    import_rendered(facade, t, folders, "import kanji again").await;

    // Packages that are refused, and leave nothing behind.
    let one = json!([{"name": "Refused", "cards": 1}]);
    let refused: [Refusal<'_>; 9] = [
        (
            "an unknown deck",
            one.clone(),
            vec![],
            vec![card("Elsewhere", "x", 1, "Q", &[])],
        ),
        (
            "an incomplete deck",
            json!([{"name": "Refused", "cards": 2}]),
            vec![],
            vec![card("Refused", "x", 1, "Q", &[])],
        ),
        (
            "a repeated card",
            json!([{"name": "Refused", "cards": 2}]),
            vec![],
            vec![
                card("Refused", "x", 1, "Q", &[]),
                card("Refused", "x", 1, "Q", &[]),
            ],
        ),
        (
            "an empty guid",
            one.clone(),
            vec![],
            vec![card("Refused", "", 1, "Q", &[])],
        ),
        (
            "unsupported media",
            one.clone(),
            vec![("notes.txt", b"plain text")],
            vec![card("Refused", "x", 1, "Q", &[])],
        ),
        (
            "a deck twice",
            json!([{"name": "Refused", "cards": 1}, {"name": "Refused", "cards": 1}]),
            vec![],
            vec![card("Refused", "x", 1, "Q", &[])],
        ),
        (
            "an empty deck",
            json!([{"name": "Refused", "cards": 0}]),
            vec![],
            vec![],
        ),
        (
            "a long deck name",
            json!([{"name": "D".repeat(121), "cards": 1}]),
            vec![],
            vec![card(&"D".repeat(121), "x", 1, "Q", &[])],
        ),
        (
            "an invalid fingerprint",
            one.clone(),
            vec![],
            vec![card("Refused", "x", 1, "Q", &[])],
        ),
    ];
    for (name, decks, media, cards) in refused {
        let package = if name == "an invalid fingerprint" {
            "xyz"
        } else {
            PACKAGE
        };
        render(folders, package, decks, &media, &cards);
        import_rendered(facade, t, folders, &format!("import {name}")).await;
    }
    // Kanji holds two cards: a thousand more exceed its capacity.
    let full = (0..1000)
        .map(|n| card("Kanji", &format!("many-{n}"), 1, "Q", &[]))
        .collect::<Vec<_>>();
    render(
        folders,
        PACKAGE,
        json!([{"name": "Kanji", "cards": 1000}]),
        &[],
        &full,
    );
    import_rendered(facade, t, folders, "import too many cards").await;
    // A deck the import created, deleted: the next import creates it again.
    let listed = decks(facade, t, "decks after kanji").await;
    let radicals = listed.iter().find(|deck| deck.name == "Radicals").unwrap();
    record(
        t,
        "delete Radicals",
        facade.delete_deck(radicals.id, radicals.version).await,
    )
    .unwrap();
    render(
        folders,
        &second,
        json!([{"name": "Radicals", "cards": 1}]),
        &[],
        &[card("Radicals", "radical-1", 1, "<p>⺨</p>", &[])],
    );
    import_rendered(facade, t, folders, "import radicals again").await;
    decks(facade, t, "decks at the end").await;
}

/// The rows the scenario writes, by name and value rather than id.
const TABLES: [(&str, &str, &str); 7] = [
    (
        "decks",
        "SELECT json_build_array(d.name, d.version,
             (SELECT count(*) FROM deck_cards dc WHERE dc.deck_id = d.id))::text
         FROM decks d ORDER BY d.name COLLATE \"C\"",
        "SELECT json_array(d.name, d.version,
             (SELECT count(*) FROM deck_cards dc WHERE dc.deck_id = d.id))
         FROM decks d ORDER BY d.name",
    ),
    (
        "memberships",
        "SELECT json_build_array(d.name, c.signature)::text
         FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id
             JOIN learning_cards c ON c.id = dc.card_id
         ORDER BY d.name COLLATE \"C\", c.signature COLLATE \"C\"",
        "SELECT json_array(d.name, c.signature)
         FROM deck_cards dc JOIN decks d ON d.id = dc.deck_id
             JOIN learning_cards c ON c.id = dc.card_id
         ORDER BY d.name, c.signature",
    ),
    (
        "cards",
        "SELECT json_build_array(c.signature, c.version, c.tags_version, to_json(c.tags),
             CASE WHEN c.payload->>'kind' = 'anki' THEN c.payload END,
             c.updated_at > c.created_at)::text
         FROM learning_cards c ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, c.version, c.tags_version, json(c.tags),
             iif(c.payload ->> 'kind' = 'anki', json(c.payload), NULL),
             json(iif(c.updated_at > c.created_at, 'true', 'false')))
         FROM learning_cards c ORDER BY c.signature",
    ),
    (
        "faces",
        "SELECT json_build_array(c.signature, f.package, f.css, f.front, f.back,
             f.template_number)::text
         FROM anki_card_faces f JOIN learning_cards c ON c.id = f.card_id
         ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, f.package, f.css, f.front, f.back, f.template_number)
         FROM anki_card_faces f JOIN learning_cards c ON c.id = f.card_id
         ORDER BY c.signature",
    ),
    (
        "media",
        "SELECT json_build_array(package, name, content_type, encode(content, 'hex'))::text
         FROM anki_media ORDER BY package COLLATE \"C\", name COLLATE \"C\"",
        "SELECT json_array(package, name, content_type, lower(hex(content)))
         FROM anki_media ORDER BY package, name",
    ),
    (
        "source decks",
        "SELECT json_build_array(s.source_name, d.name)::text
         FROM anki_source_decks s JOIN decks d ON d.id = s.deck_id
         ORDER BY s.source_name COLLATE \"C\"",
        "SELECT json_array(s.source_name, d.name)
         FROM anki_source_decks s JOIN decks d ON d.id = s.deck_id ORDER BY s.source_name",
    ),
    (
        "exports",
        "SELECT json_build_array(c.signature, e.fingerprint)::text
         FROM learning_card_exports e JOIN learning_cards c ON c.id = e.card_id
         ORDER BY c.signature COLLATE \"C\"",
        "SELECT json_array(c.signature, e.fingerprint)
         FROM learning_card_exports e JOIN learning_cards c ON c.id = e.card_id
         ORDER BY c.signature",
    ),
];

/// Every table holds rows at the end: an empty one checks nothing.
fn covered(name: &str, rows: &[Value]) {
    assert!(!rows.is_empty(), "{name} has no rows");
}

/// A renderer standing in for Anki's: it copies `rendered` to the folder
/// after `--render-to`.
fn renderer(folder: &Path, rendered: &Path) -> PathBuf {
    let script = folder.join("renderer");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nwhile [ \"$#\" -gt 0 ]; do\n  if [ \"$1\" = --render-to ]; then out=\"$2\"; fi\n  shift\ndone\ncp -R '{}/.' \"$out/\"\n",
            rendered.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[sqlx::test]
async fn anki_packages_match_postgres(pool: PgPool) {
    seed(&pool).await;
    seed_positions(&pool).await;
    seed_study(&pool).await;

    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        exports: folder.path().join("exports"),
        rendered: folder.path().join("rendered"),
        package: folder.path().join("upload.apkg"),
    };
    std::fs::create_dir(&folders.exports).unwrap();
    // The stand-in renderer below supplies the faces. Give the native reader
    // real source notes for the same GUIDs, including the capacity test.
    let path = folder.path().join("collection.sqlite");
    let source = rusqlite::Connection::open(&path).unwrap();
    source.execute_batch(r#"CREATE TABLE col(ver INTEGER, models TEXT);
        INSERT INTO col VALUES(11,'{"10":{"id":10,"name":"Vocabulary","type":0,"sortf":0,"css":"","flds":[{"ord":0,"name":"Word"}],"tmpls":[{"ord":0,"name":"Front","qfmt":"{{Word}}","afmt":"{{Word}}"},{"ord":1,"name":"Reverse","qfmt":"{{Word}}","afmt":"{{Word}}"}]}}');
        CREATE TABLE notes(id INTEGER PRIMARY KEY,guid TEXT,mid INTEGER,mod INTEGER,usn INTEGER,csum INTEGER,flags INTEGER,sfld TEXT,data TEXT,tags TEXT,flds TEXT);"#).unwrap();
    for guid in ["word-1", "kanji-1", "kanji-2", "radical-1", "x"]
        .map(String::from)
        .into_iter()
        .chain((0..1000).map(|n| format!("many-{n}")))
    {
        source
            .execute(
                "INSERT INTO notes VALUES(NULL,?1,10,0,0,0,0,?1,'','',?1)",
                [guid],
            )
            .unwrap();
    }
    drop(source);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&folders.package).unwrap());
    zip.start_file("collection.anki2", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&std::fs::read(path).unwrap()).unwrap();
    zip.finish().unwrap();
    let python = renderer(folder.path(), &folders.rendered).into_os_string();
    let configure = |mut state: crate::api::AppState| {
        state.anki_python = Some(python.clone());
        state
    };

    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, configure).await;
    let postgres = BackendFacade::new(configure(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    )));
    let mut expected = Transcript::default();
    Box::pin(anki(&postgres, &mut expected, &folders)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(anki(&library.facade, &mut found, &folders)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        covered(name, &rows);
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    parity::require_same(&found, &expected);
}
