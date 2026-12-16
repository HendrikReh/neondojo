use super::*;
use crate::{
    engine::Candidate,
    match_analysis::{RatingMethod, decision, evaluated_cube_decision, unavailable_decision},
    model::{PlayerAnalysisSummary, PlayerPerformanceRating},
    sqlite_store::codec::Json,
};

fn checker(eqs: &[f64]) -> Decision {
    let mut d = decision(0, "checker", "6/5", "6/5", Some((0.2, 0.2)));
    d.checker_candidates = eqs
        .iter()
        .enumerate()
        .map(|(i, &equity)| Candidate {
            rank: i as i32 + 1,
            notation: format!("move {i}"),
            path: None,
            equity,
            probabilities: Vec::new(),
            plies: Some(3),
        })
        .collect();
    d
}

#[test]
fn checker_spread_uses_all_saved_choices_and_includes_the_played_move() {
    let forced = decision(0, "checker", "dance", "dance", None);
    let mut played = checker(&[0.2, 0.1999]);
    played.played_equity = Some(0.1);
    played.equity_loss = 0.1;
    let counts = Counts::from_decisions(&[
        forced,
        checker(&[0.2]),
        checker(&[0.2, 0.199001]),
        checker(&[0.2, 0.199]),
        checker(&[0.2, 0.14, 0.2]),
        played,
    ])
    .unwrap();
    assert_eq!(counts.checker, [6, 0]);
    assert_eq!(counts.unforced, [3, 0]);
    assert!(Counts::from_decisions(&[checker(&[])]).is_none());
    assert!(Counts::from_decisions(&[unavailable_decision(1, "cube", "take")]).is_none());
}

#[test]
fn optional_cash_and_obvious_waits_are_excluded_but_answers_count() {
    assert!(!counts_offer(0.8, 0.6, 1., false));
    assert!(counts_offer(0.8, 0.600001, 1., false));
    assert!(counts_offer(0.8, 0.1, 1., true));
    assert!(!counts_offer(1.21, 1.4, 1., false));
    assert!(!counts_offer(1.00055, 2.4, 1., false));
    assert!(!counts_offer(1., 2., 1., true));
    assert!(counts_offer(1.00155, 2.4, 1., false));
    assert!(!counts_offer(-0.95, -0.98, 1., false));
    assert!(counts_offer(-0.85, -0.91, 1., false));
    let take = evaluated_cube_decision(1, "take", 0.9, 1., 1.).unwrap();
    let pass = evaluated_cube_decision(1, "drop", 0.9, 1., 1.).unwrap();
    assert_eq!(Counts::from_decisions(&[take, pass]).unwrap().close, [0, 2]);
    let mut mwc = evaluated_cube_decision(1, "no double", 0.9, 1., 1.).unwrap();
    mwc.cube_evaluation.as_mut().unwrap().unit = CubeEquityUnit::Mwc;
    assert!(Counts::from_decisions(&[mwc]).is_none());
}

fn classic() -> MatchAnalysisSummary {
    MatchAnalysisSummary {
        engine: "GNU Backgammon test".into(),
        plies: 3,
        total_games: 1,
        completed_games: 1,
        total_moves: 2,
        analyzed_moves: 2,
        players: [
            PlayerAnalysisSummary {
                checker_decisions: 2,
                checker_equity_loss: 0.04,
                ..Default::default()
            },
            PlayerAnalysisSummary {
                player: 1,
                ..Default::default()
            },
        ],
        performance_rating: Some(PerformanceRatingSummary {
            method: RatingMethod::Gnubg.id().into(),
            profile: RatingMethod::Gnubg.profile("GNU Backgammon test", 3, true),
            games: 1,
            multiplier: 1.,
            players: [
                PlayerPerformanceRating {
                    value: Some(10.),
                    unforced_checker_moves: 2,
                    normalized_equity_loss: 0.04,
                    ..Default::default()
                },
                PlayerPerformanceRating {
                    player: 1,
                    ..Default::default()
                },
            ],
        }),
        xg_counts_v1: None,
    }
}

#[test]
fn scale_only_one_point_pr_and_reject_missing_decisions() {
    let mut summary = classic();
    let counts = Counts::from_decisions(&[checker(&[0.2, 0.15]), checker(&[0.2, 0.1999])]).unwrap();
    for (length, expected) in [(0, 20.), (1, 30.), (3, 20.)] {
        let rating = project(&summary, length, Some(counts)).unwrap();
        assert_eq!(rating.players[0].normalized_equity_loss, 0.04);
        assert_eq!(rating.players[0].value, Some(expected));
        assert_eq!(rating.players[1].value, None);
        let mut projected = summary.clone();
        projected.performance_rating = Some(rating);
        assert!(super::super::validated_rating(&projected).is_some());
    }
    assert!(project(&summary, 1, None).is_none());
    assert!(project(&summary, 1, Some(Counts::default())).is_none());
    summary.analyzed_moves = 1;
    assert!(project(&summary, 1, Some(counts)).is_none());
}

#[test]
fn legacy_and_cached_results_switch_without_changing_the_job() -> anyhow::Result<()> {
    let db = rusqlite::Connection::open_in_memory()?;
    crate::library::functions::register(&db)?;
    db.execute_batch(
        "CREATE TABLE configuration_state(singleton INTEGER,current_configuration TEXT);
        INSERT INTO configuration_state VALUES(1,'{}');
        CREATE TABLE jobs(id INTEGER,result TEXT);CREATE TABLE matches(match_length INTEGER);
        INSERT INTO matches VALUES(1);CREATE TABLE move_analyses(job_id INTEGER,data TEXT);",
    )?;
    let mut raw = classic();
    db.execute("INSERT INTO jobs VALUES(1,?1)", [Json(&raw)])?;
    let sql = format!(
        "SELECT {} FROM jobs j CROSS JOIN matches m",
        sqlite::rated_result()
    );
    let read = || {
        db.query_row(&sql, [], |r| {
            r.get::<_, Option<Json<MatchAnalysisSummary>>>(0)
        })
    };
    let value = || {
        read()
            .unwrap()
            .unwrap()
            .0
            .performance_rating
            .unwrap()
            .players[0]
            .value
    };
    assert_eq!(value(), Some(10.));
    db.execute("UPDATE configuration_state SET current_configuration=json_set(current_configuration,'$.analysis.pr_method','xg')",[])?;
    assert!(read()?.is_none());
    let mut mistake = checker(&[0.2, 0.16]);
    mistake.played_equity = Some(0.16);
    mistake.equity_loss = 0.04;
    let moves = [mistake, checker(&[0.2, 0.1999])];
    for d in &moves {
        db.execute("INSERT INTO move_analyses VALUES(1,?1)", [Json(d)])?;
    }
    assert_eq!(value(), Some(30.));
    raw.xg_counts_v1 = Counts::from_decisions(&moves);
    db.execute("UPDATE jobs SET result=?1", [Json(&raw)])?;
    assert_eq!(value(), Some(30.));
    db.execute(
        "UPDATE configuration_state SET current_configuration='{}'",
        [],
    )?;
    assert_eq!(value(), Some(10.));
    Ok(())
}
