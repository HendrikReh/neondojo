use super::*;
#[cfg(any(test, feature = "postgres-reference"))]
use std::collections::BTreeSet;
#[cfg(any(test, feature = "postgres-reference"))]
use std::sync::Mutex;

#[cfg(any(test, feature = "postgres-reference"))]
const MAX_QUEUED_HIT_SETS: usize = 128;

/// Bounded in-memory queue of `(match_id, analysis_id)` review hit sets that
/// read-only GET requests found missing or stale. `browse_indexes::worker`
/// drains and builds them outside HTTP GET transactions.
#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Default)]
pub(crate) struct HitRefreshQueue {
    pending: Mutex<BTreeSet<(Uuid, String)>>,
}

#[cfg(any(test, feature = "postgres-reference"))]
impl HitRefreshQueue {
    #[cfg(any(test, feature = "postgres-reference"))]
    pub(crate) fn enqueue(&self, match_id: Uuid, analysis_id: &str) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.len() < MAX_QUEUED_HIT_SETS {
            pending.insert((match_id, analysis_id.to_owned()));
        }
    }

    #[cfg(any(test, feature = "postgres-reference"))]
    pub(crate) fn take_batch(&self, limit: usize) -> Vec<(Uuid, String)> {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut batch = Vec::with_capacity(limit.min(pending.len()));
        for _ in 0..limit {
            let Some(item) = pending.pop_first() else {
                break;
            };
            batch.push(item);
        }
        batch
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Saved data a hit set was built from: projection version, analysis, source
/// revision, 0089 analysis revision tokens, and per-game cube rules.
pub(super) async fn hits_fingerprint(
    connection: &mut sqlx::PgConnection,
    match_id: Uuid,
    analysis_id: &str,
    job_id: Option<Uuid>,
) -> ApiResult<String> {
    Ok(sqlx::query_scalar(
        "SELECT concat_ws('|', $3::text, m.source_revision::text, m.format,
                coalesce(n.revision, '0:0'),
                coalesce(i.revision, ''),
                coalesce((SELECT string_agg(
                    g.game_no::text || ':' || coalesce(g.cube_enabled::text, 'null'),
                    ',' ORDER BY g.game_no
                ) FROM match_games g WHERE g.match_uuid = m.id), ''))
         FROM matches m
         LEFT JOIN native_analysis_revisions n ON n.job_id = $2
         LEFT JOIN imported_analysis_revisions i ON i.match_id = m.id
         WHERE m.id = $1",
    )
    .bind(match_id)
    .bind(job_id)
    .bind(format!("{HITS_VERSION}:{analysis_id}"))
    .fetch_one(connection)
    .await
    .map_err(anyhow::Error::from)?)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Refresh one `(match_id, analysis_id)` review hit set outside a GET request.
/// Returns `Ok(false)` when the match or analysis no longer exists.
pub async fn refresh_hits(
    pool: &sqlx::PgPool,
    match_id: Uuid,
    analysis_id: &str,
) -> ApiResult<bool> {
    let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
    let format: Option<MatchFormat> = sqlx::query_scalar("SELECT format FROM matches WHERE id=$1")
        .bind(match_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    let Some(format) = format else {
        return Ok(false);
    };
    let selected =
        match crate::analysis_catalog::resolve_selection_on(&mut tx, match_id, Some(analysis_id))
            .await
        {
            Ok(Some(selected)) => selected,
            Ok(None) | Err(_) => return Ok(false),
        };
    tx.commit().await.map_err(anyhow::Error::from)?;
    let (job, imported) = match selected {
        crate::analysis_catalog::SelectedAnalysis::Job(job) => {
            if job.kind == "analysis" {
                return Ok(false);
            }
            (Some(job), false)
        }
        crate::analysis_catalog::SelectedAnalysis::Imported { .. } => (None, true),
    };
    build_hits(
        pool,
        match_id,
        analysis_id,
        job.as_deref(),
        imported,
        format,
    )
    .await?;
    Ok(true)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn drain_hit_queue(state: &AppState) -> ApiResult<bool> {
    let batch = state.review_hit_queue.take_batch(8);
    if batch.is_empty() {
        return Ok(false);
    }
    for (match_id, analysis_id) in &batch {
        if let Err(error) = refresh_hits(state.reference_pool(), *match_id, analysis_id).await {
            tracing::warn!(%match_id, %analysis_id, error = %error.1.error, "Failed to refresh review hit set");
        }
    }
    Ok(batch.len() == 8)
}

/// One validated decision of a hit set, in review order.
pub(super) struct Hit {
    pub(super) game_no: i32,
    pub(super) decision_no: i32,
    pub(super) checker: bool,
    pub(super) id: String,
    pub(super) player: i32,
    pub(super) evaluated: bool,
    pub(super) equity_loss: f64,
}

/// The hit a review row records, when it projects to a valid decision.
pub(super) fn hit_of(
    row: Row,
    match_id: Uuid,
    format: MatchFormat,
    job: Option<&Job>,
) -> Option<Hit> {
    let (game_no, decision_no, checker, id, player) = (
        row.game_no,
        row.decision_no,
        row.kind == "checker",
        row.id.clone(),
        row.player,
    );
    let decision = project(
        row,
        projection::MatchContext {
            id: match_id,
            format,
            has_original: false,
        },
        job,
    )?
    .decision;
    Some(Hit {
        game_no,
        decision_no,
        checker,
        id,
        player,
        evaluated: decision.evaluation_status == "evaluated",
        equity_loss: decision.equity_loss,
    })
}

/// The ids on a numbered page of the hit set's `rows` (id, evaluated, loss
/// in review order) that the query's grades select, and how many it selects.
pub(super) fn hit_page_ids(
    rows: impl IntoIterator<Item = (String, bool, f64)>,
    query: &ReviewQuery,
    thresholds: ErrorThresholds,
    offset: i64,
    limit: i64,
) -> ApiResult<(Vec<String>, i64)> {
    let selected: Vec<String> = rows
        .into_iter()
        .filter(|(_, evaluated, equity_loss)| {
            severity_selected(
                review_severity(*evaluated, *equity_loss, thresholds),
                query.errors_only,
                query.severity,
            )
        })
        .map(|(id, _, _)| id)
        .collect();
    let total = selected.len() as i64;
    let page = selected
        .into_iter()
        .skip(usize::try_from(offset).map_err(anyhow::Error::from)?)
        .take(usize::try_from(limit).map_err(anyhow::Error::from)?)
        .collect();
    Ok((page, total))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Project every decision of the analysis once and store the valid ones with
/// what numbered pages need to count and select them.
pub(super) async fn build_hits(
    pool: &sqlx::PgPool,
    match_id: Uuid,
    analysis_id: &str,
    job: Option<&Job>,
    imported: bool,
    format: MatchFormat,
) -> ApiResult<()> {
    let job_id = job.map(|job| job.id);
    let mut tx = pool
        .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ")
        .await
        .map_err(anyhow::Error::from)?;
    // Concurrent builds for the same analysis must not interleave their rows.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, $2))")
        .bind(format!("{match_id}:{analysis_id}"))
        .bind(crate::advisory_locks::REVIEW_HIT_SET_SEED)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    let fingerprint = hits_fingerprint(&mut tx, match_id, analysis_id, job_id).await?;
    let stored: Option<String> = sqlx::query_scalar(
        "SELECT fingerprint FROM review_hit_sets WHERE match_id=$1 AND analysis_id=$2",
    )
    .bind(match_id)
    .bind(analysis_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    if stored.as_deref() == Some(fingerprint.as_str()) {
        tx.commit().await.map_err(anyhow::Error::from)?;
        return Ok(());
    }
    let mut hits = Vec::new();
    let mut cursor: Option<(i32, i32, bool, String)> = None;
    loop {
        let rows = review_rows_query()
            .bind(match_id)
            .bind(job_id)
            .bind(None::<i32>)
            .bind(None::<i32>)
            .bind(None::<String>)
            .bind(cursor.as_ref().map(|c| c.0))
            .bind(cursor.as_ref().map(|c| c.1))
            .bind(cursor.as_ref().map(|c| c.2))
            .bind(cursor.as_ref().map(|c| c.3.clone()))
            .bind(SCAN_LIMIT)
            .bind(imported)
            .bind(None::<Vec<String>>)
            .fetch_all(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
        let complete = rows.len() < SCAN_LIMIT as usize;
        cursor = rows.last().map(|row| {
            (
                row.game_no,
                row.decision_no,
                row.kind == "checker",
                row.id.clone(),
            )
        });
        let job = job.cloned();
        let batch = tokio::task::spawn_blocking(move || {
            rows.into_iter()
                .filter_map(|row| hit_of(row, match_id, format, job.as_ref()))
                .collect::<Vec<_>>()
        })
        .await
        .map_err(anyhow::Error::from)?;
        hits.extend(batch);
        if complete {
            break;
        }
    }
    sqlx::query("DELETE FROM review_hit_sets WHERE match_id=$1 AND analysis_id=$2")
        .bind(match_id)
        .bind(analysis_id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    sqlx::query("INSERT INTO review_hit_sets(match_id,analysis_id,fingerprint) VALUES($1,$2,$3)")
        .bind(match_id)
        .bind(analysis_id)
        .bind(&fingerprint)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    sqlx::query(
        "INSERT INTO review_hits(match_id,analysis_id,game_no,decision_no,checker,id,player,evaluated,equity_loss)
         SELECT $1,$2,u.game_no,u.decision_no,u.checker,u.id,u.player,u.evaluated,u.equity_loss
         FROM unnest($3::int[],$4::int[],$5::bool[],$6::text[],$7::int[],$8::bool[],$9::float8[])
              AS u(game_no,decision_no,checker,id,player,evaluated,equity_loss)",
    )
    .bind(match_id)
    .bind(analysis_id)
    .bind(hits.iter().map(|h| h.game_no).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.decision_no).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.checker).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.id.clone()).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.player).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.evaluated).collect::<Vec<_>>())
    .bind(hits.iter().map(|h| h.equity_loss).collect::<Vec<_>>())
    .execute(&mut *tx)
    .await
    .map_err(anyhow::Error::from)?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
/// A numbered page answered from a current hit set.
pub(super) struct HitPage<'a> {
    pub(super) match_id: Uuid,
    pub(super) analysis_id: &'a str,
    pub(super) job_id: Option<Uuid>,
    pub(super) imported: bool,
    pub(super) format: MatchFormat,
    pub(super) has_original: bool,
    pub(super) job: Option<&'a Job>,
    pub(super) game: Option<i32>,
    pub(super) query: &'a ReviewQuery,
    pub(super) thresholds: ErrorThresholds,
    pub(super) offset: i64,
    pub(super) limit: i64,
}

#[cfg(any(test, feature = "postgres-reference"))]
impl HitPage<'_> {
    #[cfg(any(test, feature = "postgres-reference"))]
    /// None when the page's decisions no longer project as the set recorded;
    /// the caller then scans the analysis instead.
    pub(super) async fn load(
        self,
        connection: &mut sqlx::PgConnection,
    ) -> ApiResult<Option<ReviewDecisionPage>> {
        #[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
        struct Selected {
            id: String,
            evaluated: bool,
            equity_loss: f64,
        }
        let rows: Vec<Selected> = sqlx::query_as(
            "SELECT id,evaluated,equity_loss FROM review_hits
             WHERE match_id=$1 AND analysis_id=$2
               AND ($3::integer IS NULL OR game_no=$3) AND ($4::integer IS NULL OR player=$4)
               AND ($5::text IS NULL OR checker=($5='checker'))
             ORDER BY game_no,decision_no,checker,id",
        )
        .bind(self.match_id)
        .bind(self.analysis_id)
        .bind(self.game)
        .bind(self.query.player)
        .bind(&self.query.kind)
        .fetch_all(&mut *connection)
        .await
        .map_err(anyhow::Error::from)?;
        let (page, total) = hit_page_ids(
            rows.into_iter()
                .map(|row| (row.id, row.evaluated, row.equity_loss)),
            self.query,
            self.thresholds,
            self.offset,
            self.limit,
        )?;
        let mut items = Vec::new();
        if !page.is_empty() {
            let rows = review_rows_query()
                .bind(self.match_id)
                .bind(self.job_id)
                .bind(self.game)
                .bind(self.query.player)
                .bind(&self.query.kind)
                .bind(None::<i32>)
                .bind(None::<i32>)
                .bind(None::<bool>)
                .bind(None::<String>)
                .bind(page.len() as i64 + 1)
                .bind(self.imported)
                .bind(&page)
                .fetch_all(&mut *connection)
                .await
                .map_err(anyhow::Error::from)?;
            let context = projection::MatchContext {
                id: self.match_id,
                format: self.format,
                has_original: self.has_original,
            };
            let job = self.job.cloned();
            let (errors_only, severity, thresholds) =
                (self.query.errors_only, self.query.severity, self.thresholds);
            items = tokio::task::spawn_blocking(move || {
                rows.into_iter()
                    .filter_map(|row| {
                        filtered_decision(
                            row,
                            context,
                            job.as_ref(),
                            errors_only,
                            severity,
                            thresholds,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(anyhow::Error::from)?;
            if !items.iter().map(|item| &item.id).eq(page.iter()) {
                return Ok(None);
            }
        }
        Ok(Some(ReviewDecisionPage {
            items,
            next_cursor: None,
            total: Some(total),
        }))
    }
}
