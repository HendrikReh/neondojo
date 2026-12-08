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
 linked_notes AS (SELECT n.package,n.guid,n.source_id,n.model_id FROM anki_notes n JOIN anki_card_notes l USING(package,guid) WHERE l.card_id IN members),
 progress_cards AS (SELECT s.package,s.id,s.nid,s.did,s.odid FROM anki_card_schedules s
 JOIN anki_imported_progress p ON (s.package,s.id)=(p.package,p.source_id) WHERE ?2 AND p.card_id IN members),
 links AS (SELECT * FROM linked_notes UNION
 SELECT n.package,n.guid,n.source_id,n.model_id FROM anki_notes n JOIN progress_cards p ON (p.package,p.nid)=(n.package,n.source_id)),
 homes AS (SELECT d.package,d.source_id,d.name FROM anki_card_homes h JOIN anki_package_decks d USING(package,source_id) WHERE h.card_id IN members),
 local_decks(id) AS (SELECT ?1 UNION SELECT l.deck_id FROM anki_source_decks l JOIN homes h
 ON l.source_name=h.name OR substr(h.name,1,length(l.source_name)+2)=l.source_name||'::'),
 schedules AS (SELECT s.package,s.id,s.did,s.odid FROM anki_card_schedules s JOIN anki_notes n ON (n.package,n.source_id)=(s.package,s.nid)
 JOIN anki_card_notes l ON (l.package,l.guid)=(n.package,n.guid) JOIN anki_card_faces f ON f.card_id=l.card_id AND f.template_number=s.ord+1
 WHERE l.card_id IN members UNION SELECT package,id,did,odid FROM progress_cards),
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
    table!("anki_package_tags","package,name,usn,collapsed,config","package,name",
        "EXISTS (SELECT 1 FROM anki_notes n JOIN links l USING(package,guid) WHERE n.package=anki_package_tags.package AND
        (instr(' '||trim(replace(replace(replace(n.tags,char(9),' '),char(10),' '),char(13),' '))||' ',' '||anki_package_tags.name||' ')>0 OR
         instr(' '||trim(replace(replace(replace(n.tags,char(9),' '),char(10),' '),char(13),' '))||' ',' '||anki_package_tags.name||'::')>0))"),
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
    table!("anki_merged_models","digest,definition","digest",
        "digest IN (SELECT model_digest FROM anki_merged_cards WHERE card_id IN members)"),
    table!("anki_merged_cards","card_id,model_digest,fields,tags,modified_secs,template_number,display_deck,flags","card_id",CARD),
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
        "card_id,package,source_id,source_card_id,source_new_position",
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
// These constraints describe the package itself. Validate its references
// before merging, even when the recipient already has rows with matching IDs.
fn constraints(name: &str) -> &'static str {
    match name {
        "learning_cards" => ",UNIQUE(signature)",
        "deck_cards" => {
            ",FOREIGN KEY(deck_id) REFERENCES decks(id),FOREIGN KEY(card_id) REFERENCES learning_cards(id)"
        }
        "anki_merged_cards" => {
            ",FOREIGN KEY(card_id) REFERENCES learning_cards(id),FOREIGN KEY(model_digest) REFERENCES anki_merged_models(digest)"
        }
        "anki_card_faces"
        | "learning_card_game_plans"
        | "anki_local_card_schedules"
        | "anki_received_reviews" => ",FOREIGN KEY(card_id) REFERENCES learning_cards(id)",
        "anki_note_types"
        | "anki_package_tags"
        | "anki_deck_presets"
        | "anki_scheduler_collections"
        | "anki_package_decks"
        | "anki_collection_timing" => {
            ",FOREIGN KEY(package) REFERENCES anki_source_packages(package)"
        }
        "anki_note_type_configs" => {
            ",FOREIGN KEY(package,model_id) REFERENCES anki_note_types(package,source_id)"
        }
        "anki_notes" => {
            ",UNIQUE(package,source_id),FOREIGN KEY(package,model_id) REFERENCES anki_note_types(package,source_id)"
        }
        "anki_card_notes" => {
            ",FOREIGN KEY(card_id) REFERENCES learning_cards(id),FOREIGN KEY(package,guid) REFERENCES anki_notes(package,guid)"
        }
        "anki_source_decks" => ",UNIQUE(deck_id),FOREIGN KEY(deck_id) REFERENCES decks(id)",
        "anki_deck_preset_sources" => {
            ",FOREIGN KEY(deck_id) REFERENCES decks(id),FOREIGN KEY(package,source_id) REFERENCES anki_package_decks(package,source_id)"
        }
        "anki_card_homes" => {
            ",FOREIGN KEY(card_id) REFERENCES learning_cards(id),FOREIGN KEY(package,source_id) REFERENCES anki_package_decks(package,source_id)"
        }
        "anki_card_schedules" => {
            ",UNIQUE(package,nid,ord),FOREIGN KEY(package,nid) REFERENCES anki_notes(package,source_id),FOREIGN KEY(package) REFERENCES anki_collection_timing(package)"
        }
        "anki_package_revlog" => {
            ",FOREIGN KEY(package,cid) REFERENCES anki_card_schedules(package,id)"
        }
        "anki_imported_progress" => {
            ",FOREIGN KEY(card_id) REFERENCES learning_cards(id),FOREIGN KEY(package,source_id) REFERENCES anki_card_schedules(package,id)"
        }
        "review_sessions" => {
            ",UNIQUE(id,card_id),FOREIGN KEY(card_id) REFERENCES learning_cards(id)"
        }
        "card_reviews" => {
            ",UNIQUE(session_id),FOREIGN KEY(card_id) REFERENCES learning_cards(id),FOREIGN KEY(session_id,card_id) REFERENCES review_sessions(id,card_id)"
        }
        "anki_deck_answers" | "anki_review_exports" => {
            ",FOREIGN KEY(card_id,request_id) REFERENCES card_reviews(card_id,request_id)"
        }
        _ => "",
    }
}
pub(super) fn schema(db: &Connection) -> Result<()> {
    define_schema(db, true, true, true, true)
}
fn define_schema(
    db: &Connection,
    tags: bool,
    foreign_keys: bool,
    projections: bool,
    source_positions: bool,
) -> Result<()> {
    for t in TABLES {
        if t.name == "anki_package_tags" && !tags || !projections && projection_table(t.name) {
            continue;
        }
        let fields = if !source_positions && t.name == "anki_card_homes" {
            "card_id,package,source_id,source_card_id"
        } else {
            t.fields
        };
        let cols = fields
            .split(',')
            .map(|c| format!("{c} ANY"))
            .collect::<Vec<_>>()
            .join(",");
        db.execute_batch(&format!(
            "CREATE TABLE {} ({cols},PRIMARY KEY({}){}) STRICT",
            t.name,
            t.key,
            if foreign_keys {
                constraints(t.name)
            } else {
                ""
            }
        ))?;
    }
    db.execute_batch("CREATE TABLE media_files(package TEXT,name TEXT,content_type TEXT,sha256 TEXT,PRIMARY KEY(package,name)) STRICT")?;
    db.pragma_update(None, "application_id", APP_ID)?;
    db.pragma_update(None, "user_version", 1)?;
    Ok(())
}

pub(super) fn validate_schema(db: &Connection) -> Result<bool> {
    ensure!(
        db.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0))? == APP_ID
            && db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 1,
        "Unexpected .ndeck SQLite format"
    );
    let clean = Connection::open_in_memory()?;
    let tags = crate::untrusted_sqlite::is_regular_table(db, "anki_package_tags")?;
    let projections = crate::untrusted_sqlite::is_regular_table(db, "anki_merged_cards")?;
    let source_positions = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('anki_card_homes') WHERE name='source_new_position')",
        [],
        |row| row.get::<_, bool>(0),
    )?;
    define_schema(&clean, tags, true, projections, source_positions)?;
    fn definitions(c: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
        c.prepare(
            "SELECT name,sql FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
    }
    let actual = definitions(db)?;
    if definitions(&clean)? == actual {
        return Ok(source_positions);
    }
    let legacy = Connection::open_in_memory()?;
    define_schema(&legacy, false, false, false, false)?;
    ensure!(
        !tags && definitions(&legacy)? == actual,
        "Unexpected .ndeck SQLite schema"
    );
    // Early v1 files omit the tag directory and foreign-key declarations.
    // Check their rows against our own schema before letting a target library
    // with an overlapping ID satisfy a missing reference.
    for table in TABLES
        .iter()
        .filter(|t| t.name != "anki_package_tags" && !projection_table(t.name))
    {
        let keys = clean
            .prepare(
                r#"SELECT id,"table","from","to" FROM pragma_foreign_key_list(?1) ORDER BY id,seq"#,
            )?
            .query_map([table.name], |r| {
                Ok((
                    r.get::<_, usize>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for fk in keys.chunk_by(|a, b| a.0 == b.0) {
            let comparisons = fk
                .iter()
                .map(|(_, _, from, to)| format!("p.{to}=c.{from}"))
                .collect::<Vec<_>>()
                .join(" AND ");
            let sql = format!(
                "SELECT EXISTS(SELECT 1 FROM {} c WHERE NOT EXISTS(SELECT 1 FROM {} p WHERE {comparisons}))",
                table.name, fk[0].1
            );
            ensure!(
                !db.query_row(&sql, [], |r| r.get::<_, bool>(0))?,
                "Deck package has missing related records"
            );
        }
    }
    Ok(false)
}

fn projection_table(name: &str) -> bool {
    matches!(name, "anki_merged_cards" | "anki_merged_models")
}

pub(super) fn present(db: &Connection, t: &Table) -> Result<bool> {
    Ok((t.name != "anki_package_tags" && !projection_table(t.name))
        || crate::untrusted_sqlite::is_regular_table(db, t.name)?)
}

pub(super) fn scoped_sql(t: &Table, source_positions: bool) -> String {
    let fields = if !source_positions && t.name == "anki_card_homes" {
        "card_id,package,source_id,source_card_id,NULL AS source_new_position"
    } else {
        t.fields
    };
    format!(
        "{CTE}SELECT {fields} FROM {} WHERE {} ORDER BY {}",
        t.name, t.scope, t.key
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
    source_positions: bool,
    mut visit: impl FnMut(Vec<Value>) -> Result<()>,
) -> Result<usize> {
    let mut stmt = db.prepare(&scoped_sql(t, source_positions))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn early_version_one_without_tag_directory_still_checks_foreign_keys() -> Result<()> {
        let early = Connection::open_in_memory()?;
        define_schema(&early, false, false, false, false)?;
        assert!(!validate_schema(&early)?);
        early.execute(
            "INSERT INTO deck_cards VALUES(zeroblob(16),zeroblob(16))",
            [],
        )?;
        assert!(validate_schema(&early).is_err());
        let current = Connection::open_in_memory()?;
        define_schema(&current, false, true, false, false)?;
        assert!(!validate_schema(&current)?);
        let previous = Connection::open_in_memory()?;
        define_schema(&previous, true, true, true, false)?;
        assert!(!validate_schema(&previous)?);
        let deck = Uuid::from_u128(1);
        let card = Uuid::from_u128(2);
        previous.pragma_update(None, "foreign_keys", false)?;
        previous.execute("INSERT INTO deck_cards VALUES(?,?)", [Id(deck), Id(card)])?;
        previous.execute(
            "INSERT INTO anki_card_homes VALUES(?,'original',5,9)",
            [Id(card)],
        )?;
        let homes = TABLES.iter().find(|t| t.name == "anki_card_homes").unwrap();
        assert_eq!(
            rows(&previous, homes, deck, false, false, |row| {
                assert_eq!(row[4], Value::Null);
                Ok(())
            })?,
            1
        );
        let updated = Connection::open_in_memory()?;
        schema(&updated)?;
        assert!(validate_schema(&updated)?);
        Ok(())
    }
}
