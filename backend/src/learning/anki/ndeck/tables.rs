//! Version 1 table and column order is part of the .ndeck file format.
//! Every selector starts at the exported deck's membership, including review
//! history and the source definitions needed by shared cards.
use crate::sqlite_store::codec::Id;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params_from_iter, types::Value};
use uuid::Uuid;

pub(super) struct Table {
    pub name: &'static str,
    pub fields: &'static str,
    pub key: &'static str,
    pub scope: &'static str,
    pub progress: bool,
}
macro_rules! table {
    ($n:literal,$c:literal,$k:literal,$s:expr) => {
        Table {
            name: $n,
            fields: $c,
            key: $k,
            scope: $s,
            progress: false,
        }
    };
    ($n:literal,$c:literal,$k:literal,$s:expr,progress) => {
        Table {
            name: $n,
            fields: $c,
            key: $k,
            scope: $s,
            progress: true,
        }
    };
}
const CARD: &str = "card_id IN (SELECT id FROM members)";
const DECK: &str = "deck_id IN (SELECT id FROM local_decks)";
const PACKAGE: &str = "package IN (SELECT package FROM sources)";
const CTE:&str="WITH members(id) AS (SELECT card_id FROM deck_cards WHERE deck_id=?1),
 links AS (SELECT n.package,n.guid,n.source_id,n.model_id FROM anki_notes n JOIN anki_card_notes l USING(package,guid) WHERE l.card_id IN members),
 homes AS (SELECT d.package,d.source_id,d.name FROM anki_card_homes h JOIN anki_package_decks d USING(package,source_id) WHERE h.card_id IN members),
 local_decks(id) AS (SELECT ?1 UNION SELECT l.deck_id FROM anki_source_decks l JOIN homes h
 ON l.source_name=h.name OR substr(h.name,1,length(l.source_name)+2)=l.source_name||'::'),
 schedules AS (SELECT s.package,s.id,s.did,s.odid FROM anki_card_schedules s JOIN anki_notes n ON (n.package,n.source_id)=(s.package,s.nid)
 JOIN anki_card_notes l ON (l.package,l.guid)=(n.package,n.guid) JOIN anki_card_faces f ON f.card_id=l.card_id AND f.template_number=s.ord+1
 WHERE l.card_id IN members UNION SELECT s.package,s.id,s.did,s.odid FROM anki_card_schedules s JOIN anki_imported_progress p
 ON (s.package,s.id)=(p.package,p.source_id) WHERE p.card_id IN members),
 source_decks(package,source_id) AS (SELECT package,source_id FROM homes UNION
 SELECT package,source_id FROM anki_deck_preset_sources WHERE deck_id IN local_decks UNION
 SELECT package,did FROM schedules WHERE ?2 UNION SELECT package,odid FROM schedules WHERE ?2 AND odid<>0),
 sources(package) AS (SELECT package FROM source_decks UNION SELECT package FROM links UNION SELECT package FROM anki_card_faces WHERE card_id IN members)
 ";
pub(super) const TABLES: &[Table] = &[
    table!(
        "decks",
        "id,name,created_at,version",
        "id",
        "id IN local_decks"
    ),
    table!(
        "learning_cards",
        "id,signature,payload,stability,difficulty,last_review,due_at,version,review_count,created_at,updated_at,tags,tags_version,anki_review_count",
        "id",
        "id IN members"
    ),
    table!(
        "deck_cards",
        "deck_id,card_id",
        "deck_id,card_id",
        "deck_id=?1"
    ),
    table!(
        "learning_card_game_plans",
        "card_id,classifier,game_plan",
        "card_id,classifier",
        CARD
    ),
    table!("anki_source_packages", "package", "package", PACKAGE),
    table!(
        "anki_note_types",
        "package,source_id,definition",
        "package,source_id",
        "(package,source_id) IN (SELECT package,model_id FROM links)"
    ),
    table!(
        "anki_note_type_configs",
        "package,model_id,part,ordinal,name,modified_secs,usn,config",
        "package,model_id,part,ordinal",
        "(package,model_id) IN (SELECT package,model_id FROM links)"
    ),
    table!(
        "anki_notes",
        "package,guid,source_id,model_id,modified_secs,usn,checksum,flags,sort_value,data,tags,fields",
        "package,guid",
        "(package,guid) IN (SELECT package,guid FROM links)"
    ),
    table!(
        "anki_card_notes",
        "card_id,package,guid,audio",
        "card_id",
        CARD
    ),
    table!(
        "anki_card_faces",
        "card_id,package,css,front,back,template_number",
        "card_id",
        CARD
    ),
    table!(
        "anki_deck_presets",
        "package,source_id,name,modified_secs,usn,settings,config",
        "package,source_id",
        "EXISTS(SELECT 1 FROM anki_package_decks d WHERE (d.package,d.source_id) IN source_decks AND d.package=anki_deck_presets.package AND (d.preset_id=anki_deck_presets.source_id OR (anki_deck_presets.source_id=1 AND d.preset_id IS NOT NULL AND NOT EXISTS(SELECT 1 FROM anki_deck_presets p WHERE (p.package,p.source_id)=(d.package,d.preset_id)))))"
    ),
    table!(
        "anki_package_decks",
        "package,source_id,name,preset_id,new_override_date,new_override_limit,review_override_date,review_override_limit,desired_retention,new_limit,review_limit,new_today_date,new_today_count,review_today_date,review_today_count",
        "package,source_id",
        "(package,source_id) IN source_decks"
    ),
    table!(
        "anki_source_decks",
        "source_name,deck_id",
        "source_name",
        DECK
    ),
    table!(
        "anki_deck_preset_sources",
        "deck_id,package,source_id",
        "deck_id",
        DECK
    ),
    table!(
        "anki_card_homes",
        "card_id,package,source_id,source_card_id",
        "card_id",
        CARD
    ),
    table!(
        "anki_scheduler_collections",
        "package,fsrs,short_term_with_steps,ignore_review_limit,rollover",
        "package",
        PACKAGE
    ),
    table!(
        "anki_collection_timing",
        "package,created_secs,creation_offset_west,rollover_hour",
        "package",
        PACKAGE
    ),
    table!(
        "anki_card_schedules",
        "package,id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data",
        "package,id",
        "(package,id) IN (SELECT package,id FROM schedules)",
        progress
    ),
    table!(
        "anki_package_revlog",
        "package,id,cid,usn,ease,ivl,lastIvl,factor,time,type",
        "package,id",
        "(package,cid) IN (SELECT package,id FROM schedules)",
        progress
    ),
    table!(
        "anki_imported_progress",
        "card_id,package,source_id,held_until",
        "card_id",
        CARD,
        progress
    ),
    table!(
        "anki_local_card_schedules",
        "card_id,kind,remaining,interval_days,ease",
        "card_id",
        CARD,
        progress
    ),
    table!(
        "review_sessions",
        "id,card_id,card_version,expires_at,attempt_request_id,attempt_input,attempt_result",
        "id",
        "id IN (SELECT session_id FROM card_reviews WHERE card_id IN members)",
        progress
    ),
    table!(
        "card_reviews",
        "card_id,request_id,session_id,rating,result,reviewed_at",
        "card_id,request_id",
        CARD,
        progress
    ),
    table!(
        "anki_received_reviews",
        "card_id,review_id,rating",
        "card_id,review_id",
        CARD,
        progress
    ),
    table!(
        "anki_review_exports",
        "card_id,request_id,review_id",
        "card_id,request_id",
        CARD,
        progress
    ),
    table!(
        "anki_deck_answers",
        "card_id,request_id,home_name,study_date,kind",
        "card_id,request_id",
        CARD,
        progress
    ),
];

pub(super) const APP_ID: i64 = 0x4e444b31;
pub(super) fn schema(db: &Connection) -> Result<()> {
    for t in TABLES {
        let cols = t
            .fields
            .split(',')
            .map(|c| format!("{c} ANY"))
            .collect::<Vec<_>>()
            .join(",");
        db.execute_batch(&format!(
            "CREATE TABLE {} ({cols},PRIMARY KEY({})) STRICT",
            t.name, t.key
        ))?;
    }
    db.execute_batch("CREATE TABLE media_files(package TEXT,name TEXT,content_type TEXT,sha256 TEXT,PRIMARY KEY(package,name)) STRICT")?;
    db.pragma_update(None, "application_id", APP_ID)?;
    db.pragma_update(None, "user_version", 1)?;
    Ok(())
}

pub(super) fn validate_schema(db: &Connection) -> Result<()> {
    ensure!(
        db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == APP_ID
            && db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 1,
        "Unexpected .ndeck SQLite format"
    );
    let clean = Connection::open_in_memory()?;
    schema(&clean)?;
    fn definitions(c: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
        c.prepare(
            "SELECT name,sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY name",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    }
    ensure!(
        definitions(&clean)? == definitions(db)?,
        "Unexpected .ndeck SQLite schema"
    );
    Ok(())
}

pub(super) fn scoped_sql(t: &Table) -> String {
    format!(
        "{CTE}SELECT {} FROM {} WHERE {} ORDER BY {}",
        t.fields, t.name, t.scope, t.key
    )
}
pub(super) fn insert_sql(t: &Table) -> String {
    let markers = vec!["?"; t.fields.split(',').count()].join(",");
    format!("INSERT INTO {} ({}) VALUES({markers})", t.name, t.fields)
}
pub(super) fn rows(
    db: &Connection,
    t: &Table,
    id: Uuid,
    progress: bool,
    mut visit: impl FnMut(Vec<Value>) -> Result<()>,
) -> Result<usize> {
    let mut stmt = db.prepare(&scoped_sql(t))?;
    let n = stmt.column_count();
    let mut rs = stmt.query(rusqlite::params![Id(id), progress])?;
    let mut count = 0;
    while let Some(row) = rs.next()? {
        count += 1;
        ensure!(
            count <= 250000,
            "Too many {} rows in the selected deck",
            t.name
        );
        visit(
            (0..n)
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<_>>()?,
        )?;
    }
    Ok(count)
}

pub(super) fn reset_progress(t: &Table, row: &mut [Value], now: i64) {
    if t.name == "learning_cards" {
        for x in &mut row[3..6] {
            *x = Value::Null;
        }
        row[6] = now.into();
        row[7] = 0.into();
        row[8] = 0.into();
        row[13] = 0.into();
    } else if t.name == "anki_package_decks" {
        row[11] = Value::Null;
        row[12] = 0.into();
        row[13] = Value::Null;
        row[14] = 0.into();
    }
}

pub(super) fn insert(db: &Connection, t: &Table, r: &[Value]) -> Result<()> {
    db.prepare_cached(&insert_sql(t))?
        .execute(params_from_iter(r))?;
    Ok(())
}
