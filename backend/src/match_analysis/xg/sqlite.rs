//! Read-time rating selection. Use the same job projection for library
//! sorting/filtering and player history. Only older results need the indexed
//! scan of saved decisions. Never rewrite a job when switching profiles.
use super::{Counts, Decision, project};
use crate::{
    model::MatchAnalysisSummary,
    sqlite_store::{
        codec::{Id, Json},
        functions::SCHEMA_FUNCTION,
    },
};
use rusqlite::{
    Connection,
    functions::{Aggregate, Context},
};
use std::collections::BTreeMap;
use uuid::Uuid;

const ENABLED: &str = "coalesce((SELECT current_configuration ->> '$.analysis.pr_method'
    FROM configuration_state WHERE singleton = 1), 'classic') = 'xg'";

/// Expects the match as m and its completed job as j.
pub(crate) fn rated_result() -> String {
    format!(
        "CASE WHEN {ENABLED} THEN nd_xg_result(j.result, m.match_length,
        coalesce(j.result ->> '$.xg_counts_v1',
            (SELECT nd_xg_counts(a.data) FROM move_analyses a WHERE a.job_id = j.id)))
        ELSE j.result END"
    )
}

struct LegacyCounts;
impl Aggregate<Option<Counts>, Option<Json<Counts>>> for LegacyCounts {
    fn init(&self, _: &mut Context<'_>) -> rusqlite::Result<Option<Counts>> {
        Ok(Some(Counts::default()))
    }

    fn step(&self, ctx: &mut Context<'_>, state: &mut Option<Counts>) -> rusqlite::Result<()> {
        if let Some(counts) = state {
            let Some(d) = ctx
                .get_raw(0)
                .as_str()
                .ok()
                .and_then(|s| serde_json::from_str::<Decision>(s).ok())
            else {
                *state = None;
                return Ok(());
            };
            if counts.record(&d).is_none() {
                *state = None;
            }
        }
        Ok(())
    }

    fn finalize(
        &self,
        _: &mut Context<'_>,
        state: Option<Option<Counts>>,
    ) -> rusqlite::Result<Option<Json<Counts>>> {
        Ok(state.flatten().map(Json))
    }
}

pub(crate) fn register(db: &Connection) -> rusqlite::Result<()> {
    db.create_aggregate_function("nd_xg_counts", 1, SCHEMA_FUNCTION, LegacyCounts)?;
    db.create_scalar_function("nd_xg_result", 3, SCHEMA_FUNCTION, |ctx| {
        let (Ok(Json(mut summary)), Ok(length), Ok(Json(counts))) = (
            ctx.get::<Json<MatchAnalysisSummary>>(0),
            ctx.get::<i32>(1),
            ctx.get::<Json<Counts>>(2),
        ) else {
            return Ok(None);
        };
        let Some(rating) = project(&summary, length, Some(counts)) else {
            return Ok(None);
        };
        summary.performance_rating = Some(rating);
        Ok(Some(Json(summary)))
    })
}

pub(crate) struct Selection {
    length: i32,
    legacy: BTreeMap<i32, Option<Counts>>,
}

impl Selection {
    /// Load missing counts in one grouped read for all games in a job.
    pub(crate) fn load(
        db: &Connection,
        job_id: Uuid,
        needs_legacy: bool,
    ) -> rusqlite::Result<Option<Self>> {
        let enabled: bool = db.query_row(&format!("SELECT {ENABLED}"), [], |row| row.get(0))?;
        if !enabled {
            return Ok(None);
        }
        let length = db.query_row(
            "SELECT m.match_length FROM jobs j JOIN matches m ON m.id=j.match_uuid WHERE j.id=?1",
            [Id(job_id)],
            |row| row.get(0),
        )?;
        let mut legacy = BTreeMap::new();
        if needs_legacy {
            let mut stmt=db.prepare("SELECT game_no, nd_xg_counts(data) FROM move_analyses WHERE job_id=?1 GROUP BY game_no")?;
            for row in stmt.query_map([Id(job_id)], |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, Option<Json<Counts>>>(1)?.map(|v| v.0),
                ))
            })? {
                let (game, counts) = row?;
                legacy.insert(game, counts);
            }
        }
        Ok(Some(Self { length, legacy }))
    }

    pub(crate) fn apply(&self, summary: &mut MatchAnalysisSummary, game: Option<i32>) {
        let counts = summary.xg_counts_v1.or_else(|| match game {
            Some(no) => self.legacy.get(&no).copied().flatten(),
            None => self
                .legacy
                .values()
                .try_fold(Counts::default(), |acc, item| acc.merge((*item)?)),
        });
        summary.performance_rating = project(summary, self.length, counts);
    }
}
