use super::*;
use crate::domain_error::DomainError;
use std::path::{Path as FsPath, PathBuf};

#[cfg(any(test, feature = "postgres-reference"))]
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/databases", get(list_databases).post(create_database))
        .route(
            "/api/databases/{id}",
            axum::routing::put(update_database).delete(delete_database),
        )
        .route(
            "/api/databases/{id}/matches",
            axum::routing::delete(clear_database),
        )
        .route("/api/library/matches", get(library_matches))
        .route(
            "/api/matches/{id}/metadata",
            get(get_metadata).put(update_metadata).patch(patch_metadata),
        )
        .route("/api/library/actions", post(actions))
        .route("/api/library/export", post(export))
}

pub(crate) async fn list_databases_service(state: &AppState) -> Result<Vec<Database>, DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => Ok(sqlite::list(library).await?),
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => Ok(list_library_databases(pool).await?),
    }
}

pub(crate) async fn create_database_service(
    state: &AppState,
    w: DatabaseWrite,
) -> Result<Database, DomainError> {
    validate_database(&w)?;
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            Ok(sqlite::create(library, w.name.trim(), &w.description).await?)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            Ok(insert_database(pool, w.name.trim(), &w.description).await?)
        }
    }
}

pub(crate) async fn update_database_service(
    state: &AppState,
    id: Uuid,
    w: DatabaseWrite,
) -> Result<Database, DomainError> {
    validate_database(&w)?;
    let version = w
        .version
        .filter(|v| *v > 0)
        .ok_or_else(|| DomainError::invalid("version is required"))?;
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            Ok(sqlite::rename(library, id, w.name.trim(), &w.description, version).await?)
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            Ok(write_database(pool, id, w.name.trim(), &w.description, version).await?)
        }
    }
}

pub(crate) async fn delete_database_service(
    state: &AppState,
    id: Uuid,
    version: i64,
    delete_matches: bool,
) -> Result<(), DomainError> {
    remove(
        state,
        id,
        version,
        DatabaseRemoval::Delete { delete_matches },
    )
    .await
}

pub(crate) async fn clear_database_service(
    state: &AppState,
    id: Uuid,
    version: i64,
) -> Result<(), DomainError> {
    remove(state, id, version, DatabaseRemoval::Clear).await
}

async fn remove(
    state: &AppState,
    id: Uuid,
    version: i64,
    removal: DatabaseRemoval,
) -> Result<(), DomainError> {
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::remove(library, id, version, removal).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            remove_database_content(pool, id, version, removal).await?
        }
    };
    Ok(())
}

pub(crate) async fn get_metadata_service(
    state: &AppState,
    id: Uuid,
) -> Result<DatabaseMatch, DomainError> {
    Ok(match_row(state, id).await?)
}

pub(crate) async fn update_metadata_service(
    state: &AppState,
    id: Uuid,
    w: MetadataWrite,
) -> Result<DatabaseMatch, DomainError> {
    if w.version < 0
        || w.display_name.chars().count() > 240
        || w.tournament
            .as_ref()
            .is_some_and(|v| v.chars().count() > 240)
        || w.round.as_ref().is_some_and(|v| v.chars().count() > 120)
        || w.place.as_ref().is_some_and(|v| v.chars().count() > 240)
        || !METADATA_RESULT_STATES.contains(&w.result_state.as_str())
        || w.white_score.is_some_and(|v| v < 0)
        || w.black_score.is_some_and(|v| v < 0)
    {
        return Err(DomainError::invalid("Invalid match metadata"));
    }
    match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::write_match_metadata(library, id, w).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => write_match_metadata(pool, id, w).await?,
    }
    state.wake_browse_match(id);
    Ok(match_row(state, id).await?)
}

pub(crate) async fn apply_actions_service(
    state: &AppState,
    mut a: LibraryAction,
) -> Result<ActionResponse, DomainError> {
    if a.match_ids.is_empty() || a.match_ids.len() > MAX_ACTIONS {
        return Err(DomainError::invalid("Select between 1 and 100 matches"));
    }
    if !["copy", "move", "delete", "tags"].contains(&a.action.as_str()) {
        return Err(DomainError::invalid("Unknown library action"));
    }
    if ["copy", "move"].contains(&a.action.as_str()) {
        require_destination(state, a.required_destination()?).await?;
    }
    a.add_tags = a
        .add_tags
        .iter()
        .map(|s| normalize_tag(s))
        .collect::<ApiResult<Vec<_>>>()?
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    a.remove_tags = a
        .remove_tags
        .iter()
        .map(|s| normalize_tag(s))
        .collect::<ApiResult<Vec<_>>>()?;
    let a = std::sync::Arc::new(a);
    let mut seen = HashSet::new();
    let mut results = Vec::new();
    // Each match commits on its own. After a database error the batch stops,
    // but still reports what earlier matches committed, so the client keeps
    // only the failed and skipped matches selected.
    let mut stopped = false;
    for &id in &a.match_ids {
        if !seen.insert(id) {
            results.push(action_item(id, "duplicate_request", None, None));
            continue;
        }
        if stopped {
            results.push(action_item(id, "skipped", None, None));
            continue;
        }
        let outcome = match state.storage() {
            crate::api::StorageRef::Library(library) => {
                let a = a.clone();
                library
                    .write(move |tx| actions::sqlite::action_one(tx, &a, id))
                    .await
            }
            #[cfg(any(test, feature = "postgres-reference"))]
            crate::api::StorageRef::Postgres(pool) => action_one(pool, &a, id).await,
        };
        results.push(match outcome {
            Ok(item) => item,
            Err(error) => {
                // Converting the storage error into `ApiError` already logged
                // its cause; this entry names the match and the batch.
                tracing::warn!(
                    match_id = %id,
                    action = %a.action,
                    status = %error.0,
                    "Library batch action stopped"
                );
                stopped = true;
                ActionItem {
                    error_code: Some(LibraryActionErrorCode::ActionFailed),
                    error: Some(
                        "A database error stopped the action; the remaining matches were not changed"
                            .into(),
                    ),
                    ..action_item(id, "failed", None, None)
                }
            }
        })
    }
    state.wake_browse_matches(
        results
            .iter()
            .flat_map(|item| [Some(item.match_id), item.created_id])
            .flatten(),
    );
    Ok(ActionResponse { results })
}

struct ExportArtifact {
    filename: String,
    #[cfg(any(test, feature = "postgres-reference"))]
    content_type: &'static str,
    bytes: Vec<u8>,
}

async fn build_export_service(
    state: &AppState,
    r: ExportRequest,
) -> Result<ExportArtifact, DomainError> {
    if r.match_ids.is_empty() || r.match_ids.len() > MAX_EXPORTS {
        return Err(DomainError::invalid("Select between 1 and 50 matches"));
    }
    let mut seen = HashSet::new();
    if r.match_ids.iter().any(|id| !seen.insert(*id)) {
        return Err(DomainError::invalid("Duplicate match IDs are not allowed"));
    }
    let sources = match state.storage() {
        crate::api::StorageRef::Library(library) => {
            sqlite::load_export_sources(library, r.match_ids.clone(), r.format).await?
        }
        #[cfg(any(test, feature = "postgres-reference"))]
        crate::api::StorageRef::Postgres(pool) => {
            load_export_sources(pool, &r.match_ids, r.format).await?
        }
    };
    let files = match sources {
        ExportSources::Files(files) => files,
        ExportSources::Xg(sources) => {
            // The conversion replays every checker play, so it runs off the async
            // workers after the shared row locks are released.
            tokio::task::spawn_blocking(move || {
                sources
                    .into_iter()
                    .map(|source| {
                        let meta = crate::import::XgExportMetadata {
                            match_id: source.id,
                            played_on: source.played_on,
                            event: source.tournament.as_deref(),
                            round: source.round.as_deref(),
                            place: source.place.as_deref(),
                        };
                        match crate::import::sgf_to_xg(&source.sgf, &meta) {
                            Ok(bytes) => Ok((source.id, source.filename, bytes)),
                            Err(error) => Err(ApiError::invalid(format!(
                                "{} cannot be exported as XG: {error:#}",
                                source.filename
                            ))),
                        }
                    })
                    .collect::<Result<Vec<_>, ApiError>>()
            })
            .await
            .map_err(anyhow::Error::from)??
        }
    };
    let safe_name = |id: Uuid, name: &str| {
        let clean: String = export_basename(name).chars().take(180).collect();
        if let Some(extension) = r.format.converted_extension() {
            let stem = clean.rsplit_once('.').map(|(s, _)| s).unwrap_or(&clean);
            format!("{stem}-{id}.{extension}")
        } else {
            format!("{id}-{clean}")
        }
    };
    let mut files = files.into_iter();
    let first = files.next().ok_or_else(DomainError::missing)?;
    let (filename, bytes, _content_type) = if files.len() == 0 {
        let (id, name, data) = first;
        if data.len() > MAX_EXPORT_UNCOMPRESSED_BYTES {
            return Err(DomainError::invalid(format!(
                "Export exceeds maximum uncompressed size of {} MiB",
                MAX_EXPORT_UNCOMPRESSED_BYTES / (1024 * 1024)
            )));
        }
        (safe_name(id, &name), data, "application/octet-stream")
    } else {
        let entries: Vec<(String, Vec<u8>)> = std::iter::once(first)
            .chain(files)
            .map(|(id, name, data)| (safe_name(id, &name), data))
            .collect();
        let bytes = build_zip_archive(entries, MAX_EXPORT_UNCOMPRESSED_BYTES).await?;
        ("matches.zip".into(), bytes, "application/zip")
    };
    Ok(ExportArtifact {
        filename,
        #[cfg(any(test, feature = "postgres-reference"))]
        content_type: _content_type,
        bytes,
    })
}

const MAX_EXPORT_UNCOMPRESSED_BYTES: usize = 512 * 1024 * 1024;

async fn build_zip_archive(
    entries: Vec<(String, Vec<u8>)>,
    max_uncompressed_bytes: usize,
) -> Result<Vec<u8>, DomainError> {
    let (bytes, _thread_id) = build_zip_archive_off_worker(entries, max_uncompressed_bytes).await?;
    Ok(bytes)
}

async fn build_zip_archive_off_worker(
    entries: Vec<(String, Vec<u8>)>,
    max_uncompressed_bytes: usize,
) -> Result<(Vec<u8>, std::thread::ThreadId), DomainError> {
    let total_bytes = entries
        .iter()
        .try_fold(0usize, |acc, (_, data)| acc.checked_add(data.len()))
        .ok_or_else(|| DomainError::invalid("Export size overflow"))?;
    if total_bytes > max_uncompressed_bytes {
        return Err(DomainError::invalid(format!(
            "Export exceeds maximum uncompressed size of {} MiB",
            max_uncompressed_bytes / (1024 * 1024)
        )));
    }
    let result = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let thread_id = std::thread::current().id();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(&data)?;
        }
        let bytes = zip.finish()?.into_inner();
        Ok((bytes, thread_id))
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(result)
}

pub(crate) async fn export_to_path_service(
    state: &AppState,
    r: ExportRequest,
    destination: &FsPath,
) -> Result<PathBuf, DomainError> {
    let artifact = build_export_service(state, r).await?;
    let target = if tokio::fs::metadata(destination)
        .await
        .is_ok_and(|metadata| metadata.is_dir())
    {
        destination.join(&artifact.filename)
    } else {
        destination.to_path_buf()
    };
    crate::export_file::write(&target, Cursor::new(artifact.bytes), "library export").await?;
    Ok(target)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/databases",responses((status=200,body=[Database])),tag="Databases")]
pub(super) async fn list_databases(State(s): State<AppState>) -> ApiResult<Json<Vec<Database>>> {
    Ok(Json(list_databases_service(&s).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post,path="/api/databases",request_body=DatabaseWrite,responses((status=201,body=Database),(status=422,body=ErrorBody)),tag="Databases")]
pub(super) async fn create_database(
    State(s): State<AppState>,
    Json(w): Json<DatabaseWrite>,
) -> ApiResult<(StatusCode, Json<Database>)> {
    Ok((
        StatusCode::CREATED,
        Json(create_database_service(&s, w).await?),
    ))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put,path="/api/databases/{id}",params(("id"=Uuid,Path)),request_body=DatabaseWrite,responses((status=200,body=Database),(status=409,body=ErrorBody)),tag="Databases")]
pub(super) async fn update_database(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(w): Json<DatabaseWrite>,
) -> ApiResult<Json<Database>> {
    Ok(Json(update_database_service(&s, id, w).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(delete,path="/api/databases/{id}",params(("id"=Uuid,Path),DatabaseDelete),responses((status=204),(status=409,body=ErrorBody)),tag="Databases")]
pub(super) async fn delete_database(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<DatabaseDelete>,
) -> ApiResult<StatusCode> {
    delete_database_service(&s, id, q.version, q.delete_matches).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(delete,path="/api/databases/{id}/matches",params(("id"=Uuid,Path),DatabaseVersion),responses((status=204),(status=404,body=ErrorBody),(status=409,body=ErrorBody),(status=422,body=ErrorBody)),tag="Databases")]
pub(super) async fn clear_database(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Query(q): Query<DatabaseVersion>,
) -> ApiResult<StatusCode> {
    clear_database_service(&s, id, q.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/library/matches",params(LibraryQuery),responses((status=200,body=LibraryPage),(status=422,body=ErrorBody)),tag="Databases")]
pub(super) async fn library_matches(
    State(s): State<AppState>,
    Query(q): Query<LibraryQuery>,
) -> ApiResult<Json<LibraryPage>> {
    Ok(Json(browse_in(&s, q).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(get,path="/api/matches/{id}/metadata",params(("id"=Uuid,Path)),responses((status=200,body=DatabaseMatch),(status=404,body=ErrorBody)),tag="Databases")]
pub(super) async fn get_metadata(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<DatabaseMatch>> {
    Ok(Json(get_metadata_service(&s, id).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(put,path="/api/matches/{id}/metadata",params(("id"=Uuid,Path)),request_body=MetadataWrite,responses((status=200,body=DatabaseMatch),(status=409,body=ErrorBody)),tag="Databases")]
pub(super) async fn update_metadata(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(w): Json<MetadataWrite>,
) -> ApiResult<Json<DatabaseMatch>> {
    Ok(Json(update_metadata_service(&s, id, w).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(patch,path="/api/matches/{id}/metadata",params(("id"=Uuid,Path)),request_body=MetadataWrite,responses((status=200,body=DatabaseMatch),(status=409,body=ErrorBody)),tag="Databases")]
pub(super) async fn patch_metadata(
    State(s): State<AppState>,
    Path(id): Path<Uuid>,
    Json(w): Json<MetadataWrite>,
) -> ApiResult<Json<DatabaseMatch>> {
    Ok(Json(update_metadata_service(&s, id, w).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post,path="/api/library/actions",request_body=LibraryAction,responses((status=200,body=ActionResponse),(status=409,body=ErrorBody,description="Target is reserved for paused sessions"),(status=422,body=ErrorBody)),tag="Databases")]
pub(super) async fn actions(
    State(s): State<AppState>,
    Json(a): Json<LibraryAction>,
) -> ApiResult<Json<ActionResponse>> {
    Ok(Json(apply_actions_service(&s, a).await?))
}

#[cfg(any(test, feature = "postgres-reference"))]
#[utoipa::path(post,path="/api/library/export",request_body=ExportRequest,responses((status=200,description="Original, SGF or XG file, or a ZIP for multiple matches",content_type="application/octet-stream"),(status=404,body=ErrorBody),(status=422,body=ErrorBody)),tag="Databases")]
pub(super) async fn export(
    State(s): State<AppState>,
    Json(r): Json<ExportRequest>,
) -> ApiResult<Response> {
    let artifact = build_export_service(&s, r).await?;
    let disposition = format!(
        "attachment; filename=\"{}\"",
        artifact
            .filename
            .chars()
            .map(|c| if c.is_ascii() { c } else { '_' })
            .collect::<String>()
    );
    Ok((
        [
            (header::CONTENT_TYPE, artifact.content_type.to_string()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        artifact.bytes,
    )
        .into_response())
}

#[cfg(any(test, feature = "postgres-reference"))]
#[derive(OpenApi)]
#[openapi(paths(list_databases,create_database,update_database,delete_database,clear_database,library_matches,get_metadata,update_metadata,patch_metadata,actions,export),components(schemas(Database,DatabaseWrite,DatabaseMatch,LibraryOccurrence,LibraryPage,MetadataWrite,LibraryAction,LibraryActionErrorCode,ActionItem,ActionResponse,ExportRequest,ExportFormat)),tags((name="Databases",description="Independent match databases and library management")))]
pub struct DatabaseDoc;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread")]
    async fn zip_building_runs_off_tokio_async_worker_thread() {
        let async_thread = std::thread::current().id();
        let entries = vec![
            ("match-1.sgf".to_string(), b"(;FF[4]GM[6])".to_vec()),
            (
                "match-2.sgf".to_string(),
                b"(;FF[4]GM[6]MI[length:5])".to_vec(),
            ),
        ];
        let (zip_bytes, zip_thread) =
            build_zip_archive_off_worker(entries, MAX_EXPORT_UNCOMPRESSED_BYTES)
                .await
                .unwrap();
        assert_ne!(
            zip_thread, async_thread,
            "ZIP compression must run on Tokio's blocking pool, not the async worker thread"
        );
        // Verify the produced archive is valid and contains both files.
        let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).unwrap();
        assert_eq!(archive.len(), 2);
        assert_eq!(archive.by_index(0).unwrap().name(), "match-1.sgf");
        assert_eq!(archive.by_index(1).unwrap().name(), "match-2.sgf");
    }

    #[tokio::test]
    async fn zip_building_enforces_uncompressed_byte_cap() {
        let entries = vec![
            ("a.sgf".to_string(), vec![b'x'; 600]),
            ("b.sgf".to_string(), vec![b'y'; 600]),
        ];
        let err = build_zip_archive(entries, 1024).await.unwrap_err();
        assert_eq!(
            err.kind,
            crate::domain_error::ErrorKind::UnprocessableEntity
        );
        assert!(
            err.body.error.contains("maximum uncompressed size"),
            "unexpected error body: {:?}",
            err.body
        );
    }
}
