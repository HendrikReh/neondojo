//! Package-scoped deck options. Schema 11 uses JSON and modern Anki uses
//! protobuf. Preserve each original preset, including fields unknown to us.
use super::source_model::{charge_row, require_table};
use crate::sqlite_store::WriteTx;
use anyhow::{Context, Result, ensure};
use prost::{Message, Oneof};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

pub(super) struct Deck {
    pub(super) name: String,
    preset: Option<i64>,
    new_limit: Option<u32>,
    review_limit: Option<u32>,
    desired_retention: Option<f32>,
    new_override: (Option<String>, Option<u32>),
    review_override: (Option<String>, Option<u32>),
    new_today: (Option<String>, i64),
    review_today: (Option<String>, i64),
}

struct Preset {
    name: String,
    modified: Option<i64>,
    usn: Option<i64>,
    settings: String,
    config: Option<Vec<u8>>,
}

pub(super) struct DeckOptions {
    pub(super) decks: BTreeMap<i64, Deck>,
    presets: BTreeMap<i64, Preset>,
    fsrs: bool,
    short_term_with_steps: bool,
    ignore_review_limit: bool,
    rollover: u32,
}

impl DeckOptions {
    pub(super) fn read(db: &Connection) -> Result<Self> {
        let version: i64 = db.query_row("SELECT ver FROM col", [], |row| row.get(0))?;
        let (preset_sql, deck_sql) = if version == 11 {
            (
                "SELECT p.key, json_extract(p.value,'$.name'), json_extract(p.value,'$.mod'),
                     json_extract(p.value,'$.usn'), p.value FROM col,json_each(col.dconf) p",
                "SELECT d.key,json_extract(d.value,'$.name'),
                     CASE WHEN json_extract(d.value,'$.dyn') = 1 THEN NULL
                          ELSE CAST(coalesce(json_extract(d.value,'$.conf'),1) AS TEXT) END,
                     json_extract(d.value,'$.newLimit'),json_extract(d.value,'$.reviewLimit'),
                     json_extract(d.value,'$.newToday[0]'),coalesce(json_extract(d.value,'$.newToday[1]'),0),
                     json_extract(d.value,'$.revToday[0]'),coalesce(json_extract(d.value,'$.revToday[1]'),0),
                     json_extract(d.value,'$.newLimitToday.today'),json_extract(d.value,'$.newLimitToday.limit'),
                     json_extract(d.value,'$.reviewLimitToday.today'),json_extract(d.value,'$.reviewLimitToday.limit'),
                     json_extract(d.value,'$.desiredRetention')
              FROM col,json_each(col.decks) d",
            )
        } else {
            require_table(db, "deck_config")?;
            require_table(db, "decks")?;
            (
                "SELECT id,name,mtime_secs,usn,config FROM deck_config",
                "SELECT id,replace(name,char(31),'::'),kind,common FROM decks",
            )
        };
        let config_sql = if version == 11 {
            "SELECT json_extract(conf,'$.'||?1) FROM col"
        } else {
            require_table(db, "config")?;
            "SELECT json_extract(CAST(val AS TEXT),'$') FROM config WHERE key=?1"
        };
        use rusqlite::OptionalExtension;
        let config = |key: &str| -> Result<Option<i64>> {
            Ok(db
                .query_row(config_sql, [key], |r| r.get(0))
                .optional()?
                .flatten())
        };
        let created: i64 = db.query_row("SELECT crt FROM col", [], |r| r.get(0))?;
        let created = chrono::DateTime::from_timestamp(created, 0)
            .context("Invalid Anki collection creation time")?;
        let first = if let Some(minutes) = config("creationOffset")? {
            let seconds = i32::try_from(minutes)?
                .checked_mul(60)
                .context("Invalid Anki timezone")?;
            created
                .with_timezone(
                    &chrono::FixedOffset::west_opt(seconds).context("Invalid Anki timezone")?,
                )
                .date_naive()
        } else {
            created.with_timezone(&chrono::Local).date_naive()
        };
        let day = |number: Option<i32>| -> Result<Option<String>> {
            number
                .map(|n| {
                    first
                        .checked_add_signed(chrono::Duration::days(i64::from(n)))
                        .map(|date| date.to_string())
                        .context("Invalid Anki study date")
                })
                .transpose()
        };
        let fsrs = config("fsrs")?.unwrap_or(0) != 0;
        let short_term_with_steps = config("fsrsShortTermWithStepsEnabled")?.unwrap_or(0) != 0;
        let ignore_review_limit = config("newCardsIgnoreReviewLimit")?.unwrap_or(0) != 0;
        let rollover = u32::try_from(config("rollover")?.unwrap_or(4))?;
        ensure!(rollover < 24, "Invalid Anki rollover");
        let mut presets = BTreeMap::new();
        let mut remaining = super::flashcards::MAX_UNCOMPRESSED;
        let mut stmt = db.prepare(preset_sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            charge_row(&mut remaining, row)?;
            let (id, settings, config) = if version == 11 {
                (row.get_ref(0)?.as_str()?.parse()?, row.get(4)?, None)
            } else {
                let blob = row.get_ref(4)?.as_blob()?;
                ensure!(blob.len() <= 1024 * 1024, "Anki preset is too large");
                let config = Config::decode(blob).context("Invalid Anki deck preset")?;
                let settings = serde_json::to_string(&config)?;
                remaining = remaining
                    .checked_sub(settings.len() as u64)
                    .context("Anki deck options exceed the package limit")?;
                (row.get(0)?, settings, Some(blob.to_vec()))
            };
            let preset = Preset {
                settings,
                config,
                name: row.get(1)?,
                modified: row.get(2)?,
                usn: row.get(3)?,
            };
            ensure!(
                presets.insert(id, preset).is_none(),
                "Duplicate Anki preset ID"
            );
        }

        let mut decks = BTreeMap::new();
        let mut stmt = db.prepare(deck_sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            charge_row(&mut remaining, row)?;
            ensure!(
                decks.len() < super::flashcards::MAX_PACKAGE_DECKS,
                "Too many Anki decks"
            );
            let name = row.get(1)?;
            let (id, deck) = if version == 11 {
                (
                    row.get_ref(0)?.as_str()?.parse()?,
                    Deck {
                        name,
                        preset: row
                            .get::<_, Option<String>>(2)?
                            .map(|s| s.parse())
                            .transpose()?,
                        new_limit: row.get(3)?,
                        review_limit: row.get(4)?,
                        new_today: (day(row.get(5)?)?, row.get(6)?),
                        review_today: (day(row.get(7)?)?, row.get(8)?),
                        new_override: (day(row.get(9)?)?, row.get(10)?),
                        review_override: (day(row.get(11)?)?, row.get(12)?),
                        desired_retention: row.get(13)?,
                    },
                )
            } else {
                let kind = DeckKind::decode(row.get_ref(2)?.as_blob()?)?;
                let normal = match kind.value.context("Missing Anki deck kind")? {
                    Kind::Normal(n) => Some(n),
                    Kind::Filtered(_) => None,
                };
                let counts = DeckCommon::decode(row.get_ref(3)?.as_blob()?)?;
                let date = day(Some(counts.last_day))?;
                let override_limit =
                    |limit: Option<&DayLimit>| -> Result<(Option<String>, Option<u32>)> {
                        Ok((day(limit.map(|v| v.today))?, limit.map(|v| v.limit)))
                    };
                (
                    row.get(0)?,
                    Deck {
                        name,
                        preset: normal.as_ref().map(|n| n.config_id),
                        new_limit: normal.as_ref().and_then(|n| n.new_limit),
                        review_limit: normal.as_ref().and_then(|n| n.review_limit),
                        desired_retention: normal.as_ref().and_then(|n| n.desired_retention),
                        new_override: override_limit(
                            normal.as_ref().and_then(|n| n.new_today.as_ref()),
                        )?,
                        review_override: override_limit(
                            normal.as_ref().and_then(|n| n.review_today.as_ref()),
                        )?,
                        new_today: (date.clone(), i64::from(counts.new_studied)),
                        review_today: (date, i64::from(counts.review_studied)),
                    },
                )
            };
            ensure!(decks.insert(id, deck).is_none(), "Duplicate Anki deck ID");
        }
        Ok(Self {
            decks,
            presets,
            fsrs,
            short_term_with_steps,
            ignore_review_limit,
            rollover,
        })
    }

    pub(super) fn save(&self, tx: &WriteTx<'_>, package: &str, with_progress: bool) -> Result<()> {
        tx.execute(
            "INSERT INTO anki_scheduler_collections(package,fsrs,short_term_with_steps,ignore_review_limit,rollover)
            VALUES (?1,?2,?3,?4,?5) ON CONFLICT(package) DO NOTHING",
            params![package, self.fsrs, self.short_term_with_steps,self.ignore_review_limit, self.rollover],
        )?;
        let mut preset_row = tx.prepare(
            "INSERT INTO anki_deck_presets (package,source_id,name,modified_secs,usn,settings,config)
             VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(package,source_id) DO NOTHING")?;
        for (id, p) in &self.presets {
            preset_row.execute(params![
                package, id, p.name, p.modified, p.usn, p.settings, p.config
            ])?;
        }
        let mut deck_row = tx.prepare(
            "INSERT INTO anki_package_decks (package,source_id,name,preset_id)
             VALUES (?1,?2,?3,?4) ON CONFLICT(package,source_id) DO NOTHING",
        )?;
        for (id, d) in &self.decks {
            deck_row.execute(params![package, id, d.name, d.preset])?;
            tx.execute("UPDATE anki_package_decks SET new_limit=?3,review_limit=?4,
                new_today_date=CASE WHEN ?5 THEN ?6 ELSE new_today_date END,
                new_today_count=CASE WHEN ?5 THEN ?7 ELSE new_today_count END,
                review_today_date=CASE WHEN ?5 THEN ?8 ELSE review_today_date END,
                review_today_count=CASE WHEN ?5 THEN ?9 ELSE review_today_count END,
                new_override_date=?10,new_override_limit=?11,review_override_date=?12,review_override_limit=?13,
                desired_retention=?14
                WHERE package=?1 AND source_id=?2",
                params![package,id,d.new_limit,d.review_limit,with_progress,
                    d.new_today.0,d.new_today.1,d.review_today.0,d.review_today.1,
                    d.new_override.0,d.new_override.1,d.review_override.0,d.review_override.1,d.desired_retention])?;
        }
        tx.execute(
            "INSERT INTO anki_deck_preset_sources(deck_id,package,source_id)
             SELECT l.deck_id,d.package,d.source_id FROM anki_package_decks d
             JOIN anki_source_decks l ON l.source_name=d.name WHERE d.package=?1
             ON CONFLICT(deck_id) DO UPDATE SET package=excluded.package,source_id=excluded.source_id",
            [package])?;
        Ok(())
    }
}

#[derive(Message)]
struct DeckKind {
    #[prost(oneof = "Kind", tags = "1, 2")]
    value: Option<Kind>,
}
#[derive(Oneof)]
enum Kind {
    #[prost(message, tag = "1")]
    Normal(NormalDeck),
    #[prost(message, tag = "2")]
    Filtered(()),
}
#[derive(Message)]
struct NormalDeck {
    #[prost(int64, tag = "1")]
    config_id: i64,
    #[prost(uint32, optional, tag = "6")]
    review_limit: Option<u32>,
    #[prost(uint32, optional, tag = "7")]
    new_limit: Option<u32>,
    #[prost(message, optional, tag = "8")]
    review_today: Option<DayLimit>,
    #[prost(message, optional, tag = "9")]
    new_today: Option<DayLimit>,
    #[prost(float, optional, tag = "10")]
    desired_retention: Option<f32>,
}
#[derive(Message)]
struct DayLimit {
    #[prost(uint32, tag = "1")]
    limit: u32,
    #[prost(int32, tag = "2")]
    today: i32,
}
#[derive(Message)]
struct DeckCommon {
    #[prost(int32, tag = "3")]
    last_day: i32,
    #[prost(int32, tag = "4")]
    new_studied: i32,
    #[prost(int32, tag = "5")]
    review_studied: i32,
}

// Storage fields of DeckConfig.Config. Enum values stay numeric so a newer
// Anki can introduce values without changing the saved setting.
#[derive(Message, serde::Serialize)]
struct Config {
    #[prost(float, repeated, tag = "1")]
    learn_steps: Vec<f32>,
    #[prost(float, repeated, tag = "2")]
    relearn_steps: Vec<f32>,
    #[prost(float, repeated, tag = "3")]
    fsrs_params_4: Vec<f32>,
    #[prost(float, repeated, tag = "5")]
    fsrs_params_5: Vec<f32>,
    #[prost(float, repeated, tag = "6")]
    fsrs_params_6: Vec<f32>,
    #[prost(uint32, tag = "9")]
    new_per_day: u32,
    #[prost(uint32, tag = "10")]
    reviews_per_day: u32,
    #[prost(uint32, tag = "35")]
    new_per_day_minimum: u32,
    #[prost(float, tag = "11")]
    initial_ease: f32,
    #[prost(float, tag = "12")]
    easy_multiplier: f32,
    #[prost(float, tag = "13")]
    hard_multiplier: f32,
    #[prost(float, tag = "14")]
    lapse_multiplier: f32,
    #[prost(float, tag = "15")]
    interval_multiplier: f32,
    #[prost(uint32, tag = "16")]
    maximum_review_interval: u32,
    #[prost(uint32, tag = "17")]
    minimum_lapse_interval: u32,
    #[prost(uint32, tag = "18")]
    graduating_interval_good: u32,
    #[prost(uint32, tag = "19")]
    graduating_interval_easy: u32,
    #[prost(int32, tag = "20")]
    new_card_insert_order: i32,
    #[prost(int32, tag = "34")]
    new_card_gather_priority: i32,
    #[prost(int32, tag = "32")]
    new_card_sort_order: i32,
    #[prost(int32, tag = "30")]
    new_mix: i32,
    #[prost(int32, tag = "33")]
    review_order: i32,
    #[prost(int32, tag = "31")]
    interday_learning_mix: i32,
    #[prost(int32, tag = "21")]
    leech_action: i32,
    #[prost(uint32, tag = "22")]
    leech_threshold: u32,
    #[prost(bool, tag = "23")]
    disable_autoplay: bool,
    #[prost(uint32, tag = "24")]
    cap_answer_time_to_secs: u32,
    #[prost(bool, tag = "25")]
    show_timer: bool,
    #[prost(bool, tag = "38")]
    stop_timer_on_answer: bool,
    #[prost(float, tag = "41")]
    seconds_to_show_question: f32,
    #[prost(float, tag = "42")]
    seconds_to_show_answer: f32,
    #[prost(int32, tag = "36")]
    question_action: i32,
    #[prost(int32, tag = "43")]
    answer_action: i32,
    #[prost(bool, tag = "44")]
    wait_for_audio: bool,
    #[prost(bool, tag = "26")]
    skip_question_when_replaying_answer: bool,
    #[prost(bool, tag = "27")]
    bury_new: bool,
    #[prost(bool, tag = "28")]
    bury_reviews: bool,
    #[prost(bool, tag = "29")]
    bury_interday_learning: bool,
    #[prost(float, tag = "37")]
    desired_retention: f32,
    #[prost(string, tag = "46")]
    ignore_revlogs_before_date: String,
    #[prost(float, repeated, tag = "4")]
    easy_days_percentages: Vec<f32>,
    #[prost(float, tag = "40")]
    historical_retention: f32,
    #[prost(string, tag = "45")]
    param_search: String,
    #[prost(bytes, tag = "255")]
    other: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reimport_keeps_snapshots_and_reassigns_the_same_local_deck() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let store = crate::library::open(folder.path().join("library.sqlite")).await?;
        store.write(|tx| -> Result<()> {
            // The local deck was renamed after an older importer created it.
            tx.execute_batch("INSERT INTO decks(id,name,created_at) VALUES (zeroblob(16),'Renamed',0);
                INSERT INTO anki_source_decks VALUES ('Study',zeroblob(16));
                INSERT INTO anki_source_packages VALUES ('first'),('second');")?;
            let source = Connection::open_in_memory()?;
            source.execute_batch(r#"CREATE TABLE col(ver INTEGER,crt INTEGER,conf TEXT,decks TEXT,dconf TEXT);
                INSERT INTO col VALUES (11,0,'{}','{"7":{"name":"Study","conf":"9"}}',
                    '{"9":{"name":"Fast","new":{"perDay":17},"extension":{"unknown":true}}}');"#)?;
            DeckOptions::read(&source)?.save(tx, "first",false)?;
            // Another collection reuses the same preset ID, and has a different deck ID.
            source.execute_batch(r#"UPDATE col SET decks='{"77":{"name":"Study","conf":9}}',
                dconf='{"9":{"name":"Slow","new":{"perDay":3}}}';"#)?;
            let second = DeckOptions::read(&source)?;
            second.save(tx, "second",false)?;
            second.save(tx, "second",false)?;
            let snapshots: Vec<(String, i64, i64)> = tx.prepare(
                "SELECT d.package,d.source_id,json_extract(p.settings,'$.new.perDay')
                 FROM anki_package_decks d JOIN anki_deck_presets p
                   ON (p.package,p.source_id)=(d.package,d.preset_id) ORDER BY d.package")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            assert_eq!(snapshots, [("first".into(), 7, 17), ("second".into(), 77, 3)]);
            let active: (String, String, i64) = tx.query_row(
                "SELECT d.name,a.package,a.source_id FROM decks d JOIN anki_deck_preset_sources a ON a.deck_id=d.id",
                [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            assert_eq!(active, ("Renamed".into(), "second".into(), 77));
            Ok(())
        }).await?;
        store.close().await
    }
}
