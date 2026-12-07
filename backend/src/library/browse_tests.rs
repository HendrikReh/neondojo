//! Library browse, match metadata and analysis status on a library
//! transferred from PostgreSQL, compared with PostgreSQL.
//!
//! The seed covers what the browse reads besides the match itself: whole-match,
//! game and position analyses in every state, a stored analysis choice, play
//! sessions, match and position notes, player profiles and edited metadata.

use super::parity::{self, MISSING_GNUBG, Transcript};
use crate::{
    api::AppState,
    databases::{DatabaseWrite, LibraryPage, LibraryQuery, MetadataWrite},
    engine::Engine,
    facade::BackendFacade,
};
use chrono::NaiveDate;
use serde_json::json;
use sqlx::PgPool;
use std::path::PathBuf;
use uuid::Uuid;

pub(super) const SOURCES: [&str; 8] = [
    "WC2014.xg",
    "xg-rollout.xg",
    "tutorial.bgf",
    "analysis-game1.sgf",
    "game-results-match.sgf",
    "rollout-54.sgf",
    "WC2014.gnubg.sgf",
    "hedgehog-cdf-analyzed.ogxm",
];

const VIRTUAL_PLAYER: Uuid = Uuid::from_u128(0xb1);

pub(super) fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

pub(super) fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xa0 + n)
}

/// The rated result of a whole-match analysis of `games` games.
fn rated_result(engine: &str, plies: i32, profile: &str, white: f64, black: f64) -> String {
    format!(
        "jsonb_build_object('engine', '{engine}', 'plies', {plies}, 'total_games', g.n,
             'completed_games', g.n, 'analyzed_moves', 40, 'total_moves', 40,
             'players', jsonb_build_array(jsonb_build_object('unavailable', 0),
                 jsonb_build_object('unavailable', 0)),
             'performance_rating', jsonb_build_object('method', 'gnubg_emg_500_v1',
                 'games', g.n, 'profile', '{profile}',
                 'players', jsonb_build_array(jsonb_build_object('player', 0, 'value', {white}),
                     jsonb_build_object('player', 1, 'value', {black}))))"
    )
}

/// What the scenario needs to know about the seeded database.
pub(super) struct Seeded {
    pub(super) events: Uuid,
    pub(super) matches: Vec<Uuid>,
    profile: Uuid,
    position_id: String,
}

/// Import every source into two collections, then add what users and jobs
/// add later.
pub(super) async fn seed(pool: &PgPool) -> Seeded {
    let facade = BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new(MISSING_GNUBG.into()),
    ));
    let events = facade
        .create_database(DatabaseWrite {
            name: "Events".into(),
            description: String::new(),
            version: None,
        })
        .await
        .unwrap();
    for (n, source) in SOURCES.iter().enumerate() {
        let target = (n % 2 == 0).then_some(events.id);
        facade
            .import_match_path(&fixture(source), target)
            .await
            .unwrap();
    }
    let by_name = |name: &str| format!("(SELECT id FROM matches WHERE filename = '{name}')");
    let games = |name: &str| {
        format!(
            "FROM matches m CROSS JOIN LATERAL (SELECT count(*)::int AS n FROM match_games
                 WHERE match_uuid = m.id) g WHERE m.filename = '{name}'"
        )
    };
    let statements = [
        // Metadata, with values that sort and filter differently.
        "UPDATE matches SET played_on = '2014-08-03', tournament = 'Monte Carlo', round = 'Final',
             place = 'Monte Carlo', result_state = 'completed', white_score = 11, black_score = 7,
             display_name = 'World Final' WHERE filename = 'WC2014.xg'"
            .to_owned(),
        "UPDATE matches SET played_on = '2019-05-01', tournament = 'Club Night',
             result_state = 'completed', white_score = 3, black_score = 5
         WHERE filename = 'tutorial.bgf'"
            .to_owned(),
        "UPDATE matches SET played_on = '2019-05-01', tournament = 'club night',
             result_state = 'ongoing' WHERE filename = 'analysis-game1.sgf'"
            .to_owned(),
        "UPDATE matches SET result_state = 'completed', white_score = 5, black_score = 5
         WHERE filename = 'rollout-54.sgf'"
            .to_owned(),
        "UPDATE matches SET created_at = timestamptz '2026-01-01 10:00:00.5+00'
             + match_no * interval '1 day 1.000123 second'"
            .to_owned(),
        // Match and position notes.
        format!(
            "INSERT INTO annotations (id, match_uuid, tags, comment, version)
             VALUES (gen_random_uuid(), {}, ARRAY['blunder', 'rückspiel'], 'Zu früh gedoppelt', 1),
                    (gen_random_uuid(), {}, ARRAY['opening'], '', 1),
                    (gen_random_uuid(), {}, ARRAY[]::text[], 'Great 50% back game_', 1)",
            by_name("WC2014.xg"),
            by_name("tutorial.bgf"),
            by_name("rollout-54.sgf"),
        ),
        format!(
            "INSERT INTO annotations (id, position_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['blunder'], 'Position note', 1 FROM positions
             WHERE match_uuid = {} ORDER BY ordinal LIMIT 1",
            by_name("analysis-game1.sgf")
        ),
        // A rated GNU Backgammon whole-match analysis.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 result, engine_config, engine_snapshot, created_at)
             SELECT '{}', m.id, 'match', 2, 'completed', g.n, g.n, {}, 'a1',
                 '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-01 08:00:00+00' {}",
            job(1),
            rated_result(
                "GNU Backgammon",
                2,
                "GNU Backgammon; 2-ply cubeful deterministic",
                4.25,
                7.5
            ),
            games("WC2014.gnubg.sgf")
        ),
        // A rated NeonGammon analysis under source cube rules, chosen explicitly.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 result, engine_config, engine_snapshot, created_at)
             SELECT '{}', m.id, 'match', 3, 'completed', g.n, g.n, {}, 'a2',
                 '{{\"engine_id\":\"neongammon\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-01 09:00:00+00' {}",
            job(2),
            rated_result(
                "NeonGammon",
                3,
                "NeonGammon; 3-ply source cube rules deterministic",
                9.0,
                2.125
            ),
            games("tutorial.bgf")
        ),
        // A game analysis and a queued whole-match job.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 game_no, engine_config, engine_snapshot, created_at)
             VALUES ('{}', {m}, 'match', 2, 'completed', 1, 1, 1, 'a3',
                     '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                     timestamptz '2026-02-02 08:00:00+00'),
                    ('{}', {m}, 'match', 2, 'queued', 3, 0, NULL, 'a4',
                     '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                     timestamptz '2026-02-02 09:00:00+00')",
            job(3),
            job(4),
            m = by_name("game-results-match.sgf"),
        ),
        // A failed and a running whole-match job.
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 engine_config, engine_snapshot, created_at)
             VALUES ('{}', {m}, 'match', 1, 'failed', 1, 0, 'a6',
                     '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                     timestamptz '2026-02-03 08:00:00+00'),
                    ('{}', {m}, 'match', 2, 'running', 1, 0, 'a7',
                     '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                     timestamptz '2026-02-03 09:00:00+00')",
            job(6),
            job(7),
            m = by_name("hedgehog-cdf-analyzed.ogxm"),
        ),
        // A position analysis.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, result, engine_config, engine_snapshot, created_at)
             SELECT '{}', id, 'analysis', 1, 'completed',
                 '{{\"candidates\": [{{\"move\": \"8/5 6/5\"}}]}}', 'a5',
                 '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-04 08:00:00+00'
             FROM positions WHERE match_uuid = {} ORDER BY ordinal LIMIT 1",
            job(5),
            by_name("rollout-54.sgf"),
        ),
        format!(
            "INSERT INTO match_analysis_games (job_id, game_no, summary)
             SELECT j.id, g.game_no, '{{\"completed_games\": 1, \"total_games\": 1}}'
             FROM jobs j JOIN match_games g ON g.match_uuid = j.match_uuid
             WHERE j.id IN ('{}', '{}', '{}', '{}') AND (j.game_no IS NULL OR g.game_no = j.game_no)",
            job(1),
            job(2),
            job(3),
            job(6),
        ),
        format!(
            "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
                 equity_loss, data)
             SELECT j.id, p.id, p.game_no, p.ordinal + 1, p.player,
                 CASE WHEN p.ordinal % 3 = 0 THEN 'cube' ELSE 'checker' END, 0.01, '{{}}'
             FROM jobs j JOIN positions p ON p.match_uuid = j.match_uuid
             WHERE j.id IN ('{}', '{}', '{}') AND p.ordinal < 8
                 AND (j.game_no IS NULL OR p.game_no = j.game_no)",
            job(1),
            job(2),
            job(3),
        ),
        // A current choice and one naming an analysis of another match.
        format!(
            "INSERT INTO analysis_selections (match_id, source_revision, analysis_id)
             SELECT id, source_revision, 'job:{}' FROM matches WHERE filename = 'tutorial.bgf'
             UNION ALL
             SELECT id, source_revision, 'job:{}' FROM matches WHERE filename = 'xg-rollout.xg'",
            job(2),
            job(1),
        ),
        // A running competition, a reviewed one, a paused training game and
        // a finished money game.
        format!(
            "INSERT INTO play_sessions (id, state, gnubg_path, sgf, native_id, library_match_id,
                 paused_from_database_id)
             VALUES (gen_random_uuid(), '{{\"phase\": \"playing\", \"match_length\": 7}}', '', '', '',
                     {}, NULL),
                    (gen_random_uuid(),
                     '{{\"phase\": \"match_over\", \"match_length\": 5, \"review\": {{}}}}', '', '', '',
                     {}, NULL),
                    (gen_random_uuid(),
                     '{{\"phase\": \"playing\", \"match_length\": 0, \"play_mode\": \"training\"}}',
                     '', '', '', {}, (SELECT id FROM databases WHERE is_default)),
                    (gen_random_uuid(), '{{\"phase\": \"game_over\", \"match_length\": 0}}', '', '', '',
                     {}, NULL)",
            by_name("WC2014.xg"),
            by_name("tutorial.bgf"),
            by_name("rollout-54.sgf"),
            by_name("game-results-match.sgf"),
        ),
        // Two of them were competitions against the bot: one still running,
        // one a finished money game.
        "UPDATE matches SET play_mode = 'competition', play_human_side = 0
         WHERE filename IN ('WC2014.xg', 'game-results-match.sgf')"
            .to_owned(),
        // A decision whose first imported row has no values: the primary row
        // is the later one with values.
        format!(
            "UPDATE imported_analyses SET source_ordinal = (SELECT max(source_ordinal) + 1
                 FROM imported_analyses WHERE match_uuid = {m})
             WHERE id = (SELECT id FROM imported_analyses WHERE match_uuid = {m}
                 AND kind = 'checker' AND imported_analysis_has_values(data)
                 ORDER BY source_ordinal LIMIT 1)",
            m = by_name("xg-rollout.xg"),
        ),
        format!(
            "INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal, game_no,
                 source_move_no, kind, data)
             SELECT gen_random_uuid(), match_uuid, position_uuid,
                 (SELECT min(n) FROM generate_series(0, a.source_ordinal) n
                  WHERE NOT EXISTS (SELECT 1 FROM imported_analyses o
                      WHERE o.match_uuid = a.match_uuid AND o.source_ordinal = n)),
                 game_no, source_move_no, kind, '{{}}'
             FROM imported_analyses a WHERE match_uuid = {m}
             ORDER BY source_ordinal DESC LIMIT 1",
            m = by_name("xg-rollout.xg"),
        ),
        // A virtual profile of one imported player.
        format!(
            "INSERT INTO virtual_player_profiles (id, name) VALUES ('{VIRTUAL_PLAYER}', 'Team')"
        ),
        format!(
            "INSERT INTO virtual_player_members (profile_id, virtual_id)
             SELECT a.profile_id, '{VIRTUAL_PLAYER}' FROM match_players mp
             JOIN player_aliases a ON a.id = mp.alias_id
             WHERE (mp.match_id = {} AND mp.side = 0) OR (mp.match_id = {} AND mp.side = 1)
                 OR (mp.match_id = {} AND mp.side = 1) OR (mp.match_id = {} AND mp.side = 0)
                 OR (mp.match_id = {} AND mp.side = 1)
             ON CONFLICT DO NOTHING",
            by_name("WC2014.xg"),
            by_name("tutorial.bgf"),
            by_name("rollout-54.sgf"),
            by_name("hedgehog-cdf-analyzed.ogxm"),
            by_name("analysis-game1.sgf"),
        ),
    ];
    for statement in statements {
        sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
    let matches = sqlx::query_scalar("SELECT id FROM matches ORDER BY match_no")
        .fetch_all(pool)
        .await
        .unwrap();
    let profile = sqlx::query_scalar(
        "SELECT a.profile_id FROM match_players mp JOIN player_aliases a ON a.id = mp.alias_id
         WHERE mp.side = 1 GROUP BY a.profile_id ORDER BY count(*) DESC, a.profile_id LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let position_id = sqlx::query_scalar(
        "SELECT position_id FROM positions GROUP BY position_id
         ORDER BY count(DISTINCT match_uuid) DESC, count(*) DESC, position_id LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    Seeded {
        events: events.id,
        matches,
        profile,
        position_id,
    }
}

/// Every page of `query`, followed by cursor, as the transcript records it.
async fn walk(facade: &BackendFacade, t: &mut Transcript, name: &str, query: LibraryQuery) {
    let mut query = query;
    for page in 0..200 {
        let found = facade.search_matches(query.clone()).await;
        let next = found
            .as_ref()
            .ok()
            .and_then(|page| page.next_cursor.clone());
        let recorded = t.step(&format!("{name} page {page}"), found.map(recorded));
        recorded.unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let Some(next) = next else {
            return;
        };
        query.after = Some(next);
    }
    panic!("{name} did not end");
}

/// A page without its cursor text, whose sort key PostgreSQL prints in its
/// own way; [`walk`] follows the cursor instead.
fn recorded(page: LibraryPage) -> serde_json::Value {
    json!({
        "items": page.items,
        "total": page.total,
        "more": page.next_cursor.is_some(),
    })
}

fn sorted(sort: &str, direction: &str, limit: i64) -> LibraryQuery {
    LibraryQuery {
        sort: Some(sort.into()),
        direction: Some(direction.into()),
        limit: Some(limit),
        ..LibraryQuery::default()
    }
}

const SORTS: [&str; 19] = [
    "id",
    "match_no",
    "created_at",
    "played_at",
    "name",
    "white",
    "black",
    "match_length",
    "tournament",
    "play_mode",
    "format",
    "position_count",
    "analysis_status",
    "tags",
    "comment",
    "score",
    "result",
    "white_pr",
    "black_pr",
];

async fn browse_and_metadata(facade: &BackendFacade, t: &mut Transcript, seeded: &Seeded) {
    for sort in SORTS {
        for direction in ["asc", "desc"] {
            walk(
                facade,
                t,
                &format!("{sort} {direction}"),
                sorted(sort, direction, 3),
            )
            .await;
        }
    }
    for virtual_profile in [false, true] {
        for sort in ["opponent", "player_score", "player_pr", "created_at"] {
            for direction in ["asc", "desc"] {
                let mut query = sorted(sort, direction, 2);
                if virtual_profile {
                    query.virtual_player_id = Some(VIRTUAL_PLAYER);
                } else {
                    query.player_id = Some(seeded.profile);
                }
                walk(facade, t, &format!("player {sort} {direction}"), query).await;
            }
        }
        let player = if virtual_profile {
            VIRTUAL_PLAYER
        } else {
            seeded.profile
        };
        t.step(
            "unrated matches",
            facade.unrated_match_ids(player, virtual_profile).await,
        )
        .unwrap();
    }
    for sort in [
        "occurrence_database",
        "occurrence_game",
        "occurrence_move",
        "created_at",
        "analysis_status",
        "tags",
    ] {
        for direction in ["asc", "desc"] {
            let mut query = sorted(sort, direction, 20);
            query.position_id = Some(seeded.position_id.clone());
            walk(facade, t, &format!("occurrences {sort} {direction}"), query).await;
        }
    }

    let date = |text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").unwrap();
    let filters: Vec<(&str, LibraryQuery)> = vec![
        (
            "text world",
            LibraryQuery {
                q: Some(" World ".into()),
                ..Default::default()
            },
        ),
        (
            "text club",
            LibraryQuery {
                q: Some("club".into()),
                ..Default::default()
            },
        ),
        (
            "text in a note",
            LibraryQuery {
                q: Some("früh".into()),
                ..Default::default()
            },
        ),
        (
            "text literal",
            LibraryQuery {
                q: Some("50%".into()),
                ..Default::default()
            },
        ),
        (
            "text underscore",
            LibraryQuery {
                q: Some("_".into()),
                ..Default::default()
            },
        ),
        (
            "player",
            LibraryQuery {
                player: Some("a".into()),
                ..Default::default()
            },
        ),
        (
            "tag",
            LibraryQuery {
                tag: Some("blunder".into()),
                ..Default::default()
            },
        ),
        (
            "tag umlaut",
            LibraryQuery {
                tag: Some("Rückspiel".into()),
                ..Default::default()
            },
        ),
        (
            "comment",
            LibraryQuery {
                comment: Some("FRÜH".into()),
                ..Default::default()
            },
        ),
        (
            "comment literal",
            LibraryQuery {
                comment: Some("50%".into()),
                ..Default::default()
            },
        ),
        (
            "comment empty",
            LibraryQuery {
                comment: Some(String::new()),
                ..Default::default()
            },
        ),
        (
            "collection",
            LibraryQuery {
                database_id: Some(seeded.events),
                ..Default::default()
            },
        ),
        (
            "played",
            LibraryQuery {
                date_from: Some(date("2019-01-01")),
                date_to: Some(date("2019-12-31")),
                ..Default::default()
            },
        ),
        (
            "imported",
            LibraryQuery {
                date_field: Some("imported".into()),
                date_from: Some(date("2026-01-03")),
                date_to: Some(date("2026-01-05")),
                ..Default::default()
            },
        ),
        (
            "tournament",
            LibraryQuery {
                tournament: Some("club".into()),
                ..Default::default()
            },
        ),
        (
            "round",
            LibraryQuery {
                round: Some("fin".into()),
                ..Default::default()
            },
        ),
        (
            "name",
            LibraryQuery {
                match_name: Some("world".into()),
                ..Default::default()
            },
        ),
        (
            "money",
            LibraryQuery {
                match_type: Some("money".into()),
                ..Default::default()
            },
        ),
        (
            "match",
            LibraryQuery {
                match_type: Some("match".into()),
                ..Default::default()
            },
        ),
        (
            "points",
            LibraryQuery {
                match_points_min: Some(1),
                match_points_max: Some(7),
                ..Default::default()
            },
        ),
    ];
    for (name, query) in filters {
        walk(
            facade,
            t,
            name,
            LibraryQuery {
                limit: Some(3),
                ..query
            },
        )
        .await;
    }
    for result in crate::databases::RESULT_STATES {
        let query = LibraryQuery {
            result: Some((*result).into()),
            ..Default::default()
        };
        walk(facade, t, &format!("result {result}"), query).await;
    }
    for page in [1, 2, 4] {
        let query = LibraryQuery {
            page: Some(page),
            limit: Some(3),
            sort: Some("white_pr".into()),
            ..Default::default()
        };
        t.step(
            &format!("numbered page {page}"),
            facade.search_matches(query).await.map(recorded),
        )
        .unwrap();
    }
    let query = LibraryQuery {
        page: Some(1),
        q: Some("nowhere".into()),
        ..Default::default()
    };
    t.step(
        "empty numbered page",
        facade.search_matches(query).await.map(recorded),
    )
    .unwrap();

    // Refusals.
    let first = facade
        .search_matches(sorted("tags", "asc", 2))
        .await
        .unwrap();
    let cursor = first.next_cursor.unwrap();
    let refusals = [
        ("unknown sort", sorted("nothing", "asc", 3)),
        ("occurrence sort alone", sorted("occurrence_game", "asc", 3)),
        ("player sort alone", sorted("player_pr", "asc", 3)),
        ("no rows", sorted("created_at", "asc", 0)),
        ("direction", sorted("created_at", "up", 3)),
        (
            "two players",
            LibraryQuery {
                player_id: Some(seeded.profile),
                virtual_player_id: Some(VIRTUAL_PLAYER),
                ..Default::default()
            },
        ),
        (
            "cursor and page",
            LibraryQuery {
                after: Some(cursor.clone()),
                page: Some(2),
                ..sorted("tags", "asc", 2)
            },
        ),
        (
            "cursor of other filters",
            LibraryQuery {
                after: Some(cursor.clone()),
                q: Some("a".into()),
                ..sorted("tags", "asc", 2)
            },
        ),
        (
            "invalid cursor",
            LibraryQuery {
                after: Some("not a cursor".into()),
                ..sorted("tags", "asc", 2)
            },
        ),
    ];
    for (name, query) in refusals {
        t.step(name, facade.search_matches(query).await.map(recorded))
            .unwrap_err();
    }

    // A tag cursor's anchor that has left the filter.
    let anchored = LibraryQuery {
        date_from: Some(date("2000-01-01")),
        ..sorted("tags", "asc", 1)
    };
    let first = facade.search_matches(anchored.clone()).await.unwrap();
    let unplayed = MetadataWrite {
        played_on: None,
        ..metadata(&first.items[0])
    };
    let unplayed = facade
        .update_match_metadata(first.items[0].id, unplayed)
        .await;
    t.step("anchor leaves the filter", unplayed).unwrap();
    let after = LibraryQuery {
        after: first.next_cursor,
        ..anchored
    };
    t.step(
        "anchor missing",
        facade.search_matches(after).await.map(recorded),
    )
    .unwrap_err();

    // Metadata.
    for id in &seeded.matches {
        t.step("metadata", facade.get_match_metadata(*id).await)
            .unwrap();
    }
    t.step(
        "missing metadata",
        facade.get_match_metadata(Uuid::from_u128(7)).await,
    )
    .unwrap_err();
    let current = facade.get_match_metadata(seeded.matches[1]).await.unwrap();
    let stale = MetadataWrite {
        version: current.version + 1,
        ..metadata(&current)
    };
    t.step(
        "stale metadata",
        facade.update_match_metadata(current.id, stale).await,
    )
    .unwrap_err();
    let edit = MetadataWrite {
        display_name: "  Renamed  ".into(),
        played_on: Some(date("2020-02-29")),
        tournament: Some("Spring Open".into()),
        round: Some("Semi".into()),
        place: Some("Online".into()),
        result_state: "completed".into(),
        white_score: Some(2),
        black_score: Some(9),
        ..metadata(&current)
    };
    t.step(
        "edit metadata",
        facade.update_match_metadata(current.id, edit).await,
    )
    .unwrap();
    let invalid = MetadataWrite {
        result_state: "abandoned".into(),
        ..metadata(&current)
    };
    t.step(
        "invalid metadata",
        facade.update_match_metadata(current.id, invalid).await,
    )
    .unwrap_err();
    let missing = metadata(&current);
    t.step(
        "edit missing metadata",
        facade
            .update_match_metadata(Uuid::from_u128(7), missing)
            .await,
    )
    .unwrap_err();
    walk(facade, t, "after edits", sorted("played_at", "desc", 4)).await;

    // Analysis status of visible rows.
    for changed in [None, Some(job(1)), Some(job(5)), Some(job(9))] {
        let mut statuses = facade
            .library_analysis_statuses(&seeded.matches, changed)
            .await;
        if let Ok(statuses) = &mut statuses {
            statuses.sort();
        }
        t.step("analysis statuses", statuses).unwrap();
    }
}

fn metadata(m: &crate::databases::DatabaseMatch) -> MetadataWrite {
    MetadataWrite {
        version: m.version,
        display_name: m.display_name.clone(),
        played_on: m.played_on,
        tournament: m.tournament.clone(),
        round: m.round.clone(),
        place: m.place.clone(),
        result_state: m.result_state.clone(),
        white_score: m.white_score,
        black_score: m.black_score,
    }
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn browse_and_metadata_match_postgres(pool: PgPool) {
    let seeded = seed(&pool).await;
    parity::compare_transferred(
        pool,
        MISSING_GNUBG,
        |state| state,
        async |facade, t| browse_and_metadata(facade, t, &seeded).await,
    )
    .await;
}

/// The views a library adds for the browse hold the rows PostgreSQL's hold.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn analysis_and_player_views_match_postgres(pool: PgPool) {
    seed(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let views = [
        (
            "SELECT match_id::text, analysis_id, source, scope, job_id::text, status,
                 complete::int, checker_count, cube_count, engine, depth, game_no,
                 position_id::text
             FROM analysis_catalog_sources ORDER BY 1, 2",
            "SELECT nd_uuid(match_id), analysis_id, source, scope, nd_uuid(job_id), status,
                 complete, checker_count, cube_count, engine, depth, game_no, nd_uuid(position_id)
             FROM analysis_catalog_sources ORDER BY 1, 2",
        ),
        (
            "SELECT match_id::text, analysis_id, job_id::text, source
             FROM effective_analysis_selections ORDER BY 1",
            "SELECT nd_uuid(match_id), analysis_id, nd_uuid(job_id), source
             FROM effective_analysis_selections ORDER BY 1",
        ),
        (
            "SELECT id::text, match_uuid::text, kind FROM primary_imported_analyses ORDER BY 1",
            "SELECT nd_uuid(id), nd_uuid(match_uuid), kind FROM primary_imported_analyses
             ORDER BY 1",
        ),
        (
            "SELECT profile_id::text, match_id::text, side, rated::int FROM player_match_sides
             ORDER BY 1, 2, 3",
            "SELECT nd_uuid(profile_id), nd_uuid(match_id), side, rated FROM player_match_sides
             ORDER BY 1, 2, 3",
        ),
        (
            "SELECT virtual_id::text, match_id::text, side, rated::int FROM virtual_player_sides
             ORDER BY 1, 2, 3",
            "SELECT nd_uuid(virtual_id), nd_uuid(match_id), side, rated FROM virtual_player_sides
             ORDER BY 1, 2, 3",
        ),
    ];
    for (postgres, sqlite) in views {
        let expected = rows_on_postgres(&pool, postgres).await;
        let query = sqlite.to_owned();
        let found = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, &query)?) })
            .await
            .unwrap();
        assert!(!expected.is_empty(), "{postgres} holds no rows");
        assert_eq!(found, expected, "{sqlite}");
    }
    library.close().await;
}

/// Every row of `sql` as JSON values, in column order.
async fn rows_on_postgres(pool: &PgPool, sql: &str) -> Vec<Vec<serde_json::Value>> {
    let rows: Vec<serde_json::Value> = sqlx::query_scalar(&format!(
        "SELECT json_build_array(VARIADIC ARRAY(SELECT value FROM json_each(row_to_json(r))))::jsonb
         FROM ({sql}) r"
    ))
    .fetch_all(pool)
    .await
    .unwrap();
    rows.into_iter()
        .map(|row| row.as_array().unwrap().clone())
        .collect()
}

fn rows_on_library(
    db: &rusqlite::Connection,
    sql: &str,
) -> rusqlite::Result<Vec<Vec<serde_json::Value>>> {
    let mut statement = db.prepare(sql)?;
    let columns = statement.column_count();
    let rows = statement.query_map([], |row| {
        (0..columns)
            .map(|n| {
                Ok(match row.get_ref(n)? {
                    rusqlite::types::ValueRef::Null => serde_json::Value::Null,
                    rusqlite::types::ValueRef::Integer(v) => json!(v),
                    rusqlite::types::ValueRef::Real(v) => json!(v),
                    rusqlite::types::ValueRef::Text(v) => json!(String::from_utf8_lossy(v)),
                    rusqlite::types::ValueRef::Blob(v) => json!(format!("{v:02x?}")),
                })
            })
            .collect()
    })?;
    rows.collect()
}

/// Editing the played date drops the match from the decision search's index,
/// as PostgreSQL's `matches_invalidate_decision_index` does; other edits keep it.
#[tokio::test]
async fn a_new_played_date_drops_the_match_from_the_decision_index() {
    let library = parity::OnLibrary::open(MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let imported = facade
        .import_match_path(&fixture("tutorial.bgf"), None)
        .await
        .unwrap();
    let id = imported.r#match.id;
    let indexed = move |db: &rusqlite::Connection| -> anyhow::Result<bool> {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM decision_index_matches WHERE match_id = ?1)",
            [crate::sqlite_store::codec::Id(id)],
            |row| row.get(0),
        )?)
    };
    library
        .store()
        .write(move |tx| -> anyhow::Result<()> {
            tx.execute(
                "INSERT INTO decision_index_matches (match_id, fingerprint, indexed_at)
                 VALUES (?1, 'f', 0)",
                [crate::sqlite_store::codec::Id(id)],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let current = facade.get_match_metadata(id).await.unwrap();
    let renamed = MetadataWrite {
        display_name: "Renamed".into(),
        ..metadata(&current)
    };
    let current = facade.update_match_metadata(id, renamed).await.unwrap();
    assert!(library.store().read(indexed).await.unwrap());

    let dated = MetadataWrite {
        played_on: NaiveDate::from_ymd_opt(2021, 3, 4),
        ..metadata(&current)
    };
    facade.update_match_metadata(id, dated).await.unwrap();
    assert!(!library.store().read(indexed).await.unwrap());
    library.close().await;
}

/// Browse timings and query plans on a real library file, for the numbers a
/// change to the browse SQL reports. The times are facade calls in this
/// process: database execution plus row decoding, without the UI. With
/// `NEONDOJO_POSTGRES`, the PostgreSQL database the file was transferred
/// from runs the same cases; it is only read. Opt-in:
/// `NEONDOJO_LIBRARY=<file> cargo test --release -p neondojo --lib library::browse_tests::timings -- --ignored --nocapture`
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to measure"]
async fn timings_on_a_library_file() {
    let path = PathBuf::from(std::env::var("NEONDOJO_LIBRARY").unwrap());
    let library = super::Library::open(path).await.unwrap();
    let state = AppState::on_library(
        library.clone(),
        Engine::new(MISSING_GNUBG.into()),
        crate::match_assessment::AssessmentProvider::from_env(&[]),
        None,
        None,
    )
    .await
    .unwrap();
    let facade = BackendFacade::new(state);
    // Measure the views of this build, not those the file was created with.
    library
        .store()
        .write(|tx| recreate_views(tx))
        .await
        .unwrap();
    let (matches, position_id) = library
        .store()
        .read(|db| -> anyhow::Result<(i64, String)> {
            for sql in [
                "SELECT (SELECT e.analysis_id FROM effective_analysis_selections e
                     WHERE e.match_id = m.id) FROM matches m WHERE m.id = x'00'",
                "SELECT count(*) FROM analysis_catalog_sources c WHERE c.match_id = x'00'",
            ] {
                let mut plan = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let rows = plan.query_map([], |row| row.get::<_, String>(3))?;
                println!("{sql}");
                for row in rows {
                    println!("    {}", row?);
                }
            }
            Ok((
                db.query_row("SELECT count(*) FROM matches", [], |row| row.get(0))?,
                db.query_row(
                    "SELECT position_id FROM positions GROUP BY position_id
                     ORDER BY count(*) DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )?,
            ))
        })
        .await
        .unwrap();
    println!("{matches} matches");
    let probe = position_id.clone();
    let started = std::time::Instant::now();
    let occurrences: i64 = library
        .store()
        .read(move |db| -> anyhow::Result<i64> {
            Ok(db.query_row(
                "SELECT count(*) FROM positions hit JOIN matches m ON m.id = hit.match_uuid
                 LEFT JOIN play_sessions ps ON ps.library_match_id = m.id
                 WHERE hit.position_id = ?1 AND NOT m.collection_only",
                [probe],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    println!(
        "{occurrences} occurrences of the most frequent position, counted in {:?}",
        started.elapsed()
    );
    println!("SQLite library:");
    measure(&facade, &position_id).await;
    if let Ok(url) = std::env::var("NEONDOJO_POSTGRES") {
        let pool = PgPool::connect(&url).await.unwrap();
        let postgres = BackendFacade::new(AppState::new(pool, Engine::new(MISSING_GNUBG.into())));
        println!("PostgreSQL:");
        measure(&postgres, &position_id).await;
    }
    library.close().await.unwrap();
}

/// Time the browse cases of [`timings_on_a_library_file`] on `facade`.
async fn measure(facade: &BackendFacade, position_id: &str) {
    let position_id = position_id.to_owned();
    let cases = [
        ("newest first, 50 rows", sorted("created_at", "desc", 50)),
        ("by name, 50 rows", sorted("name", "asc", 50)),
        ("by white PR, 50 rows", sorted("white_pr", "asc", 50)),
        (
            "by analysis status, 50 rows",
            sorted("analysis_status", "desc", 50),
        ),
        ("by tags, 50 rows", sorted("tags", "asc", 50)),
        (
            "page 3 with total",
            LibraryQuery {
                page: Some(3),
                ..sorted("created_at", "desc", 50)
            },
        ),
        (
            "text search",
            LibraryQuery {
                q: Some("an".into()),
                ..sorted("created_at", "desc", 50)
            },
        ),
        (
            "most frequent position, 50 occurrences",
            LibraryQuery {
                position_id: Some(position_id.clone()),
                ..sorted("occurrence_game", "asc", 50)
            },
        ),
        (
            "most frequent position, 1 occurrence",
            LibraryQuery {
                position_id: Some(position_id.clone()),
                ..sorted("occurrence_game", "asc", 1)
            },
        ),
    ];
    for (name, query) in cases {
        let mut next = Some(query);
        let mut pages = 0;
        let started = std::time::Instant::now();
        let mut first = None;
        while let Some(query) = next.take() {
            let page_started = std::time::Instant::now();
            let page = facade.search_matches(query.clone()).await.unwrap();
            first.get_or_insert(page_started.elapsed());
            pages += 1;
            next = page
                .next_cursor
                .filter(|_| query.page.is_none())
                .map(|after| LibraryQuery {
                    after: Some(after),
                    ..query
                });
            if pages == 3 {
                break;
            }
        }
        println!(
            "{name}: first page {:?}, {pages} pages {:?}",
            first.unwrap(),
            started.elapsed()
        );
    }
    let ids = facade
        .search_matches(sorted("created_at", "desc", 50))
        .await
        .unwrap()
        .items
        .iter()
        .map(|item| item.id)
        .collect::<Vec<_>>();
    let started = std::time::Instant::now();
    facade.library_analysis_statuses(&ids, None).await.unwrap();
    println!("analysis status of 50 rows: {:?}", started.elapsed());
    let started = std::time::Instant::now();
    facade.get_match_metadata(ids[0]).await.unwrap();
    println!("one match row: {:?}", started.elapsed());
}

/// "Analyze unrated matches" takes every match of the player that can enter a
/// performance rating, has none yet and has no whole-match analysis queued,
/// running or completed, newest played first, on both stores.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn unrated_matches_follow_the_rating_rules(pool: PgPool) {
    let seeded = seed(&pool).await;
    // The running competition is finished; an assisted competition never rates.
    for statement in [
        "UPDATE play_sessions SET state = jsonb_set(state, '{phase}', '\"match_over\"')
         WHERE library_match_id = (SELECT id FROM matches WHERE filename = 'WC2014.xg')",
        "UPDATE matches SET play_mode = 'competition', play_assisted = true
         WHERE filename = 'analysis-game1.sgf'",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let names = async |facade: &BackendFacade, player: Uuid, virtual_profile: bool| {
        let mut names = Vec::new();
        for id in facade
            .unrated_match_ids(player, virtual_profile)
            .await
            .unwrap()
        {
            names.push(facade.get_match_metadata(id).await.unwrap().filename);
        }
        names
    };
    let expected_virtual = ["WC2014.xg", "rollout-54.sgf"];
    let on_postgres = BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new(MISSING_GNUBG.into()),
    ));
    assert_eq!(
        names(&on_postgres, VIRTUAL_PLAYER, true).await,
        expected_virtual
    );
    assert!(names(&on_postgres, seeded.profile, false).await.is_empty());

    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    assert_eq!(
        names(&library.facade, VIRTUAL_PLAYER, true).await,
        expected_virtual
    );
    assert!(
        names(&library.facade, seeded.profile, false)
            .await
            .is_empty()
    );
    library.close().await;
}

/// A whole-match analysis that left decisions without an evaluation, as
/// TachiAI and PureTD do for a double with a dead cube, shows as partial and
/// unrated on both stores. "Analyze unrated matches" still skips it, and a
/// result that does not report its coverage stays completed.
#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn an_analysis_with_unevaluated_decisions_shows_as_partial(pool: PgPool) {
    seed(&pool).await;
    for statement in [
        format!(
            "UPDATE jobs SET result = jsonb_set(result, '{{players,1,unavailable}}', '2')
             WHERE id = '{}'",
            job(1)
        ),
        format!(
            "UPDATE jobs SET result = result - 'players' WHERE id = '{}'",
            job(2)
        ),
    ] {
        sqlx::query(&statement).execute(&pool).await.unwrap();
    }
    let id = async |name: &str| -> Uuid {
        sqlx::query_scalar("SELECT id FROM matches WHERE filename = $1")
            .bind(name)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let (unevaluated, unreported) = (id("WC2014.gnubg.sgf").await, id("tutorial.bgf").await);
    let check = async |facade: &BackendFacade| {
        let shown = facade.get_match_metadata(unevaluated).await.unwrap();
        assert_eq!(shown.analysis_status.as_deref(), Some("partial"));
        assert_eq!((shown.white_pr, shown.black_pr), (None, None));
        let statuses = facade
            .library_analysis_statuses(&[unevaluated, unreported], None)
            .await
            .unwrap();
        assert!(statuses.contains(&(unevaluated, Some("partial".into()))));
        assert!(statuses.contains(&(unreported, Some("completed".into()))));
        let unrated = facade
            .unrated_match_ids(VIRTUAL_PLAYER, true)
            .await
            .unwrap();
        assert!(!unrated.is_empty());
        assert!(!unrated.contains(&unevaluated));
    };
    check(&BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new(MISSING_GNUBG.into()),
    )))
    .await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    check(&library.facade).await;
    library.close().await;

    // Leave only the incomplete native source so clearing the selection
    // exercises the catalog fallback.
    sqlx::query("DELETE FROM imported_analyses WHERE match_uuid=$1")
        .bind(unevaluated)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE jobs SET completed_games=total_games-1,
        result=jsonb_set(result, '{completed_games}', to_jsonb(total_games-1))
            || jsonb_build_object('total_games',total_games) WHERE id=$1",
    )
    .bind(job(1))
    .execute(&pool)
    .await
    .unwrap();
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(AppState::new(
        pool.clone(),
        Engine::new(MISSING_GNUBG.into()),
    ));
    for facade in [&postgres, &library.facade] {
        facade
            .select_displayed_analysis(unevaluated, Some(format!("job:{}", job(1))))
            .await
            .unwrap();
        facade
            .select_displayed_analysis(unevaluated, None)
            .await
            .unwrap();
        let shown = facade.get_match_metadata(unevaluated).await.unwrap();
        assert_eq!(shown.analysis_status.as_deref(), Some("partial"));
    }
    library.close().await;
}

/// Replace the views of a library file with those of this build.
pub(super) fn recreate_views(tx: &rusqlite::Connection) -> anyhow::Result<()> {
    let schema = include_str!("schema_v1.sql");
    let views = &schema[schema.find("CREATE VIEW").unwrap()..];
    for name in [
        "virtual_player_sides",
        "player_match_sides",
        "effective_analysis_selections",
        "analysis_catalog_sources",
        "analysis_catalog_imported",
        "analysis_catalog_position_jobs",
        "analysis_catalog_match_jobs",
        "primary_imported_analyses",
    ] {
        tx.execute_batch(&format!("DROP VIEW IF EXISTS {name}"))?;
    }
    tx.execute_batch(views)?;
    Ok(())
}
