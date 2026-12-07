//! Resolve an original XG attachment without changing the retained analysis.
use super::{AppState, ImportedAnalysisData, MatchFormat};
#[cfg(any(test, feature = "postgres-reference"))]
use crate::database_pool::begin_read_snapshot;
#[cfg(any(test, feature = "postgres-reference"))]
use crate::{
    api::{ApiResult, ErrorBody},
    json_errors::{Json, Path, Query},
};
use crate::{
    domain_error::DomainError,
    import::{XgRolloutDetail, decode_xg_rollout, xg_rollout_stream},
};
#[cfg(any(test, feature = "postgres-reference"))]
use axum::extract::State;
#[cfg(any(test, feature = "postgres-reference"))]
use serde::Deserialize;
#[cfg(any(test, feature = "postgres-reference"))]
use utoipa::IntoParams;
use uuid::Uuid;

/// One validated archive member per runtime, bounded by the importer's 64 MiB
/// limit. The digest also identifies byte-identical independent match copies.
#[derive(Default)]
pub(crate) struct RolloutCache(tokio::sync::Mutex<Option<CachedStream>>);
struct CachedStream {
    digest: String,
    bytes: Option<Vec<u8>>,
}

impl ImportedAnalysisData {
    pub(crate) fn xg_rollout_index(&self, slot: Option<u8>) -> Option<i32> {
        let value = match (self.kind.as_str(), slot) {
            ("checker", Some(slot)) => {
                &self.candidates.get(usize::from(slot))?.raw["rollout_index"]
            }
            // Foreign analysis retains the original engine envelope in raw.
            ("cube", None) => &self.raw["raw"]["rollout_index"],
            _ => return None,
        };
        let index = i32::try_from(value.as_i64()?).ok()?;
        (index != -1).then_some(index)
    }
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "postgres-reference"), derive(IntoParams))]
#[cfg_attr(any(test, feature = "postgres-reference"), into_params(parameter_in = Query))]
pub(super) struct RolloutQuery {
    /// Zero-based candidate slot in the original file. Omit for cube decisions.
    candidate_slot: Option<u8>,
}

pub(crate) async fn load(
    state: &AppState,
    analysis_id: Uuid,
    candidate_slot: Option<u8>,
) -> Result<XgRolloutDetail, DomainError> {
    // Waiting requests must not pin a pool of connections during inflation.
    let mut cached = state.xg_rollouts.0.lock().await;
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            load_from_library(library, &mut cached, analysis_id, candidate_slot).await
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            let mut tx = begin_read_snapshot(pool).await?;
            let (match_id, format, digest, data): (Uuid, MatchFormat, String, sqlx::types::Json<ImportedAnalysisData>) =
        sqlx::query_as("SELECT m.id,m.format,m.sha256,a.data FROM imported_analyses a JOIN matches m ON m.id=a.match_uuid WHERE a.id=$1")
        .bind(analysis_id)
        .fetch_optional(&mut *tx)
        .await.map_err(anyhow::Error::from)?
        .ok_or_else(DomainError::missing)?;
            crate::play::require_review_available_on(&mut *tx, match_id).await?;
            if format != MatchFormat::Xg {
                return Err(DomainError::invalid(
                    "Rollout details require the original XG match",
                ));
            }
            let index = data.xg_rollout_index(candidate_slot).ok_or_else(|| {
                DomainError::invalid("No rollout is attached to this XG decision or candidate")
            })?;
            if cached.as_ref().is_some_and(|entry| entry.digest == digest) {
                tx.commit().await.map_err(anyhow::Error::from)?;
            } else {
                let original: Vec<u8> =
                    sqlx::query_scalar("SELECT original FROM matches WHERE id=$1")
                        .bind(match_id)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(anyhow::Error::from)?;
                tx.commit().await.map_err(anyhow::Error::from)?;
                inflate(&mut cached, digest, original).await?;
            }
            decode(&cached, index, &data.kind)
        }
    }
}

/// The rollout record `index` of a decision of `kind` in the cached archive.
fn decode(
    cached: &Option<CachedStream>,
    index: i32,
    kind: &str,
) -> Result<XgRolloutDetail, DomainError> {
    let stream = cached
        .as_ref()
        .and_then(|entry| entry.bytes.as_deref())
        .ok_or_else(|| DomainError::invalid("The XG archive contains no rollout stream"))?;
    decode_xg_rollout(stream, index, kind).map_err(|error| {
        DomainError::invalid(format!("Cannot read the XG rollout record: {error:#}"))
    })
}

/// Inflate the rollout stream of an XG archive into the cache.
async fn inflate(
    cached: &mut Option<CachedStream>,
    digest: String,
    original: Vec<u8>,
) -> Result<(), DomainError> {
    if original.is_empty() {
        return Err(DomainError::invalid(
            "The original XG archive is unavailable",
        ));
    }
    let bytes = tokio::task::spawn_blocking(move || xg_rollout_stream(&original))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|error| {
            DomainError::invalid(format!("Cannot read the XG rollout stream: {error:#}"))
        })?;
    *cached = Some(CachedStream { digest, bytes });
    Ok(())
}

/// [`load`] on a library. The archive is read in the same snapshot as the
/// record, and only when the cache holds another one.
async fn load_from_library(
    library: &crate::sqlite_store::Store,
    cached: &mut Option<CachedStream>,
    analysis_id: Uuid,
    candidate_slot: Option<u8>,
) -> Result<XgRolloutDetail, DomainError> {
    use crate::sqlite_store::codec::{Id, Json};
    use rusqlite::OptionalExtension as _;
    let cached_digest = cached.as_ref().map(|entry| entry.digest.clone());
    let (format, digest, data, original) = library
        .read(move |db| {
            let (match_id, format, digest, data) = db
                .query_row(
                    "SELECT m.id, m.format, m.sha256, a.data FROM imported_analyses a
                     JOIN matches m ON m.id = a.match_uuid WHERE a.id = ?1",
                    [Id(analysis_id)],
                    |row| {
                        Ok((
                            row.get::<_, Id>(0)?.0,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, Json<ImportedAnalysisData>>(3)?.0,
                        ))
                    },
                )
                .optional()?
                .ok_or_else(DomainError::missing)?;
            crate::move_catalog::sqlite::review_blocked(db, match_id)?;
            let original: Option<Vec<u8>> = if cached_digest.as_ref() == Some(&digest) {
                None
            } else {
                Some(db.query_row(
                    "SELECT original FROM matches WHERE id = ?1",
                    [Id(match_id)],
                    |row| row.get(0),
                )?)
            };
            Ok::<_, DomainError>((format, digest, data, original))
        })
        .await?;
    if format != MatchFormat::Xg.id() {
        return Err(DomainError::invalid(
            "Rollout details require the original XG match",
        ));
    }
    let index = data.xg_rollout_index(candidate_slot).ok_or_else(|| {
        DomainError::invalid("No rollout is attached to this XG decision or candidate")
    })?;
    if let Some(original) = original {
        inflate(cached, digest, original).await?;
    }
    decode(cached, index, &data.kind)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/imported-analyses/{id}/rollout",params(("id"=Uuid,Path),RolloutQuery),responses((status=200,body=XgRolloutDetail),(status=403,body=ErrorBody),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Imported analysis")]
pub(super) async fn get_rollout(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<RolloutQuery>,
) -> ApiResult<Json<XgRolloutDetail>> {
    Ok(Json(load(&state, id, query.candidate_slot).await?))
}
