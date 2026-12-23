//! Original package scheduling and the initial state for NeonDojo's study queue.
use crate::{
    learning::{Rating, scheduler::replay_anki},
    sqlite_store::{
        WriteTx,
        codec::{Id, Micros},
    },
};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDate, TimeZone, Utc};
use rusqlite::{
    Connection, OptionalExtension, params, params_from_iter,
    types::{Value, ValueRef},
};

const CARD_COLUMNS: &str =
    "id,nid,did,ord,mod,usn,type,queue,due,ivl,factor,reps,lapses,left,odue,odid,flags,data";
const LOG_COLUMNS: &str = "id,cid,usn,ease,ivl,lastIvl,factor,time,type";

pub(super) struct PackageScheduling {
    created: i64,
    offset: Option<i32>,
    rollover: u32,
    cards: Vec<Vec<Value>>,
    reviews: Vec<Vec<Value>>,
}

// Charge both the owned SQL values and their backing bytes before copying
// them out of the untrusted file. The same budget covers both tables.
fn records(
    db: &Connection,
    table: &str,
    columns: &str,
    budget: &mut usize,
) -> Result<Vec<Vec<Value>>> {
    ensure!(
        crate::untrusted_sqlite::is_regular_table(db, table)?,
        "Missing Anki {table} table"
    );
    let mut stmt = db.prepare(&format!("SELECT {columns} FROM {table}"))?;
    let width = stmt.column_count();
    let mut rows = stmt.query([])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let mut size = size_of::<Vec<Value>>() + width * size_of::<Value>();
        for i in 0..width {
            match row.get_ref(i)? {
                ValueRef::Integer(_) if table == "revlog" || i < width - 1 => (),
                ValueRef::Text(s) if table == "cards" && i == width - 1 => {
                    std::str::from_utf8(s)?;
                    size += s.len();
                }
                _ => anyhow::bail!("Invalid scheduling value in Anki {table}"),
            }
        }
        *budget = budget
            .checked_sub(size)
            .context("Anki scheduling records exceed the package limit")?;
        result.push(
            (0..width)
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<_>>()?,
        );
    }
    Ok(result)
}

impl PackageScheduling {
    pub fn read(db: &Connection) -> Result<Self> {
        let (created, version): (i64, i32) = db.query_row("SELECT crt,ver FROM col", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        let (offset, rollover): (Option<i32>, Option<u32>) = if version == 11 {
            db.query_row("SELECT json_extract(conf,'$.creationOffset'),json_extract(conf,'$.rollover') FROM col",
                [], |r| Ok((r.get(0)?,r.get(1)?)))?
        } else {
            ensure!(
                crate::untrusted_sqlite::is_regular_table(db, "config")?,
                "Missing Anki config table"
            );
            let mut query =
                db.prepare("SELECT json_extract(CAST(val AS TEXT),'$') FROM config WHERE key=?1")?;
            (
                query
                    .query_row(["creationOffset"], |r| r.get(0))
                    .optional()?
                    .flatten(),
                query
                    .query_row(["rollover"], |r| r.get(0))
                    .optional()?
                    .flatten(),
            )
        };
        let rollover = rollover.unwrap_or(4);
        ensure!(
            rollover < 24 && offset.is_none_or(|m| (-1439..=1439).contains(&m)),
            "Invalid Anki collection timing"
        );
        let mut budget = super::flashcards::MAX_UNCOMPRESSED as usize;
        Ok(Self {
            created,
            offset,
            rollover,
            cards: records(db, "cards", CARD_COLUMNS, &mut budget)?,
            reviews: records(db, "revlog", LOG_COLUMNS, &mut budget)?,
        })
    }

    pub fn save(&self, tx: &WriteTx<'_>, package: &str) -> Result<()> {
        tx.execute("INSERT INTO anki_collection_timing VALUES (?1,?2,?3,?4) ON CONFLICT(package) DO NOTHING",
            params![package,self.created,self.offset,self.rollover])?;
        let package_value = Value::Text(package.to_owned());
        for (table, columns, rows) in [
            ("anki_card_schedules", CARD_COLUMNS, &self.cards),
            ("anki_package_revlog", LOG_COLUMNS, &self.reviews),
        ] {
            let placeholders = vec!["?"; columns.split(',').count() + 1].join(",");
            let mut insert = tx.prepare(&format!(
                "INSERT INTO {table}(package,{columns}) VALUES ({placeholders}) ON CONFLICT(package,id) DO NOTHING"
            ))?;
            for row in rows {
                let values = std::iter::once(&package_value).chain(row);
                insert.execute(params_from_iter(values))?;
            }
        }
        Ok(())
    }
}

struct Timing {
    first_day: NaiveDate,
    rollover: u32,
    next_day: DateTime<Utc>,
}

/// Use the destination's offset on the due date. At a spring-forward gap,
/// the day starts at the first available local minute after the cutoff.
pub(in crate::learning) fn day_start(day: NaiveDate, hour: u32) -> Result<DateTime<Utc>> {
    let wall_time = day
        .and_hms_opt(hour, 0, 0)
        .context("Invalid Anki rollover")?;
    for gap in 0..=1440 {
        let local = wall_time
            .checked_add_signed(Duration::minutes(gap))
            .context("Anki date out of range")?;
        if let Some(instant) = Local.from_local_datetime(&local).earliest() {
            return Ok(instant.to_utc());
        }
    }
    anyhow::bail!("Anki study day has no local rollover")
}

impl Timing {
    fn load(tx: &WriteTx<'_>, package: &str) -> Result<Self> {
        let (created, west, rollover): (i64, Option<i32>, u32) = tx.query_row(
            "SELECT created_secs,creation_offset_west,rollover_hour FROM anki_collection_timing WHERE package=?1",
            [package], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let now = tx.now().with_timezone(&Local);
        let created = DateTime::from_timestamp(created, 0)
            .context("Invalid Anki collection creation time")?;
        let source_zone = west
            .and_then(|m| FixedOffset::west_opt(m * 60))
            .unwrap_or(*now.offset());
        let today = now.date_naive();
        let today_start = day_start(today, rollover)?;
        let (study_day, next_day) = if tx.now() < today_start {
            (
                today.pred_opt().context("Anki date out of range")?,
                today_start,
            )
        } else {
            (
                today,
                day_start(
                    today.succ_opt().context("Anki date out of range")?,
                    rollover,
                )?,
            )
        };
        Ok(Self {
            first_day: created
                .with_timezone(&source_zone)
                .date_naive()
                .min(study_day),
            rollover,
            next_day,
        })
    }

    fn due(
        &self,
        kind: i32,
        queue: i32,
        due: i64,
        filtered: bool,
    ) -> Result<Option<DateTime<Utc>>> {
        // Filtered decks carry the original deck's position/date in odue.
        // Buried and suspended cards also need their underlying card type.
        let (new, seconds) = if filtered || queue < 0 {
            (kind == 0, matches!(kind, 1 | 3) && due > 1_000_000_000)
        } else {
            (queue == 0, matches!(queue, 1 | 4))
        };
        if new {
            return Ok(None);
        }
        if seconds {
            return Ok(Some(
                DateTime::from_timestamp(due, 0).context("Invalid Anki learning timestamp")?,
            ));
        }
        let days = Duration::try_days(due).context("Anki due day out of range")?;
        let day = self
            .first_day
            .checked_add_signed(days)
            .context("Anki due date out of range")?;
        Ok(Some(day_start(day, self.rollover)?))
    }
}

#[derive(Default, serde::Deserialize)]
struct CardData {
    #[serde(rename = "s")]
    stability: Option<f32>,
    #[serde(rename = "d")]
    difficulty: Option<f32>,
    #[serde(rename = "lrt")]
    last_review_secs: Option<i64>,
}

fn memory(
    tx: &WriteTx<'_>,
    package: &str,
    cid: i64,
    data: &str,
    due: Option<DateTime<Utc>>,
    interval: i32,
) -> Result<Option<(f64, f64, Micros)>> {
    let extra: CardData = serde_json::from_str(data).unwrap_or_default();
    let mut query = tx.prepare_cached("SELECT id,ease FROM anki_package_revlog
        WHERE package=?1 AND cid=?2 AND ease BETWEEN 1 AND 4 AND (type IN (0,1,2) OR (type=3 AND factor!=0)) ORDER BY id")?;
    let reviews = query
        .query_map(params![package, cid], |r| {
            let rating = match r.get::<_, i64>(1)? {
                1 => Rating::Again,
                2 => Rating::Hard,
                3 => Rating::Good,
                _ => Rating::Easy,
            };
            Ok((r.get(0)?, rating))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if let (Some(s), Some(d)) = (extra.stability, extra.difficulty)
        && s.is_finite()
        && s > 0.0
        && (1.0..=10.0).contains(&d)
    {
        let last = extra
            .last_review_secs
            .and_then(|secs| DateTime::from_timestamp(secs, 0))
            .or_else(|| {
                reviews
                    .last()
                    .and_then(|(id, _)| DateTime::from_timestamp_millis(*id))
            })
            .or_else(|| due?.checked_sub_signed(Duration::days(i64::from(interval))));
        if let Some(last) = last {
            return Ok(Some((s.into(), d.into(), Micros(last))));
        }
    }
    Ok(replay_anki(&reviews)?.map(|(state, last)| {
        (
            state.stability.into(),
            state.difficulty.into(),
            Micros(last),
        )
    }))
}

/// Apply the latest package progress. A locally rated card keeps its native
/// due date and memory while its imported repetition count can still advance.
pub(super) fn apply(tx: &WriteTx<'_>, package: &str) -> Result<()> {
    let timing = Timing::load(tx, package)?;
    let mut stmt = tx.prepare(
        "SELECT c.id,s.id,s.type,s.queue,s.due,s.odue,s.odid,s.reps,s.data,s.ivl,c.review_count
        FROM anki_card_schedules s JOIN anki_notes n ON (n.package,n.source_id)=(s.package,s.nid)
        JOIN anki_card_notes l ON (l.package,l.guid)=(n.package,n.guid)
        JOIN anki_card_faces f ON f.card_id=l.card_id AND f.template_number=s.ord+1
        JOIN learning_cards c ON c.id=l.card_id
        LEFT JOIN anki_imported_progress p ON p.card_id=c.id
        LEFT JOIN anki_card_schedules old ON (old.package,old.id)=(p.package,p.source_id)
        WHERE s.package=?1 AND
          (p.card_id IS NULL OR (p.package!=s.package AND s.mod>old.mod))
        ORDER BY s.id",
    )?;
    let mut rows = stmt.query([package])?;
    while let Some(row) = rows.next()? {
        let card: Id = row.get(0)?;
        let cid: i64 = row.get(1)?;
        let kind: i32 = row.get(2)?;
        let queue: i32 = row.get(3)?;
        let original_due: i64 = row.get(5)?;
        let filtered = row.get::<_, i64>(6)? != 0;
        let due = timing.due(
            kind,
            queue,
            if filtered && original_due != 0 {
                original_due
            } else {
                row.get(4)?
            },
            filtered,
        )?;
        let reps: i32 = row.get(7)?;
        ensure!(reps >= 0, "Negative Anki review count");
        let rated_here = row.get::<_, i32>(10)? > 0;
        let hold = match (rated_here, queue) {
            (false, -1) => Some(i64::MAX),
            (false, -3 | -2) => Some(timing.next_day.timestamp_micros()),
            _ => None,
        };
        tx.prepare_cached("INSERT INTO anki_imported_progress VALUES (?1,?2,?3,?4)
            ON CONFLICT(card_id) DO UPDATE SET package=excluded.package,source_id=excluded.source_id,held_until=excluded.held_until")?
            .execute(params![card,package,cid,hold])?;
        if rated_here {
            tx.prepare_cached(
                "UPDATE learning_cards SET anki_review_count=?2,version=version+1,updated_at=?3
                        WHERE id=?1 AND anki_review_count!=?2",
            )?
            .execute(params![card, reps, Micros(tx.now())])?;
            continue;
        }
        let state = if kind == 0 {
            None
        } else {
            memory(
                tx,
                package,
                cid,
                row.get_ref(8)?.as_str()?,
                due,
                row.get(9)?,
            )?
        };
        tx.prepare_cached(
            "UPDATE learning_cards SET due_at=coalesce(?2,created_at),anki_review_count=?3,
            stability=?4,difficulty=?5,last_review=?6,version=version+1,updated_at=?7 WHERE id=?1",
        )?
        .execute(params![
            card,
            due.map(Micros),
            reps,
            state.map(|s| s.0),
            state.map(|s| s.1),
            state.map(|s| s.2),
            Micros(tx.now())
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::learning::{ReviewCard, reviews::sqlite as reviews};
    use uuid::Uuid;

    // Two exports of the same Anki card use the same source IDs but have
    // different dates, repetitions and SM-2 history.
    fn snapshot(tx: &WriteTx<'_>, package: &str, modified: i64, reps: i32) -> Result<()> {
        tx.execute("INSERT INTO anki_source_packages VALUES (?1)", [package])?;
        tx.execute(
            "INSERT INTO anki_collection_timing VALUES (?1,1700000000,0,4)",
            [package],
        )?;
        tx.execute("INSERT INTO anki_note_types VALUES (?1,1,'{}')", [package])?;
        tx.execute(
            "INSERT INTO anki_notes VALUES (?1,'guid',1,1,1,1,0,0,1,'','','value')",
            [package],
        )?;
        tx.execute(
            "INSERT INTO anki_card_schedules VALUES
            (?1,10,1,1,0,?2,0,2,2,15,12,2400,?3,1,0,0,0,0,'')",
            params![package, modified, reps],
        )?;
        tx.execute(
            "INSERT INTO anki_package_revlog VALUES (?1,1700000001000,10,0,3,12,1,2400,500,1)",
            [package],
        )?;
        tx.execute(
            "INSERT INTO anki_card_notes(card_id,package,guid) VALUES(zeroblob(16),?1,'guid')
                    ON CONFLICT(card_id) DO UPDATE SET package=excluded.package",
            [package],
        )?;
        tx.execute("UPDATE anki_card_faces SET package=?1", [package])?;
        apply(tx, package)
    }

    #[tokio::test]
    async fn newer_exports_update_imported_counts_and_keep_local_grades_and_memory() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = crate::library::open(dir.path().join("library.sqlite")).await?;
        store
            .write(|tx| -> Result<()> {
                tx.execute_batch(
                    r#"INSERT INTO learning_cards(id,signature,payload,due_at,created_at,updated_at)
                VALUES(zeroblob(16),'anki:guid:1','{"kind":"anki","prompt":"Card"}',0,0,0);
                INSERT INTO anki_card_faces VALUES(zeroblob(16),'first','','Q','A',1);"#,
                )?;
                snapshot(tx, "first", 1, 7)?;
                let (s, d, last): (f64, f64, i64) = tx.query_row(
                    "SELECT stability,difficulty,last_review FROM learning_cards",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                let (memory, at) = replay_anki(&[(1700000001000, Rating::Good)])?.unwrap();
                assert_eq!(
                    (s, d, last),
                    (
                        memory.stability.into(),
                        memory.difficulty.into(),
                        at.timestamp_micros()
                    )
                );
                Ok(())
            })
            .await?;
        let id = Uuid::nil();
        let card = reviews::reveal(&store, id, 1)
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.body.error))?;
        let (grade, _) = reviews::rate_with_undo(
            &store,
            id,
            ReviewCard {
                session_id: card.session_id,
                request_id: Uuid::new_v4(),
                rating: Rating::Hard,
            },
        )
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.body.error))?;
        assert_eq!(grade.review_count, 8);
        store.write(move |tx| -> Result<()> {
            snapshot(tx,"updated",2,9)?;
            snapshot(tx,"outdated",0,3)?;
            let row = tx.query_row("SELECT review_count,anki_review_count,due_at,stability,difficulty FROM learning_cards",[],|r|
                Ok((r.get::<_,i32>(0)?,r.get::<_,i32>(1)?,r.get::<_,Micros>(2)?,r.get::<_,f64>(3)?,r.get::<_,f64>(4)?)))?;
            assert_eq!(row,(1,9,Micros(grade.due_at),grade.stability,grade.difficulty));
            assert_eq!(tx.query_row("SELECT count(*) FROM card_reviews",[],|r|r.get::<_,i32>(0))?,1);
            assert_eq!(tx.query_row("SELECT count(*) FROM anki_package_revlog",[],|r|r.get::<_,i32>(0))?,3);
            Ok(())
        }).await?;
        store.close().await
    }
}
