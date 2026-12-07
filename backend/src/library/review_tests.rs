//! Parity of review pages, their hit sets, similar positions and the
//! similar-practice history on PostgreSQL and on a library transferred from
//! it.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    browse_tests::{SOURCES, seed},
    catalog_tests::seed_catalog,
    parity::{self, MISSING_GNUBG, Transcript},
    statistics_tests::{
        COMPETITION, GNUBG, HEDGEHOG, RESULTS, ROLLOUTS, by_name, coarser, job, position_job,
        seed_statistics,
    },
};
use crate::{
    configuration::UpdateConfiguration,
    domain_error::DomainError,
    facade::BackendFacade,
    review_decisions::{ReviewDecisionPage, ReviewQuery},
    similar_positions::{SaveSimilarPracticeSummary, SimilarQuery},
};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// What the scenario needs to know about the seeded database.
struct Seeded {
    results: Uuid,
    gnubg: Uuid,
    rollouts: Uuid,
    hedgehog: Uuid,
    competition: Uuid,
    /// Positions to find similar ones of, by name.
    targets: Vec<(&'static str, Uuid)>,
    /// A position of the match in an unfinished competition.
    competing: Uuid,
}

async fn seeded(pool: &PgPool) -> Seeded {
    let id = |name: &'static str| async move {
        sqlx::query_scalar::<_, Uuid>(&format!("SELECT {}", by_name(name)))
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let position = |name: &'static str, offset: i64| async move {
        sqlx::query_scalar::<_, Uuid>(&format!(
            "SELECT id FROM positions WHERE match_uuid = {} ORDER BY ordinal OFFSET $1 LIMIT 1",
            by_name(name)
        ))
        .bind(offset)
        .fetch_one(pool)
        .await
        .unwrap()
    };
    let middle = position(GNUBG, 40).await;
    seed_similar(pool, middle).await;
    Seeded {
        results: id(RESULTS).await,
        gnubg: id(GNUBG).await,
        rollouts: id(ROLLOUTS).await,
        hedgehog: id(HEDGEHOG).await,
        competition: id(COMPETITION).await,
        targets: vec![
            ("an opening", position(RESULTS, 0).await),
            ("a middle game", middle),
            ("a race", position(GNUBG, 110).await),
            ("a rollout position", position(ROLLOUTS, 6).await),
            ("a hedgehog position", position(HEDGEHOG, 3).await),
            ("an owned cube", similar(TARGET)),
            ("a money game", similar(MONEY_TARGET)),
            ("a collection copy", similar(COLLECTION)),
        ],
        competing: position(COMPETITION, 5).await,
    }
}

/// The ids of the matches and positions [`seed_similar`] adds.
fn similar(n: u128) -> Uuid {
    Uuid::from_u128(0x5100_0000 + n)
}
/// A copy of the middle game's position in another library, from a file
/// with the same hash.
const SAME_FILE: u128 = 1;
/// A copy of it in a collection, whose source is the middle game's match.
const COLLECTION: u128 = 2;
/// Its board with an owned 2-cube at 1–2 in a match of its length.
const TARGET: u128 = 3;
/// Candidates for [`TARGET`] in another match: the same, the same seen by
/// the other player, at Crawford, and with a 4-cube.
const SAME: u128 = 4;
const MIRRORED: u128 = 5;
const CRAWFORD: u128 = 6;
const HIGHER_CUBE: u128 = 7;
/// Its board in a money game at 0–0, and in another at 3–1.
const MONEY_TARGET: u128 = 8;
const MONEY_SCORE: u128 = 9;

/// Insert a copy of the rows of `table` that `filter` selects, with
/// `overrides`: a column and the SQL expression it takes instead. Identity
/// columns take their next value.
async fn copy_rows(pool: &PgPool, table: &str, filter: &str, overrides: &[(&str, String)]) {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
         WHERE table_schema = 'public' AND table_name = $1 AND is_generated = 'NEVER'
             AND is_identity = 'NO'
         ORDER BY ordinal_position",
    )
    .bind(table)
    .fetch_all(pool)
    .await
    .unwrap();
    let values = columns
        .iter()
        .map(|column| {
            overrides
                .iter()
                .find(|(name, _)| name == column)
                .map_or_else(|| format!("t.{column}"), |(_, value)| value.clone())
        })
        .collect::<Vec<_>>();
    sqlx::raw_sql(&format!(
        "INSERT INTO {table} ({}) SELECT {} FROM {table} t WHERE {filter}",
        columns.join(", "),
        values.join(", ")
    ))
    .execute(pool)
    .await
    .unwrap();
}

/// Positions the similar-position filters tell apart, each at distance 0
/// from the middle game's position `middle`, so each ranks among the 50
/// nearest: copies of it in another library and in a collection, and
/// variants of its board that differ in one filtered field.
async fn seed_similar(pool: &PgPool, middle: Uuid) {
    use crate::backgammon::ids;
    let (source, game_no, ply, player, dice, board, notation): (
        Uuid,
        i32,
        i32,
        i32,
        Vec<i32>,
        Vec<i32>,
        String,
    ) = sqlx::query_as(
        "SELECT match_uuid, game_no, ply, player, dice, board, notation
         FROM positions WHERE id = $1",
    )
    .bind(middle)
    .fetch_one(pool)
    .await
    .unwrap();
    let length: i32 = sqlx::query_scalar("SELECT match_length FROM matches WHERE id = $1")
        .bind(source)
        .fetch_one(pool)
        .await
        .unwrap();
    assert!(length > 3, "{length}");
    let copies = Uuid::from_u128(0x51d1);
    sqlx::query("INSERT INTO databases (id, name) VALUES ($1, 'Similar copies')")
        .bind(copies)
        .execute(pool)
        .await
        .unwrap();
    let matches: [(u128, Vec<(&str, String)>); 6] = [
        (SAME_FILE, vec![("database_id", format!("'{copies}'"))]),
        (
            COLLECTION,
            vec![
                (
                    "database_id",
                    "'00000000-0000-0000-0000-000000000002'".into(),
                ),
                ("collection_only", "true".into()),
                ("source_match_id", "t.id".into()),
                ("source_match_no", "t.match_no".into()),
                ("source_database_id", "t.database_id".into()),
                (
                    "source_database_name",
                    "(SELECT name FROM databases WHERE id = t.database_id)".into(),
                ),
                ("original", "''::bytea".into()),
                ("sgf", "''".into()),
            ],
        ),
        (
            TARGET,
            vec![
                ("sha256", "'similar-target'".into()),
                ("display_name", "'Similar target'".into()),
            ],
        ),
        (
            SAME,
            vec![
                ("sha256", "'similar-variants'".into()),
                ("display_name", "'Similar variants'".into()),
            ],
        ),
        (
            MONEY_TARGET,
            vec![
                ("sha256", "'similar-money-target'".into()),
                ("match_length", "0".into()),
            ],
        ),
        (
            MONEY_SCORE,
            vec![
                ("sha256", "'similar-money'".into()),
                ("match_length", "0".into()),
            ],
        ),
    ];
    for (n, mut overrides) in matches {
        let id = similar(0x100 + n);
        overrides.extend([
            ("id", format!("'{id}'")),
            ("filename", format!("'similar-{n}.sgf'")),
            ("played_record_fingerprint", "NULL".into()),
        ]);
        copy_rows(pool, "matches", &format!("t.id = '{source}'"), &overrides).await;
        copy_rows(
            pool,
            "match_games",
            &format!("t.match_uuid = '{source}' AND t.game_no = {game_no}"),
            &[
                ("id", "gen_random_uuid()".into()),
                ("match_uuid", format!("'{id}'")),
            ],
        )
        .await;
    }
    let board: [i32; 26] = board.try_into().unwrap();
    let mirrored: [i32; 26] = std::array::from_fn(|i| -board[25 - i]);
    let roll = [dice[0], dice[1]];
    let other = 1 - player;
    // Position, match, board, player on roll, score, cube, owner, Crawford.
    let positions = [
        (SAME_FILE, SAME_FILE, board, player, [1, 2], 1, 3, false),
        (COLLECTION, COLLECTION, board, player, [1, 2], 1, 3, false),
        (TARGET, TARGET, board, player, [1, 2], 2, player, false),
        (SAME, SAME, board, player, [1, 2], 2, player, false),
        (MIRRORED, SAME, mirrored, other, [2, 1], 2, other, false),
        (CRAWFORD, SAME, board, player, [1, 2], 2, player, true),
        (HIGHER_CUBE, SAME, board, player, [1, 2], 4, player, false),
        (
            MONEY_TARGET,
            MONEY_TARGET,
            board,
            player,
            [0, 0],
            1,
            3,
            false,
        ),
        (MONEY_SCORE, MONEY_SCORE, board, player, [3, 1], 1, 3, false),
    ];
    for (ordinal, (n, in_match, board, on_roll, score, cube, owner, crawford)) in
        positions.into_iter().enumerate()
    {
        let money = matches!(in_match, MONEY_TARGET | MONEY_SCORE);
        // Scores are White's and Black's, and the cube owner a side: the
        // mirrored position swaps the sides, so its score and owner are the
        // target's seen from the other side.
        let match_id = ids::match_id(
            if money { 0 } else { length },
            score,
            cube,
            owner,
            crawford,
            false,
            on_roll,
            roll,
        );
        sqlx::query(
            "INSERT INTO positions (id, match_uuid, ordinal, game_no, ply, player, dice, board,
                 position_id, gnubg_match_id, notation)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(similar(n))
        .bind(similar(0x100 + in_match))
        .bind(ordinal as i32)
        .bind(game_no)
        .bind(ply)
        .bind(on_roll)
        .bind(&dice)
        .bind(board.to_vec())
        .bind(ids::position_id(&board, on_roll))
        .bind(match_id)
        .bind(&notation)
        .execute(pool)
        .await
        .unwrap();
    }
}

fn query(fields: Value) -> ReviewQuery {
    serde_json::from_value(fields).unwrap()
}

/// Record `page` and return its cursor.
fn page(
    t: &mut Transcript,
    name: &str,
    page: Result<ReviewDecisionPage, DomainError>,
) -> Option<String> {
    t.step(name, page).ok().and_then(|page| page.next_cursor)
}

async fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    work: impl std::future::Future<Output = Result<T, DomainError>>,
) {
    let _ = t.step(name, work.await);
}

/// Build the hit set of `analysis_id` of `id` on the store `facade` runs on:
/// PostgreSQL's browse-index worker does this after a numbered page; a
/// library already did it while answering one.
async fn build_hits(facade: &BackendFacade, id: Uuid, analysis_id: &str) {
    let state = facade.state();
    match state.library() {
        Some(library) => {
            crate::review_decisions::sqlite::refresh_hits(library, id, analysis_id.to_owned())
                .await
                .unwrap();
        }
        None => {
            crate::review_decisions::refresh_hits(state.reference_pool(), id, analysis_id)
                .await
                .unwrap();
        }
    }
}

/// Run `sql` on the store `facade` runs on.
pub(super) async fn execute(facade: &BackendFacade, postgres: &str, sqlite: &str) {
    let state = facade.state();
    match state.library() {
        Some(library) => library
            .write({
                let sqlite = sqlite.to_owned();
                move |tx| -> anyhow::Result<()> {
                    tx.execute_batch(&sqlite)?;
                    Ok(())
                }
            })
            .await
            .unwrap(),
        None => {
            sqlx::raw_sql(postgres)
                .execute(state.reference_pool())
                .await
                .unwrap();
        }
    }
}

/// Run `sql`, the same on both stores, on the store `facade` runs on.
pub(super) async fn execute_both(facade: &BackendFacade, sql: &str) {
    execute(facade, sql, sql).await;
}

/// The XG match carries imported decisions and a separate native game analysis.
async fn mixed_sources(facade: &BackendFacade, id: Uuid, native: &[String], pair: &[String]) {
    let native_job = job(10);
    let native_selection = format!("job:{native_job}");
    let imported = format!("imported:{id}");
    let mut expected = native.to_vec();
    expected.sort();
    let mut cursor = None::<String>;
    let mut seen = Vec::new();
    loop {
        let page = facade
            .list_review_decisions(
                id,
                query(json!({
                    "analysis_id":native_selection, "after":cursor, "limit":20
                })),
            )
            .await
            .unwrap();
        for row in page.items {
            assert_eq!(row.job_id, Some(native_job));
            seen.push(row.id);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    seen.sort();
    assert_eq!(seen, expected);
    for warm in [false, true] {
        if warm {
            build_hits(facade, id, &native_selection).await;
            build_hits(facade, id, &imported).await;
        } else {
            execute_both(
                facade,
                &format!("DELETE FROM review_hit_sets WHERE analysis_id='{native_selection}'"),
            )
            .await;
        }
        let page = facade
            .list_review_decisions(
                id,
                query(json!({
                    "analysis_id":native_selection, "page":1, "limit":100
                })),
            )
            .await
            .unwrap();
        assert_eq!(page.total, Some(native.len() as i64));
        let mut ids = Vec::new();
        for row in page.items {
            assert_eq!(row.job_id, Some(native_job));
            ids.push(row.id);
        }
        ids.sort();
        assert_eq!(ids, expected);
        for (index, expected) in pair.iter().enumerate() {
            if !warm {
                execute_both(
                    facade,
                    &format!("DELETE FROM review_hit_sets WHERE analysis_id='{imported}'"),
                )
                .await;
            }
            let page = facade
                .list_review_decisions(
                    id,
                    query(json!({
                        "analysis_id":imported, "game_no":1, "player":0, "page":index+1, "limit":1
                    })),
                )
                .await
                .unwrap();
            assert_eq!(page.items.len(), 1);
            assert_eq!(&page.items[0].id, expected);
        }
    }
}

/// The numbered pages and filters a review reads from a hit set.
fn numbered(analysis_id: &str) -> Vec<(&'static str, Value)> {
    vec![
        (
            "page 1",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 10}),
        ),
        (
            "page 3",
            json!({"analysis_id": analysis_id, "page": 3, "limit": 10}),
        ),
        (
            "past the end",
            json!({"analysis_id": analysis_id, "page": 400, "limit": 10}),
        ),
        (
            "all on one page",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 100}),
        ),
        (
            "errors",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 20, "errors_only": true}),
        ),
        (
            "errors, page 2",
            json!({"analysis_id": analysis_id, "page": 2, "limit": 5, "errors_only": true}),
        ),
        (
            "blunders",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 20, "severity": "blunder"}),
        ),
        (
            "doubtful",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 20, "severity": "doubtful"}),
        ),
        (
            "black",
            json!({"analysis_id": analysis_id, "page": 2, "limit": 10, "player": 1}),
        ),
        (
            "cubes",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 30, "kind": "cube"}),
        ),
        (
            "checker plays",
            json!({"analysis_id": analysis_id, "page": 2, "limit": 10, "kind": "checker"}),
        ),
        (
            "game 2",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 30, "game_no": 2}),
        ),
        (
            "white's errors in game 1",
            json!({
                "analysis_id": analysis_id, "page": 1, "limit": 30, "game_no": 1, "player": 0,
                "errors_only": true
            }),
        ),
        (
            "over the limit",
            json!({"analysis_id": analysis_id, "page": 1, "limit": 101}),
        ),
    ]
}

async fn numbered_pages(
    facade: &BackendFacade,
    t: &mut Transcript,
    label: &str,
    id: Uuid,
    analysis_id: &str,
) {
    for (name, fields) in numbered(analysis_id) {
        page(
            t,
            &format!("{label}: {name}"),
            facade.list_review_decisions(id, query(fields)).await,
        );
    }
}

/// Every page of a cursor walk of `fields`.
async fn walk(facade: &BackendFacade, t: &mut Transcript, label: &str, id: Uuid, fields: Value) {
    let mut after: Option<String> = None;
    for n in 1..=300 {
        let mut fields = fields.clone();
        fields["after"] = json!(after);
        after = page(
            t,
            &format!("{label}, page {n}"),
            facade.list_review_decisions(id, query(fields)).await,
        );
        if after.is_none() {
            return;
        }
    }
    panic!("{label} does not end");
}

#[allow(clippy::too_many_lines)]
async fn reviews(facade: &BackendFacade, t: &mut Transcript, at: &Seeded, label: &str) {
    let every = format!("job:{}", job(1));
    let long = format!("job:{}", job(8));
    let failed = format!("job:{}", job(3));
    let gap = format!("job:{}", job(4));
    let rollouts = format!("imported:{}", at.rollouts);
    let hedgehog = format!("imported:{}", at.hedgehog);
    let position = format!("job:{}", position_job(1));
    let analyses = [
        ("every game", at.results, every.as_str()),
        ("a long match", at.gnubg, long.as_str()),
        ("a failed job", at.results, failed.as_str()),
        ("a missing decision", at.results, gap.as_str()),
        ("imported rollouts", at.rollouts, rollouts.as_str()),
        ("imported analyses", at.hedgehog, hedgehog.as_str()),
        ("a position analysis", at.gnubg, position.as_str()),
    ];
    // Cursor walks.
    for (name, id, analysis_id) in analyses {
        walk(
            facade,
            t,
            &format!("{label}: {name}"),
            id,
            json!({"analysis_id": analysis_id, "limit": 40}),
        )
        .await;
    }
    walk(
        facade,
        t,
        &format!("{label}: errors of a long match"),
        at.gnubg,
        json!({"analysis_id": long, "errors_only": true, "limit": 25}),
    )
    .await;
    walk(
        facade,
        t,
        &format!("{label}: the automatic choice, cubes"),
        at.results,
        json!({"kind": "cube", "limit": 15}),
    )
    .await;
    walk(
        facade,
        t,
        &format!("{label}: a game job"),
        at.results,
        json!({"analysis_id": format!("job:{}", job(2)), "limit": 15}),
    )
    .await;
    // Numbered pages before, while and after the hit sets are built.
    for (name, id, analysis_id) in analyses {
        numbered_pages(
            facade,
            t,
            &format!("{label}: {name}, numbered"),
            id,
            analysis_id,
        )
        .await;
        build_hits(facade, id, analysis_id).await;
        numbered_pages(
            facade,
            t,
            &format!("{label}: {name}, from hits"),
            id,
            analysis_id,
        )
        .await;
    }
}

#[allow(clippy::too_many_lines)]
async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: &Seeded) {
    let every = format!("job:{}", job(1));
    reviews(facade, t, at, "default thresholds").await;
    // Refusals.
    let first = facade
        .list_review_decisions(at.results, query(json!({"analysis_id": every, "limit": 5})))
        .await
        .unwrap()
        .next_cursor;
    for (name, id, fields) in [
        ("a limit of 0", at.results, json!({"limit": 0})),
        (
            "a page and a cursor",
            at.results,
            json!({"page": 1, "after": first}),
        ),
        ("page 0", at.results, json!({"page": 0})),
        ("a garbled cursor", at.results, json!({"after": "garbled"})),
        (
            "a cursor of other filters",
            at.results,
            json!({"analysis_id": every, "limit": 5, "player": 1, "after": first}),
        ),
        ("an invalid kind", at.results, json!({"kind": "resign"})),
        ("an invalid player", at.results, json!({"player": 2})),
        ("game 0", at.results, json!({"game_no": 0})),
        (
            "a missing game",
            at.results,
            json!({"analysis_id": every, "game_no": 99, "page": 1}),
        ),
        (
            "an unknown analysis",
            at.results,
            json!({"analysis_id": "job:00000000-0000-0000-0000-0000000000ee"}),
        ),
        (
            "a match in a competition",
            at.competition,
            json!({"page": 1}),
        ),
        (
            "a missing match",
            Uuid::from_u128(0xdead),
            json!({"page": 1}),
        ),
    ] {
        record(
            t,
            &format!("refused: {name}"),
            facade.list_review_decisions(id, query(fields)),
        )
        .await;
    }
    // A hit set goes stale when a game's cube rule changes, and a page whose
    // decisions no longer project as the set recorded is scanned. The stale
    // set also misses a hit, so a page read from it would count one fewer.
    execute_both(
        facade,
        &format!(
            "DELETE FROM review_hits WHERE analysis_id = '{every}' AND game_no = 1
                 AND decision_no = (SELECT min(decision_no) FROM review_hits
                     WHERE analysis_id = '{every}' AND game_no = 1)"
        ),
    )
    .await;
    let rule = "UPDATE match_games SET cube_enabled = NOT cube_enabled
         WHERE match_uuid = (SELECT id FROM matches WHERE filename = 'game-results-match.sgf')
             AND game_no = 2";
    execute_both(facade, rule).await;
    numbered_pages(facade, t, "a changed cube rule", at.results, &every).await;
    build_hits(facade, at.results, &every).await;
    numbered_pages(
        facade,
        t,
        "a changed cube rule, rebuilt",
        at.results,
        &every,
    )
    .await;
    execute_both(
        facade,
        "UPDATE review_hits SET id = 'native:0' WHERE (match_id, analysis_id, id) = (
             SELECT match_id, analysis_id, id FROM review_hits
             WHERE analysis_id LIKE 'imported:%' ORDER BY game_no, decision_no, checker, id
             LIMIT 1)",
    )
    .await;
    let rollouts = format!("imported:{}", at.rollouts);
    numbered_pages(
        facade,
        t,
        "a hit that no longer projects",
        at.rollouts,
        &rollouts,
    )
    .await;
    // A numbered page of a current hit set counts and orders the stored hits:
    // one deleted hit is one fewer in the total.
    let long = format!("job:{}", job(8));
    execute_both(
        facade,
        &format!(
            "DELETE FROM review_hits WHERE analysis_id = '{long}' AND game_no = 1
                 AND decision_no = (SELECT min(decision_no) FROM review_hits
                     WHERE analysis_id = '{long}' AND game_no = 1)"
        ),
    )
    .await;
    numbered_pages(facade, t, "a deleted hit", at.gnubg, &long).await;
    // Other thresholds grade the hit sets' decisions anew.
    let current = facade.get_configuration().await.unwrap();
    let mut updated = current.current_configuration;
    updated.analysis.error_thresholds = coarser();
    facade
        .save_configuration(UpdateConfiguration {
            expected_revision: current.revision,
            configuration: updated,
        })
        .await
        .unwrap();
    numbered_pages(facade, t, "coarser thresholds", at.results, &every).await;
    walk(
        facade,
        t,
        "coarser thresholds, errors",
        at.results,
        json!({"analysis_id": every, "errors_only": true, "limit": 10}),
    )
    .await;

    // Similar positions.
    let flags = [
        ("default", json!({})),
        (
            "with the current match",
            json!({"include_current_match": true}),
        ),
        ("same dice", json!({"same_dice": true})),
        ("same score", json!({"same_score": true})),
        ("same cube", json!({"same_cube": true})),
        (
            "everything the same",
            json!({"include_current_match": true, "same_dice": true, "same_score": true,
                   "same_cube": true}),
        ),
    ];
    for (target, id) in &at.targets {
        for (name, fields) in &flags {
            let similar: SimilarQuery = serde_json::from_value(fields.clone()).unwrap();
            record(
                t,
                &format!("similar to {target}, {name}"),
                facade.find_similar_positions(*id, similar),
            )
            .await;
        }
    }
    for (name, id) in [
        ("a position in a competition", at.competing),
        ("a missing position", Uuid::from_u128(0xdead)),
    ] {
        record(
            t,
            &format!("similar to {name}"),
            facade.find_similar_positions(id, SimilarQuery::default()),
        )
        .await;
    }

    // The similar-practice history: rounds that tie on their completion
    // time, retries and refusals, read page by page.
    let round = |n: u128, minute: u32, losses: Value, retry: bool| {
        serde_json::from_value::<SaveSimilarPracticeSummary>(json!({
            "id": Uuid::from_u128(0x5100 + n),
            "completed_at": format!("2026-06-01T10:{minute:02}:00.123456Z"),
            "total_positions": 20,
            "losses": losses,
            "is_retry": retry,
        }))
        .unwrap()
    };
    for n in 0..30_u128 {
        let minute = if n % 4 == 0 { 7 } else { (n % 50) as u32 };
        let losses = json!([0.0, 0.012 * n as f64, 0.1, 0.0]);
        record(
            t,
            &format!("save round {n}"),
            facade.save_similar_practice_summary(round(n, minute, losses, n % 3 == 0)),
        )
        .await;
    }
    for (name, saved) in [
        (
            "save a round again",
            round(5, 5, json!([0.0, 0.06, 0.1, 0.0]), false),
        ),
        (
            "save a round with another summary",
            round(5, 5, json!([0.0]), false),
        ),
        ("save no losses", round(40, 1, json!([]), false)),
        ("save a negative loss", round(41, 1, json!([-0.1]), false)),
        (
            "save more losses than positions",
            round(42, 1, json!(vec![0.0; 21]), false),
        ),
    ] {
        record(t, name, facade.save_similar_practice_summary(saved)).await;
    }
    let mut before = None;
    for n in 1..=5 {
        let found = t.step(
            &format!("history page {n}"),
            facade.list_similar_practice_history(before).await,
        );
        before = found.ok().and_then(|page| page.next_cursor);
        if before.is_none() {
            break;
        }
    }
    record(
        t,
        "history before a missing round",
        facade.list_similar_practice_history(Some(Uuid::from_u128(0xdead))),
    )
    .await;
}

/// The rows this slice writes, on each store.
const TABLES: [(&str, &str, &str); 3] = [
    (
        "hit sets",
        "SELECT json_build_array(match_id::text, analysis_id, fingerprint)::text
         FROM review_hit_sets ORDER BY match_id, analysis_id",
        "SELECT json_array(nd_uuid(match_id), analysis_id, fingerprint)
         FROM review_hit_sets ORDER BY match_id, analysis_id",
    ),
    (
        "hits",
        "SELECT json_build_array(match_id::text, analysis_id, game_no, decision_no, checker, id,
             player, evaluated, round(equity_loss * 1000000)::bigint)::text
         FROM review_hits ORDER BY match_id, analysis_id, game_no, decision_no, checker, id",
        "SELECT json_array(nd_uuid(match_id), analysis_id, game_no, decision_no,
             json(CASE WHEN checker THEN 'true' ELSE 'false' END), id, player,
             json(CASE WHEN evaluated THEN 'true' ELSE 'false' END),
             CAST(round(equity_loss * 1000000) AS INTEGER))
         FROM review_hits ORDER BY match_id, analysis_id, game_no, decision_no, checker, id",
    ),
    (
        "practice summaries",
        "SELECT json_build_array(id::text, (extract(epoch FROM completed_at) * 1000000)::bigint,
             total_positions, scored_moves, missed_moves,
             round(total_equity_loss * 1000000000000)::bigint, is_retry)::text
         FROM similar_practice_summaries ORDER BY id",
        "SELECT json_array(nd_uuid(id), completed_at, total_positions, scored_moves,
             missed_moves, CAST(round(total_equity_loss * 1000000000000) AS INTEGER),
             json(CASE WHEN is_retry THEN 'true' ELSE 'false' END))
         FROM similar_practice_summaries ORDER BY id",
    ),
];

/// Run the scenario on PostgreSQL and on a library transferred from it, and
/// require the same answers and rows.
async fn compare(pool: PgPool) -> (parity::OnLibrary, Transcript, Seeded) {
    assert_eq!(SOURCES.len(), 8);
    seed(&pool).await;
    seed_catalog(&pool).await;
    seed_statistics(&pool).await;
    super::statistics_tests::analysed_job(
        &pool,
        10,
        ROLLOUTS,
        Some(1),
        1,
        &[(1, true)],
        "completed",
    )
    .await;
    let at = seeded(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let native: Vec<String> =
        sqlx::query_scalar("SELECT 'native:' || id::text FROM move_analyses WHERE job_id=$1")
            .bind(job(10))
            .fetch_all(&pool)
            .await
            .unwrap();
    let pair: Vec<String> = sqlx::query_scalar(
        "SELECT 'imported:' || id::text FROM primary_imported_analyses
        WHERE match_uuid=$1 AND game_no=1 AND source_move_no=2 ORDER BY kind='checker'",
    )
    .bind(at.rollouts)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(pair.len(), 2);
    assert_eq!(native.len(), 51);
    for facade in [&postgres, &library.facade] {
        mixed_sources(facade, at.rollouts, &native, &pair).await;
    }
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, &at)).await;
    for (name, sql, _) in TABLES {
        expected
            .step::<Vec<Value>>(name, Ok(rows_on_postgres(&pool, sql).await))
            .unwrap();
    }
    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, &at)).await;
    for (name, _, sql) in TABLES {
        let rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        found.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }
    parity::require_same(&found, &expected);
    (library, found, at)
}

fn step(found: &Transcript, name: &str) -> Value {
    found
        .steps()
        .iter()
        .find(|step| step["step"] == name)
        .unwrap_or_else(|| panic!("no step {name}"))["answer"]
        .clone()
}

/// The scenario reached the cases it is there for.
fn covered(found: &Transcript) {
    let ok = |name: &str| {
        let answer = step(found, name);
        assert!(answer.get("ok").is_some(), "{name}: {answer}");
        answer["ok"].clone()
    };
    let refused = |name: &str, kind: &str| {
        let answer = step(found, name);
        assert_eq!(answer["error"], kind, "{name}: {answer}");
    };
    let items = |name: &str| ok(name)["items"].as_array().unwrap().len();
    let label = "default thresholds";
    // Cursor walks run past one page; numbered pages count their totals.
    assert!(ok(&format!("{label}: a long match, page 2"))["items"].is_array());
    for name in ["every game", "a long match", "imported rollouts"] {
        let first = ok(&format!("{label}: {name}, numbered: page 1"));
        assert!(first["total"].as_i64().unwrap() > 30, "{name}: {first}");
        assert_eq!(items(&format!("{label}: {name}, numbered: page 1")), 10);
        assert_eq!(
            items(&format!("{label}: {name}, numbered: past the end")),
            0
        );
        assert!(
            items(&format!("{label}: {name}, from hits: errors")) > 0,
            "{name}"
        );
        assert!(
            items(&format!("{label}: {name}, from hits: cubes")) > 0,
            "{name}"
        );
    }
    assert_eq!(
        items(&format!("{label}: a position analysis, numbered: page 1")),
        1
    );
    let total = |name: &str| ok(name)["total"].as_i64().unwrap();
    assert_eq!(
        total("a changed cube rule: page 1"),
        total(&format!("{label}: every game, from hits: page 1"))
    );
    assert_eq!(
        total("a deleted hit: page 1"),
        total(&format!("{label}: a long match, from hits: page 1")) - 1
    );
    for (name, kind) in [
        ("a limit of 0", "UnprocessableEntity"),
        ("a page and a cursor", "UnprocessableEntity"),
        ("page 0", "UnprocessableEntity"),
        ("a garbled cursor", "UnprocessableEntity"),
        ("a cursor of other filters", "UnprocessableEntity"),
        ("an invalid kind", "UnprocessableEntity"),
        ("an invalid player", "UnprocessableEntity"),
        ("game 0", "UnprocessableEntity"),
        ("a missing game", "NotFound"),
        ("an unknown analysis", "UnprocessableEntity"),
        ("a match in a competition", "UnprocessableEntity"),
        ("a missing match", "NotFound"),
    ] {
        refused(&format!("refused: {name}"), kind);
    }
    refused(
        &format!("{label}: every game, numbered: over the limit"),
        "UnprocessableEntity",
    );
    // Similar positions: 50 hits, fewer under filters.
    for target in [
        "an opening",
        "a middle game",
        "a race",
        "a rollout position",
    ] {
        assert_eq!(
            items(&format!("similar to {target}, default")),
            50,
            "{target}"
        );
        let same = items(&format!("similar to {target}, everything the same"));
        assert!(same < 50, "{target}: {same}");
    }
    assert!(
        ok("similar to a middle game, default")["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["equity_loss"].is_number())
    );
    // The transcript numbers random ids; the seeded ones keep their value.
    let found = |name: &str| -> Vec<String> {
        ok(name)["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| hit["position"]["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let has = |name: &str, n: u128| found(name).contains(&similar(n).to_string());
    // A file imported again elsewhere is the current match; a collection
    // copy's source is, but a copy of its file elsewhere is not.
    assert!(!has("similar to a middle game, default", SAME_FILE));
    assert!(has(
        "similar to a middle game, with the current match",
        SAME_FILE
    ));
    assert_ne!(
        found("similar to a collection copy, default"),
        found("similar to a collection copy, with the current match")
    );
    assert!(has("similar to a collection copy, default", SAME_FILE));
    // The same score, seen from either side, and not at Crawford; the same
    // cube value, owned by the same side.
    for n in [SAME, MIRRORED, HIGHER_CUBE] {
        assert!(has("similar to an owned cube, same score", n), "{n}");
    }
    assert!(!has("similar to an owned cube, same score", CRAWFORD));
    for n in [SAME, MIRRORED, CRAWFORD] {
        assert!(has("similar to an owned cube, same cube", n), "{n}");
    }
    assert!(!has("similar to an owned cube, same cube", HIGHER_CUBE));
    // Money games match at any score.
    assert!(has("similar to a money game, same score", MONEY_SCORE));
    assert!(
        ok("similar to an owned cube, default")["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|hit| hit["match_name"] == "Similar variants")
    );
    refused(
        "similar to a position in a competition",
        "UnprocessableEntity",
    );
    refused("similar to a missing position", "NotFound");
    // The history.
    ok("save a round again");
    refused("save a round with another summary", "Conflict");
    refused("save no losses", "UnprocessableEntity");
    refused("save a negative loss", "UnprocessableEntity");
    refused("save more losses than positions", "UnprocessableEntity");
    assert_eq!(items("history page 1"), 25);
    assert_eq!(items("history page 2"), 5);
    assert_eq!(items("history before a missing round"), 0);
}

/// The pip band of a similar-positions scan reads the positions from
/// `positions_similar_pips_idx`.
async fn pip_band_uses_index(library: &parity::OnLibrary) {
    let plan = library
        .store()
        .read(|db| -> anyhow::Result<Vec<String>> {
            let sql = format!(
                "EXPLAIN QUERY PLAN {}",
                crate::similar_positions::sqlite::scan_sql(true)
            );
            let mut statement = db.prepare(&sql)?;
            let values: [&dyn rusqlite::ToSql; 10] = [
                &Uuid::nil().as_bytes().to_vec(),
                &false,
                &Uuid::nil().as_bytes().to_vec(),
                &None::<String>,
                &false,
                &false,
                &false,
                &10,
                &120,
                &130,
            ];
            let details = statement
                .query_map(values.as_slice(), |row| row.get::<_, String>(3))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(details)
        })
        .await
        .unwrap();
    assert!(
        plan.iter()
            .any(|step| step.contains("USING INDEX positions_similar_pips_idx")),
        "{plan:#?}"
    );
}

/// On a library a numbered page whose hit set is missing builds it, so the
/// next numbered page is read from it.
async fn numbered_page_builds_hits(library: &parity::OnLibrary, at: &Seeded) {
    let sets = || async {
        library
            .store()
            .read(|db| -> anyhow::Result<i64> {
                Ok(db.query_row("SELECT count(*) FROM review_hit_sets", [], |row| row.get(0))?)
            })
            .await
            .unwrap()
    };
    let before = sets().await;
    let every = format!("job:{}", job(1));
    execute_both(
        &library.facade,
        &format!("DELETE FROM review_hit_sets WHERE analysis_id = '{every}'"),
    )
    .await;
    assert_eq!(sets().await, before - 1);
    library
        .facade
        .list_review_decisions(at.results, query(json!({"analysis_id": every, "page": 2})))
        .await
        .unwrap();
    assert_eq!(sets().await, before);
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn review_pages_match_postgres(pool: PgPool) {
    let (library, found, at) = compare(pool).await;
    covered(&found);
    pip_band_uses_index(&library).await;
    numbered_page_builds_hits(&library, &at).await;
    library.close().await;
}
