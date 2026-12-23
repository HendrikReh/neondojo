//! Anki packages, rendered cards, their faces and media on the SQLite
//! library.
//!
//! A write holds the library's single write lock, so PostgreSQL's deck and
//! card locks and the package import's advisory lock have no counterpart.
//! Byte order of signatures is SQLite's default `BINARY` collation, the
//! `COLLATE "C"` order PostgreSQL exports in.

#[cfg(test)]
mod conflict_tests;
mod conflicts;
#[cfg(test)]
mod import_tests;
pub(super) mod merged_media;
mod model_merge;
mod preparation;

use crate::domain_error::{DomainError, DomainResult};
use preparation::PreparedSource;

use super::audio::{CardAudio, FaceAudio};
use super::flashcards::{
    AnkiCardFaceParts, AnkiImportCounts, AnkiImportReport, AnkiMediaBlob, ImportedAnkiDeck,
    PreparedCard, RenderedPackage, Side,
};
use crate::{
    learning::{
        CardAnswer, CardContent, MAX_CARDS,
        search::sqlite::answer,
        sqlite::{CARD, bump_decks, card_row, check_deck_capacity},
    },
    sqlite_store::{
        Store, WriteTx,
        codec::{Id, Json, Micros},
    },
};
use anyhow::{Context, ensure};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeMap;
use uuid::Uuid;

fn anki_cards() -> DomainError {
    DomainError::invalid("Use a .ndeck package to export the original imported cards and media")
}

pub(super) struct ExportSnapshot {
    pub name: String,
    pub cards: Vec<(Uuid, CardContent, CardAnswer)>,
    pub order: tokio::sync::OwnedMutexGuard<()>,
}

/// The name of the deck `id` and its cards with their answers, in signature
/// order, for an export. Read in one snapshot: the library needs no lock to
/// keep the deck's membership still while it reads.
pub(super) async fn export_cards(
    library: &Store,
    id: Uuid,
    compatible_copy: bool,
) -> DomainResult<ExportSnapshot> {
    // All decks share the same notes. Serialize only snapshot preparation and
    // stamping, leaving the writer free during rendering and ZIP builds parallel.
    let order = library.anki_export_order.clone().lock_owned().await;
    library
        .read(move |db| {
            let name: String = db
                .query_row("SELECT name FROM decks WHERE id = ?1", [Id(id)], |row| {
                    row.get(0)
                })
                .optional()?
                .ok_or_else(DomainError::missing)?;
            let anki: bool = db.query_row(
                "SELECT EXISTS (SELECT 1 FROM learning_cards c
                     JOIN deck_cards dc ON dc.card_id = c.id
                     WHERE dc.deck_id = ?1 AND (c.payload ->> 'kind' = 'anki' OR (?2=0 AND EXISTS (SELECT 1 FROM anki_card_faces f WHERE f.card_id=c.id))))",
                params![Id(id),compatible_copy],
                |row| row.get(0),
            )?;
            if anki {
                return Err(anki_cards());
            }
            let rows = db
                .prepare(&format!(
                    "SELECT {CARD} FROM learning_cards c JOIN deck_cards dc ON dc.card_id = c.id
                     WHERE dc.deck_id = ?1 ORDER BY c.signature LIMIT ?2"
                ))?
                .query_map(params![Id(id), MAX_CARDS + 1], card_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if rows.len() > MAX_CARDS as usize {
                return Err(DomainError::invalid("Export exceeds 1000 cards"));
            }
            let mut cards = Vec::with_capacity(rows.len());
            for row in rows {
                let content = row.decision().ok_or_else(anki_cards)?.clone();
                let answer = answer(db, &row)?;
                cards.push((row.id, content, answer));
            }
            Ok(ExportSnapshot { name, cards, order })
        })
        .await
}

/// Record each exported card's fingerprint and return the Anki modification
/// time its note carries: the stored one while the fingerprint is
/// unchanged, otherwise a later one than before, `modified` at the least. A
/// card deleted since it was read keeps `modified` and records nothing.
pub(super) async fn record_exports(
    library: &Store,
    _order: tokio::sync::OwnedMutexGuard<()>,
    exports: Vec<(Uuid, String, i64)>,
) -> DomainResult<Vec<i64>> {
    library
        .write(move |tx| {
            let mut modified = Vec::with_capacity(exports.len());
            for (card, fingerprint, candidate) in exports {
                let stored: Option<i64> = tx
                    .query_row(
                        "INSERT INTO learning_card_exports (card_id, fingerprint, modified)
                         SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM learning_cards WHERE id = ?1)
                         ON CONFLICT (card_id) DO UPDATE SET fingerprint = excluded.fingerprint,
                             modified = CASE
                                 WHEN learning_card_exports.fingerprint = excluded.fingerprint
                                 THEN learning_card_exports.modified
                                 ELSE max(learning_card_exports.modified + 1, excluded.modified)
                             END
                         RETURNING modified",
                        params![Id(card), fingerprint, candidate],
                        |row| row.get(0),
                    )
                    .optional()?;
                modified.push(stored.unwrap_or(candidate));
            }
            Ok(modified)
        })
        .await
}

/// [`load_card_face_parts`](super::flashcards::load_card_face_parts) on the
/// library.
pub(super) async fn card_face(
    library: &Store,
    card: Uuid,
    side: Side,
) -> anyhow::Result<Option<AnkiCardFaceParts>> {
    library
        .read(move |db| {
            let face = db
                .query_row(
                    "SELECT f.package, f.css, CASE WHEN ?2 THEN f.back ELSE f.front END, coalesce(p.template_number,f.template_number), l.audio,
                            json_type(c.payload,'$.source.xg2anki') IS 'object'
                     FROM anki_card_faces f JOIN learning_cards c ON c.id=f.card_id LEFT JOIN anki_card_notes l USING(card_id) LEFT JOIN anki_merged_cards p ON p.card_id=f.card_id
                     WHERE f.card_id = ?1",
                    params![Id(card), side == Side::Back],
                    |row| {
                        Ok(AnkiCardFaceParts {
                            xg2anki: row.get(5)?,
                            audio: row.get::<_, Option<Json<CardAudio>>>(4)?
                                .and_then(|Json(clips)| FaceAudio::for_side(clips, side)),
                            package: row.get(0)?,
                            css: row.get(1)?,
                            content: row.get(2)?,
                            template_number: row.get(3)?,
                        })
                    },
                )
                .optional()?;
            let Some(mut face) = face else {
                return Ok(None);
            };
            if face.content.contains("[[type:") {
                let source: Option<(String, String)> = db
                    .query_row(
                        "SELECT coalesce(mm.definition,m.definition),coalesce(p.fields,n.fields) FROM anki_card_notes l
                     LEFT JOIN anki_merged_cards p ON p.card_id=l.card_id LEFT JOIN anki_merged_models mm ON mm.digest=p.model_digest
                     JOIN anki_notes n ON (n.package,n.guid)=(l.package,l.guid)
                     JOIN anki_note_types m ON (m.package,m.source_id)=(n.package,n.model_id)
                     WHERE l.card_id=?1",
                        [Id(card)],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if let Some((definition, values)) = source {
                    let model: super::template::Model = serde_json::from_str(&definition)?;
                    face.content = super::template::reviewer(
                        &face.content,
                        &model.fields(&values),
                        face.template_number,
                        side,
                    )?;
                }
            }
            Ok(Some(face))
        })
        .await
}

/// [`load_media_blob`](super::flashcards::load_media_blob) on the library.
pub(super) async fn media(
    library: &Store,
    package: String,
    name: String,
) -> anyhow::Result<Option<AnkiMediaBlob>> {
    library
        .read(move |db| {
            Ok(db
                .query_row(
                    "SELECT content_type, content FROM anki_media
                     WHERE package = coalesce((SELECT m.package FROM anki_media m
                        WHERE m.package=?1 AND m.name=?2),
                        (SELECT l.source FROM anki_media_layers l JOIN anki_media m ON m.package=l.source AND m.name=?2
                         WHERE l.namespace=?1 ORDER BY l.priority LIMIT 1)) AND name = ?2",
                    params![package, name],
                    |row| {
                        Ok(AnkiMediaBlob {
                            content_type: row.get(0)?,
                            bytes: row.get(1)?,
                        })
                    },
                )
                .optional()?)
        })
        .await
}

/// The deck an Anki source deck `name` imports into, created on its first
/// import.
fn source_deck(tx: &WriteTx<'_>, name: &str, now: Micros) -> rusqlite::Result<Uuid> {
    if let Some(Id(id)) = tx
        .query_row(
            "SELECT deck_id FROM anki_source_decks WHERE source_name = ?1",
            [name],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    tx.execute(
        "INSERT INTO decks (id, name, created_at) VALUES (?1, ?2, ?3)",
        params![Id(id), name, now],
    )?;
    tx.execute(
        "INSERT INTO anki_source_decks (source_name, deck_id) VALUES (?1, ?2)",
        params![name, Id(id)],
    )?;
    Ok(id)
}

/// Carry local tag additions and removals from the previous source revision forward.
fn merge_source_tags(
    tx: &WriteTx<'_>,
    id: Uuid,
    package: &str,
    incoming: &[String],
) -> anyhow::Result<()> {
    use std::collections::BTreeSet;
    let previous = tx.prepare_cached("SELECT coalesce(p.tags,n.tags),c.tags FROM learning_cards c JOIN anki_card_notes l ON c.id=l.card_id
         JOIN anki_notes n USING(package,guid) LEFT JOIN anki_merged_cards p ON p.card_id=c.id
         WHERE c.id=?1 AND l.package!=?2")?.query_row(
            params![Id(id), package],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Json<BTreeSet<String>>>(1)?.0,
                ))
            },
        )
        .optional()?;
    let Some((source, local)) = previous else {
        return Ok(());
    };
    let old = super::flashcards::study_tags(
        source.split_ascii_whitespace().map(str::to_owned).collect(),
    )?;
    let mut next: BTreeSet<_> = incoming.iter().cloned().collect();
    next.retain(|tag| !old.contains(tag) || local.contains(tag));
    next.extend(local.difference(&old).cloned());
    if next != local {
        tx.prepare_cached(
            "UPDATE learning_cards SET tags=?2,tags_version=tags_version+1 WHERE id=?1",
        )?
        .execute(params![Id(id), Json(next)])?;
    }
    Ok(())
}

pub(super) const INSERT_IMPORTED_MEMBERSHIP: &str =
    "INSERT INTO deck_cards(deck_id,card_id) SELECT ?1,?2
     WHERE NOT EXISTS (SELECT 1 FROM removed_deck_memberships WHERE deck_id=?1 AND card_id=?2)
     ON CONFLICT DO NOTHING";

/// Save `card` of `package` into `deck`; whether it joined the deck.
fn save_card(
    tx: &WriteTx<'_>,
    (package, media): (&str, &str),
    card: PreparedCard,
    source_card: Option<&super::native_package::SourceCard>,
    has_source: bool,
    deck: Option<Uuid>,
    now: Micros,
) -> anyhow::Result<(Uuid, bool)> {
    let candidate = Uuid::new_v4();
    let Id(id) = tx.prepare_cached(
        "INSERT INTO learning_cards (id, signature, payload, tags, due_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5)
         ON CONFLICT (signature) DO UPDATE SET signature = excluded.signature
         RETURNING id",
    )?.query_row(
        params![
            Id(candidate),
            card.signature,
            Json(&card.payload),
            Json(&card.tags),
            now
        ],
        |row| row.get(0),
    )?;
    if has_source && id != candidate {
        merge_source_tags(tx, id, package, &card.tags)?;
    }
    let updated = tx
        .prepare_cached(
            "INSERT INTO anki_card_faces (card_id, package, css, front, back, template_number)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (card_id) DO UPDATE SET package = excluded.package, css = excluded.css,
             front = excluded.front, back = excluded.back,
             template_number = excluded.template_number
         WHERE (anki_card_faces.package, anki_card_faces.css, anki_card_faces.front,
                anki_card_faces.back, anki_card_faces.template_number)
            IS NOT (excluded.package, excluded.css, excluded.front, excluded.back,
                excluded.template_number)",
        )?
        .execute(params![
            Id(id),
            media,
            card.css,
            card.front,
            card.back,
            card.template_number
        ])?;
    if has_source {
        tx.prepare_cached(
            "INSERT INTO anki_card_notes(card_id,package,guid,audio) VALUES(?1,?2,?3,?4)
             ON CONFLICT(card_id) DO UPDATE SET package=excluded.package,
                 guid=excluded.guid, audio=excluded.audio
             WHERE (anki_card_notes.package,anki_card_notes.guid,anki_card_notes.audio)
                IS NOT (excluded.package,excluded.guid,excluded.audio)",
        )?
        .execute(params![Id(id), package, card.guid, card.audio])?;
    } else {
        tx.prepare_cached("DELETE FROM anki_card_notes WHERE card_id=?1 AND package!=?2")?
            .execute(params![Id(id), package])?;
    }
    if let Some(source) = source_card {
        tx.prepare_cached(
            "INSERT INTO anki_card_homes (card_id,package,source_id,source_card_id,source_new_position)
             VALUES (?1,?2,?3,?4,?5) ON CONFLICT(card_id) DO UPDATE SET
                 package=excluded.package,source_id=excluded.source_id,
                 source_card_id=excluded.source_card_id,source_new_position=excluded.source_new_position",
        )?.execute(
            params![Id(id), package, source.home_id, source.source_id, source.new_position],
        )?;
    }
    if id != candidate {
        let changed = tx
            .prepare_cached(
                "UPDATE learning_cards SET version = version + 1, updated_at = ?2, payload=?3
             WHERE id = ?1 AND (payload != ?3 OR ?4)",
            )?
            .execute(params![Id(id), now, Json(&card.payload), updated > 0])?;
        if changed != 0 {
            tx.prepare_cached("DELETE FROM learning_card_game_plans WHERE card_id=?1")?
                .execute([Id(id)])?;
        }
    }
    let added = if let Some(deck) = deck {
        tx.prepare_cached(INSERT_IMPORTED_MEMBERSHIP)?
            .execute(params![Id(deck), Id(id)])?
            == 1
    } else {
        false
    };
    Ok((id, added))
}

fn charge_card(remaining: &mut u64, card: &PreparedCard) -> anyhow::Result<()> {
    *remaining = remaining
        .checked_sub(
            (card.front.len()
                + card.back.len()
                + card.css.len()
                + card.audio.as_ref().map_or(0, String::len)) as u64,
        )
        .context("Anki package card records exceed the total size limit")?;
    Ok(())
}

struct RenderCard<'a> {
    guid: &'a str,
    deck: &'a str,
    number: i32,
    flags: i64,
    source_id: i64,
}

/// Render a source face or a projection selected by conflict resolution.
fn render_card(
    model: &super::template::Model,
    fields: &str,
    tags: &str,
    RenderCard {
        guid,
        deck,
        number,
        flags,
        source_id,
    }: RenderCard<'_>,
) -> anyhow::Result<PreparedCard> {
    #[cfg(test)]
    import_tests::RENDERS.set(import_tests::RENDERS.get() + 1);
    let super::template::RenderedFaces {
        front,
        back,
        prompt,
        audio,
    } = model.render(fields, tags, deck, number, flags, source_id)?;
    let mut prepared = super::flashcards::prepare_card(super::flashcards::ImportedCard {
        guid: guid.to_owned(),
        template_number: number,
        deck: deck.to_owned(),
        prompt,
        tags: tags.split_ascii_whitespace().map(str::to_owned).collect(),
        css: model.css.clone(),
        front,
        back,
    })?;
    if let Some(decision) = super::xg2anki::recognize(model, fields, tags) {
        prepared.payload = serde_json::to_value(decision)?;
    }
    if !audio.is_empty() {
        prepared.audio = Some(serde_json::to_string(&audio)?);
    }
    Ok(prepared)
}

/// Keep sibling identities fixed while processing a note in source order.
/// Discard its field buffers as soon as its last source card is published.
fn publish_cards(
    tx: &WriteTx<'_>,
    package: &str,
    cards: Vec<super::flashcards::PackageCard>,
    decks: &mut BTreeMap<String, (Uuid, usize, bool)>,
    mut source: Option<PreparedSource>,
    policy: crate::learning::AnkiReimportPolicy,
    now: Micros,
) -> anyhow::Result<()> {
    use super::flashcards::PackageCard;
    use std::collections::btree_map::Entry;
    let has_source = source.is_some();
    let has_options = source
        .as_ref()
        .is_some_and(|s| s.source.deck_options.is_some());
    let mut pending = BTreeMap::<String, usize>::new();
    for card in &cards {
        if let PackageCard::Source(card) = card {
            *pending.entry(card.guid.clone()).or_default() += 1;
        }
    }
    let mut models = conflicts::Definitions::default();
    let mut plans = BTreeMap::<String, conflicts::Plan>::new();
    let mut remaining = super::flashcards::MAX_CARD_RECORDS_BYTES;
    for (index, card) in cards.into_iter().enumerate() {
        let card = match card {
            PackageCard::Prepared(card) => {
                charge_card(&mut remaining, &card)?;
                let (deck, _, added) = decks.get_mut(&card.deck).context("Unknown source deck")?;
                *added |= save_card(
                    tx,
                    (package, package),
                    card,
                    None,
                    has_source,
                    Some(*deck),
                    now,
                )?
                .1;
                continue;
            }
            PackageCard::Source(card) => card,
        };
        let (deck, _, added) = decks.get_mut(&card.deck).context("Unknown source deck")?;
        let guid = &card.guid;
        let plan = match plans.entry(guid.clone()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(conflicts::Plan::load(
                tx,
                package,
                guid,
                policy,
                &mut models,
            )?),
        };
        match plan.select(guid, card.number)? {
            conflicts::Choice::Skip => {}
            conflicts::Choice::Keep(id) => {
                *added |= tx
                    .prepare_cached(INSERT_IMPORTED_MEMBERSHIP)?
                    .execute(params![Id(*deck), Id(id)])?
                    == 1;
            }
            conflicts::Choice::Render { signature, number } => {
                let (mut rendered, media) = if number == 0 {
                    (plan.original(tx, package, &card)?, package)
                } else if let Some(face) = source.as_mut().and_then(|s| s.take(index, plan, number))
                {
                    (face, plan.media.as_str())
                } else {
                    (
                        render_card(
                            &plan.model.view,
                            &plan.fields,
                            &plan.tags,
                            RenderCard {
                                guid,
                                deck: &card.deck,
                                number,
                                flags: card.flags,
                                source_id: card.source_id,
                            },
                        )?,
                        plan.media.as_str(),
                    )
                };
                rendered.signature = signature;
                rendered.template_number = card.number;
                charge_card(&mut remaining, &rendered)?;
                let home = has_options.then_some(&card);
                let (id, joined) =
                    save_card(tx, (package, media), rendered, home, true, Some(*deck), now)?;
                *added |= joined;
                plan.store(
                    tx,
                    id,
                    number,
                    number != card.number,
                    &card.deck,
                    card.flags,
                )?;
            }
        }
        let count = pending
            .get_mut(guid)
            .context("Missing Anki note occurrence")?;
        *count -= 1;
        if *count == 0 {
            let plan = plans.remove(guid).context("Missing planned Anki note")?;
            if policy == crate::learning::AnkiReimportPolicy::MergeNoteTypes {
                for retained in plan.retained()? {
                    let old = retained.card;
                    let mut rendered = render_card(
                        &plan.model.view,
                        &plan.fields,
                        &plan.tags,
                        RenderCard {
                            guid,
                            deck: &old.deck,
                            number: retained.number,
                            flags: old.flags,
                            source_id: old.source_id,
                        },
                    )?;
                    rendered.signature = old.signature.clone();
                    rendered.template_number = old.source_number;
                    charge_card(&mut remaining, &rendered)?;
                    merge_source_tags(tx, old.id, package, &rendered.tags)?;
                    save_card(
                        tx,
                        (&old.package, &plan.media),
                        rendered,
                        None,
                        true,
                        None,
                        now,
                    )?;
                    plan.store(tx, old.id, retained.number, true, &old.deck, old.flags)?;
                }
            }
        }
    }
    Ok(())
}

/// [`import_rendered_package`](super::flashcards::import_rendered_package)
/// on the library, for a package read in full: the same writes in one
/// transaction, and the checks that follow them in the same order.
pub(super) async fn save_rendered_package(
    library: &Store,
    rendered: RenderedPackage,
    source: Option<super::source_model::SourceModel>,
) -> anyhow::Result<AnkiImportReport> {
    save_rendered_package_with_policy(
        library,
        rendered,
        source,
        crate::learning::AnkiReimportPolicy::Update,
    )
    .await
}

pub(super) async fn save_rendered_package_with_policy(
    library: &Store,
    rendered: RenderedPackage,
    source: Option<super::source_model::SourceModel>,
    policy: crate::learning::AnkiReimportPolicy,
) -> anyhow::Result<AnkiImportReport> {
    let (rendered, source) = if let Some(source) = source {
        tokio::task::spawn_blocking(move || {
            let prepared = PreparedSource::new(source, &rendered.cards);
            (rendered, Some(prepared))
        })
        .await?
    } else {
        (rendered, None)
    };
    library
        .write_background(move |tx| {
            let mut with_progress = false;
            if let Some(prepared) = &source {
                prepared.source.save(tx, &rendered.package)?;
                if let Some(scheduling) = &prepared.source.scheduling {
                    scheduling.save(tx, &rendered.package)?;
                    with_progress = true;
                }
            }
            let now = Micros(tx.now());
            let mut decks = BTreeMap::new();
            for (name, expected) in &rendered.decks {
                let id = source_deck(tx, name, now)?;
                decks.insert(name.clone(), (id, *expected, false));
            }
            if let Some(options) = source.as_ref().and_then(|s| s.source.deck_options.as_ref()) {
                options.save(tx, &rendered.package, with_progress)?;
            }
            if !rendered.media.is_empty() {
                let mut insert = tx.prepare_cached(
                    "INSERT INTO anki_media (package, name, content_type, content)
                     VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
                )?;
                for (name, content_type, bytes) in &rendered.media {
                    insert.execute(params![rendered.package, name, content_type, bytes])?;
                }
            }
            publish_cards(tx, &rendered.package, rendered.cards, &mut decks, source, policy, now)?;
            if with_progress {
                super::scheduling::apply(tx, &rendered.package)?;
            }
            let mut imported = Vec::new();
            for (name, (id, expected, added)) in decks {
                let seen = rendered.seen.get(&name).copied().unwrap_or_default();
                ensure!(
                    seen == expected,
                    "Incomplete deck {name}: {seen}/{expected}"
                );
                check_deck_capacity(tx, id)
                    .map_err(|error| anyhow::anyhow!("{}", error.body.error))?;
                if added {
                    bump_decks(tx, &[id]).map_err(|error| anyhow::anyhow!("{}", error.body.error))?;
                }
                imported.push(ImportedAnkiDeck {name, cards:seen});
            }
            let counts = tx.query_row(
                "SELECT (SELECT count(*) FROM anki_notes WHERE package=?1),
                 (SELECT coalesce(sum(length(CAST(fields AS BLOB)) -
                    length(CAST(replace(fields,char(31),'') AS BLOB)) + 1),0) FROM anki_notes WHERE package=?1),
                 count(*), coalesce(sum(json_array_length(definition,'$.flds')),0),
                 coalesce(sum(json_array_length(definition,'$.tmpls')),0),
                 (SELECT count(*) FROM anki_package_tags WHERE package=?1),
                 (SELECT count(*) FROM anki_media WHERE package=?1)
                 FROM anki_note_types WHERE package=?1",
                [&rendered.package],
                |r| Ok(AnkiImportCounts {
                    notes:r.get(0)?,field_values:r.get(1)?,note_types:r.get(2)?,fields:r.get(3)?,
                    templates:r.get(4)?,tags:r.get(5)?,media:r.get(6)?,
                    cards:imported.iter().map(|d|d.cards).sum(),decks:imported.len(),
                })
            )?;
            Ok(AnkiImportReport {decks:imported,counts})
        })
        .await
}

#[cfg(test)]
mod export_tests {
    use super::*;

    #[tokio::test]
    async fn overlapping_exports_snapshot_and_stamp_in_edit_order() {
        let folder = tempfile::tempdir().unwrap();
        let store = crate::library::open(folder.path().join("library.sqlite3"))
            .await
            .unwrap();
        let deck = Uuid::new_v4();
        let card = Uuid::new_v4();
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO decks(id,name,created_at) VALUES(?1,'before',0)",
                    [Id(deck)],
                )?;
                tx.execute(
                    "INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at)
                VALUES(?1,'shared','{}',0,0,0)",
                    [Id(card)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let snapshot = export_cards(&store, deck, false)
            .await
            .map_err(|e| (e.kind, e.body))
            .unwrap();
        assert_eq!(snapshot.name, "before");
        let later = export_cards(&store, deck, false);
        tokio::pin!(later);
        tokio::select! {
            biased;
            _ = &mut later => panic!("second export read before the first was stamped"),
            _ = std::future::ready(()) => {}
        }
        // Render work holds no writer lock: an edit can land while both exports are open.
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute("UPDATE decks SET name='after' WHERE id=?1", [Id(deck)])?;
                Ok(())
            })
            .await
            .unwrap();
        assert!(store.anki_export_order.try_lock().is_err());
        let before = record_exports(&store, snapshot.order, vec![(card, "a".repeat(64), 100)])
            .await
            .map_err(|e| (e.kind, e.body))
            .unwrap();
        let snapshot = later.await.map_err(|e| (e.kind, e.body)).unwrap();
        assert_eq!(snapshot.name, "after");
        let after = record_exports(&store, snapshot.order, vec![(card, "b".repeat(64), 100)])
            .await
            .map_err(|e| (e.kind, e.body))
            .unwrap();
        assert!(after[0] > before[0]);
        store.close().await.unwrap();
    }

    /// AnkiConnect sync must not replace an imported card with a rendered one.
    /// Only the user's explicit compatible copy may leave its original face out.
    #[tokio::test]
    async fn only_a_compatible_copy_exports_a_card_with_its_original_anki_face() {
        let folder = tempfile::tempdir().unwrap();
        let store = crate::library::open(folder.path().join("library.sqlite3"))
            .await
            .unwrap();
        let (deck, card) = (Uuid::new_v4(), Uuid::new_v4());
        let payload = crate::learning::sqlite::tests::sample_checker_payload("shared");
        store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "INSERT INTO decks(id,name,created_at) VALUES(?1,'deck',0)",
                    [Id(deck)],
                )?;
                tx.execute(
                    "INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at)
                     VALUES(?1,'shared',?2,0,0,0)",
                    params![Id(card), payload],
                )?;
                tx.execute(
                    "INSERT INTO deck_cards(deck_id,card_id) VALUES(?1,?2)",
                    params![Id(deck), Id(card)],
                )?;
                tx.execute(
                    "INSERT INTO anki_card_faces VALUES(?1,'package','','front','back',1)",
                    [Id(card)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let refused = export_cards(&store, deck, false).await.err().unwrap();
        assert_eq!(refused.body.error, anki_cards().body.error);
        let copy = export_cards(&store, deck, true)
            .await
            .map_err(|e| (e.kind, e.body))
            .unwrap();
        assert_eq!(copy.cards.len(), 1);
        store.close().await.unwrap();
    }
}
