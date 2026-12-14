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
async fn directory_activity_falls_back_to_the_local_import_day() -> anyhow::Result<()> {
    use chrono::{Local, TimeZone, Utc};

    let dir = tempfile::tempdir()?;
    let library = super::Library::open(dir.path().join("players.sqlite3")).await?;
    let facade = player_facade(library.clone()).await?;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/game-results-match.sgf");
    facade.import_match_path(&path, None).await?;
    let id = facade.list_players(query(None)).await?.items[0].profile.id;
    let imported = Utc.with_ymd_and_hms(2026, 12, 13, 23, 30, 0).unwrap();
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "UPDATE matches SET played_on = NULL, created_at = ?1",
                [imported.timestamp_micros()],
            )?;
            Ok(())
        })
        .await?;
    let entries = facade.player_directory_entries(vec![id]).await?;
    assert_eq!(
        entries[0].last_active,
        Some(imported.with_timezone(&Local).date_naive().into())
    );
    library.close().await?;
    Ok(())
}

#[tokio::test]
async fn player_directory_uses_the_requested_page_size() -> anyhow::Result<()> {
    use crate::sqlite_store::codec::Id;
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
    let facade = player_facade(library).await?;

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

#[tokio::test]
async fn player_profile_details_survive_reopening_and_can_be_cleared() -> anyhow::Result<()> {
    use crate::{
        domain_error::ErrorKind,
        player_directory::{PlayerNameWrite, PlayerProfileWrite, country_for_code},
        sqlite_store::codec::Id,
    };

    let dir = tempfile::tempdir()?;
    let path = dir.path().join("players.sqlite3");
    let library = super::Library::open(path.clone()).await?;
    let id = Uuid::new_v4();
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO player_profiles (id, source_name) VALUES (?1, 'Anna Beispiel')",
                [Id(id)],
            )?;
            Ok(())
        })
        .await?;

    let facade = player_facade(library.clone()).await?;
    let mut profile = PlayerProfileWrite {
        name: PlayerNameWrite {
            first_name: String::new(),
            last_name: String::new(),
            version: 0,
        },
        country_code: Some(" deu ".into()),
        birth_year: Some(1985),
        profile_pr: Some(3.75),
        comment: "Club player\nTournament regular".into(),
        tags: vec![
            "  Club   player ".into(),
            "club player".into(),
            "Travel".into(),
        ],
    };
    assert!(facade.list_players(query(None)).await?.items.is_empty());
    let saved = facade.update_player_profile(id, profile.clone()).await?;
    let country = saved
        .profile
        .country_code
        .as_deref()
        .and_then(country_for_code)
        .unwrap();
    assert_eq!((country.alpha3, country.flag().as_str()), ("DEU", "🇩🇪"));
    assert_eq!(saved.profile_pr, Some(3.75));
    assert!(saved.ratings.is_empty());
    assert_eq!(saved.tags, ["club player", "travel"]);

    let stale = facade
        .update_player_profile(id, profile.clone())
        .await
        .unwrap_err();
    assert_eq!(stale.kind, ErrorKind::Conflict);
    drop(facade);
    library.close().await?;

    let library = super::Library::open_existing(path).await?;
    let facade = player_facade(library).await?;
    let fresh = facade.get_player_summary(id).await?;
    assert_eq!(fresh.profile.display_name, "Anna Beispiel");
    assert_eq!(fresh.profile.country_code.as_deref(), Some("DEU"));
    assert_eq!(fresh.birth_year, Some(1985));
    assert_eq!(fresh.profile_pr, Some(3.75));
    assert_eq!(fresh.comment, profile.comment);
    assert_eq!(fresh.tags, ["club player", "travel"]);
    assert_eq!(
        facade.list_players(query(None)).await?.items[0]
            .profile
            .country_code
            .as_deref(),
        Some("DEU"),
    );

    profile.name.version = fresh.profile.version;
    for invalid in [
        PlayerProfileWrite {
            country_code: Some("ZZZ".into()),
            ..profile.clone()
        },
        PlayerProfileWrite {
            birth_year: Some(9999),
            ..profile.clone()
        },
        PlayerProfileWrite {
            profile_pr: Some(f64::INFINITY),
            ..profile.clone()
        },
        PlayerProfileWrite {
            profile_pr: Some(-1.0),
            ..profile.clone()
        },
    ] {
        let error = facade.update_player_profile(id, invalid).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::UnprocessableEntity);
    }
    profile.name.first_name = "Anna".into();
    profile.name.last_name = "Beispiel".into();
    let renamed = facade.update_player(id, profile.name.clone()).await?;
    assert_eq!(renamed.profile.first_name, "Anna");
    assert_eq!(renamed.profile.country_code.as_deref(), Some("DEU"));
    assert_eq!(renamed.tags, fresh.tags);
    profile.name.version = renamed.profile.version;
    let cleared = facade
        .update_player_profile(
            id,
            PlayerProfileWrite {
                name: profile.name,
                country_code: None,
                birth_year: None,
                profile_pr: None,
                comment: String::new(),
                tags: Vec::new(),
            },
        )
        .await?;
    assert_eq!(cleared.profile.country_code, None);
    assert_eq!(cleared.birth_year, None);
    assert_eq!(cleared.profile_pr, None);
    assert!(cleared.comment.is_empty());
    assert!(cleared.tags.is_empty());
    Ok(())
}

#[tokio::test]
async fn merging_players_carries_over_missing_fields_and_tags() -> anyhow::Result<()> {
    use crate::{player_directory::PlayerMerge, sqlite_store::codec::Id};
    use rusqlite::params;

    let dir = tempfile::tempdir()?;
    let library = super::Library::open(dir.path().join("players.sqlite3")).await?;
    let target = Uuid::new_v4();
    let source = Uuid::new_v4();
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO player_profiles (id, source_name, country_code, tags)
                 VALUES (?1, 'Anna', 'DEU', '[\"club\"]')",
                [Id(target)],
            )?;
            tx.execute(
                "INSERT INTO player_profiles
                     (id, source_name, country_code, birth_year, profile_pr, comment, tags)
                 VALUES (?1, 'Anna B.', 'AUT', 1985, 3.75, 'Club player', '[\"club\",\"travel\"]')",
                params![Id(source)],
            )?;
            Ok(())
        })
        .await?;
    let facade = player_facade(library).await?;
    let merged = facade
        .merge_players(
            target,
            PlayerMerge {
                source_id: source,
                source_version: 0,
                version: 0,
            },
        )
        .await?;
    assert_eq!(merged.profile.country_code.as_deref(), Some("DEU"));
    assert_eq!(merged.birth_year, Some(1985));
    assert_eq!(merged.profile_pr, Some(3.75));
    assert_eq!(merged.comment, "Club player");
    assert_eq!(merged.tags, ["club", "travel"]);
    Ok(())
}

#[tokio::test]
async fn virtual_profile_member_list_keeps_aliases_with_their_players() -> anyhow::Result<()> {
    use crate::{domain_error::ErrorKind, sqlite_store::codec::Id};
    use rusqlite::params;

    let dir = tempfile::tempdir()?;
    let library = super::Library::open(dir.path().join("players.sqlite3")).await?;
    let alex = Uuid::new_v4();
    let sam = Uuid::new_v4();
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            for (id, name) in [(alex, "Alex Rivera"), (sam, "Sam Rivera")] {
                tx.execute(
                    "INSERT INTO player_profiles (id, source_name) VALUES (?1, ?2)",
                    params![Id(id), name],
                )?;
            }
            for (id, platform, name) in [
                (alex, "opengammon.com", "rivera24"),
                (alex, "backgammongalaxy.com", "rivera24"),
                (sam, "neondojo", "Sam"),
            ] {
                tx.execute(
                    "INSERT INTO player_aliases (id, profile_id, platform, name)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![Id(Uuid::new_v4()), Id(id), platform, name],
                )?;
            }
            Ok(())
        })
        .await?;
    let facade = player_facade(library).await?;
    let group = facade.create_virtual_profile("My profiles".into()).await?;
    let id = group.profile.id;
    assert!(facade.list_virtual_profile_members(id).await?.is_empty());

    let group = facade
        .add_virtual_member(id, sam, group.profile.version)
        .await?;
    facade
        .add_virtual_member(id, alex, group.profile.version)
        .await?;
    let members = facade.list_virtual_profile_members(id).await?;
    assert_eq!(
        members.iter().map(|member| member.id).collect::<Vec<_>>(),
        [alex, sam]
    );
    assert_eq!(members[0].display_name, "Alex Rivera");
    assert_eq!(members[0].aliases.len(), 2);
    assert_eq!(members[0].aliases[0].platform, "backgammongalaxy.com");
    assert_eq!(members[0].aliases[1].platform, "opengammon.com");
    assert!(
        members[0]
            .aliases
            .iter()
            .all(|alias| alias.name == "rivera24")
    );
    assert_eq!(members[1].aliases.len(), 1);
    assert_eq!(members[1].aliases[0].name, "Sam");
    assert_eq!(
        facade
            .list_virtual_profile_members(Uuid::new_v4())
            .await
            .unwrap_err()
            .kind,
        ErrorKind::NotFound
    );
    Ok(())
}

async fn player_facade(library: super::Library) -> anyhow::Result<BackendFacade> {
    Ok(BackendFacade::new(
        crate::api::AppState::on_library(
            library,
            crate::engine::Engine::new("/missing/gnubg".into()),
            crate::match_assessment::AssessmentProvider::unavailable(),
            None,
        )
        .await?,
    ))
}
