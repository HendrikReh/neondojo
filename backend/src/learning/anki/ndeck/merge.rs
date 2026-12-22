use super::super::super::{CardPayload, card_writes};
use super::{
    archive::Opened,
    tables::{self, TABLES, Table},
};
use crate::sqlite_store::{WriteTx, codec::Id};
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter, types::Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

fn col(t: &Table, name: &str) -> usize {
    t.fields
        .split(',')
        .position(|c| c == name)
        .expect("known portable column")
}
fn uuid(r: &[Value], i: usize) -> Result<Uuid> {
    match &r[i] {
        Value::Blob(b) => Ok(Uuid::from_slice(b)?),
        _ => bail!("Expected a UUID"),
    }
}
fn text(r: &[Value], i: usize) -> Result<&str> {
    match &r[i] {
        Value::Text(s) => Ok(s),
        _ => bail!("Expected text"),
    }
}
fn put_id(r: &mut [Value], i: usize, id: Uuid) {
    r[i] = Value::Blob(id.as_bytes().to_vec());
}

#[derive(Default)]
struct Identities {
    decks: HashMap<Uuid, Uuid>,
    cards: HashMap<Uuid, Uuid>,
    keep_progress: HashSet<Uuid>,
    edited_decks: HashSet<Uuid>,
    existing_decks: HashSet<Uuid>,
}
fn mapped(ids: &HashMap<Uuid, Uuid>, original: Uuid) -> Result<Uuid> {
    ids.get(&original)
        .copied()
        .context("Deck package references a missing card or deck")
}

fn deck(
    db: &Connection,
    pkg: &Connection,
    t: &Table,
    r: &mut [Value],
    ids: &mut Identities,
) -> Result<()> {
    let source = uuid(r, 0)?;
    let alias = pkg
        .query_row(
            "SELECT source_name FROM anki_source_decks WHERE deck_id=?",
            [Id(source)],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let uuid_exists = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM decks WHERE id=?)",
        [Id(source)],
        |r| r.get::<_, bool>(0),
    )?;
    let named = if let Some(name) = &alias {
        db.query_row(
            "SELECT deck_id FROM anki_source_decks WHERE source_name=?",
            [name],
            |r| r.get::<_, Id>(0),
        )
        .optional()?
        .map(|id| id.0)
    } else {
        None
    };
    ensure!(
        !uuid_exists || named.is_none_or(|id| id == source),
        "Deck UUID and Anki source name identify different local decks"
    );
    let id = named.unwrap_or(source);
    ids.decks.insert(source, id);
    if uuid_exists || named.is_some() {
        ids.existing_decks.insert(id);
    } else {
        tables::insert(db, t, r)?;
    }
    Ok(())
}

fn content(db: &Connection, r: &mut [Value]) -> Result<()> {
    let payload: serde_json::Value = serde_json::from_str(text(r, 2)?)?;
    let tags: Vec<String> = serde_json::from_str(text(r, 11)?)?;
    ensure!(tags.iter().all(|t| !t.contains('\0')), "Invalid card tag");
    if let Some(notes) = payload.get("ndeck_annotations") {
        serde_json::from_value::<Vec<(Vec<String>, String)>>(notes.clone())?;
    }
    match CardPayload::try_from(payload.clone())? {
        CardPayload::Anki(_) => ensure!(
            text(r, 1)?.starts_with("anki:"),
            "Invalid Anki card signature"
        ),
        CardPayload::Decision(c) => {
            let signature = text(r, 1)?;
            if c.source.kind == "xg2anki" {
                // Recognition retains the deck author's best action. These cards
                // have no locally measured equities or engine depth yet.
                let best = c
                    .solution
                    .decision
                    .as_ref()
                    .map(|d| d.best.as_str())
                    .unwrap_or_default();
                let valid = match c.kind.as_str() {
                    "checker" => {
                        crate::practice::validate_checker_context(&c.position).is_ok()
                            && crate::move_assessments::after_play(&c.position, best).is_some()
                    }
                    "cube_offer" => {
                        crate::practice::cube_context(&c.position, false).is_ok()
                            && matches!(best, "double" | "no double")
                    }
                    "cube_response" => {
                        crate::practice::cube_context(&c.position, true).is_ok()
                            && matches!(best, "take" | "drop")
                    }
                    _ => false,
                };
                ensure!(
                    valid && c.solution.engine == "XG2Anki" && signature.starts_with("anki:"),
                    "Invalid recognized Anki decision"
                );
            } else {
                super::super::import::validate_decision(&c)?;
                ensure!(
                    signature.strip_prefix("legacy:").unwrap_or(signature)
                        == card_writes::card_signature(&c),
                    "Invalid decision signature"
                );
            }
            let found=db.query_row("SELECT EXISTS(SELECT 1 FROM matches WHERE id=?1) AND (?2 IS NULL OR EXISTS(SELECT 1 FROM positions WHERE id=?2 AND match_uuid=?1 AND position_id=?3))",params![Id(c.source.match_id),c.source.position_id.map(Id),c.position.position_id],|r|r.get::<_,bool>(0))?;
            if !found && !c.source.match_id.is_nil() {
                let mut value = payload;
                value["ndeck_original_source"] = value["source"].clone();
                value["source"]["kind"] = "ndeck".into();
                // Keep source UUIDs as provenance. The reviewer hides the local
                // navigation target until the source exists in this library.
                r[2] = serde_json::to_string(&value)?.into();
            }
        }
    }
    Ok(())
}

fn card(
    db: &Connection,
    t: &Table,
    r: &mut [Value],
    progress: bool,
    ids: &mut Identities,
) -> Result<()> {
    let source = uuid(r, 0)?;
    let signature = text(r, 1)?.to_owned();
    content(db, r)?;
    let by_id = db
        .query_row(
            "SELECT signature FROM learning_cards WHERE id=?",
            [Id(source)],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    ensure!(
        by_id.is_none_or(|s| s == signature),
        "Card UUID belongs to a different local card"
    );
    let existing=db.query_row("SELECT id,review_count+anki_review_count>0 OR last_review IS NOT NULL OR EXISTS(SELECT 1 FROM anki_imported_progress p WHERE p.card_id=c.id) OR EXISTS(SELECT 1 FROM anki_local_card_schedules s WHERE s.card_id=c.id) FROM learning_cards c WHERE signature=?",[&signature],|r|Ok((r.get::<_,Id>(0)?.0,r.get::<_,bool>(1)?))).optional()?;
    let id = if let Some((id, studied)) = existing {
        if studied {
            ids.keep_progress.insert(id);
        } else if progress {
            db.execute("UPDATE learning_cards SET stability=?,difficulty=?,last_review=?,due_at=?,version=max(version,?),review_count=?,anki_review_count=? WHERE id=?",params![r[3],r[4],r[5],r[6],r[7],r[8],r[13],Id(id)])?;
        }
        id
    } else {
        tables::insert(db, t, r)?;
        source
    };
    ids.cards.insert(source, id);
    Ok(())
}

fn source_namespace(snapshot: &[u8; 32], original: &str) -> Result<String> {
    ensure!(
        super::super::flashcards::is_valid_media_namespace(original),
        "Invalid Anki source identifier"
    );
    let mut hash = Sha256::new();
    hash.update(snapshot);
    hash.update(original.as_bytes());
    let source = super::super::flashcards::portable_source_hash(original).unwrap_or(original);
    Ok(format!("ndeck-{:x}-{source}", hash.finalize()))
}

pub(super) fn restore(db: &WriteTx<'_>, pkg: Opened, progress: bool, now: i64) -> Result<Uuid> {
    let mut ids = Identities::default();
    let progress = progress && pkg.manifest.progress;
    // A snapshot can claim that its rows came from any APKG. All package
    // references and resolved media use a key scoped to this verified snapshot.
    let mut namespaces = HashMap::<String, String>::new();
    for t in TABLES {
        if (t.progress && !progress) || !tables::present(&pkg.db, t)? {
            continue;
        }
        let package_column = t.fields.split(',').position(|c| c == "package");
        tables::rows(
            &pkg.db,
            t,
            pkg.manifest.deck,
            pkg.manifest.progress,
            pkg.source_positions,
            |mut r| {
                if !progress {
                    tables::reset_progress(t, &mut r, now);
                }
                match t.name {
                    "decks" => return deck(db, &pkg.db, t, &mut r, &mut ids),
                    "learning_cards" => return card(db, t, &mut r, progress, &mut ids),
                    _ => {}
                }
                if t.fields.split(',').any(|c| c == "deck_id") {
                    let i = col(t, "deck_id");
                    let id = mapped(&ids.decks, uuid(&r, i)?)?;
                    put_id(&mut r, i, id);
                }
                if t.fields.split(',').any(|c| c == "card_id") {
                    let i = col(t, "card_id");
                    let source = uuid(&r, i)?;
                    let id = mapped(&ids.cards, source)?;
                    if matches!(
                        t.name,
                        "anki_local_card_schedules" | "anki_imported_progress"
                    ) && ids.keep_progress.contains(&id)
                    {
                        return Ok(());
                    }
                    // Projection rows precede incoming faces. A local face keeps the
                    // same fields and model that originally rendered its template.
                    if t.name == "anki_merged_cards"
                        && db
                            .prepare_cached(
                                "SELECT EXISTS(SELECT 1 FROM anki_card_faces WHERE card_id=?)",
                            )?
                            .query_row([Id(id)], |row| row.get::<_, bool>(0))?
                    {
                        return Ok(());
                    }
                    put_id(&mut r, i, id);
                    if source != id && t.name == "card_reviews" {
                        let mut result: serde_json::Value = serde_json::from_str(text(&r, 4)?)?;
                        result["card_id"] = serde_json::to_value(id)?;
                        r[4] = serde_json::to_string(&result)?.into();
                    }
                }
                if t.name == "anki_merged_models" {
                    let digest = format!("{:x}", Sha256::digest(text(&r, 1)?.as_bytes()));
                    ensure!(
                        digest == text(&r, 0)?,
                        "Merged Anki note type digest mismatch"
                    );
                }
                if let Some(i) = package_column {
                    let original = text(&r, i)?;
                    let namespace = match namespaces.get(original) {
                        Some(namespace) => namespace.clone(),
                        None => {
                            let namespace = source_namespace(&pkg.snapshot, original)?;
                            namespaces.insert(original.to_owned(), namespace.clone());
                            namespace
                        }
                    };
                    r[i] = namespace.into();
                }
                let sql = format!(
                    "{} ON CONFLICT({}) DO NOTHING",
                    tables::insert_sql(t),
                    t.key
                );
                let insert = if t.name == "deck_cards" {
                    super::super::sqlite::INSERT_IMPORTED_MEMBERSHIP
                } else {
                    &sql
                };
                let inserted = db.prepare_cached(insert)?.execute(params_from_iter(&r))?;
                if inserted > 0 && matches!(t.name, "card_reviews" | "anki_received_reviews") {
                    let id = uuid(&r, 0)?;
                    if ids.keep_progress.contains(&id) {
                        let sql = if t.name == "card_reviews" {
                            "UPDATE learning_cards SET review_count=review_count+1, version=version+1 WHERE id=?"
                        } else {
                            "UPDATE learning_cards SET anki_review_count=anki_review_count+1, version=version+1 WHERE id=?"
                        };
                        db.execute(sql, [Id(id)])?;
                    }
                }
                if t.name == "deck_cards" && inserted > 0 {
                    let id = uuid(&r, 0)?;
                    if ids.existing_decks.contains(&id) {
                        ids.edited_decks.insert(id);
                    }
                }
                if t.name == "review_sessions" && inserted == 0 {
                    ensure!(
                        db.query_row(
                            "SELECT card_id=?2 FROM review_sessions WHERE id=?1",
                            params![r[0], r[1]],
                            |r| r.get::<_, bool>(0)
                        )?,
                        "Review session UUID collision"
                    );
                }
                Ok(())
            },
        )?;
    }
    let deck_id = mapped(&ids.decks, pkg.manifest.deck)?;
    super::super::super::sqlite::check_deck_capacity(db, deck_id)
        .map_err(|error| anyhow::anyhow!("{}", error.body.error))?;
    for id in ids.edited_decks {
        db.execute("UPDATE decks SET version=version+1 WHERE id=?", [Id(id)])?;
    }
    for (source, name, ct, bytes) in pkg.media {
        let pkg = namespaces
            .get(&source)
            .context("Media has no source card")?;
        let inserted=db.execute("INSERT INTO anki_media(package,name,content_type,content) VALUES (?,?,?,?) ON CONFLICT(package,name) DO NOTHING",params![pkg,name,ct,bytes])?;
        if inserted == 0 {
            ensure!(db.query_row("SELECT content_type=?3 AND content=?4 FROM anki_media WHERE package=?1 AND name=?2",params![pkg,name,ct,bytes],|r|r.get::<_,bool>(0))?,"A different local file uses this source media name");
        }
    }
    Ok(deck_id)
}
