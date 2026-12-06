use neondojo::{api::AppState, domain_error::ErrorKind, engine::Engine, facade::BackendFacade};
use sqlx::PgPool;

fn facade(pool: &PgPool) -> BackendFacade {
    BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new("/missing/gnubg".into()),
    ))
}

#[sqlx::test(migrations = "../../backend/migrations")]
async fn fresh_database_seeds_standard_profile_for_startup(pool: PgPool) {
    let facade = facade(&pool);
    let (a, b) = tokio::join!(facade.get_configuration(), facade.get_configuration());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.active_profile.name, "Standard");
    assert_eq!(a.active_profile.id, b.active_profile.id);
    assert!(!a.dirty && !b.dirty);
    assert_eq!(facade.list_profiles().await.unwrap().len(), 1);
    let restarted = facade.get_configuration().await.unwrap();
    assert_eq!(restarted.revision, a.revision);
    assert_eq!(restarted.active_profile.id, a.active_profile.id);
}

#[sqlx::test(migrations = "../../backend/migrations")]
async fn unrelated_read_error_is_propagated_without_creating_a_profile(pool: PgPool) {
    sqlx::query("ALTER TABLE configuration_state RENAME TO unavailable_configuration_state")
        .execute(&pool)
        .await
        .unwrap();
    let error = facade(&pool).get_configuration().await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Internal);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM configuration_profiles")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}
