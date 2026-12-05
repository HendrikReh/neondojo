use neondojo::{
    api::AppState, configuration::ConfigurationEngine, domain_error::ErrorKind, engine::Engine,
    facade::BackendFacade,
};
use neondojo_desktop::{
    local_state::LocalUiState,
    settings::draft_guard::default_profile_configuration,
    theme::{NeonPaletteId, ThemeMode},
};
use neondojo_i18n::Locale;
use sqlx::PgPool;

fn desktop_defaults() -> neondojo::configuration::ProfileConfiguration {
    default_profile_configuration(
        Locale::En,
        NeonPaletteId::Graphite,
        ThemeMode::System,
        &LocalUiState::default(),
    )
}

fn facade(pool: &PgPool) -> BackendFacade {
    BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new("/missing/gnubg".into()),
    ))
}

#[sqlx::test(migrations = "../../backend/migrations")]
async fn two_first_launches_share_one_standard_profile(pool: PgPool) {
    let facade = facade(&pool);
    let (a, b) = tokio::join!(
        facade.configuration_for_startup(desktop_defaults()),
        facade.configuration_for_startup(desktop_defaults()),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.active_profile.name, "Standard");
    assert_eq!(a.active_profile.id, b.active_profile.id);
    assert!(!a.dirty && !b.dirty);
    assert_eq!(facade.list_profiles().await.unwrap().len(), 1);
    let restarted = facade
        .configuration_for_startup(desktop_defaults())
        .await
        .unwrap();
    assert_eq!(restarted.revision, a.revision);
    assert_eq!(restarted.active_profile.id, a.active_profile.id);
}

#[sqlx::test(migrations = "../../backend/migrations")]
async fn first_launch_adopts_existing_engine_and_opening_book(pool: PgPool) {
    let facade = facade(&pool);
    facade.get_settings().await.unwrap();
    sqlx::query(
        "UPDATE app_settings SET player_name='Legacy', analysis_engine='bgsage', analysis_plies=2",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO opening_book_settings(singleton, provider, path, xg_path) VALUES (true, 'xg', '/legacy/bgdb.sqlite', '/legacy/XG.ob') ON CONFLICT (singleton) DO UPDATE SET provider=EXCLUDED.provider, path=EXCLUDED.path, xg_path=EXCLUDED.xg_path").execute(&pool).await.unwrap();
    let state = facade
        .configuration_for_startup(desktop_defaults())
        .await
        .unwrap();
    let config = state.current_configuration;
    assert_eq!(config.general.player_name, "Legacy");
    assert_eq!(
        config.analysis.engine,
        ConfigurationEngine::NeonGammonNative
    );
    assert_eq!(config.analysis.plies, 2);
    assert_eq!(
        config.opening_book.provider,
        neondojo::configuration::ConfigurationBookProvider::Xg
    );
    assert_eq!(config.opening_book.path, "/legacy/bgdb.sqlite");
    assert_eq!(config.opening_book.xg_path, "/legacy/XG.ob");
    assert!(!state.dirty);
}

#[sqlx::test(migrations = "../../backend/migrations")]
async fn unrelated_read_error_is_propagated_without_creating_a_profile(pool: PgPool) {
    sqlx::query("ALTER TABLE configuration_state RENAME TO unavailable_configuration_state")
        .execute(&pool)
        .await
        .unwrap();
    let error = facade(&pool)
        .configuration_for_startup(desktop_defaults())
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Internal);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM configuration_profiles")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}
