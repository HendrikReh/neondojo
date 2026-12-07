use super::*;
use crate::domain_error::DomainError;


pub(super) fn validate_path(path: &str) -> ApiResult<()> {
    if path.is_empty()
        || path.len() > 4096
        || path.chars().any(char::is_control)
        || !FsPath::new(path).is_absolute()
    {
        return Err(ApiError::invalid(
            "Opening book path must be absolute, nonempty, at most 4096 bytes and contain no control characters",
        ));
    }
    Ok(())
}

pub(crate) async fn read_settings(state: &AppState) -> Result<BookSettings, DomainError> {
    let config = load(state).await?;
    let status = status(&config).await;
    let xg_status = state.opening_books.xg.status(&config.xg_path).await;
    Ok(BookSettings {
        config,
        status,
        xg_status,
    })
}

pub(crate) async fn write_settings(
    state: &AppState,
    config: BookConfigWrite,
) -> Result<BookSettings, DomainError> {
    if !(0..i64::MAX).contains(&config.version)
        || !matches!(
            config.provider.as_str(),
            "off" | "backgammondb" | "automatic" | "xg"
        )
    {
        return Err(DomainError::invalid(
            "Invalid opening book version or provider",
        ));
    }
    validate_path(&config.path)?;
    if let Some(path) = &config.xg_path {
        validate_path(path)?;
    }
    {let library = state.library(); 
            use crate::configuration::sqlite;
            let config = library
                .write(move |tx| {
                    let latest = sqlite::book(tx)?;
                    if latest.version != config.version {
                        return Err(DomainError::conflict(
                            "Opening book settings changed; reload before saving",
                        ));
                    }
                    let config = BookConfig {
                        version: config.version,
                        provider: config.provider,
                        path: config.path,
                        xg_path: config.xg_path.unwrap_or(latest.xg_path),
                    };
                    sqlite::save_book(tx, &config)?;
                    sqlite::raise_book_version(tx, config.version)?;
                    Ok(sqlite::book(tx)?)
                })
                .await?;
            let status = status(&config).await;
            let xg_status = state.opening_books.xg.status(&config.xg_path).await;
            Ok(BookSettings {
                config,
                status,
                xg_status,
            })
        }
}

pub(crate) async fn check_book_path(path: String) -> Result<BookStatus, DomainError> {
    validate_path(&path)?;
    Ok(status(&BookConfig {
        version: 0,
        provider: "backgammondb".into(),
        path,
        xg_path: xg_book::default_path(),
    })
    .await)
}

pub(crate) async fn install_book_path(
    state: &AppState,
    path: String,
) -> Result<BookStatus, DomainError> {
    validate_path(&path)?;
    let config = load(state).await?;
    install_from_path(&config, &path)
        .await
        .map_err(|error| DomainError::invalid(format!("Cannot install opening book: {error:#}")))
}

pub(crate) async fn check_xg_book_path(
    state: &AppState,
    path: String,
) -> Result<xg_book::XgBookStatus, DomainError> {
    validate_path(&path)?;
    Ok(state.opening_books.xg.status(&path).await)
}

pub(crate) async fn install_xg_book_path(
    state: &AppState,
    path: String,
) -> Result<xg_book::XgBookStatus, DomainError> {
    validate_path(&path)?;
    let config = load(state).await?;
    state
        .opening_books
        .xg
        .install_from_path(&config.xg_path, &path)
        .await
        .map_err(|error| DomainError::invalid(format!("Cannot install XG opening book: {error:#}")))
}







pub(crate) async fn lookup_position_book(
    state: &AppState,
    id: Uuid,
) -> Result<BookLookup, DomainError> {
    let position = crate::api::get_position_by_id(state, id).await?;
    let config = load(state).await?;
    if config.provider == "off"
        || crate::backgammon::ids::MatchId::decode(&position.gnubg_match_id).is_none()
    {
        return Ok(state
            .opening_books
            .lookup(&config, &position, None, None)
            .await?);
    }
    let rule = {
            crate::store::matches_sqlite::evaluation_cube_rule(state.library(), &position).await?
        };
    if rule != crate::import::EvaluationCubeRule::Standard {
        let mut result = BookLookup::miss("The opening book does not cover this game's cube rules");
        result.provider = config.provider;
        return Ok(result);
    }
    let beaver = state
        .opening_books
        .source_beaver_rule(state, &position)
        .await?;
    Ok(state
        .opening_books
        .lookup(&config, &position, None, beaver)
        .await?)
}


