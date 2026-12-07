//! Parity of learning reports and their AI assessments, on PostgreSQL and on
//! a library transferred from it. The answers of every call and the
//! assessment rows they leave behind are compared.
//!
//! The seed holds finished point sessions, a point session archived in a
//! snapshot, an ended money session archived game by game, a running money
//! session, and sessions that are not reports. The assessment worker runs
//! with a provider whose address differs from the job's, or on a deleted
//! report, so it never sends a request.

use super::{
    actions_tests::{rows_on_library, rows_on_postgres},
    parity::{self, MISSING_GNUBG, Transcript},
    study_tests::record,
};
use crate::{
    configuration::ConfigurationLocale,
    facade::BackendFacade,
    match_assessment::{AssessmentProvider, OPENAI_BASE_URL, ReasoningEffort},
    study::ReportQuery,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// A finished 5-point match with a valid SGF and an analysed decision.
const POINT: Uuid = Uuid::from_u128(0x101);
/// A finished point match without analysed decisions, against a named
/// NeonGammon opponent, saved at the same time as [`POINT`].
const UNANALYSED: Uuid = Uuid::from_u128(0x102);
/// A finished point session archived in [`SNAPSHOT`].
const ARCHIVED: Uuid = Uuid::from_u128(0x103);
const SNAPSHOT: Uuid = Uuid::from_u128(0x203);
/// An ended money session archived in three game snapshots.
const ENDED_MONEY: Uuid = Uuid::from_u128(0x104);
const MONEY_GAMES: [Uuid; 3] = [
    Uuid::from_u128(0x211),
    Uuid::from_u128(0x212),
    Uuid::from_u128(0x213),
];
/// A money session still running, whose first game has a review.
const RUNNING_MONEY: Uuid = Uuid::from_u128(0x105);
/// A session still being played, and a finished one without a review.
const PLAYING: Uuid = Uuid::from_u128(0x106);
const UNREVIEWED: Uuid = Uuid::from_u128(0x107);
const MATCH: Uuid = Uuid::from_u128(0x301);
/// A library match without a display name, of [`UNANALYSED`].
const UNNAMED_MATCH: Uuid = Uuid::from_u128(0x302);
const MISSING: Uuid = Uuid::from_u128(0x999);

const SGF: &str = "(;GM[6]FF[4]MI[length:5][ws:0][bs:0];W[31hefe];B[double];W[take];B[42qusu])";

fn review(analysed: bool) -> Value {
    let decisions = if analysed {
        json!([{
            "decision_no": 1, "checker_no": 1, "player": 0, "kind": "checker",
            "played": "8/5 6/5", "best": "8/5 6/5", "played_equity": 0.1,
            "best_equity": 0.1, "equity_loss": 0.0, "severity": "none",
            "dice": [3, 1], "evaluation_status": "evaluated"
        }])
    } else {
        json!([])
    };
    json!({
        "analysis_plies": 2, "assisted": true, "first_attempt_loss": 0.12,
        "final_choice_loss": 0.02, "first_attempt_count": 3, "retry_count": 1,
        "first_attempt_rating": 4.5, "first_attempt_rating_decisions": 3,
        "first_attempt_rating_method": "emg500", "first_attempt_rating_profile": "saved-profile",
        "independent_first_attempt_count": 2, "assisted_first_attempt_count": 1,
        "games": [{"engine": "test", "game_no": 1, "decisions": decisions}]
    })
}

/// A finished session's state.
fn session(id: Uuid, version: i64) -> Value {
    let board = [0; 26];
    crate::play::test_session_json(
        id,
        json!({
            "version": version, "human_player": 0, "human_name": "Archive learner",
            "match_length": 5, "bearoff_direction": "right",
            "engine": {"id": "gnubg", "version": "saved engine", "plies": 1},
            "phase": "match_over", "can_double": false, "legal_moves": [],
            "history": [
                {"player": 0, "dice": [3, 1], "notation": "8/5 6/5"},
                {"player": 1, "dice": [], "notation": "double"},
                {"player": 0, "dice": [], "notation": "take"},
                {"player": 1, "dice": [4, 2], "notation": "8/4 6/4"}
            ],
            "scores": [5, 3], "game_no": 2, "winner": 0,
            "position": {"id": id, "match_uuid": id, "ordinal": 0, "game_no": 2, "ply": 0,
                "player": 0, "dice": [], "board": board, "position_id": "4HPwATDgc/ABMA",
                "gnubg_match_id": "cAgAAAAAAAAA", "notation": ""},
            "play_mode": "tutor", "review": review(true)
        }),
    )
}

/// `state` saved as a session at `second` past the seed's start.
async fn insert_session(pool: &PgPool, state: &Value, sgf: &str, second: i32) {
    let id: Uuid = state["id"].as_str().unwrap().parse().unwrap();
    sqlx::query(
        "INSERT INTO play_sessions (id, state, gnubg_path, sgf, native_id, created_at, updated_at)
         VALUES ($1, $2, '/unavailable', $3, 'saved',
             '2026-01-01'::timestamptz + $4 * interval '1 second',
             '2026-01-02'::timestamptz + $4 * interval '1 second')",
    )
    .bind(id)
    .bind(state)
    .bind(sgf)
    .bind(second)
    .execute(pool)
    .await
    .unwrap();
}

async fn insert_snapshot(
    pool: &PgPool,
    id: Uuid,
    session: Uuid,
    game: i32,
    state: &Value,
    library_match: Option<Uuid>,
    second: i32,
) {
    sqlx::query(
        "INSERT INTO study_report_snapshots
             (id, session_id, game_no, library_match_id, state, sgf, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6,
             '2026-01-01'::timestamptz + $7 * interval '1 second',
             '2026-01-02'::timestamptz + $7 * interval '1 second')",
    )
    .bind(id)
    .bind(session)
    .bind(game)
    .bind(library_match)
    .bind(state)
    .bind(SGF)
    .bind(second)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_reports(pool: &PgPool) {
    for (id, name) in [(MATCH, "Learning match"), (UNNAMED_MATCH, "")] {
        sqlx::query(
            "INSERT INTO matches (id, filename, format, sha256, white, black, match_length,
                 position_count, original, sgf, display_name)
             VALUES ($1, 'learning.sgf', 'sgf', $2, 'Learner', 'GNUbg', 5, 0, ''::bytea, '', $3)",
        )
        .bind(id)
        .bind(id.to_string())
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    }

    insert_session(pool, &session(POINT, 7), SGF, 10).await;
    sqlx::query("UPDATE play_sessions SET library_match_id = $1 WHERE id = $2")
        .bind(MATCH)
        .bind(POINT)
        .execute(pool)
        .await
        .unwrap();

    let mut unanalysed = session(UNANALYSED, 3);
    unanalysed["review"] = review(false);
    unanalysed["review"]["first_attempt_rating"] = Value::Null;
    unanalysed["review"]["assisted"] = json!(false);
    unanalysed["engine"] = json!({"id": "neongammon", "version": "NeonGammon 4.1.1", "plies": 2});
    unanalysed["opponent_name"] = json!("Sparring partner");
    unanalysed["play_mode"] = json!("competition");
    insert_session(pool, &unanalysed, "invalid sgf deliberately", 10).await;
    sqlx::query("UPDATE play_sessions SET library_match_id = $1 WHERE id = $2")
        .bind(UNNAMED_MATCH)
        .bind(UNANALYSED)
        .execute(pool)
        .await
        .unwrap();
    // A completed assessment of an earlier version of the point report.
    sqlx::query(
        "INSERT INTO match_assessments (id, report_id, report_version, language, prompt_version,
             model, status, result)
         VALUES ($1, $2, 6, 'en', 1, 'earlier-model', 'completed',
             '{\"summary\": \"Earlier\", \"next_match_focus\": \"Focus\", \"topics\": [],
               \"key_decisions\": [], \"training\": [], \"limitations\": []}')",
    )
    .bind(Uuid::from_u128(0x401))
    .bind(POINT)
    .execute(pool)
    .await
    .unwrap();

    // The live session moved on to version 5; its report stays at 4.
    insert_session(pool, &session(ARCHIVED, 5), SGF, 30).await;
    insert_snapshot(
        pool,
        SNAPSHOT,
        ARCHIVED,
        0,
        &session(ARCHIVED, 4),
        Some(MATCH),
        20,
    )
    .await;

    let money = |id: Uuid, game: i64, scores: Value| {
        let mut state = session(id, 2);
        state["match_length"] = json!(0);
        state["game_no"] = json!(game);
        state["scores"] = scores;
        state["review"] = review(game == 1);
        state
    };
    let mut ended = money(ENDED_MONEY, 3, json!([10, 6]));
    ended["money_session_ended"] = json!(true);
    ended["review"] = Value::Null;
    insert_session(pool, &ended, SGF, 0).await;
    for (id, game, scores, second) in [
        (MONEY_GAMES[0], 1, json!([3, 0]), 5),
        (MONEY_GAMES[1], 2, json!([3, 6]), 15),
        (MONEY_GAMES[2], 3, json!([8, 6]), 40),
    ] {
        let state = money(ENDED_MONEY, game.into(), scores);
        insert_snapshot(pool, id, ENDED_MONEY, game, &state, None, second).await;
    }
    let mut running = money(RUNNING_MONEY, 1, json!([0, 2]));
    running["money_session_ended"] = json!(false);
    insert_session(pool, &running, SGF, 25).await;

    let mut playing = session(PLAYING, 1);
    playing["phase"] = json!("move");
    insert_session(pool, &playing, SGF, 50).await;
    let mut unreviewed = session(UNREVIEWED, 1);
    unreviewed["review"] = Value::Null;
    insert_session(pool, &unreviewed, SGF, 60).await;
}

fn query(limit: Option<i64>, after: Option<&str>, group_by: Option<&str>) -> ReportQuery {
    ReportQuery {
        limit,
        after: after.map(str::to_owned),
        group_by: group_by.map(str::to_owned),
    }
}

/// Walk every page of `limit` reports, grouped or not, and return the ids in
/// page order.
async fn walk(
    facade: &BackendFacade,
    t: &mut Transcript,
    limit: i64,
    group_by: Option<&str>,
) -> Vec<Uuid> {
    let mut after: Option<String> = None;
    let mut ids = Vec::new();
    loop {
        let page = record(
            t,
            &format!("page of {limit}, grouped by {group_by:?}"),
            facade
                .list_study_reports(query(Some(limit), after.as_deref(), group_by))
                .await,
        )
        .unwrap();
        ids.extend(page.items.iter().map(|report| report.id));
        match page.next_cursor {
            Some(cursor) => after = Some(cursor),
            None => return ids,
        }
    }
}

fn provider(base_url: &str, effort: ReasoningEffort) -> AssessmentProvider {
    AssessmentProvider::from_settings(base_url, "test-model", effort, "test-key".into()).unwrap()
}

/// Run one claim of the assessment worker.
async fn run_worker(facade: &BackendFacade, t: &mut Transcript, name: &str) {
    let claimed = crate::match_assessment::run_one(facade.state())
        .await
        .unwrap();
    t.step::<bool>(name, Ok(claimed)).unwrap();
}

/// Run `postgres` on PostgreSQL or `library` on the library.
async fn execute(facade: &BackendFacade, postgres: &str, library: &'static str) {
    let state = facade.state();
    match state.library() {
        Some(store) => store
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute_batch(library)?;
                Ok(())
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

const ASSESSMENTS: (&str, &str) = (
    "SELECT jsonb_build_object('report', replace(report_id::text, '-', ''),
         'version', report_version, 'language', language, 'prompt', prompt_version,
         'model', model, 'status', status, 'result', result, 'error', error_code,
         'leased', lease_token IS NOT NULL, 'lease_until', lease_until IS NOT NULL,
         'base_url', provider_base_url, 'effort', reasoning_effort)::text
     FROM match_assessments ORDER BY report_id, language",
    "SELECT json_object('report', lower(hex(report_id)),
         'version', report_version, 'language', language, 'prompt', prompt_version,
         'model', model, 'status', status, 'result', json(result), 'error', error_code,
         'leased', json(iif(lease_token IS NOT NULL, 'true', 'false')),
         'lease_until', json(iif(lease_until IS NOT NULL, 'true', 'false')),
         'base_url', provider_base_url, 'effort', reasoning_effort)
     FROM match_assessments ORDER BY report_id, language",
);

async fn assessments(facade: &BackendFacade, t: &mut Transcript, name: &str) {
    let state = facade.state();
    let rows = match state.library() {
        Some(library) => library
            .read(|db| -> anyhow::Result<_> { Ok(rows_on_library(db, ASSESSMENTS.1)?) })
            .await
            .unwrap(),
        None => rows_on_postgres(state.reference_pool(), ASSESSMENTS.0).await,
    };
    t.step::<Vec<Value>>(name, Ok(rows)).unwrap();
}

async fn reports(facade: &BackendFacade, t: &mut Transcript) {
    let flat = record(
        t,
        "every report",
        facade.list_study_reports(ReportQuery::default()).await,
    )
    .unwrap();
    let ids: Vec<Uuid> = flat.items.iter().map(|report| report.id).collect();
    // Newest first; a snapshot replaces its session, and ties go by id.
    assert_eq!(
        ids,
        [
            MONEY_GAMES[2],
            RUNNING_MONEY,
            SNAPSHOT,
            MONEY_GAMES[1],
            UNANALYSED,
            POINT,
            MONEY_GAMES[0]
        ]
    );
    let grouped = record(
        t,
        "every report by session",
        facade
            .list_study_reports(query(None, None, Some("session")))
            .await,
    )
    .unwrap();
    let ids: Vec<Uuid> = grouped.items.iter().map(|report| report.id).collect();
    assert_eq!(
        ids,
        [
            MONEY_GAMES[0],
            MONEY_GAMES[1],
            MONEY_GAMES[2],
            RUNNING_MONEY,
            SNAPSHOT,
            UNANALYSED,
            POINT
        ]
    );
    // Pages of one report split the two reports saved at the same time.
    for (limit, group_by) in [
        (1, None),
        (2, None),
        (3, None),
        (1, Some("session")),
        (2, Some("session")),
    ] {
        let walked = walk(facade, t, limit, group_by).await;
        assert_eq!(walked.len(), 7, "{limit} {group_by:?}");
    }
    let flat_cursor = facade
        .list_study_reports(query(Some(1), None, None))
        .await
        .unwrap()
        .next_cursor
        .unwrap();
    for (name, query) in [
        ("no reports", query(Some(0), None, None)),
        ("too many reports", query(Some(101), None, None)),
        ("unknown grouping", query(None, None, Some("game"))),
        ("garbled cursor", query(None, Some("garbage"), None)),
        (
            "cursor of another grouping",
            query(None, Some(&flat_cursor), Some("session")),
        ),
    ] {
        record(t, name, facade.list_study_reports(query).await)
            .map(drop)
            .expect_err("refused");
    }

    for id in [
        POINT,
        UNANALYSED,
        SNAPSHOT,
        RUNNING_MONEY,
        MONEY_GAMES[0],
        MONEY_GAMES[2],
    ] {
        record(t, "report", facade.get_study_report(id).await).unwrap();
    }
    // A session with a snapshot is read through the snapshot only.
    for id in [ARCHIVED, ENDED_MONEY, PLAYING, UNREVIEWED, MISSING] {
        record(t, "no report", facade.get_study_report(id).await)
            .map(drop)
            .expect_err("refused");
    }

    record(t, "history", facade.study_report_history(POINT, 7).await).unwrap();
    record(
        t,
        "snapshot history",
        facade.study_report_history(SNAPSHOT, 4).await,
    )
    .unwrap();
    record(
        t,
        "history of another version",
        facade.study_report_history(POINT, 6).await,
    )
    .map(drop)
    .expect_err("refused");
    record(
        t,
        "snapshot history at its session's version",
        facade.study_report_history(SNAPSHOT, 5).await,
    )
    .map(drop)
    .expect_err("refused");
    record(
        t,
        "history of an invalid record",
        facade.study_report_history(UNANALYSED, 3).await,
    )
    .map(drop)
    .expect_err("refused");
    record(
        t,
        "history of no report",
        facade.study_report_history(MISSING, 1).await,
    )
    .map(drop)
    .expect_err("refused");
}

async fn assessment_jobs(facade: &BackendFacade, t: &mut Transcript) {
    let state = facade.state();
    let (de, en) = (ConfigurationLocale::De, ConfigurationLocale::En);
    let example = "https://example.invalid/v1";
    state.set_desktop_assessment_provider(Some(provider(example, ReasoningEffort::Max)));
    for (name, id) in [
        ("ready", POINT),
        ("ready snapshot", SNAPSHOT),
        ("no analysed decision", UNANALYSED),
        ("money", RUNNING_MONEY),
    ] {
        record(t, name, facade.get_match_assessment(id, en.clone()).await).unwrap();
    }
    record(
        t,
        "assessment of no report",
        facade.get_match_assessment(MISSING, en.clone()).await,
    )
    .map(drop)
    .expect_err("refused");
    for (name, id, version) in [
        ("start an old version", POINT, 6),
        ("start without analysed decisions", UNANALYSED, 3),
        ("start a money game", RUNNING_MONEY, 2),
        ("start no report", MISSING, 1),
    ] {
        record(
            t,
            name,
            facade.start_match_assessment(id, en.clone(), version).await,
        )
        .map(drop)
        .expect_err("refused");
    }
    let queued = record(
        t,
        "start",
        facade.start_match_assessment(POINT, de.clone(), 7).await,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&queued.job.unwrap().status).unwrap(),
        "queued"
    );
    record(
        t,
        "start again",
        facade.start_match_assessment(POINT, de.clone(), 7).await,
    )
    .unwrap();
    record(
        t,
        "start in English",
        facade.start_match_assessment(POINT, en.clone(), 7).await,
    )
    .unwrap();
    assessments(facade, t, "queued").await;

    // The provider changed its address: the oldest job fails unsent.
    state.set_desktop_assessment_provider(Some(provider(OPENAI_BASE_URL, ReasoningEffort::Xhigh)));
    run_worker(facade, t, "claim the German job").await;
    let failed = record(
        t,
        "failed",
        facade.get_match_assessment(POINT, de.clone()).await,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&failed.job.unwrap().error).unwrap(),
        "not_configured"
    );
    // Starting a failed job queues it again with the new provider.
    record(
        t,
        "start the failed job",
        facade.start_match_assessment(POINT, de.clone(), 7).await,
    )
    .unwrap();
    run_worker(facade, t, "claim the English job").await;
    assessments(facade, t, "requeued").await;

    // The report is gone before the worker reads it.
    execute(
        facade,
        &format!("DELETE FROM play_sessions WHERE id = '{POINT}'"),
        "DELETE FROM play_sessions WHERE id = x'00000000000000000000000000000101'",
    )
    .await;
    run_worker(facade, t, "claim the requeued job").await;
    run_worker(facade, t, "claim nothing").await;
    assessments(facade, t, "source gone").await;

    // A worker stopped while it held the job.
    record(
        t,
        "start the snapshot",
        facade.start_match_assessment(SNAPSHOT, en.clone(), 4).await,
    )
    .unwrap();
    execute(
        facade,
        "UPDATE match_assessments SET status = 'running', lease_token = gen_random_uuid(),
             lease_until = now() - interval '1 second' WHERE status = 'queued'",
        "UPDATE match_assessments SET status = 'running', lease_token = randomblob(16),
             lease_until = 0 WHERE status = 'queued'",
    )
    .await;
    run_worker(facade, t, "recover the stopped job").await;
    let interrupted = record(
        t,
        "interrupted",
        facade.get_match_assessment(SNAPSHOT, en.clone()).await,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&interrupted.job.unwrap().error).unwrap(),
        "interrupted"
    );

    // A completed job is kept by a new start.
    execute(
        facade,
        "UPDATE match_assessments SET status = 'completed', error_code = NULL,
             result = '{\"summary\": \"Saved\", \"next_match_focus\": \"Focus\", \"topics\": [],
                 \"key_decisions\": [], \"training\": [], \"limitations\": []}'
         WHERE error_code = 'interrupted'",
        "UPDATE match_assessments SET status = 'completed', error_code = NULL,
             result = '{\"summary\": \"Saved\", \"next_match_focus\": \"Focus\", \"topics\": [],
                 \"key_decisions\": [], \"training\": [], \"limitations\": []}'
         WHERE error_code = 'interrupted'",
    )
    .await;
    let completed = record(
        t,
        "start the completed job",
        facade.start_match_assessment(SNAPSHOT, en.clone(), 4).await,
    )
    .unwrap();
    assert_eq!(completed.job.unwrap().result.unwrap().summary, "Saved");
    assessments(facade, t, "completed").await;
}

#[sqlx::test(migrator = "crate::schema_migrations::MIGRATOR")]
#[cfg_attr(
    not(feature = "postgres-reference"),
    ignore = "requires the legacy PostgreSQL test server"
)]
async fn reports_and_assessments_match_postgres(pool: PgPool) {
    seed_reports(&pool).await;
    parity::compare_transferred(
        pool,
        MISSING_GNUBG,
        |state| state,
        async |facade, t| {
            reports(facade, t).await;
            assessment_jobs(facade, t).await;
        },
    )
    .await;
}
