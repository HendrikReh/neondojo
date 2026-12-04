//! Parity of the analysis catalog and the imported analyses: catalog pages,
//! the displayed analysis and its deletion, the selected result of a
//! position, the position jobs of the analysis view, imported records and
//! XG rollouts, on PostgreSQL and on a library transferred from it.

use super::{
    actions_tests::{REVISIONS, revisions, rows_on_library, rows_on_postgres},
    browse_tests::{self, SOURCES, seed},
    parity::{self, MISSING_GNUBG, Transcript},
};
use crate::{
    analysis_catalog::AnalysisCatalogQuery, api::MatchAnalysisEngine, domain_error::DomainError,
    facade::BackendFacade,
};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use std::collections::HashSet;
use uuid::Uuid;

/// A job the seed adds.
fn job(n: u128) -> Uuid {
    Uuid::from_u128(0xd0 + n)
}

fn by_name(name: &str) -> String {
    format!("(SELECT id FROM matches WHERE filename = '{name}')")
}

/// The analysed position of a match: the position at `ordinal`.
fn position_at(name: &str, ordinal: i32) -> String {
    format!(
        "(SELECT id FROM positions WHERE match_uuid = {} AND ordinal = {ordinal})",
        by_name(name)
    )
}

const GNUBG: &str = "WC2014.gnubg.sgf";
/// A match in an unfinished competition, see the browse seed.
const COMPETITION: &str = "WC2014.xg";
const ROLLOUTS: &str = "xg-rollout.xg";
const RESULTS: &str = "game-results-match.sgf";
/// The reviewable match with imported checker analyses and native jobs.
const HEDGEHOG: &str = "hedgehog-cdf-analyzed.ogxm";
/// The match whose imported analyses the seed uncatalogues.
const UNCATALOGUED: &str = "analysis-game1.sgf";

/// A saved position analysis of `notation`, with its checker mode when
/// `cube_enabled` names one.
fn position_analysis(engine: &str, cube_enabled: &str) -> String {
    format!(
        "jsonb_build_object('engine', '{engine}', 'plies', 2{cube_enabled}, 'candidates',
             jsonb_build_array(jsonb_build_object('rank', 1, 'notation', p.notation,
                 'equity', 0.1, 'probabilities', jsonb_build_array(0.5, 0.1, 0, 0.5, 0.1, 0))))"
    )
}

/// A saved NeonGammon engine snapshot whose engine identity names the
/// checker mode, and that identity for cubeless play.
fn sage_snapshot() -> (Value, String) {
    let sage = crate::engines::SageSnapshot {
        python: "/missing/python".into(),
        package_version: "3.1.0".into(),
        artifact_fingerprint: "26e7701c27c6c5e0cd3cc864768e27675f0d72149c2ad545ffb0c5293ff705d5"
            .into(),
        threads: 2,
        plies: 2,
        adapter_version: 1,
        one_ply_verified: true,
        rollouts: None,
        cubeless: false,
        native: false,
    };
    let engine = sage.describe("cubeless");
    (
        serde_json::json!({"engine_id": "bgsage", "gnubg_path": "", "engine_version": null,
            "open_sage": sage}),
        engine,
    )
}

/// Add to the browse seed real saved decisions, position analyses and dice
/// jobs of one position in every state and of an older source revision, a
/// listed running whole-match job, a stored choice of an older source
/// revision, and a match whose imported analyses are not catalogued yet.
pub(super) async fn seed_catalog(pool: &PgPool) {
    let (snapshot, sage_engine) = sage_snapshot();
    let p1 = position_at(GNUBG, 1);
    let p2 = position_at(GNUBG, 2);
    let position_job = |n: u128, position: &str, kind: &str, status: &str, at: &str| {
        format!(
            "INSERT INTO jobs (id, position_uuid, kind, plies, status, created_at)
             VALUES ('{}', {position}, '{kind}', 2, '{status}', timestamptz '{at}')",
            job(n)
        )
    };
    let statements = [
        // Saved checker decisions that read back as decisions.
        format!(
            "UPDATE move_analyses a SET equity_loss = 0, data = jsonb_build_object(
                 'decision_no', a.decision_no, 'checker_no', p.ply, 'player', p.player,
                 'kind', 'checker', 'played', p.notation, 'best', p.notation,
                 'played_equity', 0.1, 'best_equity', 0.1, 'equity_loss', 0,
                 'severity', 'none', 'dice', jsonb_build_array(p.dice[1], p.dice[2]),
                 'evaluation_status', 'evaluated')
             FROM positions p
             WHERE p.id = a.position_uuid AND a.kind = 'checker' AND a.job_id IN ('{}', '{}')",
            browse_tests::job(1),
            browse_tests::job(3),
        ),
        // The whole-match analysis evaluated its checker plays cubeless.
        format!(
            "UPDATE match_analysis_games SET summary = summary || '{{\"cube_enabled\": false}}'
             WHERE job_id = '{}'",
            browse_tests::job(1)
        ),
        // The turn of the first position's checker play also held a cube
        // decision, saved before it.
        format!(
            "INSERT INTO move_analyses (id, job_id, position_uuid, game_no, decision_no, player,
                 kind, equity_loss, data)
             SELECT (SELECT min(id) - 1 FROM move_analyses), job_id, position_uuid, game_no,
                 1000, player, 'cube', 0, jsonb_build_object('kind', 'cube', 'player', player)
             FROM move_analyses WHERE job_id = '{}' AND position_uuid = ({p1}) AND kind = 'checker'",
            browse_tests::job(1)
        ),
        // The running whole-match job has a checkpoint, so the catalog lists it.
        format!(
            "INSERT INTO match_analysis_games (job_id, game_no, summary)
             VALUES ('{}', 1, '{{\"completed_games\": 1, \"total_games\": 1}}')",
            browse_tests::job(7)
        ),
        position_job(1, &p1, "analysis", "completed", "2026-03-01 08:00:00+00"),
        position_job(2, &p1, "analysis", "completed", "2026-03-01 08:00:00+00"),
        position_job(3, &p2, "analysis", "completed", "2026-03-02 08:00:00+00"),
        position_job(4, &p1, "dice", "completed", "2026-03-03 08:00:00+00"),
        position_job(5, &p1, "dice", "running", "2026-03-03 08:00:00+00"),
        position_job(6, &p1, "dice", "completed", "2026-03-04 08:00:00+00"),
        position_job(7, &p1, "analysis", "completed", "2026-03-04 08:00:00+00"),
        position_job(8, &p2, "dice", "failed", "2026-03-05 08:00:00+00"),
        // GNU Backgammon recorded evaluating cubeless, or nothing; NeonGammon
        // named its mode in its engine identity.
        format!(
            "UPDATE jobs j SET result = {} FROM positions p
             WHERE p.id = j.position_uuid AND j.id IN ('{}', '{}')",
            position_analysis("GNU Backgammon", ", 'cube_enabled', false"),
            job(1),
            job(7),
        ),
        format!(
            "UPDATE jobs j SET result = {} FROM positions p
             WHERE p.id = j.position_uuid AND j.id = '{}'",
            position_analysis("GNU Backgammon", ""),
            job(3),
        ),
        format!(
            "UPDATE jobs j SET result = {}, engine_snapshot = '{snapshot}'
             FROM positions p WHERE p.id = j.position_uuid AND j.id = '{}'",
            position_analysis(&sage_engine, ""),
            job(2),
        ),
        // The browse seed's NeonGammon whole-match job, with a whole snapshot.
        format!(
            "UPDATE jobs SET engine_snapshot = '{snapshot}' WHERE id = '{}'",
            browse_tests::job(2),
        ),
        // The browse seed's imported record without values, readable.
        "UPDATE imported_analyses x SET data = jsonb_set(o.data, '{candidates}', '[]')
         FROM imported_analyses o
         WHERE x.data = '{}' AND o.match_uuid = x.match_uuid AND o.position_uuid = x.position_uuid
             AND o.kind = x.kind AND o.id <> x.id"
            .to_owned(),
        format!(
            "UPDATE jobs SET source_revision = source_revision + 1 WHERE id IN ('{}', '{}')",
            job(6),
            job(7),
        ),
        // A choice stored for another source revision.
        format!(
            "INSERT INTO analysis_selections (match_id, source_revision, analysis_id)
             SELECT id, source_revision + 1, 'job:{}' FROM matches
             WHERE filename = '{RESULTS}'",
            browse_tests::job(3)
        ),
        // A position of the imported analyses without a record.
        format!(
            "DELETE FROM imported_analyses WHERE position_uuid = {}",
            position_at(HEDGEHOG, 5)
        ),
        // A match imported before the library kept imported analyses.
        format!(
            "DELETE FROM imported_analyses WHERE match_uuid = {}",
            by_name(UNCATALOGUED)
        ),
        format!(
            "UPDATE matches SET imported_analysis_loaded = false WHERE filename = '{UNCATALOGUED}'"
        ),
    ];
    for sql in statements {
        sqlx::query(&sql)
            .execute(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
    }
}

/// What the scenario needs to know about the seeded database.
struct Seeded {
    gnubg: Uuid,
    competition: Uuid,
    rollouts: Uuid,
    results: Uuid,
    tutorial: Uuid,
    hedgehog: Uuid,
    uncatalogued: Uuid,
    p1: Uuid,
    p2: Uuid,
    competition_position: Uuid,
    foreign_position: Uuid,
    /// A position of the browse seed's position job, whose result is no
    /// candidate list.
    rollout_position: Uuid,
    /// A checker position of the game analysis.
    results_position: Uuid,
    tutorial_position: Uuid,
    /// A position of the hedgehog match with imported records, and one without.
    recorded_position: Uuid,
    unrecorded_position: Uuid,
    /// A position with a primary and a later imported record.
    doubled_position: Uuid,
    doubled_move: Uuid,
    competition_move: Uuid,
    competition_record: Uuid,
    checker_rollout: Uuid,
    cube_rollout: Uuid,
    ogxm_record: Uuid,
    rollout_record_position: Uuid,
    gnubg_revision: i64,
}

async fn seeded(pool: &PgPool) -> Seeded {
    let id = |sql: String| async move {
        sqlx::query_scalar::<_, Uuid>(&sql)
            .fetch_one(pool)
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"))
    };
    let record = |index: &str, kind: &str| {
        format!(
            "SELECT id FROM imported_analyses WHERE match_uuid = {} AND kind = '{kind}'
                 AND data #>> '{{raw,raw,record_index}}' = '{index}'
             ORDER BY source_ordinal LIMIT 1",
            by_name(ROLLOUTS)
        )
    };
    let doubled = format!(
        "SELECT position_uuid FROM imported_analyses
         WHERE match_uuid = {} AND kind = 'checker'
         GROUP BY position_uuid HAVING count(*) > 1 ORDER BY position_uuid LIMIT 1",
        by_name(ROLLOUTS)
    );
    Seeded {
        gnubg: id(format!("SELECT {}", by_name(GNUBG))).await,
        competition: id(format!("SELECT {}", by_name(COMPETITION))).await,
        rollouts: id(format!("SELECT {}", by_name(ROLLOUTS))).await,
        results: id(format!("SELECT {}", by_name(RESULTS))).await,
        tutorial: id(format!("SELECT {}", by_name("tutorial.bgf"))).await,
        hedgehog: id(format!("SELECT {}", by_name(HEDGEHOG))).await,
        uncatalogued: id(format!("SELECT {}", by_name(UNCATALOGUED))).await,
        p1: id(format!("SELECT {}", position_at(GNUBG, 1))).await,
        p2: id(format!("SELECT {}", position_at(GNUBG, 2))).await,
        competition_position: id(format!("SELECT {}", position_at(COMPETITION, 0))).await,
        foreign_position: id(format!("SELECT {}", position_at("tutorial.bgf", 0))).await,
        rollout_position: id(format!(
            "SELECT position_uuid FROM jobs WHERE id = '{}'",
            browse_tests::job(5)
        ))
        .await,
        results_position: id(format!(
            "SELECT position_uuid FROM move_analyses WHERE job_id = '{}' AND kind = 'checker'
             ORDER BY id LIMIT 1",
            browse_tests::job(3)
        ))
        .await,
        tutorial_position: id(format!("SELECT {}", position_at("tutorial.bgf", 1))).await,
        recorded_position: id(format!("SELECT {}", position_at(HEDGEHOG, 1))).await,
        unrecorded_position: id(format!("SELECT {}", position_at(HEDGEHOG, 5))).await,
        doubled_position: id(doubled.clone()).await,
        doubled_move: id(format!(
            "SELECT mm.id FROM match_moves mm JOIN imported_analyses a
                 ON a.match_uuid = mm.match_uuid AND a.game_no = mm.game_no
                 AND a.source_move_no = mm.move_no
             WHERE a.position_uuid = ({doubled}) LIMIT 1"
        ))
        .await,
        competition_move: id(format!(
            "SELECT id FROM match_moves WHERE match_uuid = {}
             ORDER BY game_no, move_no LIMIT 1",
            by_name(COMPETITION)
        ))
        .await,
        competition_record: id(format!(
            "SELECT id FROM imported_analyses WHERE match_uuid = {}
             ORDER BY source_ordinal LIMIT 1",
            by_name(COMPETITION)
        ))
        .await,
        checker_rollout: id(record("31", "checker")).await,
        cube_rollout: id(record("142", "cube")).await,
        ogxm_record: id(format!(
            "SELECT id FROM imported_analyses WHERE match_uuid = {} AND kind = 'checker'
             ORDER BY source_ordinal LIMIT 1",
            by_name(HEDGEHOG)
        ))
        .await,
        rollout_record_position: id(format!(
            "SELECT position_uuid FROM imported_analyses WHERE id = ({})",
            record("31", "checker")
        ))
        .await,
        gnubg_revision: sqlx::query_scalar(&format!(
            "SELECT source_revision FROM matches WHERE id = {}",
            by_name(GNUBG)
        ))
        .fetch_one(pool)
        .await
        .unwrap(),
    }
}

fn catalog(
    limit: Option<i64>,
    cursor: Option<String>,
    position: Option<Uuid>,
) -> AnalysisCatalogQuery {
    AnalysisCatalogQuery {
        limit,
        cursor,
        position_id: position,
    }
}

/// Every page of the catalog of `id`, followed by cursor, as the transcript
/// records it; the first page's cursor.
async fn walk(
    facade: &BackendFacade,
    t: &mut Transcript,
    name: &str,
    id: Uuid,
    position: Option<Uuid>,
) -> Option<String> {
    let mut cursor = None;
    let mut first = None;
    for page in 1.. {
        let found = t.step(
            &format!("{name} page {page}"),
            facade
                .list_analysis_catalog(id, catalog(Some(2), cursor, position))
                .await,
        );
        cursor = found.ok().and_then(|found| found.next_cursor);
        if page == 1 {
            first.clone_from(&cursor);
        }
        if cursor.is_none() {
            break;
        }
    }
    first
}

fn analysis(id: Uuid) -> String {
    format!("job:{id}")
}

fn imported(id: Uuid) -> String {
    format!("imported:{id}")
}

async fn record<T: Serialize>(
    t: &mut Transcript,
    name: &str,
    work: impl std::future::Future<Output = Result<T, DomainError>>,
) {
    let _ = t.step(name, work.await);
}

#[allow(clippy::too_many_lines)]
async fn scenario(facade: &BackendFacade, t: &mut Transcript, at: &Seeded) {
    let missing = Uuid::from_u128(0xdead);
    let p1 = at.p1;

    // Catalog pages.
    record(t, "catalog of a missing match", async {
        facade
            .list_analysis_catalog(missing, catalog(None, None, None))
            .await
    })
    .await;
    record(t, "catalog in a competition", async {
        facade
            .list_analysis_catalog(at.competition, catalog(None, None, None))
            .await
    })
    .await;
    for limit in [0, 101] {
        record(t, &format!("catalog of {limit}"), async {
            facade
                .list_analysis_catalog(at.gnubg, catalog(Some(limit), None, None))
                .await
        })
        .await;
    }
    let cursor = walk(facade, t, "catalog", at.gnubg, None).await;
    walk(facade, t, "catalog of one position", at.gnubg, Some(p1)).await;
    for (name, id) in [
        ("catalog with a stored choice", at.tutorial),
        ("catalog with another match's choice", at.rollouts),
        ("catalog with an older choice", at.results),
        ("catalog with failed and running jobs", at.hedgehog),
    ] {
        walk(facade, t, name, id, None).await;
    }
    record(t, "catalog of another match's position", async {
        facade
            .list_analysis_catalog(at.gnubg, catalog(None, None, Some(at.foreign_position)))
            .await
    })
    .await;
    for (name, id, position, cursor) in [
        ("cursor of another match", at.rollouts, None, cursor.clone()),
        (
            "cursor of another filter",
            at.gnubg,
            Some(p1),
            cursor.clone(),
        ),
        ("invalid cursor", at.gnubg, None, Some("garbage".into())),
    ] {
        record(t, name, async {
            facade
                .list_analysis_catalog(id, catalog(None, cursor, position))
                .await
        })
        .await;
    }

    // Selected results of positions, with the automatic choice.
    let result = |position: Uuid, analysis: Option<String>| async move {
        facade
            .get_position_analysis_result(position, analysis.as_deref())
            .await
    };
    record(t, "result of a missing position", result(missing, None)).await;
    record(
        t,
        "result in a competition",
        result(at.competition_position, None),
    )
    .await;
    record(t, "result of the whole-match analysis", result(p1, None)).await;
    record(
        t,
        "result of a cubeless position analysis",
        result(p1, Some(analysis(job(1)))),
    )
    .await;
    record(
        t,
        "result of an open position analysis",
        result(p1, Some(analysis(job(2)))),
    )
    .await;
    record(
        t,
        "result of another position's analysis",
        result(at.p2, Some(analysis(job(1)))),
    )
    .await;
    record(
        t,
        "result of a position analysis under the source rule",
        result(at.p2, Some(analysis(job(3)))),
    )
    .await;
    record(
        t,
        "result of the imported analysis",
        result(at.recorded_position, Some(imported(at.hedgehog))),
    )
    .await;
    record(
        t,
        "result without imported records",
        result(at.unrecorded_position, Some(imported(at.hedgehog))),
    )
    .await;
    record(
        t,
        "result of a missing imported analysis",
        result(p1, Some(imported(at.gnubg))),
    )
    .await;
    record(
        t,
        "result of a decision with two imported records",
        result(at.doubled_position, Some(imported(at.rollouts))),
    )
    .await;
    record(
        t,
        "result of an older choice",
        result(at.results_position, None),
    )
    .await;
    record(
        t,
        "result of a game analysis",
        result(at.results_position, Some(analysis(browse_tests::job(3)))),
    )
    .await;
    record(
        t,
        "result of another match's choice",
        result(at.doubled_position, None),
    )
    .await;
    record(
        t,
        "result of unsaved decisions",
        result(at.tutorial_position, None),
    )
    .await;
    record(
        t,
        "result of an unreadable analysis",
        result(at.rollout_position, None),
    )
    .await;
    record(
        t,
        "result of an older analysis",
        result(p1, Some(analysis(job(7)))),
    )
    .await;
    record(
        t,
        "result of an unknown analysis",
        result(p1, Some("job:garbage".into())),
    )
    .await;
    record(
        t,
        "result of another match's analysis",
        result(p1, Some(imported(at.rollouts))),
    )
    .await;

    // Choices.
    let select = |id: Uuid, analysis: Option<String>| async move {
        facade.select_displayed_analysis(id, analysis).await
    };
    record(t, "select in a competition", select(at.competition, None)).await;
    record(t, "select for a missing match", select(missing, None)).await;
    record(
        t,
        "select an unknown analysis",
        select(at.gnubg, Some(analysis(missing))),
    )
    .await;
    record(
        t,
        "select another match's analysis",
        select(at.rollouts, Some(analysis(browse_tests::job(1)))),
    )
    .await;
    record(
        t,
        "select an older analysis",
        select(at.gnubg, Some(analysis(job(7)))),
    )
    .await;
    record(
        t,
        "select the imported analysis",
        select(at.hedgehog, Some(imported(at.hedgehog))),
    )
    .await;
    record(t, "catalog after selecting", async {
        facade
            .list_analysis_catalog(at.hedgehog, catalog(Some(1), None, None))
            .await
    })
    .await;
    record(
        t,
        "result of the chosen analysis",
        result(at.recorded_position, None),
    )
    .await;
    record(
        t,
        "select a position analysis",
        select(at.gnubg, Some(analysis(job(2)))),
    )
    .await;
    record(
        t,
        "result of the chosen position analysis",
        result(p1, None),
    )
    .await;
    record(
        t,
        "select over a choice",
        select(at.gnubg, Some(analysis(job(1)))),
    )
    .await;
    record(t, "catalog after replacing the choice", async {
        facade
            .list_analysis_catalog(at.gnubg, catalog(Some(1), None, None))
            .await
    })
    .await;
    record(t, "select automatically", select(at.gnubg, None)).await;
    record(t, "catalog after selecting automatically", async {
        facade
            .list_analysis_catalog(at.gnubg, catalog(Some(1), None, None))
            .await
    })
    .await;
    record(
        t,
        "select over an older choice",
        select(at.results, Some(analysis(browse_tests::job(3)))),
    )
    .await;
    record(
        t,
        "result after choosing again",
        result(at.results_position, None),
    )
    .await;
    record(
        t,
        "select on an uncatalogued match",
        select(at.uncatalogued, None),
    )
    .await;
    walk(
        facade,
        t,
        "catalog after cataloguing",
        at.uncatalogued,
        None,
    )
    .await;
    record(t, "imported summary after cataloguing", async {
        facade.get_imported_analysis(at.uncatalogued).await
    })
    .await;

    // Position jobs.
    let jobs = |position: Uuid, engine: Option<MatchAnalysisEngine>| async move {
        facade.list_position_jobs(position, engine).await
    };
    record(t, "position jobs", jobs(p1, None)).await;
    record(
        t,
        "GNU Backgammon position jobs",
        jobs(p1, Some(MatchAnalysisEngine::Gnubg)),
    )
    .await;
    record(
        t,
        "NeonGammon position jobs",
        jobs(p1, Some(MatchAnalysisEngine::Bgsage)),
    )
    .await;
    record(t, "jobs of another position", jobs(at.p2, None)).await;
    record(t, "jobs of a missing position", jobs(missing, None)).await;
    record(
        t,
        "jobs in a competition",
        jobs(at.competition_position, None),
    )
    .await;
    let remove =
        |position: Uuid, id: Uuid| async move { facade.delete_position_job(position, id).await };
    record(t, "delete from a missing position", remove(missing, job(4))).await;
    record(t, "delete another position's job", remove(p1, job(8))).await;
    record(t, "delete a missing job", remove(p1, missing)).await;
    record(t, "delete a position analysis", remove(p1, job(1))).await;
    record(t, "delete a running dice job", remove(p1, job(5))).await;
    record(
        t,
        "delete in a competition",
        remove(at.competition_position, job(4)),
    )
    .await;
    record(t, "delete a completed dice job", remove(p1, job(4))).await;
    record(t, "delete a failed dice job", remove(at.p2, job(8))).await;
    record(t, "position jobs after deleting", jobs(p1, None)).await;

    // Imported analyses.
    let matches = [
        at.hedgehog,
        at.gnubg,
        at.rollouts,
        at.results,
        at.tutorial,
        at.hedgehog,
        at.competition,
        missing,
    ];
    for (n, id) in matches.into_iter().enumerate() {
        record(t, &format!("imported summary {n}"), async {
            facade.get_imported_analysis(id).await
        })
        .await;
    }
    for (name, position) in [
        ("imported records", at.recorded_position),
        ("imported records without values", p1),
        (
            "imported records of a decision with two",
            at.doubled_position,
        ),
        ("imported records with rollouts", at.rollout_record_position),
        ("imported records in a competition", at.competition_position),
        ("imported records of a missing position", missing),
    ] {
        record(t, name, async {
            facade.get_position_imported_analysis(position).await
        })
        .await;
    }
    record(t, "imported records of a move", async {
        facade.get_move_imported_analysis(at.doubled_move).await
    })
    .await;
    record(t, "imported records of a move in a competition", async {
        facade.get_move_imported_analysis(at.competition_move).await
    })
    .await;
    record(t, "imported records of a missing move", async {
        facade.get_move_imported_analysis(missing).await
    })
    .await;
    for (name, id, slot) in [
        ("checker rollout", at.checker_rollout, Some(0)),
        ("cube rollout", at.cube_rollout, None),
        ("checker rollout again", at.checker_rollout, Some(1)),
        (
            "rollout of a candidate without one",
            at.checker_rollout,
            Some(2),
        ),
        (
            "rollout of a checker decision without a slot",
            at.checker_rollout,
            None,
        ),
        ("rollout of an OGXM record", at.ogxm_record, Some(0)),
        ("rollout of a missing record", missing, Some(0)),
        ("rollout in a competition", at.competition_record, Some(0)),
    ] {
        record(t, name, async {
            facade.get_imported_rollout(id, slot).await
        })
        .await;
    }

    // Deletions.
    let delete = |id: Uuid, analysis: String, revision: i64| async move {
        facade.delete_analysis_entry(id, &analysis, revision).await
    };
    let revision = at.gnubg_revision;
    record(
        t,
        "delete with a negative revision",
        delete(at.gnubg, analysis(job(1)), -1),
    )
    .await;
    record(
        t,
        "delete from a missing match",
        delete(missing, analysis(job(1)), 0),
    )
    .await;
    record(
        t,
        "delete in a competition",
        delete(at.competition, imported(at.competition), 0),
    )
    .await;
    record(
        t,
        "delete with another revision",
        delete(at.gnubg, analysis(job(1)), revision + 1),
    )
    .await;
    record(
        t,
        "delete an unknown analysis",
        delete(at.gnubg, analysis(missing), revision),
    )
    .await;
    record(
        t,
        "delete another match's analysis",
        delete(at.gnubg, analysis(browse_tests::job(3)), revision),
    )
    .await;
    record(
        t,
        "delete a running analysis",
        delete(at.hedgehog, analysis(browse_tests::job(7)), 0),
    )
    .await;
    record(
        t,
        "select before deleting",
        select(at.gnubg, Some(analysis(job(1)))),
    )
    .await;
    record(
        t,
        "delete the chosen position analysis",
        delete(at.gnubg, analysis(job(1)), revision),
    )
    .await;
    record(
        t,
        "delete the whole-match analysis",
        delete(at.gnubg, analysis(browse_tests::job(1)), revision),
    )
    .await;
    record(
        t,
        "delete a failed analysis",
        delete(at.hedgehog, analysis(browse_tests::job(6)), 0),
    )
    .await;
    walk(
        facade,
        t,
        "catalog after deleting a failed analysis",
        at.hedgehog,
        None,
    )
    .await;
    record(
        t,
        "delete the imported analysis",
        delete(at.hedgehog, imported(at.hedgehog), 0),
    )
    .await;
    record(
        t,
        "delete the imported analysis again",
        delete(at.hedgehog, imported(at.hedgehog), 0),
    )
    .await;
    walk(facade, t, "catalog after deleting", at.gnubg, None).await;
    walk(
        facade,
        t,
        "catalog after deleting the imported analysis",
        at.hedgehog,
        None,
    )
    .await;
    record(t, "imported summary after deleting", async {
        facade.get_imported_analysis(at.hedgehog).await
    })
    .await;
    record(
        t,
        "result after deleting",
        result(at.recorded_position, None),
    )
    .await;
}

/// Jobs, saved decisions, checkpoints, imported analyses, choices and
/// revisions, in an order both stores share.
const TABLES: [(&str, &str, &str); 6] = [
    (
        "jobs",
        "SELECT json_build_array(id::text, kind, status, source_revision)::text
         FROM jobs ORDER BY created_at, id",
        "SELECT json_array(nd_uuid(id), kind, status, source_revision)
         FROM jobs ORDER BY created_at, id",
    ),
    (
        "move analyses",
        "SELECT json_build_array(id, job_id::text, position_uuid::text, kind)::text
         FROM move_analyses ORDER BY id",
        "SELECT json_array(id, nd_uuid(job_id), nd_uuid(position_uuid), kind)
         FROM move_analyses ORDER BY id",
    ),
    (
        "game checkpoints",
        "SELECT json_build_array(job_id::text, game_no)::text
         FROM match_analysis_games ORDER BY job_id, game_no",
        "SELECT json_array(nd_uuid(job_id), game_no)
         FROM match_analysis_games ORDER BY job_id, game_no",
    ),
    (
        "imported analyses",
        "SELECT json_build_array(m.filename, a.source_ordinal, a.position_uuid::text, a.game_no,
             a.source_move_no, a.kind, a.data)::text
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.filename, a.source_ordinal",
        "SELECT json_array(m.filename, a.source_ordinal, nd_uuid(a.position_uuid), a.game_no,
             a.source_move_no, a.kind, json(a.data))
         FROM imported_analyses a JOIN matches m ON m.id = a.match_uuid
         ORDER BY m.filename, a.source_ordinal",
    ),
    (
        "choices",
        "SELECT json_build_array(match_id::text, analysis_id, source_revision)::text
         FROM analysis_selections ORDER BY match_id",
        "SELECT json_array(nd_uuid(match_id), analysis_id, source_revision)
         FROM analysis_selections ORDER BY match_id",
    ),
    (
        "revisions",
        "SELECT json_build_array(id::text, revision)::text FROM (
             SELECT match_id AS id, revision FROM imported_analysis_revisions
             UNION ALL SELECT job_id, revision FROM native_analysis_revisions) r ORDER BY id",
        "SELECT json_array(nd_uuid(id), revision) FROM (
             SELECT match_id AS id, revision FROM imported_analysis_revisions
             UNION ALL SELECT job_id AS id, revision FROM native_analysis_revisions) ORDER BY id",
    ),
];

/// Run the scenario on PostgreSQL and on a library transferred from it, and
/// require the same answers and tables.
async fn compare(pool: PgPool) -> (parity::OnLibrary, Transcript, Seeded) {
    assert_eq!(SOURCES.len(), 8);
    seed(&pool).await;
    seed_catalog(&pool).await;
    let at = seeded(&pool).await;
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let before: HashSet<String> = sqlx::query_scalar(REVISIONS.0)
        .fetch_all(&pool)
        .await
        .unwrap()
        .into_iter()
        .collect();

    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let mut expected = Transcript::default();
    Box::pin(scenario(&postgres, &mut expected, &at)).await;
    for (name, sql, _) in TABLES {
        let mut rows = rows_on_postgres(&pool, sql).await;
        if name == "revisions" {
            revisions(&mut rows, &before);
        }
        expected.step::<Vec<Value>>(name, Ok(rows)).unwrap();
    }

    let mut found = Transcript::default();
    Box::pin(scenario(&library.facade, &mut found, &at)).await;
    for (name, _, sql) in TABLES {
        let mut rows = library
            .store()
            .read(move |db| -> anyhow::Result<_> { Ok(rows_on_library(db, sql)?) })
            .await
            .unwrap_or_else(|error| panic!("{sql}: {error}"));
        if name == "revisions" {
            revisions(&mut rows, &before);
        }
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
#[allow(clippy::too_many_lines)]
fn covered(found: &Transcript, at: &Seeded) {
    let ok = |name: &str| {
        let answer = step(found, name);
        assert!(answer.get("ok").is_some(), "{name}: {answer}");
        answer["ok"].clone()
    };
    let refused = |name: &str, kind: &str| {
        let answer = step(found, name);
        assert_eq!(answer["error"], kind, "{name}: {answer}");
    };
    let items = |name: &str| ok(name)["items"].as_array().unwrap().clone();
    // Two position analyses tie on their creation time; the catalog pages
    // through the whole-match, game-less and imported entries.
    let pages: Vec<Value> = (1..)
        .map_while(|page| {
            found
                .steps()
                .iter()
                .find(|step| step["step"] == format!("catalog page {page}"))
                .map(|step| step["answer"]["ok"].clone())
        })
        .collect();
    // The first page ends between the two position analyses that tie on
    // their creation time.
    assert_eq!(pages.len(), 2, "{pages:?}");
    assert_eq!(
        pages[0]["items"][1]["id"],
        format!("job:{}", job(2)),
        "{pages:?}"
    );
    assert_eq!(pages[1]["items"][0]["id"], format!("job:{}", job(1)));
    let listed: Vec<Value> = pages
        .iter()
        .flat_map(|page| page["items"].as_array().unwrap().clone())
        .collect();
    for scope in ["match", "position"] {
        assert!(
            listed.iter().any(|entry| entry["scope"] == scope),
            "{scope}"
        );
    }
    assert!(
        !listed
            .iter()
            .any(|entry| entry["id"] == format!("job:{}", job(7))),
        "an analysis of an older source revision is not listed"
    );
    let one_position: Vec<Value> = (1..)
        .map_while(|page| {
            found
                .steps()
                .iter()
                .find(|step| step["step"] == format!("catalog of one position page {page}"))
                .map(|step| step["answer"]["ok"]["items"].as_array().unwrap().clone())
        })
        .flatten()
        .collect();
    assert!(
        one_position
            .iter()
            .any(|entry| entry["scope"] == "position")
            && one_position.iter().any(|entry| entry["scope"] == "match")
            && one_position.len() < listed.len(),
        "the position filter keeps match entries and drops other positions' jobs"
    );
    assert!(
        ok("catalog with another match's choice page 1")["selected"].is_null()
            && ok("catalog with another match's choice page 1")["selected_id"].is_string()
    );
    assert!(ok("catalog with a stored choice page 1")["selected"].is_object());
    let hedgehog: Vec<Value> = (1..)
        .map_while(|page| {
            found
                .steps()
                .iter()
                .find(|step| {
                    step["step"] == format!("catalog with failed and running jobs page {page}")
                })
                .map(|step| step["answer"]["ok"]["items"].as_array().unwrap().clone())
        })
        .flatten()
        .collect();
    for status in ["failed", "running"] {
        assert!(
            hedgehog.iter().any(|entry| entry["status"] == status),
            "{status}"
        );
    }
    assert!(hedgehog.iter().any(|entry| entry["source"] == "imported"));
    for name in [
        "catalog in a competition",
        "catalog of 0",
        "catalog of 101",
        "catalog of another match's position",
        "cursor of another match",
        "cursor of another filter",
        "invalid cursor",
        "result in a competition",
        "result of an older choice",
        "result of another match's choice",
        "result of an unknown analysis",
        "result of another match's analysis",
        "result of an older analysis",
        "select in a competition",
        "select an unknown analysis",
        "select another match's analysis",
        "select an older analysis",
        "jobs in a competition",
        "delete a position analysis",
        "delete in a competition",
        "imported records in a competition",
        "rollout of a candidate without one",
        "rollout of a checker decision without a slot",
        "rollout of an OGXM record",
        "result of a missing imported analysis",
        "imported records of a move in a competition",
        "rollout in a competition",
        "delete with a negative revision",
        "delete in a competition",
    ] {
        refused(name, "UnprocessableEntity");
    }
    for name in [
        "catalog of a missing match",
        "result of a missing position",
        "select for a missing match",
        "jobs of a missing position",
        "delete from a missing position",
        "delete another position's job",
        "delete a missing job",
        "imported records of a missing position",
        "imported records of a missing move",
        "rollout of a missing record",
        "delete from a missing match",
        "delete an unknown analysis",
        "delete another match's analysis",
        "delete the imported analysis again",
    ] {
        refused(name, "NotFound");
    }
    for name in [
        "delete a running dice job",
        "delete with another revision",
        "delete a running analysis",
    ] {
        refused(name, "Conflict");
    }
    let depth = |name: &str| ok(name)["depth"].clone();
    assert_eq!(
        depth("result of the whole-match analysis"),
        "2-ply cubeless"
    );
    assert!(ok("result of the whole-match analysis")["decision"].is_object());
    assert_eq!(
        depth("result of a cubeless position analysis"),
        "2-ply cubeless"
    );
    assert_eq!(
        ok("result of a cubeless position analysis")["native_checker_equity_kind"],
        "cubeless"
    );
    assert_eq!(
        depth("result of an open position analysis"),
        "2-ply cubeless"
    );
    assert!(ok("result of an open position analysis")["analysis"].is_object());
    assert_eq!(
        depth("result of a position analysis under the source rule"),
        "2-ply cubeful"
    );
    assert!(ok("result of another position's analysis").is_null());
    assert!(
        !ok("result of the imported analysis")["records"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(ok("result without imported records").is_null());
    assert_eq!(
        ok("result of a game analysis")["native_checker_equity_kind"],
        "normalized_cubeful"
    );
    assert!(ok("result after choosing again")["decision"].is_object());
    assert!(ok("result of unsaved decisions").is_null());
    assert!(ok("result of an unreadable analysis").is_null());
    assert_eq!(
        ok("result of the chosen analysis")["analysis_id"],
        format!("imported:{}", at.hedgehog)
    );
    assert!(ok("result of the chosen position analysis")["analysis"].is_object());
    assert_eq!(
        ok("catalog after selecting")["selected_id"],
        format!("imported:{}", at.hedgehog)
    );
    assert_eq!(
        ok("catalog after replacing the choice")["selected_id"],
        format!("job:{}", job(1))
    );
    assert!(ok("catalog after selecting automatically")["selected_id"].is_null());
    assert!(
        ok("imported records with rollouts")
            .as_array()
            .unwrap()
            .iter()
            .any(|record| !record["rollout_slots"].as_array().unwrap().is_empty()),
        "a record of the rollout match lists its rollouts"
    );
    assert!(
        items("catalog after cataloguing page 1")
            .iter()
            .any(|entry| entry["source"] == "imported"),
        "the uncatalogued match's imported analysis is catalogued"
    );
    assert_eq!(
        ok("imported summary after cataloguing")["status"],
        "available"
    );
    let kinds = |name: &str| {
        ok(name)
            .as_array()
            .unwrap()
            .iter()
            .map(|job| job["kind"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds("position jobs"), ["analysis", "dice"]);
    assert_eq!(kinds("GNU Backgammon position jobs"), ["analysis", "dice"]);
    assert_eq!(kinds("NeonGammon position jobs"), ["analysis"]);
    assert_eq!(kinds("position jobs after deleting"), ["analysis", "dice"]);
    assert_eq!(ok("imported summary 0")["status"], "available");
    assert!(
        ok("imported summary 1")["engines"]
            .as_array()
            .unwrap()
            .len()
            == 1
    );
    assert_eq!(
        ok("imported records of a decision with two")
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        !ok("imported records of a move")
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(ok("checker rollout")["lines"][0]["trials"], 1296);
    assert!(ok("cube rollout")["lines"].is_array());
    assert!(ok("catalog after deleting page 1")["selected_id"].is_null());
    assert_eq!(
        ok("catalog after deleting a failed analysis page 1")["selected_id"],
        format!("imported:{}", at.hedgehog),
        "deleting one analysis keeps the choice of another"
    );
    assert_eq!(
        ok("result of a decision with two imported records")["records"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "a result shows the decision's primary record"
    );
    assert!(ok("catalog after deleting the imported analysis page 1")["selected_id"].is_null());
    assert_eq!(ok("imported summary after deleting")["status"], "missing");
    assert!(ok("result after deleting").is_null());
    let revisions = ok("revisions");
    let renewed = revisions
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row[1] == "new")
        .count();
    // The catalogued match and the deleted imported analysis.
    assert_eq!(renewed, 2, "{revisions}");
}

#[sqlx::test]
async fn analysis_catalog_matches_postgres(pool: PgPool) {
    let (library, found, at) = compare(pool).await;
    covered(&found, &at);
    library.close().await;
}

/// A library catalogs the imported analyses of a match imported before it
/// kept them when any read needs them; PostgreSQL answers 503 until its
/// browse-index worker has catalogued them.
#[sqlx::test]
async fn a_library_catalogs_imported_analyses_when_read(pool: PgPool) {
    seed(&pool).await;
    seed_catalog(&pool).await;
    let at = seeded(&pool).await;
    let (position, source_move): (Uuid, Uuid) = sqlx::query_as(&format!(
        "SELECT p.id, mm.id FROM positions p JOIN match_moves mm ON mm.position_uuid = p.id
         WHERE p.match_uuid = {} ORDER BY p.ordinal LIMIT 1",
        by_name(UNCATALOGUED)
    ))
    .fetch_one(&pool)
    .await
    .unwrap();
    let postgres = BackendFacade::new(crate::api::AppState::new(
        pool.clone(),
        crate::engine::Engine::new(MISSING_GNUBG.into()),
    ));
    let Err(preparing) = postgres
        .list_analysis_catalog(at.uncatalogued, AnalysisCatalogQuery::default())
        .await
    else {
        panic!("PostgreSQL catalogues the match in its browse-index worker");
    };
    assert_eq!(
        preparing.body.code.as_deref(),
        Some("index_preparing"),
        "{preparing:?}"
    );
    let library = parity::OnLibrary::transferred(&pool, MISSING_GNUBG, |state| state).await;
    let facade = &library.facade;
    let id = at.uncatalogued;
    let uncatalogue = || async {
        library
            .store()
            .write(move |tx| -> anyhow::Result<()> {
                tx.execute(
                    "DELETE FROM imported_analyses WHERE match_uuid = ?1",
                    [crate::sqlite_store::codec::Id(id)],
                )?;
                tx.execute(
                    "UPDATE matches SET imported_analysis_loaded = 0 WHERE id = ?1",
                    [crate::sqlite_store::codec::Id(id)],
                )?;
                Ok(())
            })
            .await
            .unwrap();
    };
    let catalogued = || async {
        library
            .store()
            .read(move |db| -> anyhow::Result<i64> {
                Ok(db.query_row(
                    "SELECT count(*) FROM imported_analyses WHERE match_uuid = ?1",
                    [crate::sqlite_store::codec::Id(id)],
                    |row| row.get(0),
                )?)
            })
            .await
            .unwrap()
    };
    uncatalogue().await;
    let page = facade
        .list_analysis_catalog(id, AnalysisCatalogQuery::default())
        .await
        .unwrap();
    assert!(page.items.iter().any(|entry| entry.source == "imported"));
    let records = catalogued().await;
    assert!(records > 0);
    uncatalogue().await;
    assert_eq!(
        facade.get_imported_analysis(id).await.unwrap().record_count,
        records
    );
    uncatalogue().await;
    assert!(
        !facade
            .get_position_imported_analysis(position)
            .await
            .unwrap()
            .is_empty()
    );
    uncatalogue().await;
    assert!(
        !facade
            .get_move_imported_analysis(source_move)
            .await
            .unwrap()
            .is_empty()
    );
    uncatalogue().await;
    let result = facade
        .get_position_analysis_result(position, None)
        .await
        .unwrap()
        .expect("the imported analysis of the position");
    assert!(!result.records.is_empty());
    uncatalogue().await;
    facade.select_displayed_analysis(id, None).await.unwrap();
    assert_eq!(catalogued().await, records);
    library.close().await;
}
