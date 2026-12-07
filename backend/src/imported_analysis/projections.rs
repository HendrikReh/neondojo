//! Versioned, derived checker projections for indexed saved-position filters.
//! Original imported records stay immutable; Rust projection owns every rule.
#[cfg(any(test, feature = "postgres-reference"))]
use crate::{
    imported_analysis::ImportedAnalysisData, move_catalog::StoredMove,
    recurring_mistakes::imported_projection,
};
#[cfg(any(test, feature = "postgres-reference"))]
use serde_json::Value;
#[cfg(any(test, feature = "postgres-reference"))]
use sqlx::{FromRow, PgConnection};
#[cfg(any(test, feature = "postgres-reference"))]
use uuid::Uuid;

pub(crate) mod sqlite;

pub(crate) const REVISION: i32 = 3;
#[cfg(any(test, feature = "postgres-reference"))]
const BATCH: usize = 2_000;

// OFFSET 0 keeps the primary-record lookup local to each saved position.
#[cfg(any(test, feature = "postgres-reference"))]
const SOURCES: &str = "FROM saved_positions saved JOIN positions p ON p.id=saved.position_uuid
    JOIN matches m ON m.id=p.match_uuid
    JOIN LATERAL (SELECT primary_record.* FROM primary_imported_analyses primary_record
        WHERE primary_record.position_uuid=p.id AND primary_record.match_uuid=m.id AND primary_record.kind='checker' OFFSET 0) ia ON true
    LEFT JOIN imported_analysis_projections cached ON cached.imported_analysis_id=ia.id
        AND cached.revision=$1 AND cached.source_revision=m.source_revision";
#[cfg(any(test, feature = "postgres-reference"))]
const IN_DATABASE: &str = "($2::uuid IS NULL OR coalesce(m.source_database_id,m.database_id)=$2)";

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) fn pending_sql() -> String {
    format!(
        "SELECT EXISTS(SELECT 1 {SOURCES} WHERE cached.imported_analysis_id IS NULL AND {IN_DATABASE})"
    )
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn pending(conn: &mut PgConnection, database: Option<Uuid>) -> sqlx::Result<bool> {
    sqlx::query_scalar(&pending_sql())
        .bind(REVISION)
        .bind(database)
        .fetch_one(conn)
        .await
}

#[cfg(any(test, feature = "postgres-reference"))]
pub(crate) async fn refresh(
    conn: &mut PgConnection,
    position: Option<Uuid>,
) -> anyhow::Result<bool> {
    #[cfg(any(test, feature = "postgres-reference"))]
    #[cfg_attr(any(test, feature = "postgres-reference"), derive(FromRow))]
    struct Row {
        cube_enabled: Option<bool>,
        id: Uuid,
        data: Value,
        format: crate::import::MatchFormat,
        checker_ply: i32,
        source_revision: i64,
        event: Option<sqlx::types::Json<StoredMove>>,
    }
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT ia.id,ia.data,m.format,m.source_revision,g.cube_enabled,p.ply AS checker_ply,to_jsonb(e) AS event
         {SOURCES}
         LEFT JOIN match_games g ON g.match_uuid=p.match_uuid AND g.game_no=p.game_no
         LEFT JOIN match_moves e ON e.match_uuid=m.id AND e.game_no=ia.game_no AND e.move_no=ia.source_move_no AND e.position_uuid=p.id
         WHERE cached.imported_analysis_id IS NULL AND ($2::uuid IS NULL OR p.id=$2)
         ORDER BY ia.id LIMIT $3"))
        .bind(REVISION).bind(position).bind(BATCH as i64).fetch_all(&mut *conn).await?;
    if rows.is_empty() {
        return Ok(false);
    }
    let full = rows.len() == BATCH;
    let projected = tokio::task::spawn_blocking(move || {
        rows.into_iter().map(|row| {
            let projection = row.event.and_then(|event| {
                let record=serde_json::from_value::<ImportedAnalysisData>(row.data).ok()?;
                let source=imported_projection::source_move(&event.0,Some(row.checker_ply))?;
                let projected=imported_projection::project(&record,&source,event.match_uuid,event.position_uuid,row.format,row.cube_enabled)?;
                Some(serde_json::json!({"decision":projected.decision,"depth":projected.depth,"plies":projected.depth_plies}))
            });
            (row.id,row.source_revision,projection)
        }).collect::<Vec<_>>()
    }).await?;

    let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
        "INSERT INTO imported_analysis_projections(imported_analysis_id,revision,source_revision,projection) ",
    );
    query.push_values(projected, |mut row, (id, source_revision, projection)| {
        row.push_bind(id)
            .push_bind(REVISION)
            .push_bind(source_revision)
            .push_bind(projection);
    });
    query.push(" ON CONFLICT(imported_analysis_id) DO UPDATE SET revision=EXCLUDED.revision,source_revision=EXCLUDED.source_revision,projection=EXCLUDED.projection WHERE imported_analysis_projections.source_revision<=EXCLUDED.source_revision");
    query.build().execute(conn).await?;
    Ok(full)
}
