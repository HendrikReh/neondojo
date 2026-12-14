//! Scheduling context for an imported card. Membership in another study deck
//! changes where the card is visible; its home supplies the policy and budget.
use crate::{
    learning::{
        CardRow, Rating, RatingIntervals, ReviewResult,
        preset_scheduler::{self, Preset, State, Transition},
    },
    sqlite_store::{WriteTx, codec::Id},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Days, Duration, Local, NaiveDate, Timelike, Utc};
use rand::Rng;
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

pub(super) struct Home {
    name: String,
    preset: Preset,
    state: State,
    rollover: u32,
    fsrs: bool,
    seed: u64,
}

fn study_date(at: DateTime<Utc>, rollover: u32) -> NaiveDate {
    let local = at.with_timezone(&Local);
    let date = local.date_naive();
    if local.hour() < rollover {
        date.pred_opt().unwrap_or(date)
    } else {
        date
    }
}

impl Home {
    pub(super) fn load(db: &Connection, row: &CardRow) -> Result<Option<Self>> {
        let options = db
            .query_row(
                "SELECT p.home_name,p.settings,p.modern,p.rollover,p.fsrs,h.source_card_id,
               coalesce(s.kind,CASE WHEN c.review_count>0 THEN 2
                   WHEN i.type BETWEEN 0 AND 3 THEN i.type WHEN i.type IS NOT NULL THEN 2 ELSE 0 END),
               coalesce(s.remaining,CASE WHEN c.review_count=0 THEN max(0,i.left%1000) END,0),
               coalesce(s.interval_days,CASE WHEN c.review_count=0 THEN i.ivl END),
               CASE WHEN s.ease>0 THEN s.ease WHEN i.factor>0 THEN i.factor/1000.0 END,
               p.desired_retention,p.short_term_with_steps
             FROM anki_card_homes h JOIN learning_cards c ON c.id=h.card_id
             JOIN anki_home_presets p ON (p.home_package,p.home_id)=(h.package,h.source_id)
             LEFT JOIN anki_local_card_schedules s ON s.card_id=h.card_id
             LEFT JOIN anki_imported_progress a ON a.card_id=h.card_id
             LEFT JOIN anki_card_schedules i ON (i.package,i.id)=(a.package,a.source_id)
             WHERE h.card_id=?1",
                [Id(row.id)],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, bool>(2)?,
                        r.get::<_, u32>(3)?,
                        r.get::<_, bool>(4)?,
                        r.get::<_, Option<i64>>(5)?,
                        r.get::<_, i32>(6)?,
                        r.get::<_, u32>(7)?,
                        r.get::<_, Option<i32>>(8)?,
                        r.get::<_, Option<f32>>(9)?,
                        r.get::<_, Option<f32>>(10)?,
                        r.get::<_, bool>(11)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            name,
            settings,
            modern,
            rollover,
            fsrs,
            cid,
            kind,
            remaining,
            interval,
            ease,
            retention,
            short_term_with_steps,
        )) = options
        else {
            return Ok(None);
        };
        let interval = interval.map(|n| n.max(0) as u32).unwrap_or_else(|| {
            row.last_review.map_or(0, |at| {
                (study_date(row.due_at, rollover) - study_date(at, rollover))
                    .num_days()
                    .max(1) as u32
            })
        });
        let mut preset = Preset::from_settings(&settings, modern)?;
        preset.short_term_with_steps = short_term_with_steps;
        preset.set_desired_retention(retention);
        // A legacy local grade can predate the home assignment and have no
        // SM-2 ease. Seed its first preset-driven review with the preset ease.
        let ease = ease
            .filter(|value| value.is_finite())
            .unwrap_or(preset.initial_ease);
        Ok(Some(Self {
            name,
            preset,
            state: State {
                kind,
                remaining,
                interval,
                ease,
            },
            rollover,
            fsrs,
            seed: cid
                .map_or(row.id.as_u128() as u64, |id| id as u64)
                .wrapping_add(row.review_count as u64)
                .wrapping_add(row.anki_review_count as u64),
        }))
    }

    pub(super) fn schedule(&self) -> crate::learning::HomeSchedule {
        crate::learning::HomeSchedule {
            name: self.name.clone(),
            retention: self.fsrs.then_some(self.preset.retention),
        }
    }

    fn next(&self, row: &CardRow, rating: Rating, now: DateTime<Utc>) -> Result<Transition> {
        let today = study_date(now, self.rollover);
        let elapsed = row.last_review.map_or(0, |at| {
            (today - study_date(at, self.rollover)).num_days().max(0) as u32
        });
        let late = (today - study_date(row.due_at, self.rollover)).num_days() as i32;
        preset_scheduler::transition(
            &self.preset,
            self.state,
            row,
            rating,
            elapsed,
            late,
            self.fsrs,
            self.seed,
        )
    }

    pub(super) fn previews(&self, row: &CardRow, now: DateTime<Utc>) -> Result<RatingIntervals> {
        let seconds = |r| self.next(row, r, now).map(|t| t.seconds);
        Ok(RatingIntervals {
            again: seconds(Rating::Again)?,
            hard: seconds(Rating::Hard)?,
            good: seconds(Rating::Good)?,
            easy: seconds(Rating::Easy)?,
        })
    }

    pub(super) fn grade(
        &self,
        tx: &WriteTx<'_>,
        row: &CardRow,
        rating: Rating,
        now: DateTime<Utc>,
    ) -> Result<ReviewResult> {
        let t = self.next(row, rating, now)?;
        let today = study_date(now, self.rollover);
        let day_start = super::super::anki::study_day_start;
        let due_at = if t.state.kind == 2 {
            let day = today
                .checked_add_days(Days::new(u64::from(t.state.interval)))
                .context("Review date out of range")?;
            day_start(day, self.rollover)?
        } else {
            let raw = now
                .checked_add_signed(
                    Duration::try_seconds(t.seconds).context("Learning interval out of range")?,
                )
                .context("Learning date out of range")?;
            let day = study_date(raw, self.rollover);
            if day > today {
                day_start(day, self.rollover)?
            } else {
                let cutoff = day_start(
                    today.succ_opt().context("Review date out of range")?,
                    self.rollover,
                )?;
                let width = (t.seconds / 4).clamp(1, 300);
                (raw + Duration::seconds(rand::rng().random_range(0..width)))
                    .min(cutoff - Duration::seconds(1))
            }
        };
        tx.execute(
            "INSERT INTO anki_local_card_schedules(card_id,kind,remaining,interval_days,ease)
            VALUES (?1,?2,?3,?4,?5) ON CONFLICT(card_id) DO UPDATE SET kind=excluded.kind,
            remaining=excluded.remaining,interval_days=excluded.interval_days,ease=excluded.ease",
            params![
                Id(row.id),
                t.state.kind,
                t.state.remaining,
                t.state.interval,
                t.state.ease
            ],
        )?;
        Ok(ReviewResult {
            card_id: row.id,
            version: row.version + 1,
            due_at,
            interval_seconds: t.seconds,
            stability: f64::from(t.memory.stability),
            difficulty: f64::from(t.memory.difficulty),
            review_count: row.review_count + 1,
        })
    }

    pub(super) fn count_answer(
        &self,
        tx: &WriteTx<'_>,
        card: Uuid,
        request: Uuid,
        now: DateTime<Utc>,
    ) -> Result<()> {
        tx.execute(
            "INSERT INTO anki_deck_answers(card_id,request_id,home_name,study_date,kind)
            VALUES (?1,?2,?3,?4,?5)",
            params![
                Id(card),
                Id(request),
                self.name,
                study_date(now, self.rollover).to_string(),
                self.state.kind
            ],
        )?;
        Ok(())
    }
}
