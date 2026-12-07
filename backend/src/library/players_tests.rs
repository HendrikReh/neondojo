//! The player directory, virtual profiles and the player scope on a library
//! transferred from PostgreSQL, compared with PostgreSQL: the answers of
//! every call and the rows they leave behind.
//!
//! The seed adds to the browse seed rated whole-match analyses: the latest
//! and an older one of one rating profile, another rating profile of the same
//! match, one without saved decisions, one of a running competition, and
//! analyses that cannot rate (incomplete, of an older source, without a
//! value). It adds profiles listed only by their own name, one sharing
//! another's display name, and enough of them for a second page.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres, timed},
    browse_tests::{SOURCES, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    facade::BackendFacade,
    match_analysis::{
        PERFORMANCE_RATING_METHOD, performance_rating_profile, performance_rating_value,
        rule_aware_rating_profile,
    },
    model::{
        MatchAnalysisSummary, PerformanceRatingSummary, PlayerAnalysisSummary,
        PlayerPerformanceRating,
    },
    player_directory::{
        PlayerAliasWrite, PlayerMerge, PlayerNameWrite, PlayerQuery, PlayerSort,
        PlayerSortDirection,
    },
    sqlite_store::Store,
};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

const GNUBG: &str = "WC2014.gnubg.sgf";

fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xc0 + n)
}

/// The result of a complete whole-match analysis of `games` games, rating
/// each side from its normalized loss, unforced checker plays and close cube
/// decisions.
fn rated_result(
    engine: &str,
    plies: i32,
    rule_aware: bool,
    games: i32,
    sides: [(f64, i32, i32); 2],
) -> String {
    let profile = if rule_aware {
        rule_aware_rating_profile(engine, plies)
    } else {
        performance_rating_profile(engine, plies)
    };
    let summary = MatchAnalysisSummary {
        engine: engine.into(),
        plies,
        total_games: games,
        completed_games: games,
        total_moves: 40,
        analyzed_moves: 40,
        players: std::array::from_fn(|player| PlayerAnalysisSummary {
            player: player as i32,
            ..Default::default()
        }),
        performance_rating: Some(PerformanceRatingSummary {
            method: PERFORMANCE_RATING_METHOD.into(),
            profile,
            games,
            players: std::array::from_fn(|player| {
                let (loss, checker, cube) = sides[player];
                PlayerPerformanceRating {
                    player: player as i32,
                    value: performance_rating_value(loss, i64::from(checker + cube)),
                    normalized_equity_loss: loss,
                    unforced_checker_moves: checker,
                    close_cube_decisions: cube,
                }
            }),
        }),
    };
    serde_json::to_string(&summary).unwrap()
}

/// A rated analysis to seed.
struct Rated {
    n: u128,
    file: &'static str,
    engine: &'static str,
    plies: i32,
    rule_aware: bool,
    created: &'static str,
    sides: [(f64, i32, i32); 2],
    /// Games the job has not completed.
    missing_games: i32,
    /// Revisions the match's source moved on since.
    stale: i32,
}

const RATED: [Rated; 8] = [
    // The latest analysis of its rating profile, with saved decisions.
    Rated {
        n: 1,
        file: GNUBG,
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-01 08:00:00+00",
        sides: [(2.5, 30, 4), (0.05, 28, 3)],
        missing_games: 0,
        stale: 0,
    },
    // An older one of the same profile: superseded.
    Rated {
        n: 2,
        file: GNUBG,
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-02-15 08:00:00+00",
        sides: [(9.0, 30, 4), (9.0, 28, 3)],
        missing_games: 0,
        stale: 0,
    },
    // Another rating profile of the same match, with saved decisions.
    Rated {
        n: 3,
        file: GNUBG,
        engine: "NeonGammon",
        plies: 3,
        rule_aware: true,
        created: "2026-02-20 08:00:00+00",
        sides: [(1.75, 31, 2), (3.125, 27, 5)],
        missing_games: 0,
        stale: 0,
    },
    // Without saved decisions: no checker and cube split.
    Rated {
        n: 4,
        file: "tutorial.bgf",
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-02 08:00:00+00",
        sides: [(4.0, 20, 2), (6.5, 22, 1)],
        missing_games: 0,
        stale: 0,
    },
    // Incomplete.
    Rated {
        n: 5,
        file: "analysis-game1.sgf",
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-03 08:00:00+00",
        sides: [(1.0, 10, 1), (1.0, 10, 1)],
        missing_games: 1,
        stale: 0,
    },
    // Of an older source.
    Rated {
        n: 6,
        file: "rollout-54.sgf",
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-04 08:00:00+00",
        sides: [(1.0, 10, 1), (1.0, 10, 1)],
        missing_games: 0,
        stale: 1,
    },
    // Of a running competition: its sides are not rated.
    Rated {
        n: 7,
        file: "WC2014.xg",
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-05 08:00:00+00",
        sides: [(3.0, 25, 2), (2.0, 24, 2)],
        missing_games: 0,
        stale: 0,
    },
    // A finished money game against the bot, one side without decisions.
    Rated {
        n: 8,
        file: "game-results-match.sgf",
        engine: "GNU Backgammon",
        plies: 2,
        rule_aware: false,
        created: "2026-03-06 08:00:00+00",
        sides: [(0.875, 12, 1), (0.0, 0, 0)],
        missing_games: 0,
        stale: 0,
    },
];

/// Rows the scenario reads or writes, found on PostgreSQL before the
/// transfer, which keeps their ids.
struct Targets {
    team: Uuid,
    /// The sides of `GNUBG`.
    gnubg: [Uuid; 2],
    /// Members of Team, by id.
    members: Vec<Uuid>,
    /// Profiles with matches in no virtual profile, by id.
    free: Vec<Uuid>,
    /// A profile listed only by its own name.
    named: Uuid,
    /// A profile whose display name another listed profile shares.
    twin: Uuid,
    /// A profile that played both sides of a rated match.
    alone: Uuid,
    /// Every match name, as the player choices start from them.
    match_names: Vec<String>,
}

async fn ids(pool: &PgPool, sql: &str) -> Vec<Uuid> {
    sqlx::query_scalar(sql)
        .fetch_all(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

async fn execute(pool: &PgPool, sql: &str) -> u64 {
    sqlx::query(sql)
        .execute(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
        .rows_affected()
}

/// Seed `rated` as an analysis of the match imported from `file`.
async fn insert_rated(pool: &PgPool, rated: &Rated, file: &str) {
    let games: i32 = sqlx::query_scalar(
        "SELECT count(*)::int FROM match_games g JOIN matches m ON m.id = g.match_uuid
         WHERE m.filename = $1",
    )
    .bind(file)
    .fetch_one(pool)
    .await
    .unwrap();
    let result = rated_result(
        rated.engine,
        rated.plies,
        rated.rule_aware,
        games,
        rated.sides,
    );
    let added = sqlx::query(
        "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 result, engine_config, engine_snapshot, created_at, source_revision)
             SELECT $1, m.id, 'match', $2, 'completed', $3, $3 - $4, $5::jsonb, 'p',
                 '{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}'::jsonb,
                 $6::timestamptz, m.source_revision + $7
             FROM matches m WHERE m.filename = $8",
    )
    .bind(job(rated.n))
    .bind(rated.plies)
    .bind(games)
    .bind(rated.missing_games)
    .bind(result)
    .bind(rated.created)
    .bind(rated.stale)
    .bind(file)
    .execute(pool)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(added, 1, "{file}");
}

/// What the players need beyond the browse seed.
async fn seed_players(pool: &PgPool) -> Targets {
    for rated in &RATED {
        insert_rated(pool, rated, rated.file).await;
    }
    // A match whose sides are one profile: its rating has two points of one
    // match and rating profile.
    let (alone, alone_file): (Uuid, String) = sqlx::query_as(
        "SELECT min(a.profile_id::text)::uuid, m.filename FROM matches m
         JOIN match_players mp ON mp.match_id = m.id JOIN player_aliases a ON a.id = mp.alias_id
         GROUP BY m.id, m.filename HAVING count(*) = 2 AND count(DISTINCT a.profile_id) = 1
         ORDER BY m.match_no LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    insert_rated(
        pool,
        &Rated {
            n: 9,
            file: "",
            engine: "GNU Backgammon",
            plies: 2,
            rule_aware: false,
            created: "2026-03-07 08:00:00+00",
            sides: [(1.5, 18, 2), (2.25, 17, 3)],
            missing_games: 0,
            stale: 0,
        },
        &alone_file,
    )
    .await;
    // Saved decisions of both rating profiles of `GNUBG`, with losses whose
    // sum depends on the order they are added in. One side's saved loss
    // exceeds its normalized loss.
    for n in [1, 3] {
        let added = execute(
            pool,
            &format!(
                "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player,
                     kind, equity_loss, data)
                 SELECT '{}', p.id, p.game_no, p.ordinal + 1, p.player,
                     CASE WHEN p.ordinal % 5 = 0 THEN 'cube' ELSE 'checker' END,
                     0.0137 + p.ordinal * 0.00071, '{{}}'
                 FROM positions p JOIN matches m ON m.id = p.match_uuid
                 WHERE m.filename = '{GNUBG}' AND p.ordinal < 60",
                job(n)
            ),
        )
        .await;
        assert!(added > 20);
    }
    // Profiles listed by their own name: enough for a second page, one with
    // an umlaut.
    execute(
        pool,
        "INSERT INTO player_profiles (id, source_name, first_name, last_name)
         SELECT gen_random_uuid(), 'synthetic ' || n, 'Synthetic', 'Player ' || lpad(n::text, 2, '0')
         FROM generate_series(1, 60) n",
    )
    .await;
    // A name with `%` and `_`, and a profile without aliases that will share
    // a display name with one that has them.
    execute(
        pool,
        "INSERT INTO player_profiles (id, source_name, first_name, last_name)
         VALUES (gen_random_uuid(), 'mueller', 'Synthetic', 'Müller'),
                (gen_random_uuid(), 'club', 'Synthetic', 'Club 50%_Night'),
                (gen_random_uuid(), 'gerda', 'Gerda', 'Gnu')",
    )
    .await;
    // Alice also played as White: two matches with fewer games than
    // Hendrik's one, so the match and game orders differ.
    assert_eq!(
        execute(
            pool,
            "UPDATE player_aliases SET profile_id = (SELECT profile_id FROM player_aliases
                 WHERE platform = '' AND name = 'Alice')
             WHERE platform = '' AND name = 'White'",
        )
        .await,
        1
    );
    // A match imported before the game catalog existed: Black has a match
    // and no games, so the ascending match and game orders end their first
    // page at different profiles.
    assert!(
        execute(
            pool,
            "DELETE FROM match_games WHERE match_uuid = (SELECT id FROM matches
                 WHERE filename = 'rollout-54.sgf')",
        )
        .await
            > 0
    );
    // One of the two profiles called Akiko Yazawa shows another name: the
    // match name stays the choice of both.
    assert_eq!(
        execute(
            pool,
            "UPDATE player_profiles SET first_name = 'Aaron' WHERE id = (SELECT a.profile_id
                 FROM player_aliases a JOIN match_players mp ON mp.alias_id = a.id
                 JOIN matches m ON m.id = mp.match_id
                 WHERE a.name = 'Akiko Yazawa' AND m.filename = 'WC2014.xg')",
        )
        .await,
        1
    );
    let gnubg: Vec<Uuid> = ids(
        pool,
        &format!(
            "SELECT a.profile_id FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
             JOIN matches m ON m.id = mp.match_id WHERE m.filename = '{GNUBG}' ORDER BY mp.side"
        ),
    )
    .await;
    // A profile sharing the display name of `GNUBG`'s White.
    execute(
        pool,
        &format!(
            "INSERT INTO player_profiles (id, source_name, first_name)
             SELECT gen_random_uuid(), 'twin', source_name FROM player_profiles WHERE id = '{}'",
            gnubg[0]
        ),
    )
    .await;
    let team = ids(
        pool,
        "SELECT id FROM virtual_player_profiles WHERE name = 'Team'",
    )
    .await[0];
    let members = ids(
        pool,
        &format!("SELECT profile_id FROM virtual_player_members WHERE virtual_id = '{team}' ORDER BY profile_id"),
    )
    .await;
    let free = ids(
        pool,
        "SELECT DISTINCT a.profile_id FROM player_aliases a JOIN match_players mp ON mp.alias_id = a.id
         WHERE NOT EXISTS (SELECT 1 FROM virtual_player_members v WHERE v.profile_id = a.profile_id)
         ORDER BY a.profile_id",
    )
    .await;
    assert!(members.len() >= 2, "Team has {} members", members.len());
    assert!(
        free.len() >= 3,
        "{} profiles without a virtual profile",
        free.len()
    );
    let match_names = sqlx::query_scalar(
        "SELECT DISTINCT btrim(name) FROM matches m
         CROSS JOIN LATERAL (VALUES (m.white), (m.black)) names(name)
         WHERE btrim(name) <> '' ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    Targets {
        team,
        gnubg: [gnubg[0], gnubg[1]],
        members,
        free,
        named: ids(
            pool,
            "SELECT id FROM player_profiles WHERE source_name = 'synthetic 7'",
        )
        .await[0],
        twin: ids(
            pool,
            "SELECT id FROM player_profiles WHERE source_name = 'twin'",
        )
        .await[0],
        alone,
        match_names,
    }
}

fn query(q: Option<&str>) -> PlayerQuery {
    PlayerQuery {
        q: q.map(str::to_owned),
        ..Default::default()
    }
}

/// Every page of `query` by cursor, as the transcript records it.
async fn walk(facade: &BackendFacade, t: &mut Transcript, name: &str, query: PlayerQuery) {
    let mut query = query;
    for page in 0..10 {
        assert!(page < 9, "the player cursor does not advance");
        let found = t
            .step(
                &format!("{name} {page}"),
                facade.list_players(query.clone()).await,
            )
            .unwrap();
        let Some(next) = found.next_cursor else {
            break;
        };
        query.after = Some(next);
    }
}

async fn version(facade: &BackendFacade, id: Uuid) -> i64 {
    facade
        .get_player_summary(id)
        .await
        .map_or(-1, |details| details.profile.version)
}

async fn virtual_version(facade: &BackendFacade, id: Uuid) -> i64 {
    facade
        .get_virtual_profile(id)
        .await
        .map_or(-1, |details| details.profile.version)
}

async fn players(facade: &BackendFacade, t: &mut Transcript, ids: &Targets) {
    use PlayerSort::{Games, Matches, Name};
    use PlayerSortDirection::{Asc, Desc};
    let unknown = Uuid::from_u128(0xdead);

    // The directory: every sort, both directions, cursors, pages, searches.
    walk(facade, t, "directory", query(None)).await;
    for (sort, direction) in [
        (Name, None),
        (Name, Some(Desc)),
        (Matches, None),
        (Matches, Some(Asc)),
        (Games, None),
        (Games, Some(Asc)),
    ] {
        for page in [1, 2, 3] {
            let query = PlayerQuery {
                sort,
                direction,
                page: Some(page),
                ..query(None)
            };
            t.step(
                &format!("{sort:?} {direction:?} page {page}"),
                facade.list_players(query).await,
            )
            .ok();
        }
    }
    for (name, query) in [
        ("search display name", query(Some("SYNTHETIC player 1"))),
        ("search umlaut", query(Some("MÜLL"))),
        // Unescaped, `%` would match "Akiko Yazawa" and `_` "Douglas";
        // without an escape character, neither would match "50%_".
        ("search percent", query(Some("a%z"))),
        ("search underscore", query(Some("G_"))),
        ("search a literal percent", query(Some("50%"))),
        ("search a literal underscore", query(Some("%_n"))),
        ("search spaces", query(Some("   "))),
        ("search too long", query(Some(&"x".repeat(241)))),
        (
            "exclude a profile",
            PlayerQuery {
                exclude_id: Some(ids.named),
                ..query(Some("synthetic player 0"))
            },
        ),
        (
            "cursor with another sort",
            PlayerQuery {
                sort: Matches,
                after: Some(ids.named),
                ..query(None)
            },
        ),
        (
            "cursor descending",
            PlayerQuery {
                direction: Some(Desc),
                after: Some(ids.named),
                ..query(None)
            },
        ),
        (
            "cursor and page",
            PlayerQuery {
                page: Some(1),
                after: Some(ids.named),
                ..query(None)
            },
        ),
        (
            "page zero",
            PlayerQuery {
                page: Some(0),
                ..query(None)
            },
        ),
        (
            "cursor of a missing profile",
            PlayerQuery {
                after: Some(unknown),
                ..query(None)
            },
        ),
    ] {
        t.step(name, facade.list_players(query).await).ok();
    }

    // Details: rated sides, the twin, a named profile, a missing one.
    for (name, id) in [
        ("White of the rated match", ids.gnubg[0]),
        ("Black of the rated match", ids.gnubg[1]),
        ("twin", ids.twin),
        ("named", ids.named),
        ("both sides of one match", ids.alone),
        ("missing", unknown),
    ] {
        t.step(name, facade.get_player_summary(id).await).ok();
    }
    for (n, id) in ids.members.iter().chain(&ids.free).enumerate() {
        t.step(
            &format!("profile {n}"),
            facade.get_player_summary(*id).await,
        )
        .ok();
    }

    // Aliases: added, refused, taken, stale. The twin gains two platforms.
    let alias = |platform: &str, name: &str, version| PlayerAliasWrite {
        platform: platform.into(),
        name: name.into(),
        version,
    };
    let current = version(facade, ids.twin).await;
    for (step, id, body) in [
        (
            "alias",
            ids.twin,
            alias("opengammon.com", "Twin Online", current),
        ),
        (
            "alias on a second platform",
            ids.twin,
            alias("backgammongalaxy.com", "Twin", current + 1),
        ),
        (
            "alias taken",
            ids.named,
            alias(
                "opengammon.com",
                "Twin Online",
                version(facade, ids.named).await,
            ),
        ),
        ("alias stale", ids.twin, alias("", "Twin Offline", current)),
        (
            "alias umlaut",
            ids.twin,
            alias("", "ÜBERZWILLING", current + 2),
        ),
        (
            "alias platform",
            ids.twin,
            alias("example.com", "Twin", current + 3),
        ),
        ("alias empty", ids.twin, alias("", "  ", current + 3)),
    ] {
        t.step(step, facade.add_player_alias(id, body).await).ok();
    }
    // The twin now shows its platforms next to the profile it resembles.
    let shared = facade
        .get_player_summary(ids.twin)
        .await
        .map(|details| details.profile.display_name)
        .unwrap_or_default();
    t.step(
        "twins listed",
        facade.list_players(query(Some(&shared))).await,
    )
    .ok();
    // Two aliases match: the first by name is shown. An uppercase umlaut
    // matches only after folding.
    for (step, q) in [
        ("search two aliases", "twin"),
        ("search an umlaut alias", "überzw"),
    ] {
        t.step(step, facade.list_players(query(Some(q))).await).ok();
    }

    // Names: an edit makes the match name an alias hit, refusals.
    let white = ids.gnubg[0];
    let current = version(facade, white).await;
    let name = |first: &str, last: &str, version| PlayerNameWrite {
        first_name: first.into(),
        last_name: last.into(),
        version,
    };
    for (step, id, body) in [
        ("rename", white, name("  Gerda ", "Gnu", current)),
        ("rename stale", white, name("Late", "", current)),
        ("rename missing", unknown, name("Nobody", "", 0)),
        ("rename control", white, name("bell\u{7}", "", current + 1)),
        (
            "rename too long",
            white,
            name(&"x".repeat(121), "", current + 1),
        ),
    ] {
        t.step(step, facade.update_player(id, body).await).ok();
    }
    let alias_hit = facade
        .get_player_summary(white)
        .await
        .ok()
        .and_then(|details| details.aliases.first().map(|alias| alias.name.clone()))
        .unwrap_or_default();
    t.step(
        "search the old name",
        facade.list_players(query(Some(&alias_hit))).await,
    )
    .ok();

    // Virtual profiles: create, refusals, members.
    let long = "x".repeat(121);
    let created = t
        .step(
            "create Duo",
            facade.create_virtual_profile(" Duo ".into()).await,
        )
        .ok();
    let duo = created.map_or(unknown, |details| details.profile.id);
    for (step, name) in [
        ("create taken", "TEAM"),
        ("create empty", "   "),
        ("create too long", long.as_str()),
    ] {
        t.step(step, facade.create_virtual_profile(name.into()).await)
            .ok();
    }
    let trio = t
        .step(
            "create Trio",
            facade.create_virtual_profile("Trio".into()).await,
        )
        .ok()
        .map_or(unknown, |details| details.profile.id);
    let v = virtual_version(facade, duo).await;
    let members = [
        ("add a free profile", duo, ids.free[1], v),
        ("add it again", duo, ids.free[1], v + 1),
        ("add a Team member", duo, ids.members[0], v + 1),
        ("add a missing profile", duo, unknown, v + 1),
        ("add stale", duo, ids.free[2], v),
        ("add to a missing profile", unknown, ids.free[2], 0),
        ("add another", duo, ids.free[2], v + 1),
    ];
    for (step, id, profile, version) in members {
        t.step(step, facade.add_virtual_member(id, profile, version).await)
            .ok();
    }
    let v = virtual_version(facade, duo).await;
    for (step, id, profile, version) in [
        ("remove one that is not a member", duo, ids.free[0], v),
        ("remove", duo, ids.free[2], v),
        ("remove stale", duo, ids.free[1], v),
    ] {
        t.step(
            step,
            facade.remove_virtual_member(id, profile, version).await,
        )
        .ok();
    }
    let v = virtual_version(facade, trio).await;
    for (step, id, name, version) in [
        ("rename Trio", trio, "Trio Club", v),
        ("rename stale", trio, "Late", v),
        ("rename to a taken name", trio, "duo", v + 1),
        ("rename missing", unknown, "Nobody", 0),
        ("rename empty", trio, " ", v + 1),
    ] {
        t.step(
            step,
            facade
                .update_virtual_profile(id, name.into(), version)
                .await,
        )
        .ok();
    }

    // Me: none, a missing profile, chosen, switched, cleared, chosen again.
    t.step("me", facade.get_my_player_profile().await).ok();
    for (step, id) in [
        ("choose a missing profile", Some(unknown)),
        ("choose Team", Some(ids.team)),
        ("choose Team again", Some(ids.team)),
        ("choose Duo", Some(duo)),
        ("choose none", None),
        ("choose Team at last", Some(ids.team)),
    ] {
        t.step(step, facade.set_my_player_profile(id).await).ok();
    }
    t.step("me at last", facade.get_my_player_profile().await)
        .ok();

    // Merges: the destination inherits the source's virtual profile, or
    // keeps its own.
    let merge = async |source: Uuid, target: Uuid, stale: bool| {
        let body = PlayerMerge {
            source_id: source,
            source_version: version(facade, source).await - i64::from(stale),
            version: version(facade, target).await,
        };
        facade.merge_players(target, body).await
    };
    t.step(
        "merge into itself",
        merge(ids.free[0], ids.free[0], false).await,
    )
    .ok();
    t.step(
        "merge stale",
        merge(ids.members[0], ids.free[0], true).await,
    )
    .ok();
    t.step(
        "merge a Team member into a free profile",
        merge(ids.members[0], ids.free[0], false).await,
    )
    .ok();
    t.step(
        "merge a Team member into a Duo member",
        merge(ids.members[1], ids.free[1], false).await,
    )
    .ok();
    t.step(
        "merged-away profile",
        facade.get_player_summary(ids.members[0]).await,
    )
    .ok();
    t.step(
        "merge a missing profile",
        merge(unknown, ids.free[0], false).await,
    )
    .ok();

    // Virtual profiles after the merges, then a deletion.
    t.step("virtual profiles", facade.list_virtual_profiles().await)
        .ok();
    for (step, id) in [
        ("Team", ids.team),
        ("Duo", duo),
        ("Trio", trio),
        ("missing", unknown),
    ] {
        t.step(step, facade.get_virtual_profile(id).await).ok();
    }
    let v = virtual_version(facade, ids.team).await;
    t.step(
        "delete stale",
        facade.delete_virtual_profile(ids.team, v - 1).await,
    )
    .ok();
    t.step(
        "delete missing",
        facade.delete_virtual_profile(unknown, 0).await,
    )
    .ok();
    t.step(
        "delete Team",
        facade.delete_virtual_profile(ids.team, v).await,
    )
    .ok();
    t.step(
        "me after the deletion",
        facade.get_my_player_profile().await,
    )
    .ok();
    t.step(
        "virtual profiles at last",
        facade.list_virtual_profiles().await,
    )
    .ok();
    walk(facade, t, "directory at last", query(None)).await;
}

/// The names [`player_scope`](crate::player_scope) resolves, by store.
enum Scope<'a> {
    Postgres(&'a PgPool),
    Library(&'a Store),
}

impl Scope<'_> {
    async fn names(&self, player: &str) -> Vec<String> {
        match self {
            Scope::Postgres(pool) => crate::player_scope::names(pool, player).await.unwrap(),
            Scope::Library(store) => {
                let player = player.to_owned();
                store
                    .read(move |db| -> anyhow::Result<_> {
                        Ok(crate::player_scope::sqlite::names(db, &player)?)
                    })
                    .await
                    .unwrap()
            }
        }
    }

    async fn display_names(&self, names: Vec<String>) -> Vec<String> {
        let mut shown = match self {
            Scope::Postgres(pool) => crate::player_scope::display_names(pool, names)
                .await
                .unwrap(),
            Scope::Library(store) => store
                .read(move |db| -> anyhow::Result<_> {
                    Ok(crate::player_scope::sqlite::display_names(db, &names)?)
                })
                .await
                .unwrap(),
        };
        shown.sort();
        shown
    }

    async fn choices(&self, names: Vec<String>) -> Vec<String> {
        let mut shown = match self {
            Scope::Postgres(pool) => crate::player_scope::choices(pool, names).await.unwrap(),
            Scope::Library(store) => store
                .read(move |db| -> anyhow::Result<_> {
                    Ok(crate::player_scope::sqlite::choices(db, &names)?)
                })
                .await
                .unwrap(),
        };
        shown.sort();
        shown
    }

    async fn my_choice(&self, configured: Option<String>) -> Option<String> {
        match self {
            Scope::Postgres(pool) => crate::player_scope::my_choice(pool, configured)
                .await
                .unwrap(),
            Scope::Library(store) => store
                .read(move |db| -> anyhow::Result<_> {
                    Ok(crate::player_scope::sqlite::my_choice(db, configured)?)
                })
                .await
                .unwrap(),
        }
    }
}

/// The player scope's answers for every match name, display name and
/// virtual profile, and for names that match nothing or several profiles.
async fn scope(scope: &Scope<'_>, t: &mut Transcript, label: &str, ids: &Targets) {
    let mut asked: Vec<String> = ids.match_names.clone();
    asked.extend(
        [
            "Team",
            "duo",
            " TRIO CLUB ",
            "Gerda Gnu",
            "Synthetic Müller",
            "nobody",
            "Twin Online",
        ]
        .map(str::to_owned),
    );
    for player in &asked {
        let names = scope.names(player).await;
        t.step::<Vec<String>>(&format!("{label}: names of {player:?}"), Ok(names))
            .unwrap();
    }
    let mut all = ids.match_names.clone();
    all.push("Unknown Player".into());
    let shown = scope.display_names(all.clone()).await;
    t.step::<Vec<String>>(&format!("{label}: display names"), Ok(shown))
        .unwrap();
    let choices = scope.choices(all).await;
    t.step::<Vec<String>>(&format!("{label}: choices"), Ok(choices))
        .unwrap();
    for configured in [
        None,
        Some(ids.match_names[0].clone()),
        Some("Unknown".into()),
    ] {
        let choice = scope.my_choice(configured.clone()).await;
        t.step::<Option<String>>(
            &format!("{label}: my choice for {configured:?}"),
            Ok(choice),
        )
        .unwrap();
    }
}

/// The rows the scenario writes, the same on both stores: ids the transfer
/// kept, new rows by name.
const TABLES: [(&str, &str, &str); 3] = [
    (
        "player profiles",
        "SELECT json_build_array(p.id::text, p.source_name, p.first_name, p.last_name, p.version,
             (SELECT coalesce(json_agg(json_build_array(a.platform, a.name)
                 ORDER BY a.platform, a.name), '[]') FROM player_aliases a WHERE a.profile_id = p.id),
             (SELECT vp.name FROM virtual_player_members v
                 JOIN virtual_player_profiles vp ON vp.id = v.virtual_id WHERE v.profile_id = p.id))::text
         FROM player_profiles p ORDER BY p.id",
        "SELECT json_array(nd_uuid(p.id), p.source_name, p.first_name, p.last_name, p.version,
             (SELECT json_group_array(json_array(a.platform, a.name) ORDER BY a.platform, a.name)
                 FROM player_aliases a WHERE a.profile_id = p.id),
             (SELECT vp.name FROM virtual_player_members v
                 JOIN virtual_player_profiles vp ON vp.id = v.virtual_id WHERE v.profile_id = p.id))
         FROM player_profiles p ORDER BY p.id",
    ),
    (
        "virtual profiles",
        "SELECT json_build_array(vp.name, vp.is_me, vp.version,
             (SELECT count(*) FROM virtual_player_members v WHERE v.virtual_id = vp.id))::text
         FROM virtual_player_profiles vp ORDER BY vp.name",
        "SELECT json_array(vp.name, json(iif(vp.is_me, 'true', 'false')), vp.version,
             (SELECT count(*) FROM virtual_player_members v WHERE v.virtual_id = vp.id))
         FROM virtual_player_profiles vp ORDER BY vp.name",
    ),
    (
        "match sides",
        "SELECT json_build_array(m.match_no, mp.side, a.platform, a.name, a.profile_id::text)::text
         FROM match_players mp JOIN matches m ON m.id = mp.match_id
         JOIN player_aliases a ON a.id = mp.alias_id ORDER BY m.match_no, mp.side",
        "SELECT json_array(m.match_no, mp.side, a.platform, a.name, nd_uuid(a.profile_id))
         FROM match_players mp JOIN matches m ON m.id = mp.match_id
         JOIN player_aliases a ON a.id = mp.alias_id ORDER BY m.match_no, mp.side",
    ),
];

/// Every value under `key` anywhere in `value`.
fn values<'a>(value: &'a Value, key: &str, found: &mut Vec<&'a Value>) {
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                if name == key {
                    found.push(field);
                }
                values(field, key, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| values(item, key, found)),
        _ => {}
    }
}

/// The scenario reached the cases it is meant to compare.
fn covered(steps: &[Value]) {
    let all = Value::Array(steps.to_vec());
    let mut found = Vec::new();
    let mut of = |key: &str| {
        found.clear();
        values(&all, key, &mut found);
        found.clone()
    };
    assert!(of("matching_alias").iter().any(|alias| alias.is_object()));
    assert!(
        of("name_platforms")
            .iter()
            .any(|platforms| platforms.as_array().is_some_and(|list| list.len() > 1)),
        "a shared name lists several platforms"
    );
    assert!(of("checker_value").iter().any(|value| value.is_number()));
    assert!(of("checker_value").iter().any(|value| value.is_null()));
    assert!(
        of("rating_history").iter().any(|points| {
            let points = points.as_array().unwrap();
            points.windows(2).any(|pair| {
                pair[0]["match_id"] == pair[1]["match_id"]
                    && pair[0]["profile"] == pair[1]["profile"]
            })
        }),
        "a profile is rated for both sides of one match"
    );
    assert!(of("next_cursor").iter().any(|cursor| cursor.is_string()));
    assert!(of("total").iter().any(|total| total.as_i64() > Some(50)));
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn players_match_postgres(pool: PgPool) {
    assert_eq!(SOURCES.len(), 8);
    seed(&pool).await;
    let ids = seed_players(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scope(
        &Scope::Postgres(&pool),
        &mut expected,
        "before",
        &ids,
    ))
    .await;
    Box::pin(players(&postgres, &mut expected, &ids)).await;
    Box::pin(scope(&Scope::Postgres(&pool), &mut expected, "after", &ids)).await;
    for (name, sql, _) in TABLES {
        let rows = rows_on_postgres(&pool, sql).await;
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(scope(
        &Scope::Library(library.store()),
        &mut found,
        "before",
        &ids,
    ))
    .await;
    Box::pin(players(&library.facade, &mut found, &ids)).await;
    Box::pin(scope(
        &Scope::Library(library.store()),
        &mut found,
        "after",
        &ids,
    ))
    .await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        assert!(!rows.is_empty(), "{name} holds no rows");
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    library.close().await;
    covered(found.steps());
    parity::require_same(&found, &expected);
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
/// ([`library_clone`](super::actions_tests::library_clone)). With
/// `NEONDOJO_POSTGRES`, the database the file was transferred from, it also
/// times the read-only cases there; that database is only read. Opt-in:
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
    if let Ok(url) = std::env::var("NEONDOJO_POSTGRES") {
        let pool = PgPool::connect(&url).await.unwrap();
        let postgres = BackendFacade::new(crate::api::AppState::new(
            pool.clone(),
            crate::engine::Engine::new(MISSING_GNUBG.into()),
        ));
        println!("PostgreSQL:");
        measure_reads(&postgres, profiles[0]).await;
        timed(
            "names of a match name",
            crate::player_scope::names(&pool, &names[0]),
        )
        .await
        .unwrap();
        timed(
            "player choices of every match name",
            crate::player_scope::choices(&pool, names),
        )
        .await
        .unwrap();
    }
}
