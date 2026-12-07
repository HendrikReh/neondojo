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
