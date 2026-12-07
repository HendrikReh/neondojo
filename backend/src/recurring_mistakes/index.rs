//! Persisted per-match index of the decisions in the displayed analysis.
//!
//! Mistake groups and the decision search read this index with SQL. A match
//! is re-indexed when its fingerprint changes: another analysis is displayed,
//! its saved analysis revision changed, the source or a player name changed,
//! or the index format moved on.
#[cfg(any(test, feature = "postgres-reference"))]
use super::source;
use super::{
    can_practice_correct_cube, kind, opportunity,
    search::{DecisionHit, context, owner_filter},
    source::SourceDecision,
};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::api::ApiError;
use crate::api::ApiResult;
use chrono::NaiveDate;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

/// Bump when the stored columns or the hit format change.
pub(super) const INDEX_VERSION: &str = "3";
#[cfg(any(test, feature = "postgres-reference"))]
/// Bound both fingerprint checks on a warm library and costly projections
/// when a new classifier or restored backup leaves the whole index stale.
const SCAN_SIZE: usize = 128;
#[cfg(any(test, feature = "postgres-reference"))]
const BATCH_SIZE: usize = 16;
/// Loads of one match per worker pass while its saved decisions keep changing.
pub(super) const MAX_PUBLISH_ATTEMPTS: usize = 3;
pub(super) const CHANGED: &str =
    "Saved analyses changed repeatedly during decision index preparation";

#[derive(Clone)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
pub(super) struct Candidate {
    pub(super) id: Uuid,
    pub(super) fingerprint: String,
    pub(super) played: NaiveDate,
    pub(super) white: String,
    pub(super) black: String,
    #[cfg(any(test, feature = "postgres-reference"))]
    pub(super) native_revision_job: Option<Uuid>,
    #[cfg(any(test, feature = "postgres-reference"))]
    pub(super) imported_revision_match: Option<Uuid>,
    pub(super) stored: Option<String>,
}

impl Candidate {
    pub(super) fn is_current(&self) -> bool {
        self.stored.as_deref() == Some(self.fingerprint.as_str())
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Each match's current fingerprint and stored index entry. `$1` is the index
/// version; callers append their filter. Transactional revision tokens describe
/// the displayed analysis, including changes that leave its row IDs intact.
const CANDIDATES: &str = concat!(
    "SELECT m.id,
                concat_ws('|', $1::text, coalesce(sel.analysis_id,''), coalesce(sel.source,''),
                          coalesce(sel.job_id::text,''), m.source_revision::text,
                          lower(btrim(m.white)), lower(btrim(m.black)),
                          live.blocked::text, gr.cube_rules,
                          coalesce(n.revision,'0:0'), nullif(i.revision,'')) AS fingerprint,
                coalesce(m.played_on, m.created_at::date) AS played,
                m.white, m.black,
                n.job_id AS native_revision_job, i.match_id AS imported_revision_match,
                x.fingerprint AS stored
         FROM matches m
         -- OFFSET 0 keeps the catalog lookup scoped to this match.
         LEFT JOIN LATERAL (
             SELECT s.analysis_id,s.source,s.job_id FROM effective_analysis_selections s
             WHERE s.match_id=m.id OFFSET 0
         ) sel ON true
         LEFT JOIN native_analysis_revisions n ON n.job_id=sel.job_id
         LEFT JOIN imported_analysis_revisions i ON i.match_id=m.id AND sel.source='imported'
         CROSS JOIN LATERAL (
             SELECT ",
    crate::play::review_blocked_sql!("m.id"),
    " AS blocked
         ) live
         LEFT JOIN LATERAL (
             SELECT coalesce(
                 string_agg(
                     CASE WHEN g.cube_enabled IS TRUE THEN '1'
                          WHEN g.cube_enabled IS FALSE THEN '0'
                          ELSE '?' END,
                     '' ORDER BY g.game_no
                 ),
                 ''
             ) AS cube_rules
             FROM match_games g
             WHERE g.match_uuid=m.id
             OFFSET 0
         ) gr ON true
         LEFT JOIN decision_index_matches x ON x.match_id=m.id
         WHERE NOT m.collection_only"
);

#[cfg(any(test, feature = "postgres-reference"))]
const STALE: &str = "stored IS DISTINCT FROM fingerprint";

#[cfg(any(test, feature = "postgres-reference"))]
/// Plan the player scope independently so PostgreSQL uses its participant
/// indexes even under EXISTS. Only a boolean per visited match is buffered,
/// and the reader can stop at the first stale one.
pub(super) fn scope_pending_sql() -> String {
    format!(
        "WITH freshness AS MATERIALIZED (SELECT ({STALE}) AS pending FROM ({CANDIDATES}
            AND ($2::uuid IS NULL OR m.database_id=$2)
            AND (lower(btrim(m.white))=ANY($3) OR lower(btrim(m.black))=ANY($3))
            AND (NOT $4 OR {INDEPENDENT_MATCH})) candidates)
         SELECT EXISTS(SELECT 1 FROM freshness WHERE pending)"
    )
}

pub(super) fn version() -> String {
    format!("{INDEX_VERSION}:{}", crate::game_plan::CLASSIFIER)
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(super) async fn require_current(
    state: &crate::api::AppState,
    connection: &mut PgConnection,
    database: Option<Uuid>,
    player: &[String],
    independent_only: bool,
) -> ApiResult<()> {
    let pending: bool = sqlx::query_scalar(&scope_pending_sql())
        .bind(version())
        .bind(database)
        .bind(player)
        .bind(independent_only)
        .persistent(false)
        .fetch_one(connection)
        .await
        .map_err(anyhow::Error::from)?;
    if pending {
        return Err(crate::browse_indexes::preparing(
            state,
            "The decision index",
        ));
    }
    Ok(())
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Advance in UUID order so a damaged or changing source cannot prevent
/// other matches from being indexed. Continue immediately at either batch
/// limit. A later wakeup starts a new pass and retries failed matches.
pub async fn backfill_batch(pool: &PgPool, after: &mut Option<Uuid>) -> ApiResult<bool> {
    let matches: Vec<(Uuid, bool)> = sqlx::query_as(&format!(
        "SELECT id, ({STALE}) FROM ({CANDIDATES} AND m.id=ANY(ARRAY(
             SELECT id FROM matches WHERE NOT collection_only AND ($2::uuid IS NULL OR id>$2)
             ORDER BY id LIMIT $3))) candidates ORDER BY id"
    ))
    .bind(version())
    .bind(*after)
    .bind(SCAN_SIZE as i64)
    .persistent(false)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;
    let full_scan = matches.len() == SCAN_SIZE;
    let mut attempted = 0;
    for (id, stale) in matches {
        *after = Some(id);
        if stale {
            if let Err(ApiError(status, body)) = publish(pool, id).await {
                tracing::warn!(match_id=%id, %status, error=%body.error, "Could not prepare decision index");
            }
            attempted += 1;
            if attempted == BATCH_SIZE {
                return Ok(true);
            }
        }
    }
    if !full_scan {
        *after = None;
    }
    Ok(full_scan)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Record the current fingerprint for every match that already has an index
/// entry, without loading its decisions. Only the ignored performance test
/// uses this, to mark synthetic decision rows as current.
pub(super) async fn adopt_current_fingerprints(pool: &PgPool) -> sqlx::Result<u64> {
    Ok(sqlx::query(&format!(
        "UPDATE decision_index_matches target SET fingerprint=current.fingerprint
         FROM ({CANDIDATES}) current WHERE current.id=target.match_id"
    ))
    .bind(version())
    .execute(pool)
    .await?
    .rows_affected())
}

/// What `store` found under the match lock.
pub(super) enum Published {
    /// The index holds the match's current state, or the match left its scope.
    Current,
    /// The decisions changed after they were loaded; load them again.
    Outdated,
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn candidate_on(connection: &mut PgConnection, id: Uuid) -> ApiResult<Option<Candidate>> {
    Ok(sqlx::query_as(&format!("{CANDIDATES} AND m.id=$2"))
        .bind(version())
        .bind(id)
        .fetch_optional(connection)
        .await
        .map_err(anyhow::Error::from)?)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn read_for_index(
    pool: &PgPool,
    id: Uuid,
) -> ApiResult<Option<(Candidate, source::SavedDecisions)>> {
    let mut tx = crate::database_pool::begin_read_snapshot(pool).await?;
    // The fingerprint and decisions must describe the same selection even
    // when the displayed analysis changes temporarily during a rebuild.
    let Some(candidate) = candidate_on(&mut tx, id)
        .await?
        .filter(|candidate| !candidate.is_current())
    else {
        return Ok(None);
    };
    let saved = source::read_saved_decisions(&mut tx, None, Some(id), None).await?;
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Some((candidate, saved)))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Re-index one match if its fingerprint is stale.
pub async fn refresh_match(pool: &PgPool, id: Uuid) -> ApiResult<()> {
    publish(pool, id).await
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Re-index one match until the stored entry matches its saved decisions.
async fn publish(pool: &PgPool, id: Uuid) -> ApiResult<()> {
    for _ in 0..MAX_PUBLISH_ATTEMPTS {
        let Some((candidate, saved)) = read_for_index(pool, id).await? else {
            return Ok(());
        };
        match store(pool, &candidate, saved.project().await?).await? {
            Published::Current => return Ok(()),
            Published::Outdated => {}
        }
    }
    Err(ApiError::invalid(CHANGED))
}

/// One indexed decision of a match, in the columns of `decision_index`.
pub(super) struct IndexRow {
    pub(super) seq: i32,
    pub(super) game_no: i32,
    pub(super) decision_no: i32,
    pub(super) player_name: String,
    pub(super) question_kind: String,
    pub(super) game_plan: &'static str,
    pub(super) opportunity: Option<&'static str>,
    pub(super) mistake_kind: &'static str,
    pub(super) equity_loss: f64,
    pub(super) match_length: i32,
    pub(super) away_own: Option<i32>,
    pub(super) away_opponent: Option<i32>,
    pub(super) cube_value: i32,
    pub(super) cube_owner: &'static str,
    pub(super) hit: serde_json::Value,
}

/// The index rows of a match's projected decisions: those with a cube
/// context and a named deciding player, numbered in order.
pub(super) fn index_rows(rows: Vec<SourceDecision>) -> ApiResult<Vec<IndexRow>> {
    let mut indexed = Vec::new();
    for row in rows {
        let Some(context) = context(&row) else {
            continue;
        };
        let Some(name) = usize::try_from(row.decision.player)
            .ok()
            .and_then(|index| row.question.players.get(index))
            .map(|name| name.trim().to_lowercase())
        else {
            continue;
        };
        let practicable = row.decision.equity_loss > 0.0 || can_practice_correct_cube(&row);
        indexed.push(IndexRow {
            seq: i32::try_from(indexed.len()).map_err(anyhow::Error::from)?,
            game_no: row.question.reference.game_no,
            decision_no: row.question.reference.decision_no,
            player_name: name,
            question_kind: row.question.kind.clone(),
            game_plan: crate::position_game_plans::label(row.plan),
            opportunity: opportunity(&row.decision).map(super::history::kind_name),
            mistake_kind: super::history::kind_name(kind(&row.decision)),
            equity_loss: row.decision.equity_loss,
            match_length: context.match_length,
            away_own: context.away.map(|away| away[0]),
            away_opponent: context.away.map(|away| away[1]),
            cube_value: context.cube_value,
            cube_owner: owner_filter(&context, row.decision.player).name(),
            hit: serde_json::to_value(DecisionHit::new(row, &context, practicable))
                .map_err(anyhow::Error::from)?,
        });
    }
    Ok(indexed)
}

#[cfg(any(test, feature = "postgres-reference"))]
async fn store(
    pool: &PgPool,
    candidate: &Candidate,
    rows: Vec<SourceDecision>,
) -> ApiResult<Published> {
    let indexed = index_rows(rows)?;
    let mut seq = Vec::new();
    let mut game_no = Vec::new();
    let mut decision_no = Vec::new();
    let mut player_name = Vec::new();
    let mut question_kind = Vec::new();
    let mut game_plan = Vec::new();
    let mut opportunities: Vec<Option<&'static str>> = Vec::new();
    let mut mistake_kind = Vec::new();
    let mut equity_loss = Vec::new();
    let mut match_length = Vec::new();
    let mut away_own: Vec<Option<i32>> = Vec::new();
    let mut away_opponent: Vec<Option<i32>> = Vec::new();
    let mut cube_value = Vec::new();
    let mut cube_owner = Vec::new();
    let mut hits = Vec::new();
    for row in indexed {
        seq.push(row.seq);
        game_no.push(row.game_no);
        decision_no.push(row.decision_no);
        player_name.push(row.player_name);
        question_kind.push(row.question_kind);
        game_plan.push(row.game_plan);
        opportunities.push(row.opportunity);
        mistake_kind.push(row.mistake_kind);
        equity_loss.push(row.equity_loss);
        match_length.push(row.match_length);
        away_own.push(row.away_own);
        away_opponent.push(row.away_opponent);
        cube_value.push(row.cube_value);
        cube_owner.push(row.cube_owner);
        hits.push(row.hit);
    }
    let mut tx = pool.begin().await.map_err(anyhow::Error::from)?;
    // Concurrent requests for the same match must not interleave their rows.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1::text, $2))")
        .bind(candidate.id)
        .bind(crate::advisory_locks::RECURRING_MISTAKE_MATCH_SEED)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    // Keep participant and date updates from invalidating the match between
    // the check and publication, including when the previous player is searched.
    let match_exists: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM matches WHERE id=$1 AND NOT collection_only FOR SHARE")
            .bind(candidate.id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
    if match_exists.is_none() {
        return Ok(Published::Current);
    }
    // Writers upsert these rows. Lock the source used by the snapshot until
    // commit so a correction cannot slip between the check and publication.
    if let Some(job_id) = candidate.native_revision_job {
        sqlx::query("SELECT job_id FROM native_analysis_revisions WHERE job_id=$1 FOR SHARE")
            .bind(job_id)
            .execute(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
    }
    if let Some(match_id) = candidate.imported_revision_match {
        sqlx::query("SELECT match_id FROM imported_analysis_revisions WHERE match_id=$1 FOR SHARE")
            .bind(match_id)
            .execute(&mut *tx)
            .await
            .map_err(anyhow::Error::from)?;
    }
    // The rows describe the decisions saved under the candidate's fingerprint.
    // A slower request must not replace a newer entry with them.
    let Some(current) = candidate_on(&mut tx, candidate.id).await? else {
        return Ok(Published::Current);
    };
    if current.is_current() {
        return Ok(Published::Current);
    }
    if current.fingerprint != candidate.fingerprint
        || current.played != candidate.played
        || current.white != candidate.white
        || current.black != candidate.black
    {
        return Ok(Published::Outdated);
    }
    sqlx::query("DELETE FROM decision_index_matches WHERE match_id=$1")
        .bind(candidate.id)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    sqlx::query("INSERT INTO decision_index_matches(match_id,fingerprint) VALUES($1,$2)")
        .bind(candidate.id)
        .bind(&candidate.fingerprint)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    if !seq.is_empty() {
        sqlx::query(
            "INSERT INTO decision_index(match_id,seq,game_no,decision_no,player_name,question_kind,
                game_plan,opportunity,mistake_kind,equity_loss,match_length,away_own,away_opponent,
                cube_value,cube_owner,played_on,hit)
             SELECT $1,u.seq,u.game_no,u.decision_no,u.player_name,u.question_kind,u.game_plan,
                    u.opportunity,u.mistake_kind,u.equity_loss,u.match_length,u.away_own,
                    u.away_opponent,u.cube_value,u.cube_owner,$16,u.hit
             FROM unnest($2::int[],$3::int[],$4::int[],$5::text[],$6::text[],$7::text[],
                         $8::text[],$9::text[],$10::float8[],$11::int[],$12::int[],$13::int[],
                         $14::int[],$15::text[],$17::jsonb[])
                  AS u(seq,game_no,decision_no,player_name,question_kind,game_plan,opportunity,
                       mistake_kind,equity_loss,match_length,away_own,away_opponent,cube_value,
                       cube_owner,hit)",
        )
        .bind(candidate.id)
        .bind(&seq)
        .bind(&game_no)
        .bind(&decision_no)
        .bind(&player_name)
        .bind(&question_kind)
        .bind(&game_plan)
        .bind(&opportunities)
        .bind(&mistake_kind)
        .bind(&equity_loss)
        .bind(&match_length)
        .bind(&away_own)
        .bind(&away_opponent)
        .bind(&cube_value)
        .bind(&cube_owner)
        .bind(candidate.played)
        .bind(&hits)
        .execute(&mut *tx)
        .await
        .map_err(anyhow::Error::from)?;
    }
    tx.commit().await.map_err(anyhow::Error::from)?;
    Ok(Published::Current)
}

/// Decisions needed on each side of the comparison before a trend is shown.
pub(super) const MIN_TREND_DECISIONS: i64 = 10;

#[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
pub(super) struct GroupRow {
    pub(super) game_plan: String,
    pub(super) kind: String,
    pub(super) errors: i64,
    pub(super) matches: i64,
    pub(super) loss: f64,
    pub(super) earlier_errors: i64,
    pub(super) recent_errors: i64,
    pub(super) decisions: Option<i64>,
    pub(super) earlier_decisions: Option<i64>,
    pub(super) recent_decisions: Option<i64>,
}

/// A match played without learning aids: an import, or a bot match in
/// Competition mode that used no hint, Coach, Tutor or Training feedback.
/// The match database applies the same rule before it shows a PR.
pub(super) const INDEPENDENT_MATCH: &str =
    "(NOT m.play_assisted AND coalesce(m.play_mode,'competition')='competition')";

#[cfg(any(test, feature = "postgres-reference"))]
/// Aggregate one player's indexed decisions into mistake groups.
/// Returns the groups, the evaluable decisions and the matches they cover.
pub(super) async fn groups(
    connection: &mut PgConnection,
    database: Option<Uuid>,
    player: &[String],
    plan: Option<crate::game_plan::GamePlan>,
    min_loss: f64,
    independent_only: bool,
) -> ApiResult<(Vec<super::MistakeGroup>, usize, usize)> {
    // The player's matches are split by date into an earlier and a recent
    // half, so each group can show whether its error rate is moving.
    let scoped = format!(
        "WITH scoped AS (
            SELECT d.match_id,d.game_plan,d.opportunity,d.mistake_kind,d.equity_loss,d.played_on
            FROM decision_index d JOIN matches m ON m.id=d.match_id
            WHERE d.player_name=ANY($1) AND ($2::uuid IS NULL OR m.database_id=$2)
              AND ($3::text IS NULL OR d.game_plan=$3)
              AND (NOT $4 OR {INDEPENDENT_MATCH})
        ), halves AS (
            SELECT match_id,ntile(2) OVER (ORDER BY min(played_on),match_id) AS half
            FROM scoped GROUP BY match_id
        )"
    );
    let plan = plan.map(crate::position_game_plans::label);
    let (decisions, matches): (i64, i64) = sqlx::query_as(&format!(
        "{scoped} SELECT count(*),count(DISTINCT match_id) FROM scoped"
    ))
    .bind(player)
    .bind(database)
    .bind(plan)
    .bind(independent_only)
    .fetch_one(&mut *connection)
    .await
    .map_err(anyhow::Error::from)?;
    let rows: Vec<GroupRow> = sqlx::query_as(&format!("{scoped}, {GROUP_SQL}"))
        .bind(player)
        .bind(database)
        .bind(plan)
        .bind(independent_only)
        .bind(min_loss)
        .fetch_all(&mut *connection)
        .await
        .map_err(anyhow::Error::from)?;
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    Ok((assemble(rows)?, count(decisions), count(matches)))
}

/// The CTEs and final SELECT of the groups, appended to each store's `scoped`
/// decisions and `halves`, which splits the player's matches by date into an
/// earlier and a recent half, so each group can show whether its error rate
/// is moving. `$5` is the minimum loss; [`assemble`] orders the rows.
pub(super) const GROUP_SQL: &str = "opportunities AS (
            SELECT s.game_plan,s.opportunity AS kind,count(*) AS decisions,
                   count(*) FILTER (WHERE h.half=1) AS earlier_decisions,
                   count(*) FILTER (WHERE h.half=2) AS recent_decisions
            FROM scoped s JOIN halves h USING (match_id)
            WHERE s.opportunity IS NOT NULL GROUP BY 1,2
        ), errors AS (
            SELECT s.game_plan,s.mistake_kind AS kind,count(*) AS errors,
                   count(DISTINCT s.match_id) AS matches,sum(s.equity_loss) AS loss,
                   count(*) FILTER (WHERE h.half=1) AS earlier_errors,
                   count(*) FILTER (WHERE h.half=2) AS recent_errors
            FROM scoped s JOIN halves h USING (match_id)
            WHERE s.equity_loss>=$5 AND s.equity_loss>0 GROUP BY 1,2
        )
        SELECT e.game_plan,e.kind,e.errors,e.matches,e.loss,e.earlier_errors,e.recent_errors,
               o.decisions,o.earlier_decisions,o.recent_decisions
        FROM errors e LEFT JOIN opportunities o USING (game_plan,kind)";

/// The mistake groups of the aggregated rows, largest loss first. The loss
/// sums round to the six decimals losses are saved with, as in
/// [`analysis_statistics`](crate::analysis_statistics): each store adds them
/// in an order of its own, PostgreSQL without compensation, so their binary
/// noise differs, and the order is decided on the rounded sums.
pub(super) fn assemble(rows: Vec<GroupRow>) -> ApiResult<Vec<super::MistakeGroup>> {
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    let mut rows = rows;
    for row in &mut rows {
        row.loss = crate::analysis_statistics::summed_loss(row.loss);
    }
    rows.sort_by(|a, b| {
        b.loss
            .total_cmp(&a.loss)
            .then_with(|| a.game_plan.cmp(&b.game_plan))
            .then_with(|| a.kind.cmp(&b.kind))
    });
    let mut groups = Vec::with_capacity(rows.len());
    for row in rows {
        let game_plan = serde_json::from_value(serde_json::Value::String(row.game_plan))
            .map_err(anyhow::Error::from)?;
        let mistake_kind = serde_json::from_value(serde_json::Value::String(row.kind))
            .map_err(anyhow::Error::from)?;
        let rates = row.decisions.filter(|n| *n > 0).map(|decisions| {
            let trend = row
                .earlier_decisions
                .zip(row.recent_decisions)
                .filter(|(earlier, recent)| {
                    *earlier >= MIN_TREND_DECISIONS && *recent >= MIN_TREND_DECISIONS
                })
                .map(|(earlier, recent)| super::MistakeTrend {
                    earlier_error_rate: row.earlier_errors as f64 / earlier as f64,
                    recent_error_rate: row.recent_errors as f64 / recent as f64,
                    earlier_decisions: count(earlier),
                    recent_decisions: count(recent),
                });
            super::MistakeRates {
                decision_count: count(decisions),
                error_rate: row.errors as f64 / decisions as f64,
                loss_per_100: row.loss / decisions as f64 * 100.0,
                small_sample: count(decisions) < super::MIN_RANKED_DECISIONS,
                trend,
            }
        });
        groups.push(super::MistakeGroup {
            game_plan,
            mistake_kind,
            count: count(row.errors),
            match_count: count(row.matches),
            total_loss: row.loss,
            rates,
        });
    }
    Ok(groups)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// The player's matches in the scope and how many of them have no indexed
/// decision. Read in the snapshot verified by `require_current`.
pub(super) async fn coverage(
    connection: &mut PgConnection,
    database: Option<Uuid>,
    player: &[String],
    independent_only: bool,
) -> ApiResult<(usize, usize)> {
    let (matches, unanalyzed): (i64, i64) = sqlx::query_as(&format!(
        "SELECT count(*),
                count(*) FILTER (WHERE NOT EXISTS(
                    SELECT 1 FROM decision_index d WHERE d.match_id=m.id))
         FROM matches m
         WHERE NOT m.collection_only AND ($1::uuid IS NULL OR m.database_id=$1)
           AND (lower(btrim(m.white))=ANY($2) OR lower(btrim(m.black))=ANY($2))
           AND (NOT $3 OR {INDEPENDENT_MATCH})"
    ))
    .bind(database)
    .bind(player)
    .bind(independent_only)
    .fetch_one(&mut *connection)
    .await
    .map_err(anyhow::Error::from)?;
    let count = |value: i64| usize::try_from(value).unwrap_or(0);
    Ok((count(matches), count(unanalyzed)))
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Player matches in scope that have no indexed decision yet.
pub(super) async fn unanalyzed_matches(
    connection: &mut PgConnection,
    database: Option<Uuid>,
    player: &[String],
    independent_only: bool,
    limit: i64,
) -> ApiResult<Vec<crate::model::MatchSummary>> {
    let rows = sqlx::query_as(&format!(
        "SELECT m.id, NOT m.collection_only AS source_available, m.filename, m.format,
                m.white, m.black, m.match_length, m.position_count, m.created_at
         FROM matches m
         WHERE NOT m.collection_only AND ($1::uuid IS NULL OR m.database_id=$1)
           AND (lower(btrim(m.white))=ANY($2) OR lower(btrim(m.black))=ANY($2))
           AND (NOT $3 OR {INDEPENDENT_MATCH})
           AND NOT EXISTS(SELECT 1 FROM decision_index d WHERE d.match_id=m.id)
         ORDER BY m.created_at DESC, m.id DESC LIMIT $4"
    ))
    .bind(database)
    .bind(player)
    .bind(independent_only)
    .bind(limit)
    .fetch_all(&mut *connection)
    .await
    .map_err(anyhow::Error::from)?;
    Ok(rows)
}

#[cfg(any(test, feature = "postgres-reference"))]
/// Of the given matches, those played without learning aids.
pub(super) async fn independent_matches(
    pool: &PgPool,
    matches: &[Uuid],
) -> ApiResult<std::collections::HashSet<Uuid>> {
    let ids: Vec<Uuid> = sqlx::query_scalar(&format!(
        "SELECT m.id FROM matches m WHERE m.id=ANY($1) AND {INDEPENDENT_MATCH}"
    ))
    .bind(matches)
    .fetch_all(pool)
    .await
    .map_err(anyhow::Error::from)?;
    Ok(ids.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str =
        "(;GM[6]FF[4]PW[Alice]PB[Bob]MI[length:7][ws:0][bs:0];W[31hefe];B[42qusu])";

    fn ok<T>(result: ApiResult<T>) -> T {
        result.unwrap_or_else(|ApiError(status, body)| panic!("{status}: {}", body.error))
    }

    async fn current(pool: &PgPool, id: Uuid) -> Candidate {
        sqlx::query_as(&format!("{CANDIDATES} AND m.id=$2"))
            .bind(version())
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn entry(pool: &PgPool, id: Uuid) -> Option<(String, String)> {
        sqlx::query_as(
            "SELECT fingerprint,indexed_at::text FROM decision_index_matches WHERE match_id=$1",
        )
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
    }

    async fn native_source(pool: &PgPool) -> (Uuid, Uuid) {
        let id = crate::store::import_match(
            pool,
            "revisions.sgf",
            "sgf",
            SOURCE.as_bytes(),
            SOURCE,
            &crate::import::parse_sgf(SOURCE).unwrap(),
        )
        .await
        .unwrap()
        .r#match
        .id;
        let snapshot = crate::settings::EngineSnapshot::gnubg("gnubg");
        let job = sqlx::query_scalar(
            "INSERT INTO jobs(id,match_uuid,kind,plies,status,total_games,completed_games,engine_config,engine_snapshot)
             VALUES(gen_random_uuid(),$1,'match',3,'completed',1,1,$2,$3) RETURNING id",
        )
        .bind(id)
        .bind(snapshot.fingerprint())
        .bind(sqlx::types::Json(&snapshot))
        .fetch_one(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO match_analysis_games(job_id,game_no,summary) VALUES($1,1,'{}')")
            .bind(job)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO move_analyses(job_id,game_no,decision_no,player,kind,equity_loss,data)
             VALUES($1,1,1,0,'checker',0.1,$2)",
        )
        .bind(job)
        .bind(serde_json::json!({
            "decision_no":1, "checker_no":1, "player":0, "kind":"checker",
            "played":"8/5 6/5", "best":"6/3 6/5", "played_equity":0.0, "best_equity":0.1,
            "equity_loss":0.1, "severity":"bad", "dice":[3,1], "evaluation_status":"evaluated"
        }))
        .execute(pool)
        .await
        .unwrap();
        (id, job)
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn slower_rebuilds_never_publish_an_older_fingerprint(pool: PgPool) {
        let parsed = crate::import::parse_sgf(SOURCE).unwrap();
        let id = crate::store::import_match(
            &pool,
            "race.sgf",
            "sgf",
            SOURCE.as_bytes(),
            SOURCE,
            &parsed,
        )
        .await
        .unwrap()
        .r#match
        .id;
        let fresh = current(&pool, id).await;
        // A request that read the fingerprint before the decisions changed.
        let read_before_change = Candidate {
            fingerprint: format!("{}-before", fresh.fingerprint),
            ..fresh.clone()
        };

        assert!(matches!(
            ok(store(&pool, &read_before_change, Vec::new()).await),
            Published::Outdated
        ));
        assert_eq!(entry(&pool, id).await, None);

        // The rebuild loads again under the current fingerprint.
        ok(publish(&pool, id).await);
        let published = entry(&pool, id).await.unwrap();
        assert_eq!(published.0, fresh.fingerprint);

        // Once the current state is stored, a slower request leaves it alone.
        assert!(matches!(
            ok(store(&pool, &read_before_change, Vec::new()).await),
            Published::Current
        ));
        assert_eq!(entry(&pool, id).await, Some(published));
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn in_place_decision_and_checkpoint_changes_invalidate_an_in_flight_rebuild(
        pool: PgPool,
    ) {
        let (id, job) = native_source(&pool).await;
        let before = current(&pool, id).await;
        sqlx::query("UPDATE move_analyses SET equity_loss=0.2 WHERE job_id=$1")
            .bind(job)
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            matches!(
                ok(store(&pool, &before, Vec::new()).await),
                Published::Outdated
            ),
            "published a rebuild that missed an in-place decision update"
        );
        assert_eq!(entry(&pool, id).await, None);
        let after_update = current(&pool, id).await;

        let mut tx = pool.begin().await.unwrap();
        sqlx::query("DELETE FROM match_analysis_games WHERE job_id=$1")
            .bind(job)
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("INSERT INTO match_analysis_games(job_id,game_no,summary) VALUES($1,1,'{}')")
            .bind(job)
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        assert!(matches!(
            ok(store(&pool, &after_update, Vec::new()).await),
            Published::Outdated
        ));
    }

    #[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
    #[cfg_attr(
        not(feature = "postgres-reference"),
        ignore = "requires the legacy PostgreSQL test server"
    )]
    async fn temporary_selection_change_cannot_label_a_projection_with_the_previous_selection(
        pool: PgPool,
    ) {
        let (id, job) = native_source(&pool).await;
        let (first, saved) = ok(read_for_index(&pool, id).await).unwrap();
        assert_eq!(
            ok(saved.project().await)[0].question.reference.job_id,
            Some(job)
        );

        // An unavailable explicit choice hides the native result until reset.
        sqlx::query("INSERT INTO analysis_selections(match_id,analysis_id) VALUES($1,$2)")
            .bind(id)
            .bind(format!("job:{}", Uuid::new_v4()))
            .execute(&pool)
            .await
            .unwrap();
        let (temporary, saved) = ok(read_for_index(&pool, id).await).unwrap();
        sqlx::query("DELETE FROM analysis_selections WHERE match_id=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(current(&pool, id).await.fingerprint, first.fingerprint);
        let hidden_rows = ok(saved.project().await);
        assert!(hidden_rows.is_empty());
        assert!(matches!(
            ok(store(&pool, &temporary, hidden_rows).await),
            Published::Outdated
        ));
        ok(publish(&pool, id).await);
        let cached: i64 =
            sqlx::query_scalar("SELECT count(*) FROM decision_index WHERE match_id=$1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(cached, 1);
    }
}
