use super::{
    Competitor, CreateSeries, DuelFormat, ENGINE_DUELS_DATABASE_ID, MAX_BLOCK_GAMES, Series,
    SeriesConfig, SeriesDetails, SeriesEngines, SeriesPage, dice, runner, sqlite, summarize,
};
use crate::domain_error::DomainError;
use crate::{
    api::{ApiError, ApiResult, AppState},
    engine::{Engine, resolve_binary_async},
    engines::EngineId,
    model::MatchSummary,
    settings::{self, EngineSnapshot},
    store,
};
use sha2::Digest;
use uuid::Uuid;



const PAGE_SIZE: usize = 50;


pub(crate) async fn list_series(
    state: &AppState,
    before: Option<Uuid>,
) -> Result<SeriesPage, DomainError> {
    {
            Ok(sqlite::list(state.library(), before, PAGE_SIZE).await?)
        }
}

pub(crate) async fn create_series(
    state: &AppState,
    request: CreateSeries,
) -> Result<Series, DomainError> {
    if !(1..=1000).contains(&request.count) {
        return Err(DomainError::invalid("Count must be 1–1000"));
    }
    let valid_format = match request.format {
        DuelFormat::Match => {
            (1..=25).contains(&request.match_length) && request.block_games.is_none()
        }
        DuelFormat::MoneyCubeless => {
            request.match_length == 0
                && request
                    .block_games
                    .is_some_and(|games| (1..=MAX_BLOCK_GAMES).contains(&games))
        }
    };
    if !valid_format {
        return Err(DomainError::invalid(
            "Matches need a length of 1–25 and no block size; cubeless money blocks need 1–1000 games and no match length",
        ));
    }
    let cubeless = request.format == DuelFormat::MoneyCubeless;
    for side in [&request.a, &request.b] {
        if !EngineId::parse(&side.engine_id)
            .is_some_and(|engine| engine.depths("duel").contains(&side.plies))
        {
            return Err(DomainError::invalid(
                "Unsupported playing engine or strength",
            ));
        }
    }
    let settings = settings::load(state).await?;
    let path = resolve_binary_async(&settings.gnubg_path)
        .await
        .map_err(|e| DomainError::invalid(e.to_string()))?;
    let gnubg_threads = settings::clamp_background_gnubg_threads(settings.gnubg_threads)
        .await
        .filter(|&threads| threads != 1);
    let version = Engine::new(path.clone())
        .with_threads(gnubg_threads)
        .check_installation()
        .await
        .map_err(|error| {
            DomainError::invalid(format!("GNUbg installation check failed: {error:#}"))
        })?;
    crate::play::probe_native(
        &Engine::new(path.clone())
            .with_threads(gnubg_threads)
            .with_expected_version(Some(version.clone())),
    )
    .await
    .map_err(|error| {
        DomainError::invalid(format!("GNUbg play installation check failed: {error:#}"))
    })?;
    let neongammon_threads =
        settings::clamp_background_neongammon_threads(settings.neongammon_analysis_threads()).await;
    let snapshot = |side: &Competitor| {
        let path = path.clone();
        let version = version.clone();
        let id = side.engine_id.clone();
        let plies = side.plies;
        async move {
            // The rules engine side reuses the installation checked above;
            // other engines (IDs checked against their duel depths) verify theirs.
            if EngineId::parse(&id).is_some_and(EngineId::is_rules_engine) {
                Ok::<_, DomainError>(EngineSnapshot {
                    engine_id: id,
                    gnubg_path: path,
                    engine_version: Some(version),
                    gnubg_threads,
                    gnubg_move_filter: None,
                    neongammon: None,
                    tachiai: None,
                    puretd: None,
                })
            } else {
                let name = EngineId::parse(&id).map_or("Engine", EngineId::display_name);
                let mut snapshot =
                    settings::snapshot_for(state, &id, &path, None, neongammon_threads, plies)
                        .await
                        .map_err(|error| {
                            DomainError::invalid(format!(
                                "{name} installation check failed: {error:#}"
                            ))
                        })?;
                if cubeless {
                    if let Some(tachiai) = snapshot.tachiai.as_mut() {
                        // TachiAI's checker plays are cubeless already; the
                        // flag keeps its cube out of the series.
                        tachiai.cubeless = true;
                    } else if let Some(puretd) = snapshot.puretd.as_mut() {
                        puretd.cubeless = true;
                    } else {
                        snapshot =
                            settings::cubeless_neongammon(snapshot)
                                .await
                                .map_err(|error| {
                                    DomainError::invalid(format!(
                                        "NeonGammon cubeless check failed: {error:#}"
                                    ))
                                })?;
                    }
                }
                Ok(snapshot)
            }
        }
    };
    let a = snapshot(&request.a).await?;
    let b = if request.a.engine_id == request.b.engine_id && request.a.plies == request.b.plies {
        a.clone()
    } else {
        snapshot(&request.b).await?
    };
    let engines = SeriesEngines {
        rules_version: version,
        a,
        b,
    };
    let configuration = SeriesConfig {
        a: request.a,
        b: request.b,
        format: request.format,
        match_length: request.match_length,
        block_games: request.block_games,
        count: request.count,
        mode: request.mode,
        seed: request.seed.unwrap_or_else(Uuid::new_v4),
    };
    let total_matches = configuration.count * configuration.mode.matches_per_unit();
    let series: Series = {
            sqlite::insert(state.library(), configuration, engines, dice::VERSION, total_matches).await?
        };
    state.duel_wake.notify_one();
    state.notify_engine_match_update(series.id);
    Ok(series)
}

pub(crate) async fn series_details(
    state: &AppState,
    id: Uuid,
    offset: i32,
) -> Result<SeriesDetails, DomainError> {
    if !(0..=2000).contains(&offset) {
        return Err(DomainError::invalid("Invalid result offset"));
    }
    let offset_usize = offset as usize;
    let (series, live_progress, mut results) = sqlite::details(state.library(), id).await?;
    let statistics = summarize(
        series.configuration.format,
        series.configuration.mode,
        &results,
    );
    let next_offset =
        (offset_usize.saturating_add(PAGE_SIZE) < results.len()).then(|| offset + PAGE_SIZE as i32);
    let previous_offset = (offset_usize > 0).then(|| (offset - PAGE_SIZE as i32).max(0));
    let matches = results
        .drain(offset_usize.min(results.len())..)
        .take(PAGE_SIZE)
        .collect();
    Ok(SeriesDetails {
        series,
        live_progress,
        statistics,
        matches,
        next_offset,
        previous_offset,
    })
}

pub(crate) async fn cancel_series(state: &AppState, id: Uuid) -> Result<Series, DomainError> {
    {
            let series = sqlite::cancel(state.library(), id).await?;
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
}

pub(crate) async fn resume_series(state: &AppState, id: Uuid) -> Result<Series, DomainError> {
    {
            let series = sqlite::resume(state.library(), id).await?;
            state.duel_wake.notify_one();
            state.notify_engine_match_update(series.id);
            Ok(series)
        }
}

pub(crate) async fn delete_series(state: &AppState, id: Uuid) -> Result<(), DomainError> {
    {
            let archived_match = delete_on_library(state.library(), id).await?;
            if let Some(match_id) = archived_match {
                state.wake_browse_match(match_id);
            }
            state.notify_engine_match_update(id);
            Ok(())
        }
}

/// [`delete_series`] on a library: read the stopped series and its saved
/// games, prepare their archive outside the write, and delete the series in
/// one write if it is still where it was read.
async fn delete_on_library(
    library: &crate::sqlite_store::Store,
    id: Uuid,
) -> Result<Option<Uuid>, DomainError> {
    loop {
        let (series, saved) = sqlite::stopped(library, id).await?;
        let read = sqlite::Read {
            id,
            completed_matches: series.completed_matches,
            last_game: saved
                .as_ref()
                .map(|saved| saved.state.progress.completed_games),
        };
        let archive = match saved {
            Some(saved) => {
                let archive = runner::prepare_archive(
                    &series,
                    series.completed_matches,
                    &saved.into_sgf().await?,
                )
                .await?;
                Some(archive.prepare().await?.into())
            }
            None => None,
        };
        if let Some(archived) = sqlite::remove(library, read, archive).await? {
            return Ok(archived);
        }
    }
}

pub(crate) async fn series_sgf(
    state: &AppState,
    id: Uuid,
    index: i32,
) -> Result<String, DomainError> {
    Ok(stored_sgf(state, id, index).await?)
}

pub(crate) async fn series_library_match(
    state: &AppState,
    id: Uuid,
    index: i32,
) -> Result<MatchSummary, DomainError> {
    let source = stored_sgf(state, id, index).await?;
    let entry = {let library = state.library(); 
            let hash = format!("{:x}", sha2::Sha256::digest(source.as_bytes()));
            sqlite::match_by_source(library, hash, ENGINE_DUELS_DATABASE_ID).await?
        };
    if let Some(entry) = entry {
        return Ok(entry);
    }
    let parse_source = source.clone();
    let imported = tokio::task::spawn_blocking(move || crate::import::parse_sgf(&parse_source))
        .await
        .map_err(anyhow::Error::from)??;
    let restored = store::import_source(
        state,
        &runner::archive_filename(id, index),
        "sgf",
        source.as_bytes(),
        &source,
        &imported,
        Vec::new(),
        ENGINE_DUELS_DATABASE_ID,
    )
    .await?;
    Ok(restored.r#match)
}








async fn stored_sgf(state: &AppState, id: Uuid, index: i32) -> ApiResult<String> {
    sqlite::stored_sgf(state.library(), id, index).await?
    .ok_or_else(ApiError::missing)
}



