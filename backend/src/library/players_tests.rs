use super::actions_tests::timed;
use crate::{
    facade::BackendFacade,
    player_directory::{PlayerQuery, PlayerSort},
};
use uuid::Uuid;
fn query(q: Option<&str>) -> PlayerQuery {
    PlayerQuery {
        q: q.map(str::to_owned),
        ..Default::default()
    }
}

#[tokio::test]
async fn player_directory_uses_the_requested_page_size() -> anyhow::Result<()> {
    use crate::{api::AppState, sqlite_store::codec::Id};
    use rusqlite::params;

    let dir = tempfile::tempdir()?;
    let library = super::Library::open(dir.path().join("library.sqlite3")).await?;
    library
        .store()
        .write(|tx| -> anyhow::Result<()> {
            let mut insert = tx.prepare(
                "INSERT INTO player_profiles (id, source_name, first_name) VALUES (?1, ?2, ?2)",
            )?;
            for index in 1..=151 {
                insert.execute(params![
                    Id(Uuid::from_u128(index)),
                    format!("Player {index:03}")
                ])?;
            }
            Ok(())
        })
        .await?;
    let facade = BackendFacade::new(
        AppState::on_library(
            library,
            crate::engine::Engine::new("/missing/gnubg".into()),
            crate::match_assessment::AssessmentProvider::unavailable(),
            None,
        )
        .await?,
    );

    for limit in [None, Some(75), Some(100)] {
        let size = limit.unwrap_or(50);
        let first = facade
            .list_players(PlayerQuery {
                page: Some(1),
                limit,
                ..query(Some("Player"))
            })
            .await?;
        assert_eq!(first.total, Some(151));
        assert_eq!(first.items.len(), size as usize);
        assert_eq!(first.next_cursor, Some(Uuid::from_u128(size as u128)));

        let second = facade
            .list_players(PlayerQuery {
                page: Some(2),
                limit,
                ..query(Some("Player"))
            })
            .await?;
        let cursor = facade
            .list_players(PlayerQuery {
                after: first.next_cursor,
                limit,
                ..query(Some("Player"))
            })
            .await?;
        assert_eq!(second.total, Some(151));
        assert_eq!(cursor.total, None);
        let ids = |page: crate::player_directory::PlayerPage| {
            page.items
                .into_iter()
                .map(|hit| hit.profile.id)
                .collect::<Vec<_>>()
        };
        let expected = ((size + 1)..=(size * 2).min(151))
            .map(|index| Uuid::from_u128(index as u128))
            .collect::<Vec<_>>();
        assert_eq!(ids(second), expected);
        assert_eq!(ids(cursor), expected);
    }
    Ok(())
}

/// The read-only cases of [`players_timings_on_a_library_file`].
async fn measure_reads(facade: &BackendFacade, busiest: Uuid) {
    use PlayerSort::{Games, Matches};
    for (name, query) in [
        ("directory, first page", query(None)),
        (
            "directory by matches, first page",
            PlayerQuery {
                sort: Matches,
                ..query(None)
            },
        ),
        (
            "directory by games, page 2 with total",
            PlayerQuery {
                sort: Games,
                page: Some(2),
                ..query(None)
            },
        ),
        ("search names and aliases", query(Some("an"))),
    ] {
        let page = timed(name, facade.list_players(query)).await.unwrap();
        println!("    {} players, total {:?}", page.items.len(), page.total);
    }
    let details = timed(
        "details of the profile with the most matches",
        facade.get_player_summary(busiest),
    )
    .await
    .unwrap();
    println!(
        "    {} matches, {} rating points",
        details.profile.match_count,
        details.rating_history.len()
    );
    let list = timed("virtual profiles", facade.list_virtual_profiles())
        .await
        .unwrap();
    println!("    {} virtual profiles", list.items.len());
}

/// Times the player directory, a virtual profile and the player scope on a
/// clone of a real library
/// ([`library_clone`](super::actions_tests::library_clone)).
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::players_tests::players_timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn players_timings_on_a_library_file() {
    use crate::sqlite_store::codec::Id;
    let (_folder, library, facade) = super::actions_tests::library_clone().await;
    let (profiles, names) = library
        .store()
        .read(|db| -> anyhow::Result<_> {
            let profiles = db
                .prepare(
                    "SELECT a.profile_id FROM player_aliases a
                     JOIN match_players mp ON mp.alias_id = a.id
                     GROUP BY a.profile_id ORDER BY count(DISTINCT mp.match_id) DESC LIMIT 5",
                )?
                .query_map([], |row| row.get::<_, Id>(0).map(|id| id.0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let names = db
                .prepare(
                    "SELECT DISTINCT trim(name) FROM (SELECT white AS name FROM matches
                         UNION ALL SELECT black FROM matches) WHERE trim(name) <> ''",
                )?
                .query_map([], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for line in db
                .prepare(&format!(
                    "EXPLAIN QUERY PLAN SELECT p.id, {} FROM player_profiles p",
                    crate::player_directory::sqlite::GAME_COUNT
                ))?
                .query_map([], |row| row.get::<_, String>(3))?
            {
                println!("  plan: {}", line?);
            }
            Ok((profiles, names))
        })
        .await
        .unwrap();
    println!(
        "SQLite library ({} match names, busiest profiles {}):",
        names.len(),
        profiles.len()
    );
    measure_reads(&facade, profiles[0]).await;
    let created = facade
        .create_virtual_profile("Timing".into())
        .await
        .unwrap();
    let mut version = created.profile.version;
    for profile in &profiles {
        if let Ok(details) = facade
            .add_virtual_member(created.profile.id, *profile, version)
            .await
        {
            version = details.profile.version;
        }
    }
    let details = timed(
        "details of a virtual profile of the 5 busiest profiles",
        facade.get_virtual_profile(created.profile.id),
    )
    .await
    .unwrap();
    println!(
        "    {} members, {} matches, {} rating points",
        details.members.len(),
        details.profile.match_count,
        details.rating_history.len()
    );
    let store = library.store();
    let first = names[0].clone();
    timed(
        "names of a match name",
        store.read(move |db| -> anyhow::Result<_> {
            Ok(crate::player_scope::sqlite::names(db, &first)?)
        }),
    )
    .await
    .unwrap();
    let all = names.clone();
    timed(
        "player choices of every match name",
        store.read(move |db| -> anyhow::Result<_> {
            Ok(crate::player_scope::sqlite::choices(db, &all)?)
        }),
    )
    .await
    .unwrap();
    library.close().await.unwrap();
}
