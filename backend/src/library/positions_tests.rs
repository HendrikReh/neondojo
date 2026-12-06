//! The saved-position browser, its analysis readiness and the move catalog
//! on a library transferred from PostgreSQL, compared with PostgreSQL.
//!
//! The seed adds to the browse seed native decisions with usable solutions,
//! a later position analysis with a candidate, notes on a game, a move and
//! a position, saved positions in eight matches (two of a running
//! competition) and two decks of their cards.

use super::{
    actions_tests::timed,
    browse_tests::{Seeded, job, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    facade::BackendFacade,
    position_browser::{PositionBrowserPage, PositionFilterDefinition},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const GNUBG: &str = "WC2014.gnubg.sgf";
/// A match whose analysis is its import, with checker records of its first
/// two positions, which the seed saves.
const IMPORTED: &str = "(SELECT id FROM matches WHERE filename = 'analysis-game1.sgf')";

/// Rows the scenario reads, found on PostgreSQL before the transfer, which
/// keeps their ids.
struct Targets {
    saved: Vec<Uuid>,
    /// A position that is not saved, with a usable analysis.
    unsaved: Uuid,
    /// A saved position of the running competition `WC2014.xg`.
    hidden: Uuid,
    gnubg: Uuid,
    competition: Uuid,
    checker_move: Uuid,
    cube_move: Uuid,
    blocked_move: Uuid,
    /// Part of the name of the player on roll in a saved position.
    player: String,
    position_id: String,
}

async fn id(pool: &PgPool, sql: &str) -> Uuid {
    sqlx::query_scalar(sql)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"))
}

fn by_name(name: &str) -> String {
    format!("(SELECT id FROM matches WHERE filename = '{name}')")
}

/// What the saved-position browser needs beyond the browse seed.
async fn seed_positions(pool: &PgPool) -> Targets {
    let statements = [
        // Native decisions with usable solutions: evaluated ones with tied
        // losses, a forced one, and one without a best move.
        "UPDATE move_analyses SET
             equity_loss = CASE WHEN decision_no = 2 THEN 0 ELSE (decision_no % 4) * 0.0125 END,
             data = jsonb_build_object('decision_no', decision_no, 'checker_no', NULL,
                 'player', player, 'kind', kind, 'played', '13/7',
                 'best', CASE WHEN decision_no = 5 THEN '' ELSE '24/18' END,
                 'played_equity', CASE WHEN decision_no = 2 THEN NULL
                     ELSE -0.1 - (decision_no % 4) * 0.0125 END,
                 'best_equity', CASE WHEN decision_no = 2 THEN NULL ELSE -0.1 END,
                 'equity_loss', CASE WHEN decision_no = 2 THEN 0
                     ELSE (decision_no % 4) * 0.0125 END,
                 'severity', 'ok', 'dice', NULL,
                 'evaluation_status', CASE WHEN decision_no = 2 THEN 'forced'
                     ELSE 'evaluated' END)"
            .to_owned(),
        // A forced record without loss stored with a loss, of saved gnubg
        // positions: unusable. Decisions 2 (forced) and 5 (no best move)
        // keep their records.
        format!(
            "UPDATE move_analyses ma SET equity_loss = 0.025,
                 data = ma.data || '{{\"evaluation_status\": \"forced\", \"equity_loss\": 0,
                     \"played_equity\": null, \"best_equity\": null}}'
             FROM positions p WHERE p.id = ma.position_uuid AND p.match_uuid = {}
                 AND ma.game_no = 1 AND ma.decision_no IN (6, 7) AND ma.kind = 'checker'",
            by_name(GNUBG)
        ),
        // Later analyses of the first two saved gnubg checker decisions that
        // the records above leave alone, one with a loss no other decision
        // has and one without a best move: the browse and the cards read the
        // latest.
        format!(
            "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
                 equity_loss, data)
             SELECT ma.job_id, ma.position_uuid, ma.game_no, ma.decision_no + 1000, ma.player,
                 ma.kind, 0.05, jsonb_build_object('decision_no', ma.decision_no + 1000,
                     'checker_no', NULL, 'player', ma.player, 'kind', ma.kind,
                     'played', '13/9', 'best', CASE WHEN picked.n = 1 THEN '24/20' ELSE '' END,
                     'played_equity', -0.15, 'best_equity', -0.1, 'equity_loss', 0.05,
                     'severity', 'ok', 'dice', NULL, 'evaluation_status', 'evaluated')
             FROM (SELECT x.id, row_number() OVER (ORDER BY p.ordinal, x.id) AS n
                     FROM move_analyses x JOIN positions p ON p.id = x.position_uuid
                     WHERE p.match_uuid = {} AND p.ordinal < 10 AND x.kind = 'checker'
                         AND x.decision_no NOT IN (2, 5, 6, 7)
                     ORDER BY p.ordinal, x.id LIMIT 2) picked
             JOIN move_analyses ma ON ma.id = picked.id",
            by_name(GNUBG)
        ),
        // A later position analysis with a usable candidate: rollout-54's
        // analysis is now this one.
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, result, engine_config, engine_snapshot, created_at)
             SELECT '{}', id, 'analysis', 2, 'completed',
                 '{{\"engine\": \"GNU Backgammon\", \"plies\": 2, \"candidates\":
                     [{{\"rank\": 1, \"notation\": \"8/5 6/5\", \"equity\": 0.1,
                         \"probabilities\": [0.55, 0.12, 0.01, 0.45, 0.1, 0.01]}}]}}',
                 'pos-gnubg',
                 '{{\"engine_id\":\"gnubg\",\"gnubg_path\":\"/missing/gnubg\",\"engine_version\":null}}'::jsonb,
                 timestamptz '2026-02-05 08:00:00+00'
             FROM positions WHERE match_uuid = {} ORDER BY ordinal OFFSET 1 LIMIT 1",
            job(8),
            by_name("rollout-54.sgf"),
        ),
        // Notes on a game, a checker move and a position.
        format!(
            "INSERT INTO annotations (id, game_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['race', 'plan'], 'Race to the end', 1
             FROM match_games WHERE match_uuid = {} AND game_no = 1",
            by_name(GNUBG)
        ),
        format!(
            "INSERT INTO annotations (id, position_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['prime'], 'Prime here, then PRIME again. Über', 1
             FROM positions WHERE match_uuid = {} ORDER BY ordinal OFFSET 3 LIMIT 1",
            by_name(GNUBG)
        ),
        format!(
            "INSERT INTO annotations (id, move_uuid, tags, comment, version)
             SELECT gen_random_uuid(), id, ARRAY['zz'], 'Old move note', 1 FROM match_moves
             WHERE match_uuid = {} AND kind = 'checker' AND position_uuid IS NOT NULL
             ORDER BY game_no, move_no OFFSET 2 LIMIT 1",
            by_name(GNUBG)
        ),
        // A second primary checker record of the first saved position of
        // `IMPORTED`, of another move and later in the source: the browse and
        // the cards read the first.
        format!(
            "INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal, game_no,
                 source_move_no, kind, data)
             SELECT gen_random_uuid(), a.match_uuid, a.position_uuid,
                 (SELECT max(source_ordinal) + 1 FROM imported_analyses
                     WHERE match_uuid = a.match_uuid),
                 a.game_no, a.source_move_no + 1000, a.kind, a.data
             FROM imported_analyses a WHERE a.match_uuid = {IMPORTED} AND a.kind = 'checker'
                 AND a.position_uuid IS NOT NULL ORDER BY a.source_ordinal LIMIT 1"
        ),
        // A record of the same move as the second position's, whose position
        // is gone, ahead of it in the source: it belongs to another decision,
        // so the position keeps its record.
        format!(
            "WITH chosen AS (SELECT id, match_uuid FROM imported_analyses
                     WHERE match_uuid = {IMPORTED} AND kind = 'checker'
                         AND position_uuid IS NOT NULL AND source_move_no < 1000
                     ORDER BY source_ordinal OFFSET 1 LIMIT 1),
                 moved AS (UPDATE imported_analyses a SET source_ordinal = (SELECT
                         max(source_ordinal) + 2 FROM imported_analyses
                         WHERE match_uuid = chosen.match_uuid)
                     FROM chosen WHERE a.id = chosen.id RETURNING a.*)
             INSERT INTO imported_analyses (id, match_uuid, position_uuid, source_ordinal, game_no,
                 source_move_no, kind, data)
             SELECT gen_random_uuid(), match_uuid, NULL, source_ordinal - 1, game_no,
                 source_move_no, kind, data FROM moved"
        ),
    ];
    for statement in statements {
        let changed = sqlx::query(&statement)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"))
            .rows_affected();
        assert!(changed > 0, "{statement}: no row changed");
    }
    let source: Option<String> = sqlx::query_scalar(&format!(
        "SELECT source FROM effective_analysis_selections WHERE match_id = {IMPORTED}"
    ))
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(source.as_deref(), Some("imported"));
    let facade = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let saved: Vec<Uuid> = sqlx::query_scalar(
        "SELECT p.id FROM positions p JOIN matches m ON m.id = p.match_uuid
         WHERE (m.filename = 'WC2014.gnubg.sgf' AND p.ordinal < 10)
             OR (m.filename IN ('tutorial.bgf', 'game-results-match.sgf') AND p.ordinal < 6)
             OR (m.filename IN ('rollout-54.sgf', 'analysis-game1.sgf', 'WC2014.xg')
                 AND p.ordinal < 2)
             OR (m.filename = 'hedgehog-cdf-analyzed.ogxm' AND p.ordinal < 3)
             OR (m.filename IN ('WC2014.gnubg.sgf', 'tutorial.bgf', 'game-results-match.sgf')
                 AND p.ply = (SELECT min(q.ply) FROM positions q
                     WHERE q.match_uuid = m.id AND q.game_no = p.game_no))
             OR (m.filename = 'xg-rollout.xg' AND p.id IN (SELECT position_uuid
                 FROM imported_analyses WHERE match_uuid = m.id AND kind = 'checker'))
         ORDER BY m.match_no, p.ordinal",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    for id in &saved {
        facade.bookmark_position(*id).await.unwrap();
    }
    let decks = [
        facade.create_deck("Zeta".into()).await.unwrap(),
        facade.create_deck("alpha".into()).await.unwrap(),
    ];
    facade
        .add_positions_to_deck(decks[0].id, saved.clone())
        .await
        .unwrap();
    facade
        .add_positions_to_deck(decks[1].id, saved[6..].to_vec())
        .await
        .unwrap();
    // A match of Events deleted with its saved positions: a host match
    // keeps them, with Events and the match's number as its source.
    let retained = id(
        pool,
        "SELECT m.id FROM matches m JOIN databases d ON d.id = m.database_id
         WHERE d.name = 'Events' AND m.filename IN ('tutorial.bgf', 'game-results-match.sgf',
             'hedgehog-cdf-analyzed.ogxm', 'analysis-game1.sgf', 'rollout-54.sgf')
             AND NOT EXISTS (SELECT 1 FROM jobs j LEFT JOIN positions q ON q.id = j.position_uuid
                 WHERE (j.match_uuid = m.id OR q.match_uuid = m.id)
                     AND j.status IN ('queued', 'running'))
         ORDER BY m.filename LIMIT 1",
    )
    .await;
    let deleted =
        serde_json::to_value(facade.delete_matches(vec![retained], None).await.unwrap()).unwrap();
    assert_eq!(deleted["results"][0]["status"], "deleted", "{deleted}");
    let hosted: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM matches m JOIN databases d ON d.id = m.source_database_id
             WHERE m.source_match_id = $1 AND d.name = 'Events' AND m.source_match_no IS NOT NULL)",
    )
    .bind(retained)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(hosted, "no host keeps the deleted match's saved positions");
    let player: String = sqlx::query_scalar(
        "SELECT substr(CASE WHEN p.player = 0 THEN m.white ELSE m.black END, 2, 3)
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN matches m ON m.id = p.match_uuid
         WHERE m.filename = 'WC2014.gnubg.sgf' ORDER BY p.ordinal LIMIT 1",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    Targets {
        unsaved: id(
            pool,
            "SELECT a.position_uuid FROM imported_analyses a
             JOIN effective_analysis_selections e ON e.match_id = a.match_uuid
                 AND e.source = 'imported'
             WHERE a.kind = 'checker' AND a.position_uuid IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM saved_positions s
                     WHERE s.position_uuid = a.position_uuid)
             ORDER BY a.position_uuid LIMIT 1",
        )
        .await,
        hidden: id(
            pool,
            &format!(
                "SELECT position_uuid FROM saved_positions s JOIN positions p
                     ON p.id = s.position_uuid WHERE p.match_uuid = {} LIMIT 1",
                by_name("WC2014.xg")
            ),
        )
        .await,
        gnubg: id(pool, &by_name(GNUBG)).await,
        competition: id(pool, &by_name("WC2014.xg")).await,
        checker_move: id(
            pool,
            &format!(
                "SELECT id FROM match_moves WHERE match_uuid = {} AND kind = 'checker'
                 ORDER BY game_no, move_no LIMIT 1",
                by_name(GNUBG)
            ),
        )
        .await,
        cube_move: id(
            pool,
            &format!(
                "SELECT id FROM match_moves WHERE match_uuid = {} AND kind <> 'checker'
                 ORDER BY game_no, move_no LIMIT 1",
                by_name(GNUBG)
            ),
        )
        .await,
        blocked_move: id(
            pool,
            &format!(
                "SELECT id FROM match_moves WHERE match_uuid = {} ORDER BY game_no, move_no LIMIT 1",
                by_name("WC2014.xg")
            ),
        )
        .await,
        position_id: sqlx::query_scalar(&format!(
            "SELECT position_id FROM positions WHERE match_uuid = {} ORDER BY ordinal
             OFFSET 4 LIMIT 1",
            by_name(GNUBG)
        ))
        .fetch_one(pool)
        .await
        .unwrap(),
        player,
        saved,
    }
}

fn filters(fields: Value) -> PositionFilterDefinition {
    let mut definition = json!({"schema_version": 1});
    for (key, value) in fields.as_object().unwrap() {
        definition[key] = value.clone();
    }
    serde_json::from_value(definition).unwrap()
}

const SORTS: [&str; 15] = [
    "match",
    "loss",
    "match_id",
    "database",
    "game",
    "ply",
    "player",
    "opponent",
    "dice",
    "score",
    "cube",
    "played_move",
    "decks",
    "tags",
    "comment",
];

/// Every page of `definition` by cursor, as the transcript records it.
async fn walk(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    definition: Value,
    limit: i64,
) {
    let mut after = None;
    for page in 0..40 {
        assert!(page < 39, "{name}: the cursor does not advance");
        let found = facade
            .search_saved_positions(filters(definition.clone()), after, None, Some(limit))
            .await;
        let Ok(found) = t.step(&format!("{name} {page}"), found) else {
            return;
        };
        match found.next_cursor {
            Some(next) => after = Some(next),
            None => return,
        }
    }
}

async fn positions(facade: &BackendFacade, t: &mut Transcript, seeded: &Seeded, ids: &Targets) {
    let unknown = Uuid::from_u128(0xdead);

    // Every sort in every direction, by cursor.
    for sort in SORTS {
        for direction in [None, Some("asc"), Some("desc")] {
            let mut definition = json!({"sort": sort});
            if let Some(direction) = direction {
                definition["direction"] = json!(direction);
            }
            walk(facade, t, &format!("{sort} {direction:?}"), definition, 7).await;
        }
    }

    // Numbered pages with totals.
    for (sort, page) in [
        ("loss", 1),
        ("loss", 2),
        ("tags", 2),
        ("decks", 3),
        ("match", 40),
    ] {
        let found = facade
            .search_saved_positions(filters(json!({"sort": sort})), None, Some(page), Some(5))
            .await;
        t.step(&format!("{sort} page {page}"), found).ok();
    }

    // Every filter.
    let plans = [
        "opening",
        "pure_race",
        "racing",
        "attacking",
        "priming",
        "anchoring",
    ];
    let mut cases: Vec<(String, Value)> = plans
        .iter()
        .map(|plan| (format!("plan {plan}"), json!({"game_plan": plan})))
        .collect();
    cases.extend([
        ("Events".into(), json!({"database_id": seeded.events})),
        ("text".into(), json!({"q": "club"})),
        ("note text".into(), json!({"q": "PRIME again"})),
        ("percent".into(), json!({"q": "50%"})),
        (
            "position id text".into(),
            json!({"q": ids.position_id[..6]}),
        ),
        (
            "player".into(),
            json!({"player": ids.player.to_uppercase()}),
        ),
        ("match name".into(), json!({"match_name": "TUTORIAL"})),
        ("tournament".into(), json!({"tournament": "club"})),
        ("round".into(), json!({"round": "fin"})),
        ("tag".into(), json!({"tag": "Blunder"})),
        ("game tag".into(), json!({"tag": "race"})),
        ("move tag".into(), json!({"tag": "zz"})),
        ("comment".into(), json!({"comment": "prime"})),
        ("comment umlaut".into(), json!({"comment": "über"})),
        (
            "tag and comment".into(),
            json!({"tag": "prime", "comment": "race"}),
        ),
        (
            "position id".into(),
            json!({"position_id": ids.position_id}),
        ),
        (
            "match points".into(),
            json!({"match_points_min": 1, "match_points_max": 5}),
        ),
        ("long matches".into(), json!({"match_points_min": 7})),
        ("either die".into(), json!({"die1": 6})),
        ("other die".into(), json!({"die2": 1})),
        ("both dice".into(), json!({"die1": 3, "die2": 1})),
        ("white score".into(), json!({"white_score": 0})),
        ("black score".into(), json!({"black_score": 1})),
        ("crawford".into(), json!({"crawford": true})),
        ("no crawford".into(), json!({"crawford": false})),
        ("cube".into(), json!({"cube_value": 2})),
        ("ready".into(), json!({"analysis_state": "ready"})),
        ("missing".into(), json!({"analysis_state": "missing"})),
        ("min loss".into(), json!({"min_loss": 0.02})),
        (
            "loss band".into(),
            json!({"min_loss": 0.01, "max_loss": 0.03, "sort": "loss"}),
        ),
        ("no loss".into(), json!({"max_loss": 0})),
        (
            "plan and text".into(),
            json!({"game_plan": "opening", "q": "gnubg", "sort": "ply", "direction": "desc"}),
        ),
    ]);
    for (name, definition) in cases {
        let found = facade
            .search_saved_positions(filters(definition), None, None, Some(100))
            .await;
        t.step(&name, found).ok();
    }
    walk(
        facade,
        t,
        "ready by loss",
        json!({"analysis_state": "ready", "sort": "loss", "direction": "asc"}),
        3,
    )
    .await;

    // Refusals.
    let first = facade
        .search_saved_positions(filters(json!({})), None, None, Some(2))
        .await
        .unwrap();
    let cursor = first.next_cursor.clone().unwrap();
    let refused = [
        (
            "missing collection",
            facade
                .search_saved_positions(filters(json!({"database_id": unknown})), None, None, None)
                .await,
        ),
        (
            "garbled cursor",
            facade
                .search_saved_positions(filters(json!({})), Some("x".into()), None, None)
                .await,
        ),
        (
            "cursor of other filters",
            facade
                .search_saved_positions(
                    filters(json!({"q": "a"})),
                    Some(cursor.clone()),
                    None,
                    None,
                )
                .await,
        ),
        (
            "legacy cursor on a table sort",
            facade
                .search_saved_positions(
                    filters(json!({"direction": "asc"})),
                    Some(cursor.clone()),
                    None,
                    None,
                )
                .await,
        ),
        (
            "page and cursor",
            facade
                .search_saved_positions(filters(json!({})), Some(cursor.clone()), Some(2), None)
                .await,
        ),
        (
            "limit zero",
            facade
                .search_saved_positions(filters(json!({})), None, None, Some(0))
                .await,
        ),
        (
            "page zero",
            facade
                .search_saved_positions(filters(json!({})), None, Some(0), None)
                .await,
        ),
        (
            "bad filters",
            facade
                .search_saved_positions(filters(json!({"die1": 7})), None, None, None)
                .await,
        ),
    ];
    for (name, found) in refused {
        t.step(name, found).ok();
    }

    // Readiness of saved, unsaved, hidden, unknown and repeated positions.
    let mut asked = ids.saved.clone();
    asked.extend([ids.unsaved, ids.hidden, unknown, ids.saved[0]]);
    t.step("readiness", facade.position_analysis_readiness(asked).await)
        .ok();
    t.step(
        "readiness of nothing",
        facade.position_analysis_readiness(vec![]).await,
    )
    .ok();

    // The move catalog.
    for (name, match_id, game_no) in [
        ("first game", ids.gnubg, 1),
        ("second game", ids.gnubg, 2),
        ("missing game", ids.gnubg, 99),
        ("missing match", unknown, 1),
        ("running competition", ids.competition, 1),
    ] {
        t.step(name, facade.get_move_catalog(match_id, game_no).await)
            .ok();
    }
    for (name, id) in [
        ("checker move", ids.checker_move),
        ("cube move", ids.cube_move),
        ("move of a running competition", ids.blocked_move),
        ("missing move", unknown),
    ] {
        t.step(name, facade.get_move(id).await).ok();
    }

    // A cursor whose anchor left the saved positions.
    let anchor = first.items.last().unwrap().position.id;
    facade.unbookmark_position(anchor).await.unwrap();
    t.step(
        "anchor removed",
        facade
            .search_saved_positions(filters(json!({})), Some(cursor), None, Some(2))
            .await,
    )
    .ok();
}

#[sqlx::test]
async fn saved_position_browse_matches_postgres(pool: PgPool) {
    let seeded = seed(&pool).await;
    let ids = seed_positions(&pool).await;
    parity::compare_transferred(
        pool,
        MISSING_GNUBG,
        |state| state,
        async |facade, t| {
            positions(facade, t, &seeded, &ids).await;
        },
    )
    .await;
}

/// The browse of a library whose saved positions lack their game plans and
/// projections, and whose matches lack their catalogs, equals the browse of
/// the library they were taken from, and so do the game decisions read first.
#[sqlx::test]
async fn a_library_fills_in_what_the_browse_reads(pool: PgPool) {
    seed(&pool).await;
    let ids = seed_positions(&pool).await;
    let complete = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let stripped = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let gnubg = ids.gnubg;
    // The gnubg match and the matches whose saved positions have imported
    // checker records; their projections need the move catalog.
    let legacy = "SELECT id FROM matches WHERE id = ?1 OR id IN (SELECT p.match_uuid
         FROM saved_positions s JOIN positions p ON p.id = s.position_uuid
         JOIN imported_analyses a ON a.position_uuid = p.id AND a.kind = 'checker')"
        .to_owned();
    // A move note goes with its catalogued move, so neither library keeps
    // the notes on the moves stripped below.
    for library in [&complete, &stripped] {
        let legacy = legacy.clone();
        library
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    &format!(
                        "DELETE FROM annotations WHERE move_uuid IN
                             (SELECT id FROM match_moves WHERE match_uuid IN ({legacy}))"
                    ),
                    [crate::sqlite_store::codec::Id(gnubg)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    }
    let stripped_matches = stripped
        .store()
        .write(move |tx| -> anyhow::Result<usize> {
            tx.execute_batch(
                "DELETE FROM position_game_plans; DELETE FROM imported_analysis_projections;",
            )?;
            tx.execute(
                &format!("DELETE FROM match_moves WHERE match_uuid IN ({legacy})"),
                [crate::sqlite_store::codec::Id(gnubg)],
            )?;
            Ok(tx.execute(
                &format!("UPDATE matches SET moves_cataloged = 0 WHERE id IN ({legacy})"),
                [crate::sqlite_store::codec::Id(gnubg)],
            )?)
        })
        .await
        .unwrap();
    assert!(
        stripped_matches > 1,
        "only {stripped_matches} match stripped"
    );
    let moves = |decisions: crate::move_catalog::GameDecisions| {
        decisions
            .items
            .into_iter()
            .map(|event| {
                (
                    event.move_no,
                    event.kind,
                    event.notation,
                    event.position_uuid,
                )
            })
            .collect::<Vec<_>>()
    };
    let expected = moves(complete.facade.get_move_catalog(gnubg, 1).await.unwrap());
    assert!(!expected.is_empty());
    assert_eq!(
        moves(stripped.facade.get_move_catalog(gnubg, 1).await.unwrap()),
        expected,
        "the decisions of an uncatalogued game"
    );
    let read = async |facade: &BackendFacade, t: &mut Transcript| {
        for definition in [
            json!({"game_plan": "opening"}),
            json!({"sort": "loss"}),
            json!({"analysis_state": "ready", "sort": "decks"}),
        ] {
            let found: Result<PositionBrowserPage, _> = facade
                .search_saved_positions(filters(definition), None, None, Some(100))
                .await;
            t.step("browse", found).unwrap();
        }
    };
    let mut expected = Transcript::default();
    read(&complete.facade, &mut expected).await;
    let mut found = Transcript::default();
    read(&stripped.facade, &mut found).await;
    parity::require_same(&found, &expected);
    complete.close().await;
    stripped.close().await;
}

/// Plans and timings of the browse on a library file, read-only on
/// PostgreSQL when `NEONDOJO_POSTGRES` names one.
#[tokio::test]
#[ignore = "needs NEONDOJO_LIBRARY, a library file to clone"]
async fn browse_timings_on_a_library_file() {
    let (_folder, library, facade) = super::actions_tests::library_clone().await;
    let definitions = [
        ("default", json!({})),
        ("by loss", json!({"sort": "loss"})),
        ("by tags", json!({"sort": "tags"})),
        (
            "by decks, descending",
            json!({"sort": "decks", "direction": "desc"}),
        ),
        ("ready", json!({"analysis_state": "ready"})),
        ("text", json!({"q": "a"})),
        ("either die", json!({"die1": 6})),
        ("opening plan", json!({"game_plan": "opening"})),
    ];
    for (name, definition) in &definitions {
        let (sql, params) = crate::position_browser::browse_explain(&filters(definition.clone()));
        let plan = library
            .store()
            .read(move |db| -> anyhow::Result<Vec<String>> {
                Ok(db
                    .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                    .query_map(rusqlite::params_from_iter(&params), |row| row.get(3))?
                    .collect::<rusqlite::Result<_>>()?)
            })
            .await
            .unwrap();
        println!("{name}:");
        for line in plan {
            println!("  plan: {line}");
        }
    }
    let time_all = async |label: &str| {
        for (name, definition) in &definitions {
            timed(
                &format!("{label}: {name}, first page"),
                facade.search_saved_positions(filters(definition.clone()), None, None, Some(50)),
            )
            .await
            .unwrap();
            timed(
                &format!("{label}: {name}, page 3 with total"),
                facade.search_saved_positions(filters(definition.clone()), None, Some(3), Some(50)),
            )
            .await
            .unwrap();
        }
    };
    type Keys = Vec<Vec<u8>>;
    // The view of primary records holds the rows PostgreSQL's window ranks
    // first, here on every imported record of the library.
    let (window, view) = library
        .store()
        .read(|db| -> anyhow::Result<(Keys, Keys)> {
            let ids = |sql: &str| -> anyhow::Result<Keys> {
                let started = std::time::Instant::now();
                let ids = db
                    .prepare(sql)?
                    .query_map([], |row| row.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                println!("  {}: {:?}", &sql[..sql.len().min(40)], started.elapsed());
                Ok(ids)
            };
            Ok((
                ids("SELECT id FROM (SELECT id, row_number() OVER (
                         PARTITION BY match_uuid, position_uuid, game_no, source_move_no, kind
                         ORDER BY nd_analysis_has_values(data) DESC, source_ordinal, id) AS n
                     FROM imported_analyses) WHERE n = 1 ORDER BY id")?,
                ids("SELECT id FROM primary_imported_analyses ORDER BY id")?,
            ))
        })
        .await
        .unwrap();
    println!("primary imported records: {}", view.len());
    assert!(window == view, "the view differs from the window");
    time_all("as cloned").await;
    // Save every n-th position, by id, so that the browse has rows to read
    // and its first call fills in their game plans and projections.
    let wanted: i64 = std::env::var("NEONDOJO_SAVED")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2_000);
    let saved = library
        .store()
        .write(move |tx| -> anyhow::Result<usize> {
            let positions: i64 =
                tx.query_row("SELECT count(*) FROM positions", [], |row| row.get(0))?;
            let step = (positions / wanted).max(1);
            Ok(tx.execute(
                "INSERT OR IGNORE INTO saved_positions (position_uuid, saved_at)
                 SELECT id, 0 FROM (SELECT id, row_number() OVER (ORDER BY id) AS n FROM positions)
                 WHERE n % ?1 = 0 LIMIT ?2",
                rusqlite::params![step, wanted],
            )?)
        })
        .await
        .unwrap();
    println!("saved positions: {saved}");
    timed(
        "first browse, filling in plans and projections",
        facade.search_saved_positions(
            filters(json!({"game_plan": "opening"})),
            None,
            None,
            Some(50),
        ),
    )
    .await
    .unwrap();
    time_all(&format!("{saved} saved")).await;
    let page = facade
        .search_saved_positions(filters(json!({})), None, None, Some(100))
        .await
        .unwrap();
    let ids: Vec<Uuid> = page.items.iter().map(|hit| hit.position.id).collect();
    timed("readiness of 100", facade.position_analysis_readiness(ids))
        .await
        .unwrap();
    if let Some(hit) = page.items.first() {
        timed(
            "decisions of a game",
            facade.get_move_catalog(hit.position.match_uuid, hit.position.game_no),
        )
        .await
        .unwrap();
    }
    if let Ok(url) = std::env::var("NEONDOJO_POSTGRES") {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect(&url)
            .await
            .unwrap();
        let postgres = BackendFacade::new(crate::api::AppState::new(
            pool,
            crate::engine::Engine::new(MISSING_GNUBG.into()),
        ));
        for (name, definition) in &definitions {
            let _ = timed(
                &format!("PostgreSQL: {name}, first page"),
                postgres.search_saved_positions(filters(definition.clone()), None, None, Some(50)),
            )
            .await;
            let _ = timed(
                &format!("PostgreSQL: {name}, page 3 with total"),
                postgres.search_saved_positions(
                    filters(definition.clone()),
                    None,
                    Some(3),
                    Some(50),
                ),
            )
            .await;
        }
    }
    library.close().await.unwrap();
}
