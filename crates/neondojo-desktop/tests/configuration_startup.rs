use neondojo::runtime::{CoreConfig, CoreRuntime};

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
