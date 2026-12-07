use neondojo::{
    api::AppState,
    domain_error::ErrorKind,
    engine::Engine,
    facade::BackendFacade,
    runtime::{CoreConfig, CoreRuntime},
};
use sqlx::PgPool;

/// A new library starts with the Standard profile: concurrent first reads
/// agree on it, and a restart finds the same profile at the same revision.
#[tokio::test]
async fn new_library_starts_with_the_standard_profile() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("library.sqlite3");
    let mut seen = None;
    for _ in 0..2 {
        let runtime = CoreRuntime::start(CoreConfig::on_library(path.clone()).allow_test_sqlite())
            .await
            .unwrap();
        let facade = runtime.facade();
        let (a, b) = tokio::join!(facade.get_configuration(), facade.get_configuration());
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a.active_profile.name, "Standard");
        assert_eq!(a.active_profile.id, b.active_profile.id);
        assert!(!a.dirty && !b.dirty);
        assert_eq!(facade.list_profiles().await.unwrap().len(), 1);
        let (revision, id) = *seen.get_or_insert((a.revision, a.active_profile.id));
        assert_eq!((a.revision, a.active_profile.id), (revision, id));
        runtime.shutdown().await.unwrap();
    }
}

/// PostgreSQL creates the Standard profile on the first read; a read that
/// fails for another reason must not create one. A library starts with the
/// profile, so this case leaves with PostgreSQL at the cutover.
#[sqlx::test(migrations = "../../backend/migrations")]
async fn unrelated_read_error_is_propagated_without_creating_a_profile(pool: PgPool) {
    sqlx::query("ALTER TABLE configuration_state RENAME TO unavailable_configuration_state")
        .execute(&pool)
        .await
        .unwrap();
    let facade = BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new("/missing/gnubg".into()),
    ));
    let error = facade.get_configuration().await.unwrap_err();
    assert_eq!(error.kind, ErrorKind::Internal);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM configuration_profiles")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
}
