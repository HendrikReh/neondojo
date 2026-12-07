//! Collections and match imports through the native facade.
use super::test_support::{self, MISSING_GNUBG, OnLibrary, Transcript};
use crate::{
    databases::DatabaseWrite, domain_error::ErrorKind, engine_matches::ENGINE_DUELS_DATABASE_ID,
    facade::BackendFacade, play::PAUSED_MATCHES_DATABASE_ID,
};
use serde_json::json;
use std::path::PathBuf;
use uuid::Uuid;

/// Sources that convert without GNUbg: XG, BGF, SGF and OpenGammon files,
/// with and without analyses, rollouts and game results.
const SOURCES: [&str; 8] = [
    "WC2014.xg",
    "xg-rollout.xg",
    "tutorial.bgf",
    "analysis-game1.sgf",
    "game-results-match.sgf",
    "rollout-54.sgf",
    "WC2014.gnubg.sgf",
    "hedgehog-cdf-analyzed.ogxm",
];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn write(name: &str, version: Option<i64>) -> DatabaseWrite {
    DatabaseWrite {
        name: name.into(),
        description: format!("{name} matches"),
        version,
    }
}

/// Create, rename and remove collections, and import into them.
async fn collections_and_imports(facade: &BackendFacade, t: &mut Transcript) {
    t.step("list", facade.list_databases().await).unwrap();
    let invalid = t.step("unnamed", facade.create_database(write(" ", None)).await);
    assert_eq!(invalid.unwrap_err().kind, ErrorKind::UnprocessableEntity);
    let tournaments = t
        .step(
            "create",
            facade.create_database(write("Tournaments", None)).await,
        )
        .unwrap();
    let practice = t
        .step(
            "create another",
            facade.create_database(write("Practice", None)).await,
        )
        .unwrap();
    let stale = facade
        .rename_database(
            tournaments.id,
            write("Events", Some(tournaments.version + 1)),
        )
        .await;
    assert_eq!(
        t.step("rename stale", stale).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let tournaments = t
        .step(
            "rename",
            facade
                .rename_database(tournaments.id, write("Events", Some(tournaments.version)))
                .await,
        )
        .unwrap();
    let databases = facade.list_databases().await.unwrap();
    let unsorted = databases.iter().find(|d| d.is_default).unwrap();
    let renamed = facade
        .rename_database(unsorted.id, write("Inbox", Some(unsorted.version)))
        .await;
    assert_eq!(
        t.step("rename system", renamed).unwrap_err().kind,
        ErrorKind::Conflict
    );

    let mut first = None;
    for (n, source) in SOURCES.into_iter().enumerate() {
        // Alternate between the default collection and a named one.
        let target = (n % 2 == 1).then_some(tournaments.id);
        let imported = t
            .step(
                source,
                facade.import_match_path(&fixture(source), target).await,
            )
            .unwrap();
        assert!(!imported.duplicate, "{source}");
        first.get_or_insert(imported.r#match.id);
    }
    let again = t
        .step(
            "same bytes again",
            facade.import_match_path(&fixture(SOURCES[0]), None).await,
        )
        .unwrap();
    assert!(again.duplicate);
    t.step(
        "same bytes elsewhere",
        facade
            .import_match_path(&fixture(SOURCES[0]), Some(practice.id))
            .await,
    )
    .unwrap();
    for (name, target) in [
        ("into paused matches", PAUSED_MATCHES_DATABASE_ID),
        ("into engine duels", ENGINE_DUELS_DATABASE_ID),
        ("into a missing collection", Uuid::new_v4()),
    ] {
        let refused = facade
            .import_match_path(&fixture(SOURCES[2]), Some(target))
            .await;
        assert!(t.step(name, refused).is_err(), "{name}");
    }
    let missing = t.step(
        "a missing file",
        facade.import_match_path(&fixture("absent.xg"), None).await,
    );
    assert_eq!(missing.unwrap_err().kind, ErrorKind::NotFound);

    t.step("get", facade.get_match(first.unwrap()).await)
        .unwrap();
    let unknown = t.step("get unknown", facade.get_match(Uuid::new_v4()).await);
    assert_eq!(unknown.unwrap_err().kind, ErrorKind::NotFound);
    t.step("list with matches", facade.list_databases().await)
        .unwrap();

    let practice = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.id == practice.id)
        .unwrap();
    let kept = facade
        .delete_database(practice.id, practice.version, false)
        .await;
    assert_eq!(
        t.step("delete non-empty", kept).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let system = facade
        .delete_database(unsorted.id, unsorted.version, true)
        .await;
    assert_eq!(
        t.step("delete system", system).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let cleared = facade
        .empty_database(tournaments.id, tournaments.version)
        .await;
    assert_eq!(
        t.step("clear named", cleared).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let stale = facade
        .delete_database(practice.id, practice.version + 1, true)
        .await;
    assert_eq!(
        t.step("delete stale", stale).unwrap_err().kind,
        ErrorKind::Conflict
    );
    let empty = t
        .step(
            "create empty",
            facade.create_database(write("Empty", None)).await,
        )
        .unwrap();
    t.step(
        "delete empty",
        facade.delete_database(empty.id, empty.version, false).await,
    )
    .unwrap();
    let bots = facade
        .list_databases()
        .await
        .unwrap()
        .into_iter()
        .find(|d| d.name == "Bot Matches")
        .unwrap();
    t.step(
        "clear empty system",
        facade.empty_database(bots.id, bots.version).await,
    )
    .unwrap();
    t.step("list at the end", facade.list_databases().await)
        .unwrap();
}

#[tokio::test]
async fn collections_and_imports_on_a_library() {
    test_support::on_library(MISSING_GNUBG, |state| state, collections_and_imports).await;
}
/// A library deletes a collection together with its matches, and keeps one
/// that holds matches unless asked to delete them.
#[tokio::test]
async fn a_library_deletes_a_collection_with_its_matches() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let events = facade.create_database(write("Events", None)).await.unwrap();
    facade
        .import_match_path(&fixture(SOURCES[0]), Some(events.id))
        .await
        .unwrap();
    let refused = facade
        .delete_database(events.id, events.version, false)
        .await
        .unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Conflict);
    let kept = facade.list_databases().await.unwrap();
    assert_eq!(
        kept.iter().find(|d| d.id == events.id).unwrap().match_count,
        1
    );
    facade
        .delete_database(events.id, events.version, true)
        .await
        .unwrap();
    let left = facade.list_databases().await.unwrap();
    assert!(left.iter().all(|d| d.id != events.id));
    let matches: i64 = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(matches, 0);

    // The schema guards the built-in collections.
    let guarded = library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            assert!(
                tx.execute("DELETE FROM databases WHERE is_default", [])
                    .is_err()
            );
            assert!(
                tx.execute("UPDATE databases SET is_default = 0 WHERE is_default", [])
                    .is_err()
            );
            Ok(tx
                .execute(
                    "UPDATE databases SET description = 'kept' WHERE is_default",
                    [],
                )
                .map(drop)?)
        })
        .await;
    guarded.unwrap();
    library.close().await;
}

/// Two imports of the same file at once store it once.
#[tokio::test]
async fn concurrent_imports_of_one_file_store_it_once() {
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let path = fixture(SOURCES[1]);
    let (a, b) = tokio::join!(
        library.facade.import_match_path(&path, None),
        library.facade.import_match_path(&path, None)
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.r#match.id, b.r#match.id);
    assert!(a.duplicate != b.duplicate);
    let count: i64 = library
        .store()
        .read(|db| -> anyhow::Result<i64> {
            Ok(db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?)
        })
        .await
        .unwrap();
    assert_eq!(count, 1);
    library.close().await;
}

#[test]
fn player_platform_uses_place_and_tournament() {
    let cases: [(Option<&str>, Option<&str>); 14] = [
        (None, None),
        (Some("BackgammonGalaxy"), None),
        (Some("  backgammongalaxy.com  "), Some("Club night")),
        (Some("\tBackgammonGalaxy"), None),
        (None, Some("https://www.backgammongalaxy.com/")),
        (None, Some("https://www.BackgammonGalaxy.com/")),
        (None, Some("backgammongalaxy.com/")),
        (Some("OpenGammon"), None),
        (Some("Galaxy"), Some(" opengammon.com ")),
        (None, Some("https://opengammon.com/")),
        (Some("opengammon.com"), Some("backgammongalaxy.com")),
        (Some("Monte Carlo"), Some("World Championship")),
        (Some(""), Some("")),
        (Some("ÖPENGAMMON"), None),
    ];

    let expected = [
        "",
        "backgammongalaxy.com",
        "backgammongalaxy.com",
        "",
        "backgammongalaxy.com",
        "backgammongalaxy.com",
        "",
        "opengammon.com",
        "opengammon.com",
        "opengammon.com",
        "backgammongalaxy.com",
        "",
        "",
        "",
    ];
    for ((place, tournament), expected) in cases.into_iter().zip(expected) {
        assert_eq!(
            super::derived::player_platform(place, tournament),
            expected,
            "{place:?} {tournament:?}"
        );
    }
}

#[tokio::test]
async fn active_competitions_follow_phase_and_match_length() {
    let states = [
        json!({"phase": "playing", "match_length": 5}),
        json!({"phase": "playing", "match_length": 5, "play_mode": "competition"}),
        json!({"phase": "playing", "match_length": 5, "play_mode": "practice"}),
        json!({"phase": "match_over", "match_length": 5}),
        json!({"phase": "game_over", "match_length": 5}),
        json!({"phase": "game_over", "match_length": 0}),
        json!({"phase": "game_over", "match_length": "0"}),
        json!({"phase": "playing", "match_length": 0}),
        json!({"phase": "game_over"}),
        json!({"match_length": 0}),
        json!({"phase": "match_over", "play_mode": null}),
    ];
    let library = OnLibrary::open(MISSING_GNUBG, |state| state).await;

    let expected = [
        Some(true),
        Some(true),
        Some(false),
        Some(false),
        Some(true),
        Some(false),
        Some(false),
        Some(true),
        None,
        None,
        Some(false),
    ];
    for (state, expected) in states.into_iter().zip(expected) {
        let text = state.to_string();
        let found = library
            .store()
            .read(move |db| -> anyhow::Result<Option<bool>> {
                Ok(db.query_row(
                    &format!(
                        "SELECT {} FROM (SELECT ?1 AS state) live",
                        crate::play::ACTIVE_COMPETITION_SQLITE
                    ),
                    [text],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap();
        assert_eq!(found, expected, "{state}");
    }
    library.close().await;
}
