use super::{ApiError, ApiResult, AppState, StorageRef};
use crate::domain_error::DomainError;
use crate::{
    engine::{Engine, valid_id},
    import::{self, MatchFormat},
    model::*,
    store,
};
use axum::body::Bytes;
use serde::Deserialize;
use std::path::Path as FsPath;
use tokio::io::AsyncReadExt;
use uuid::Uuid;

/// Maximum local match file size accepted by path-based imports (32 MiB),
/// matching the binary XG/MAT parser limits.
const MAX_IMPORT_FILE_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
pub struct ImportQuery {
    /// Target logical database. Omitted: default database.
    pub database_id: Option<Uuid>,
}


fn clean_import_filename(raw: &str) -> Result<String, DomainError> {
    let filename = raw.rsplit(['/', '\\']).next().unwrap_or("").to_owned();
    if filename.len() > 255 || filename.is_empty() || filename.chars().any(char::is_control) {
        return Err(DomainError::invalid("Invalid filename"));
    }
    Ok(filename)
}

async fn import_match_bytes(
    state: &AppState,
    filename: String,
    bytes: Bytes,
    database_id: Option<Uuid>,
) -> Result<ImportResponse, DomainError> {
    let extension = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let format = MatchFormat::from_extension(&extension).ok_or_else(|| {
        DomainError::invalid(format!(
            "Supported formats: {}",
            import::supported_extensions()
        ))
    })?;
    if bytes.is_empty() {
        return Err(DomainError::invalid("Empty file"));
    }
    let gnubg = async {
        let settings = crate::settings::load(state).await?;
        Ok(Engine::new(settings.gnubg_path))
    };
    let import::ConvertedMatch { sgf, warnings } = format
        .convert(bytes.clone(), gnubg)
        .await?
        .map_err(|e| DomainError::invalid(format.conversion_error(&extension, &e)))?;
    let parse_source = sgf.clone();
    let imported = tokio::task::spawn_blocking(move || import::parse_sgf(&parse_source))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|e| DomainError::invalid(format!("Invalid game: {e:#}")))?;
    if imported.positions.is_empty() || imported.positions.len() > 100_000 {
        return Err(DomainError::invalid("Expected 1–100000 checker moves"));
    }
    let database_id = match database_id {
        Some(id) => id,
        None => crate::databases::default_collection(state).await?,
    };
    crate::databases::require_destination(state, database_id).await?;
    let mut result = store::import_source(
        state,
        &filename,
        format.id(),
        &bytes,
        &sgf,
        &imported,
        warnings.clone(),
        database_id,
    )
    .await?;
    // Conversion warnings describe the source file, so a duplicate upload of
    // the same file reports them too.
    result.warnings = warnings;
    if !result.duplicate {
        state.wake_browse_match(result.r#match.id);
    }
    Ok(result)
}

pub(crate) async fn import_match_from_path(
    state: &AppState,
    path: &FsPath,
    database_id: Option<Uuid>,
) -> Result<ImportResponse, DomainError> {
    let _permit = state
        .imports
        .try_acquire()
        .map_err(|_| DomainError::too_many_requests("Two imports are already in progress"))?;
    let raw_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| DomainError::invalid("Missing filename"))?;
    let filename = clean_import_filename(raw_name)?;
    let extension = filename
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if MatchFormat::from_extension(&extension).is_none() {
        return Err(DomainError::invalid(format!(
            "Supported formats: {}",
            import::supported_extensions()
        )));
    }
    let file = tokio::fs::File::open(path).await.map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            DomainError::missing()
        } else {
            DomainError::invalid(format!("Cannot read match file: {error}"))
        }
    })?;
    let metadata = file
        .metadata()
        .await
        .map_err(|error| DomainError::invalid(format!("Cannot read match file: {error}")))?;
    if !metadata.is_file() {
        return Err(DomainError::invalid("Match import requires a regular file"));
    }
    if metadata.len() > MAX_IMPORT_FILE_BYTES {
        return Err(DomainError::payload_too_large(
            "Match file exceeds the 32 MiB limit",
        ));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_IMPORT_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|error| DomainError::invalid(format!("Cannot read match file: {error}")))?;
    if bytes.len() as u64 > MAX_IMPORT_FILE_BYTES {
        return Err(DomainError::payload_too_large(
            "Match file exceeds the 32 MiB limit",
        ));
    }
    import_match_bytes(state, filename, Bytes::from(bytes), database_id).await
}



pub(super) fn limit(value: Option<i64>) -> ApiResult<i64> {
    let limit = value.unwrap_or(50);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::invalid("limit must be between 1 and 100"));
    }
    Ok(limit)
}


pub(crate) async fn get_match_by_id(
    state: &AppState,
    id: Uuid,
) -> Result<MatchSummary, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    store::get_match_on(state, id)
        .await?
        .ok_or_else(DomainError::missing)
}


pub(crate) async fn get_match_games(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<MatchGame>, DomainError> {
    store::matches_sqlite::match_games(state.library(), id).await
}


pub(crate) async fn get_match_import_warnings(
    state: &AppState,
    id: Uuid,
) -> Result<Vec<ImportWarning>, DomainError> {
    store::matches_sqlite::import_warnings(state.library(), id).await
}


pub(crate) async fn get_position_by_id(
    state: &AppState,
    id: Uuid,
) -> Result<Position, DomainError> {
    crate::play::require_position_review_available_in(state, id).await?;
    super::jobs::position_in(state, id)
        .await?
        .ok_or_else(DomainError::missing)
}


#[derive(Debug, Default, Deserialize)]
pub struct GameScope {
    /// One-based source game number; omitted means the whole match.
    pub game_no: Option<i32>,
}

pub(super) async fn validate_game(
    state: &AppState,
    match_id: Uuid,
    game_no: Option<i32>,
) -> ApiResult<Vec<MatchGame>> {
    // Existence and scope come from the catalog; results are not needed here.
    let games = store::game_catalog_on(state, match_id)
        .await?
        .ok_or_else(ApiError::missing)?;
    if game_no.is_some_and(|n| !games.iter().any(|g| g.game_no == n)) {
        return Err(ApiError::invalid("game_no is outside this match"));
    }
    Ok(games)
}

pub(crate) async fn get_match_source_sgf(
    state: &AppState,
    id: Uuid,
) -> Result<String, DomainError> {
    store::matches_sqlite::match_sgf(state.library(), id).await
}


#[derive(Debug, Default, Deserialize)]
pub struct PositionQuery {
    pub database_id: Option<Uuid>,
    pub match_id: Option<Uuid>,
    pub game_no: Option<i32>,
    pub position_id: Option<String>,
    pub after: Option<Uuid>,
    pub limit: Option<i64>,
}

impl PositionQuery {
    pub(crate) fn page_limit(&self) -> Result<i64, DomainError> {
        Ok(limit(self.limit)?)
    }

    pub(crate) fn check_cursor(&self, p: &Position) -> Result<(), DomainError> {
        if self.match_id.is_some_and(|id| id != p.match_uuid)
            || self.game_no.is_some_and(|n| n != p.game_no)
            || self
                .position_id
                .as_ref()
                .is_some_and(|id| *id != p.position_id)
        {
            return Err(DomainError::invalid("Cursor does not match the filters"));
        }
        Ok(())
    }
}

pub(crate) async fn list_positions(
    state: &AppState,
    query: PositionQuery,
) -> Result<PositionPage, DomainError> {
    if let Some(id) = query.match_id {
        crate::play::require_review_available_in(state, id).await?;
    }
    if query.game_no.is_some() {
        let match_id = query
            .match_id
            .ok_or_else(|| DomainError::invalid("game_no requires match_id"))?;
        validate_game(state, match_id, query.game_no).await?;
    }
    if let Some(ref id) = query.position_id
        && !valid_id(id, 14)
    {
        return Err(DomainError::invalid(
            "Expected a 14-character GNUbg Position ID",
        ));
    }
    if query.position_id.is_none() && query.match_id.is_none() {
        return Err(DomainError::invalid("Supply match_id or position_id"));
    }
    store::matches_sqlite::positions(state.library(), query).await
}



pub(crate) async fn get_match_dice(
    state: &AppState,
    id: Uuid,
    game_no: Option<i32>,
) -> Result<DiceStats, DomainError> {
    crate::play::require_review_available_in(state, id).await?;
    validate_game(state, id, game_no).await?;
    {
            store::matches_sqlite::dice_stats(state.library(), id, game_no).await
        }
}

