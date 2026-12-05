//! Parity of analysis statistics: the statistics of a match job, of a match's
//! chosen analysis and of its games, the checker marks of a game, and the
//! batch review they read, on PostgreSQL and on a library transferred from it.

use super::{
    browse_tests::{self, SOURCES, seed},
    catalog_tests::seed_catalog,
    match_analysis_tests::removed_source_copy,
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    analysis_statistics::catalog::CatalogStatisticsQuery,
    configuration::{ErrorThresholds, InitializeConfiguration, ProfileConfiguration},
    domain_error::DomainError,
    facade::BackendFacade,
    match_analysis::{AnalyzedGame, Decision},
    model::{MatchAnalysisSummary, PlayerAnalysisSummary, Position},
    move_assessments::{MoveAssessmentQuery, after_play, rounded_loss},
    move_catalog::StoredMove,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

/// A job the seed adds.
pub(super) fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xf0 + n)
}

/// A position analysis of the catalog seed.
pub(super) fn position_job(n: u128) -> Uuid {
    Uuid::from_u128(0xd0 + n)
}

pub(super) fn by_name(name: &str) -> String {
    format!("(SELECT id FROM matches WHERE filename = '{name}')")
}

pub(super) const RESULTS: &str = "game-results-match.sgf";
pub(super) const GNUBG: &str = "WC2014.gnubg.sgf";
/// A match in an unfinished competition, see the browse seed.
pub(super) const COMPETITION: &str = "WC2014.xg";
pub(super) const ROLLOUTS: &str = "xg-rollout.xg";
pub(super) const HEDGEHOG: &str = "hedgehog-cdf-analyzed.ogxm";
/// The match whose game catalog the seed removes.
const UNCATALOGED: &str = "rollout-54.sgf";
/// A match without analyses of any kind.
const UNANALYSED: &str = "analysis-game1.sgf";
/// The collection-only copy of the tutorial match.
pub(super) const REMOVED: u128 = 0xf0de;

/// A checker decision of `position`, the `index`th of its game: forced when
/// it cannot move, otherwise evaluated with one of a spread of losses, one
/// of them on the default large-blunder threshold, or, now and then,
/// unavailable with a loss no grade counts. It plays and recommends the
/// recorded play, so review accepts it; its grade is the default thresholds'
/// one.
fn checker(index: usize, position: &Position) -> Decision {
    const LOSSES: [f64; 8] = [0.0, 0.012, 0.035, 0.07, 0.11, 0.12, 0.18, 0.42];
    let (status, played, best, loss) = if after_play(position, "Cannot move").is_some() {
        ("forced", Some(0.2), Some(0.2), 0.0)
    } else if index % 11 == 7 {
        ("unavailable", None, None, LOSSES[index % 4 + 4])
    } else {
        let loss = LOSSES[index % LOSSES.len()];
        (
            "evaluated",
            Some(0.5 - loss),
            Some(0.5),
            rounded_loss(0.5 - loss, 0.5).unwrap(),
        )
    };
    Decision {
        decision_no: 0,
        checker_no: Some(index as i32 + 1),
        player: position.player,
        kind: "checker".into(),
        played: position.notation.clone(),
        best: position.notation.clone(),
        played_equity: played,
        best_equity: best,
        equity_loss: loss,
        severity: grade(status, loss),
        dice: Some([position.dice[0], position.dice[1]]),
        evaluation_status: status.into(),
        checker_candidates: Vec::new(),
        cube_evaluation: None,
    }
}

/// A cube decision of `player` that played `played`, losing `loss`; before
/// a roll it names the checker play `checker_no` that follows.
fn cube(player: i32, played: &str, loss: f64, checker_no: Option<i32>) -> Decision {
    let loss = rounded_loss(0.4 - loss, 0.4).unwrap();
    Decision {
        decision_no: 0,
        checker_no,
        player,
        kind: "cube".into(),
        played: played.into(),
        best: if loss > 0.0 { "Double, take" } else { played }.into(),
        played_equity: Some(0.4 - loss),
        best_equity: Some(0.4),
        equity_loss: loss,
        severity: grade("evaluated", loss),
        dice: None,
        evaluation_status: "evaluated".into(),
        checker_candidates: Vec::new(),
        cube_evaluation: None,
    }
}

/// The grade the default thresholds give an evaluated `loss`.
fn grade(status: &str, loss: f64) -> String {
    if status == "evaluated" {
        ErrorThresholds::default().classify(loss).as_str().into()
    } else {
        "none".into()
    }
}

/// Game `game_no` of `name` as an engine analyses it: a decision for each
/// source event in order (each checker play, each explicit cube action),
/// with a decision not to double before every fifth roll.
async fn analysed(pool: &PgPool, name: &str, game_no: i32, cube_enabled: bool) -> AnalyzedGame {
    let positions: Vec<Position> = sqlx::query_as(&format!(
        "SELECT * FROM positions WHERE match_uuid = {} AND game_no = $1 ORDER BY ordinal",
        by_name(name)
    ))
    .bind(game_no)
    .fetch_all(pool)
    .await
    .unwrap();
    let events: Vec<StoredMove> = sqlx::query_as(&format!(
        "SELECT * FROM match_moves WHERE match_uuid = {} AND game_no = $1 ORDER BY move_no",
        by_name(name)
    ))
    .bind(game_no)
    .fetch_all(pool)
    .await
    .unwrap();
    let mut checkers = positions.iter().enumerate();
    let mut decisions = Vec::new();
    for event in &events {
        match event.kind.as_str() {
            "checker" => {
                let (index, position) = checkers.next().expect("a position for each checker play");
                assert_eq!(event.position_uuid, Some(position.id));
                if index % 5 == 3 {
                    let loss = if index % 10 == 3 { 0.0 } else { 0.05 };
                    decisions.push(cube(position.player, "no double", loss, Some(position.ply)));
                }
                decisions.push(checker(index, position));
            }
            "cube" => decisions.push(cube(event.player, &event.notation, 0.02, None)),
            _ => {}
        }
    }
    assert!(checkers.next().is_none(), "{name} game {game_no}");
    for (n, decision) in decisions.iter_mut().enumerate() {
        decision.decision_no = n as i32 + 1;
    }
    AnalyzedGame {
        cube_enabled,
        engine: "GNU Backgammon fixture".into(),
        game_no,
        decisions,
        statistics: None,
    }
}

/// A match job of `name` (of game `game_no`, or of all `total` games) whose
/// `games` the worker analysed and checkpointed, each with its cube rule, and
/// that then ended with `status`.
async fn analysed_job(
    pool: &PgPool,
    n: u128,
    name: &str,
    game_no: Option<i32>,
    total: i32,
    games: &[(i32, bool)],
    status: &str,
) {
    let token = Uuid::from_u128(0xf100 + n);
    sqlx::query(&format!(
        "INSERT INTO jobs (id, match_uuid, kind, plies, status, attempts, lease_token,
             lease_until, total_games, completed_games, game_no, engine_config, created_at)
         VALUES ($1, {}, 'match', 2, 'running', 1, $2, now() + interval '1 day', $3, 0, $4,
             $5, timestamptz '2026-05-01 08:00:00+00' + $6 * interval '1 minute')",
        by_name(name)
    ))
    .bind(job(n))
    .bind(token)
    .bind(total)
    .bind(game_no)
    .bind(format!("f{n}"))
    .bind(n as i32)
    .execute(pool)
    .await
    .unwrap();
    let running = crate::store::get_job(pool, job(n)).await.unwrap().unwrap();
    let moves: i64 = sqlx::query_scalar(&format!(
        "SELECT count(*) FROM positions WHERE match_uuid = {} AND ($1::integer IS NULL OR game_no = $1)",
        by_name(name)
    ))
    .bind(game_no)
    .fetch_one(pool)
    .await
    .unwrap();
    let mut summary = MatchAnalysisSummary {
        engine: "GNU Backgammon fixture".into(),
        plies: 2,
        total_games: total,
        completed_games: 0,
        total_moves: moves as i32,
        analyzed_moves: 0,
        players: [
            PlayerAnalysisSummary::default(),
            PlayerAnalysisSummary {
                player: 1,
                ..Default::default()
            },
        ],
        performance_rating: None,
    };
    for &(game, cube_enabled) in games {
        let analysed = analysed(pool, name, game, cube_enabled).await;
        crate::match_jobs::checkpoint(pool, &running, token, &analysed, &mut summary, None)
            .await
            .unwrap_or_else(|error| panic!("{name} game {game}: {error:#}"));
    }
    sqlx::query(
        "UPDATE jobs SET status = $2, lease_token = NULL, lease_until = NULL WHERE id = $1",
    )
    .bind(job(n))
    .bind(status)
    .execute(pool)
    .await
    .unwrap();
}

/// Add to the browse and catalog seeds match jobs that the worker analysed
/// with realistic decisions: every game of the results match (one game
/// evaluated with the cube although its rule is cubeless), one game of it,
/// a failed job with two games whose first checkpoint predates game
/// summaries and that holds decisions of a game it never checkpointed, and a
/// job missing one saved decision; every game of a long match, more than one
/// scan batch; a job of a match without a game catalog; jobs in an unfinished
/// competition, of an earlier source revision and of a removed source; and
/// imported records of a later game of the rollout match, one by another
/// engine and one whose position was deleted.
pub(super) async fn seed_statistics(pool: &PgPool) {
    sqlx::query(&format!(
        "UPDATE match_games SET cube_enabled = false WHERE match_uuid = {} AND game_no IN (3, 4)",
        by_name(RESULTS)
    ))
    .execute(pool)
    .await
    .unwrap();
    let every: Vec<(i32, bool)> = (1..=6).map(|game| (game, game != 4)).collect();
    analysed_job(pool, 1, RESULTS, None, 6, &every, "completed").await;
    analysed_job(pool, 2, RESULTS, Some(2), 1, &[(2, true)], "completed").await;
    analysed_job(pool, 3, RESULTS, None, 6, &every[..2], "failed").await;
    analysed_job(pool, 4, RESULTS, None, 6, &every, "completed").await;
    analysed_job(pool, 9, UNCATALOGED, None, 1, &[(1, true)], "completed").await;
    let long: i32 = sqlx::query_scalar(&format!(
        "SELECT count(*)::integer FROM match_games WHERE match_uuid = {}",
        by_name(GNUBG)
    ))
    .fetch_one(pool)
    .await
    .unwrap();
    let long_games: Vec<(i32, bool)> = (1..=long).map(|game| (game, true)).collect();
    analysed_job(pool, 8, GNUBG, None, long, &long_games, "completed").await;
    let finished = |n: u128, name: &str| {
        format!(
            "INSERT INTO jobs (id, match_uuid, kind, plies, status, total_games, completed_games,
                 engine_config, created_at)
             VALUES ('{}', {}, 'match', 2, 'completed', 1, 1, 'f{n}',
                 timestamptz '2026-05-02 08:00:00+00')",
            job(n),
            by_name(name)
        )
    };
    // A catalogued match without analyses of any kind.
    let unanalysed: Uuid = sqlx::query_scalar(&format!("SELECT {}", by_name(UNANALYSED)))
        .fetch_one(pool)
        .await
        .unwrap();
    crate::move_catalog::ensure_catalog(pool, unanalysed)
        .await
        .unwrap();
    crate::imported_analysis::ensure_catalog(pool, unanalysed)
        .await
        .unwrap();
    for sql in [
        format!("DELETE FROM imported_analyses WHERE match_uuid = '{unanalysed}'"),
        // The first checkpoint of the failed job predates game summaries.
        format!(
            "UPDATE match_analysis_games SET summary = NULL WHERE job_id = '{}' AND game_no = 1",
            job(3)
        ),
        // The long match's checkpoints predate game summaries, so its game
        // statistics come from its decision totals.
        format!(
            "UPDATE match_analysis_games SET summary = NULL WHERE job_id = '{}'",
            job(8)
        ),
        // One decision of the long match's first game is gone, which moves
        // the end of its review's first scan batch onto a checker play.
        format!(
            "DELETE FROM move_analyses WHERE id = (SELECT min(id) FROM move_analyses
                 WHERE job_id = '{}' AND game_no = 1)",
            job(8)
        ),
        // The failed job holds decisions of a game it never checkpointed.
        format!(
            "INSERT INTO move_analyses (job_id, position_uuid, game_no, decision_no, player, kind,
                 equity_loss, data)
             SELECT '{}', position_uuid, game_no, decision_no, player, kind, equity_loss, data
             FROM move_analyses WHERE job_id = '{}' AND game_no = 3",
            job(3),
            job(1)
        ),
        // The position of a reviewable imported checker record of a later
        // game was deleted.
        format!(
            "UPDATE imported_analyses SET position_uuid = NULL WHERE id = (
                 SELECT id FROM imported_analyses
                 WHERE match_uuid = {} AND game_no > 1 AND kind = 'checker'
                     AND position_uuid IS NOT NULL AND imported_analysis_has_values(data)
                 ORDER BY source_ordinal DESC LIMIT 1)",
            by_name(ROLLOUTS)
        ),
        // A later game of the rollout match was analysed by another engine.
        format!(
            "UPDATE imported_analyses SET data = jsonb_set(data, '{{engine}}', '\"Seeded engine\"')
             WHERE id = (
                 SELECT id FROM imported_analyses
                 WHERE match_uuid = {} AND game_no > 1 AND kind = 'checker'
                     AND position_uuid IS NOT NULL AND imported_analysis_has_values(data)
                 ORDER BY source_ordinal LIMIT 1)",
            by_name(ROLLOUTS)
        ),
        // One saved decision of the fifth game is gone.
        format!(
            "DELETE FROM move_analyses WHERE id = (SELECT min(id) FROM move_analyses
                 WHERE job_id = '{}' AND game_no = 5 AND kind = 'checker')",
            job(4)
        ),
        // A match imported before the game catalog existed.
        format!(
            "DELETE FROM match_games WHERE match_uuid = {}",
            by_name(UNCATALOGED)
        ),
        format!("UPDATE matches SET games_cataloged = false WHERE filename = '{UNCATALOGED}'"),
        finished(5, COMPETITION),
        finished(6, RESULTS),
        format!(
            "UPDATE jobs SET source_revision = source_revision + 1 WHERE id = '{}'",
            job(6)
        ),
        removed_source_copy(Uuid::from_u128(REMOVED)),
        finished(7, "removed-source.bgf"),
    ] {
        sqlx::query(&sql)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
}

/// What the scenario needs to know about the seeded database.
struct Seeded {
    results: Uuid,
    gnubg: Uuid,
    competition: Uuid,
    rollouts: Uuid,
    hedgehog: Uuid,
    tutorial: Uuid,
    uncataloged: Uuid,
    /// A match without analyses of any kind.
    unanalysed: Uuid,
    /// The game of the catalog seed's analysed position.
    position_game: i32,
    hedgehog_games: i32,
}

async fn seeded(pool: &PgPool) -> Seeded {
    let id = |name: &'static str| async move {
        sqlx::query_scalar::<_, Uuid>(&format!("SELECT {}", by_name(name)))
            .fetch_one(pool)
            .await
            .unwrap()
    };
    Seeded {
        results: id(RESULTS).await,
        gnubg: id(GNUBG).await,
        competition: id(COMPETITION).await,
        rollouts: id(ROLLOUTS).await,
        hedgehog: id(HEDGEHOG).await,
        tutorial: id("tutorial.bgf").await,
        uncataloged: id(UNCATALOGED).await,
        unanalysed: id(UNANALYSED).await,
        position_game: sqlx::query_scalar(
            "SELECT p.game_no FROM jobs j JOIN positions p ON p.id = j.position_uuid
             WHERE j.id = $1",
        )
        .bind(position_job(1))
        .fetch_one(pool)
        .await
        .unwrap(),
        hedgehog_games: sqlx::query_scalar(&format!(
            "SELECT count(*)::integer FROM match_games WHERE match_uuid = {}",
            by_name(HEDGEHOG)
        ))
        .fetch_one(pool)
        .await
        .unwrap(),
    }
}

fn analysis(id: Uuid) -> Option<String> {
    Some(format!("job:{id}"))
}

fn imported(id: Uuid) -> Option<String> {
    Some(format!("imported:{id}"))
}

async fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    work: impl std::future::Future<Output = Result<T, DomainError>>,
) {
    let _ = t.step(name, work.await);
}

/// The batch review of `analysis_id` of match `id`, as statistics and
/// checker marks read it, on the store `facade` runs on.
async fn all_review(
    facade: &BackendFacade,
    id: Uuid,
    analysis_id: &str,
    game_no: Option<i32>,
    kind: Option<&str>,
) -> Result<Vec<crate::review_decisions::ReviewDecision>, DomainError> {
    let state = facade.state();
    let (key, kind) = (analysis_id.to_owned(), kind.map(str::to_owned));
    match state.library() {
        Some(library) => {
            crate::review_decisions::sqlite::require_cataloged(library, id).await?;
            Ok(library
                .read(move |db| {
                    crate::review_decisions::sqlite::all_review(db, id, &key, game_no, kind)
                })
                .await?)
        }
        None => {
            let mut connection = state.pool.acquire().await.map_err(anyhow::Error::from)?;
            Ok(crate::review_decisions::load_all_review_on(
                &mut connection,
                id,
                &key,
                game_no,
                kind,
            )
            .await?)
        }
    }
}

/// Thresholds that grade differently from the defaults the seeded decisions
/// were graded with, and leave the smallest seeded loss ungraded.
pub(super) fn coarser() -> ErrorThresholds {
    ErrorThresholds {
        questionable: 0.02,
        error: 0.05,
        blunder: 0.1,
        large_blunder: 0.15,
    }
}

/// The configuration fixture's base profile with `thresholds`.
pub(super) fn configuration(thresholds: ErrorThresholds) -> ProfileConfiguration {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/configuration-normalization.json"
    ))
    .unwrap();
    let mut configuration = crate::configuration::validation::normalize(
        serde_json::from_value(fixture["base"].clone()).unwrap(),
    )
    .unwrap();
    configuration.analysis.error_thresholds = thresholds;
    configuration
}

#[allow(clippy::too_many_lines)]
async fn reads(facade: &BackendFacade, t: &mut Transcript, at: &Seeded, label: &str) {
    let missing = Uuid::from_u128(0xdead);
    // Job statistics.
    for (name, id) in [
        ("every game", job(1)),
        ("one game", job(2)),
        ("a failed job with a legacy checkpoint", job(3)),
        ("a missing decision", job(4)),
        ("a match without a game catalog", job(9)),
        ("a long match", job(8)),
        ("a competition", job(5)),
        ("an earlier source", job(6)),
        ("a removed source", job(7)),
        ("the browse seed's game analysis", browse_tests::job(3)),
        ("a position analysis", position_job(1)),
        ("a missing job", missing),
    ] {
        record(
            t,
            &format!("{label}: job statistics of {name}"),
            facade.get_job_statistics(id),
        )
        .await;
    }
    // Statistics of a match's chosen analysis.
    let statistics = |id: Uuid, analysis_id: Option<String>, game_no: Option<i32>| async move {
        facade
            .get_match_statistics(
                id,
                CatalogStatisticsQuery {
                    analysis_id,
                    game_no,
                },
            )
            .await
    };
    for game in [
        None,
        Some(1),
        Some(2),
        Some(3),
        Some(4),
        Some(5),
        Some(6),
        Some(7),
    ] {
        record(
            t,
            &format!("{label}: statistics of every game, game {game:?}"),
            statistics(at.results, analysis(job(1)), game),
        )
        .await;
    }
    for (name, id, analysis_id, game) in [
        ("one game", at.results, analysis(job(2)), None),
        ("one game, its game", at.results, analysis(job(2)), Some(2)),
        (
            "one game, another game",
            at.results,
            analysis(job(2)),
            Some(1),
        ),
        ("a failed job", at.results, analysis(job(3)), None),
        ("a missing decision", at.results, analysis(job(4)), None),
        (
            "a match without a game catalog",
            at.uncataloged,
            analysis(job(9)),
            None,
        ),
        ("the automatic choice", at.gnubg, None, None),
        (
            "a position analysis",
            at.gnubg,
            analysis(position_job(1)),
            None,
        ),
        (
            "an older position analysis",
            at.gnubg,
            analysis(position_job(7)),
            None,
        ),
        ("the stored choice", at.tutorial, None, None),
        (
            "imported analyses",
            at.hedgehog,
            imported(at.hedgehog),
            None,
        ),
        (
            "imported rollouts",
            at.rollouts,
            imported(at.rollouts),
            None,
        ),
        (
            "imported rollouts, game 1",
            at.rollouts,
            imported(at.rollouts),
            Some(1),
        ),
        (
            "imported analyses, a missing game",
            at.hedgehog,
            imported(at.hedgehog),
            Some(99),
        ),
        ("an invalid game", at.results, None, Some(0)),
        ("a competition", at.competition, None, None),
        ("a missing match", missing, None, None),
    ] {
        record(
            t,
            &format!("{label}: statistics of {name}"),
            statistics(id, analysis_id, game),
        )
        .await;
    }
    for game in 1..=at.hedgehog_games {
        record(
            t,
            &format!("{label}: imported statistics of game {game}"),
            statistics(at.hedgehog, imported(at.hedgehog), Some(game)),
        )
        .await;
    }
    // Checker marks of a game.
    let marks = |id: Uuid, game_no: i32, job_id: Option<Uuid>, analysis_id: Option<String>| async move {
        facade
            .get_move_assessments(
                id,
                MoveAssessmentQuery {
                    game_no,
                    job_id,
                    analysis_id,
                },
            )
            .await
    };
    for game in 1..=6 {
        record(
            t,
            &format!("{label}: marks of game {game}"),
            marks(at.results, game, None, analysis(job(1))),
        )
        .await;
    }
    for (name, id, game, job_id, analysis_id) in [
        ("a game job", at.results, 2, Some(job(2)), None),
        (
            "a game job, another game",
            at.results,
            3,
            Some(job(2)),
            None,
        ),
        (
            "a game job's analysis, another game",
            at.results,
            3,
            None,
            analysis(job(2)),
        ),
        (
            "a job and another analysis",
            at.results,
            2,
            Some(job(1)),
            analysis(job(2)),
        ),
        (
            "a job and its analysis",
            at.results,
            2,
            Some(job(1)),
            analysis(job(1)),
        ),
        ("the automatic choice", at.gnubg, 1, None, None),
        (
            "a position analysis",
            at.gnubg,
            at.position_game,
            None,
            analysis(position_job(1)),
        ),
        (
            "a position analysis of another game",
            at.gnubg,
            at.position_game + 1,
            None,
            analysis(position_job(1)),
        ),
        (
            "imported analyses",
            at.hedgehog,
            1,
            None,
            imported(at.hedgehog),
        ),
        (
            "imported rollouts",
            at.rollouts,
            1,
            None,
            imported(at.rollouts),
        ),
        ("a missing game", at.results, 99, None, analysis(job(1))),
        ("a match without analyses", at.unanalysed, 1, None, None),
        (
            "a match without analyses, a missing game",
            at.unanalysed,
            99,
            None,
            None,
        ),
        ("an invalid game", at.results, 0, None, None),
        (
            "a match without a game catalog",
            at.uncataloged,
            1,
            None,
            analysis(job(9)),
        ),
        ("a competition", at.competition, 1, None, None),
        ("a missing match", missing, 1, None, None),
    ] {
        record(
            t,
            &format!("{label}: marks of {name}"),
            marks(id, game, job_id, analysis_id),
        )
        .await;
    }
    // The batch review every read above builds on.
    let every = format!("job:{}", job(1));
    let hedgehog = format!("imported:{}", at.hedgehog);
    let rollouts = format!("imported:{}", at.rollouts);
    let position = format!("job:{}", position_job(1));
    let failed = format!("job:{}", job(3));
    let gap = format!("job:{}", job(4));
    let long = format!("job:{}", job(8));
    for (name, id, key, game, kind) in [
        ("every game", at.results, every.as_str(), None, None),
        (
            "every game, game 2",
            at.results,
            every.as_str(),
            Some(2),
            None,
        ),
        (
            "every game, cube",
            at.results,
            every.as_str(),
            None,
            Some("cube"),
        ),
        (
            "every game, checker",
            at.results,
            every.as_str(),
            Some(5),
            Some("checker"),
        ),
        ("a failed job", at.results, failed.as_str(), None, None),
        (
            "a missing decision, cube",
            at.results,
            gap.as_str(),
            Some(5),
            Some("cube"),
        ),
        ("a long match", at.gnubg, long.as_str(), None, None),
        (
            "imported analyses",
            at.hedgehog,
            hedgehog.as_str(),
            None,
            None,
        ),
        (
            "imported rollouts",
            at.rollouts,
            rollouts.as_str(),
            None,
            None,
        ),
        (
            "imported rollouts, cube",
            at.rollouts,
            rollouts.as_str(),
            None,
            Some("cube"),
        ),
        (
            "a position analysis",
            at.gnubg,
            position.as_str(),
            None,
            None,
        ),
        (
            "an invalid kind",
            at.results,
            every.as_str(),
            None,
            Some("resign"),
        ),
    ] {
        record(
            t,
            &format!("{label}: review of {name}"),
            all_review(facade, id, key, game, kind),
        )
        .await;
    }
}

async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: &Seeded) {
    reads(facade, t, at, "default thresholds").await;
    let settings = facade.get_settings().await.unwrap();
    let book = facade.get_opening_book().await.unwrap().config;
    record(t, "coarser thresholds", async {
        facade
            .initialize_configuration(InitializeConfiguration {
                expected_settings_version: settings.version,
                expected_book_version: book.version,
                configuration: configuration(coarser()),
            })
            .await
            .map(|state| state.current_configuration.analysis.error_thresholds)
    })
    .await;
    reads(facade, t, at, "coarser thresholds").await;
}

/// Run the scenario on PostgreSQL and on a library transferred from it, and
/// require the same answers.
async fn compare(pool: PgPool) -> (parity::OnLibrary, Transcript, Seeded) {
    assert_eq!(SOURCES.len(), 8);
    seed(&pool).await;
    seed_catalog(&pool).await;
    seed_statistics(&pool).await;
    let at = seeded(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, &at)).await;
    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, &at)).await;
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
#[allow(clippy::too_many_lines)]
fn covered(found: &Transcript) {
    let ok = |name: &str| {
        let answer = step(found, name);
        assert!(answer.get("ok").is_some(), "{name}: {answer}");
        answer["ok"].clone()
    };
    let refused = |name: &str, kind: &str| {
        let answer = step(found, name);
        assert_eq!(answer["error"], kind, "{name}: {answer}");
        answer["body"]["error"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };
    for label in ["default thresholds", "coarser thresholds"] {
        let at = |name: &str| format!("{label}: {name}");
        // A complete job: every game analysed with typed errors, the game
        // evaluated with the cube under a cubeless rule flagged.
        let every = ok(&at("job statistics of every game"));
        assert!(every["error_breakdown"].is_array(), "{every}");
        let games = every["games"].as_array().unwrap();
        assert_eq!(games.len(), 6);
        assert!(
            games
                .iter()
                .all(|g| g["analyzed"] == true && g["error_breakdown"].is_array())
        );
        assert_eq!(games[2]["needs_cube_rule_reanalysis"], true);
        assert!(games[3].get("needs_cube_rule_reanalysis").is_none());
        // A failed job: its legacy checkpoint is covered by the job's summary,
        // and its typed errors cover the games it checkpointed.
        let failed = ok(&at(
            "job statistics of a failed job with a legacy checkpoint",
        ));
        assert!(failed["error_breakdown"].is_array(), "{failed}");
        let games = failed["games"].as_array().unwrap();
        assert!(games[0]["summary"].is_object() && games[0]["error_breakdown"].is_array());
        assert!(games[1]["error_breakdown"].is_array());
        assert!(games[2..].iter().all(|g| g["analyzed"] == false));
        // A missing decision leaves its game and the job without typed errors.
        let gap = ok(&at("job statistics of a missing decision"));
        assert!(gap["error_breakdown"].is_null());
        assert!(gap["games"][4]["error_breakdown"].is_null());
        assert!(gap["games"][3]["error_breakdown"].is_array());
        assert!(
            !ok(&at("job statistics of a match without a game catalog"))["games"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        for (name, kind) in [
            ("job statistics of a competition", "UnprocessableEntity"),
            ("job statistics of an earlier source", "UnprocessableEntity"),
            ("job statistics of a removed source", "UnprocessableEntity"),
            (
                "job statistics of a position analysis",
                "UnprocessableEntity",
            ),
            ("job statistics of a missing job", "NotFound"),
            ("statistics of an invalid game", "UnprocessableEntity"),
            ("statistics of a competition", "UnprocessableEntity"),
            ("statistics of a missing match", "NotFound"),
            (
                "statistics of imported analyses, a missing game",
                "NotFound",
            ),
            ("marks of a game job, another game", "UnprocessableEntity"),
            ("marks of a job and another analysis", "UnprocessableEntity"),
            ("marks of a missing game", "NotFound"),
            ("marks of an invalid game", "UnprocessableEntity"),
            ("marks of a match without a game catalog", "NotFound"),
            ("marks of a competition", "UnprocessableEntity"),
            ("marks of a missing match", "NotFound"),
            (
                "marks of a match without analyses, a missing game",
                "NotFound",
            ),
            ("review of an invalid kind", "UnprocessableEntity"),
        ] {
            refused(&at(name), kind);
        }
        assert!(
            refused(
                &at("statistics of an older position analysis"),
                "UnprocessableEntity"
            )
            .contains("source revision")
        );
        // Game scopes of the chosen analysis.
        assert!(
            ok(&at("statistics of every game, game Some(3)"))["needs_cube_rule_reanalysis"] == true
        );
        assert!(ok(&at("statistics of every game, game Some(7)"))["summary"].is_null());
        assert!(ok(&at("statistics of one game, its game"))["summary"].is_object());
        assert!(ok(&at("statistics of a position analysis"))["summary"].is_null());
        // Imported statistics, whole and per game. No imported record of the
        // hedgehog match is a reviewable decision; those of the rollout match are.
        assert!(ok(&at("statistics of imported analyses"))["summary"].is_null());
        // The record without its position leaves its game's coverage, and
        // so the whole match's, incomplete.
        let imported = ok(&at("statistics of imported rollouts"));
        assert!(imported["summary"].is_object(), "{imported}");
        assert!(imported["error_breakdown"].is_null(), "{imported}");
        let game = ok(&at("statistics of imported rollouts, game 1"));
        assert!(game["summary"].is_object(), "{game}");
        assert!(game["error_breakdown"].is_array(), "{game}");
        // Only the whole match shows the engine of a later game.
        assert!(
            imported["summary"]["engine"]
                .as_str()
                .unwrap()
                .contains("Seeded engine")
        );
        assert!(
            !game["summary"]["engine"]
                .as_str()
                .unwrap()
                .contains("Seeded engine")
        );
        // Checker marks of native, single-position and imported results.
        let marks = |name: &str| ok(&at(name))["items"].as_array().unwrap().len();
        assert!((1..=6).all(|game| marks(&format!("marks of game {game}")) > 0));
        assert_eq!(marks("marks of a position analysis"), 1);
        assert_eq!(marks("marks of a position analysis of another game"), 0);
        assert_eq!(marks("marks of imported analyses"), 0);
        assert!(marks("marks of imported rollouts") > 0);
        assert!(marks("marks of a game job") > 0);
        // The review: native cube decisions before a roll and explicit ones,
        // imported cube decisions with rollouts, and a position analysis.
        let review = |name: &str| ok(&at(name)).as_array().unwrap().clone();
        let cubes = review("review of every game, cube");
        assert!(
            cubes
                .iter()
                .any(|d| d["played"] == "no double" && d["move_id"].is_string())
        );
        assert!(
            cubes
                .iter()
                .any(|d| d["played"] != "no double" && d["move_id"].is_string())
        );
        assert!(cubes.iter().any(|d| d["next_checker_no"].is_number()));
        assert!(
            review("review of imported rollouts")
                .iter()
                .any(|d| d["imported_rollout_id"].is_string())
        );
        assert_eq!(review("review of a position analysis").len(), 1);
        // A review longer than one scan batch, with forced plays.
        assert!(review("review of a long match").len() > 512);
        // Its first scan batch ends on a checker play.
        assert_eq!(review("review of a long match")[511]["kind"], "checker");
        assert!(
            ok(&at("job statistics of a long match"))["games"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|game| game["summary"]["players"].as_array().unwrap().clone())
                .any(|player| player["forced_moves"].as_i64() > Some(0)),
        );
        // Decisions of a game the job never checkpointed stay out.
        let failed = review("review of a failed job");
        assert!(!failed.is_empty() && failed.iter().all(|d| d["game_no"] != 3));
        assert!(!review("review of a missing decision, cube").is_empty());
        let none = ok(&at("marks of a match without analyses"));
        assert!(none["analysis_id"].is_null() && none["items"] == Value::Array(Vec::new()));
        assert!(marks("marks of a game job's analysis, another game") == 0);
    }
    // The coarser thresholds grade fewer errors than the decisions were
    // saved with, and grade them differently.
    let errors = |label: &str| {
        let breakdown =
            ok(&format!("{label}: job statistics of every game"))["error_breakdown"].clone();
        breakdown
            .as_array()
            .unwrap()
            .iter()
            .map(|player| {
                ["checker", "cube"]
                    .iter()
                    .map(|kind| {
                        ["doubtful", "bad", "very_bad", "blunder"]
                            .iter()
                            .map(|grade| player[kind][grade].as_i64().unwrap())
                            .sum::<i64>()
                    })
                    .sum::<i64>()
            })
            .sum::<i64>()
    };
    assert!(errors("coarser thresholds") < errors("default thresholds"));
    let breakdown = |label: &str| {
        ok(&format!("{label}: job statistics of one game"))["error_breakdown"].clone()
    };
    assert_ne!(
        breakdown("coarser thresholds"),
        breakdown("default thresholds")
    );
}

#[sqlx::test]
async fn analysis_statistics_match_postgres(pool: PgPool) {
    let (library, found, _) = compare(pool).await;
    covered(&found);
    library.close().await;
}

/// `answer` without the ids a library assigns when it catalogues a match's
/// moves and imported analyses again.
fn without_catalog_ids(mut answer: Value) -> Value {
    match &mut answer {
        Value::Object(fields) => {
            for key in ["id", "move_id", "imported_rollout_id"] {
                fields.remove(key);
            }
            for value in fields.values_mut() {
                *value = without_catalog_ids(value.take());
            }
        }
        Value::Array(items) => {
            for item in items {
                *item = without_catalog_ids(item.take());
            }
        }
        _ => {}
    }
    answer
}

/// The reads of [`a_library_catalogs_what_statistics_read`], by number.
async fn catalog_read(facade: &BackendFacade, at: &Seeded, n: usize) -> Value {
    let statistics = |id: Uuid, analysis_id: Option<String>| async move {
        serde_json::to_value(
            facade
                .get_match_statistics(
                    id,
                    CatalogStatisticsQuery {
                        analysis_id,
                        game_no: None,
                    },
                )
                .await
                .unwrap(),
        )
    };
    let marks = |id: Uuid, game_no: i32, analysis_id: Option<String>| async move {
        serde_json::to_value(
            facade
                .get_move_assessments(
                    id,
                    MoveAssessmentQuery {
                        game_no,
                        job_id: None,
                        analysis_id,
                    },
                )
                .await
                .unwrap(),
        )
    };
    let review = |id: Uuid, key: String| async move {
        serde_json::to_value(all_review(facade, id, &key, None, None).await.unwrap())
    };
    let answer = match n {
        0 => statistics(at.rollouts, imported(at.rollouts)).await,
        1 => statistics(at.results, analysis(job(1))).await,
        2 => marks(at.rollouts, 1, imported(at.rollouts)).await,
        3 => marks(at.results, 2, analysis(job(1))).await,
        4 => review(at.rollouts, format!("imported:{}", at.rollouts)).await,
        5 => review(at.results, format!("job:{}", job(1))).await,
        _ => unreachable!(),
    };
    without_catalog_ids(answer.unwrap())
}

/// A library catalogues the moves and imported analyses of a match imported
/// before it kept them when its statistics, checker marks or review need
/// them, and not when it refuses the read; PostgreSQL answers 503 until its
/// browse-index worker has catalogued them.
#[sqlx::test]
async fn a_library_catalogs_what_statistics_read(pool: PgPool) {
    seed(&pool).await;
    seed_catalog(&pool).await;
    seed_statistics(&pool).await;
    let at = seeded(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let matches = [at.results, at.rollouts, at.competition];
    let uncatalogue = || async {
        library
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                for id in matches {
                    let id = crate::sqlite_store::codec::Id(id);
                    tx.execute("DELETE FROM match_moves WHERE match_uuid = ?1", [id])?;
                    tx.execute("DELETE FROM imported_analyses WHERE match_uuid = ?1", [id])?;
                    tx.execute(
                        "UPDATE matches SET moves_cataloged = 0, imported_analysis_loaded = 0
                         WHERE id = ?1",
                        [id],
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();
    };
    let store = library.store();
    let catalogued = |id: Uuid| async move {
        store
            .read(move |db| -> anyhow::Result<(i64, i64)> {
                Ok(db.query_row(
                    "SELECT (SELECT count(*) FROM match_moves WHERE match_uuid = ?1),
                         (SELECT count(*) FROM imported_analyses WHERE match_uuid = ?1)",
                    [crate::sqlite_store::codec::Id(id)],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?)
            })
            .await
            .unwrap()
    };
    // The seeds edit the transferred records, so the answers and catalogs of
    // reads that catalogued the matches themselves are the reference.
    uncatalogue().await;
    let mut expected = Vec::new();
    for n in 0..6 {
        expected.push(catalog_read(facade, &at, n).await);
    }
    let counts = catalogued(at.rollouts).await;
    assert!(counts.0 > 0 && counts.1 > 0, "{counts:?}");
    for (n, expected) in expected.iter().enumerate() {
        uncatalogue().await;
        assert_eq!(catalogued(at.rollouts).await, (0, 0));
        assert_eq!(&catalog_read(facade, &at, n).await, expected, "read {n}");
        if n % 2 == 0 {
            assert_eq!(catalogued(at.rollouts).await, counts, "read {n}");
        }
    }
    // Refused reads of a match in an unfinished competition catalogue nothing.
    uncatalogue().await;
    assert!(
        facade
            .get_match_statistics(at.competition, CatalogStatisticsQuery::default())
            .await
            .is_err()
    );
    assert!(
        facade
            .get_move_assessments(
                at.competition,
                MoveAssessmentQuery {
                    game_no: 1,
                    job_id: None,
                    analysis_id: None,
                },
            )
            .await
            .is_err()
    );
    assert!(
        all_review(facade, at.competition, "imported:x", None, None)
            .await
            .is_err()
    );
    assert_eq!(catalogued(at.competition).await, (0, 0));
    library.close().await;

    sqlx::query(
        "UPDATE matches SET moves_cataloged = false, imported_analysis_loaded = false
         WHERE id = $1",
    )
    .bind(at.rollouts)
    .execute(&pool)
    .await
    .unwrap();
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let preparing = |error: DomainError| {
        assert_eq!(
            error.body.code.as_deref(),
            Some("index_preparing"),
            "{error:?}"
        );
    };
    preparing(
        postgres
            .get_match_statistics(
                at.rollouts,
                CatalogStatisticsQuery {
                    analysis_id: imported(at.rollouts),
                    game_no: None,
                },
            )
            .await
            .err()
            .expect("PostgreSQL catalogues the match in its browse-index worker"),
    );
    preparing(
        postgres
            .get_move_assessments(
                at.rollouts,
                MoveAssessmentQuery {
                    game_no: 1,
                    job_id: None,
                    analysis_id: imported(at.rollouts),
                },
            )
            .await
            .unwrap_err(),
    );
}
