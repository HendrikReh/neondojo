#[cfg(unix)]
mod lease;
#[cfg(unix)]
mod worker_lifetime;

use super::dice;
use crate::{
    engine::Engine,
    engines::AnalysisEngine,
    play::engine_match::{self, GameDice},
};
use uuid::Uuid;


#[tokio::test]
#[ignore = "requires local GNUbg with embedded Python"]
async fn identical_engines_split_a_pair_with_multiple_games() {
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()));
    rules.check_installation().await.unwrap();
    let engine_a = AnalysisEngine::Gnubg(rules.clone());
    let engine_b = AnalysisEngine::Gnubg(rules.clone());
    let seed = Uuid::from_u128(13);
    assert_eq!(
        dice::opening(seed, 1).unwrap(),
        [[1, 1], [2, 2], [4, 4], [6, 3]]
    );
    let schedule = |game| {
        Ok(GameDice {
            opening: dice::opening(seed, game)?,
            turns: dice::turns(seed, game),
        })
    };
    let first = engine_match::play(
        &rules,
        [&engine_a, &engine_b],
        [1, 1],
        DuelUnit::Match { length: 5 },
        schedule,
    )
    .await
    .unwrap();
    let second = engine_match::play(
        &rules,
        [&engine_b, &engine_a],
        [1, 1],
        DuelUnit::Match { length: 5 },
        schedule,
    )
    .await
    .unwrap();
    assert!(first.games > 1);
    assert_eq!(first.scores, second.scores);
    assert_eq!(first.games, second.games);
    let measured = first
        .costs
        .map(|side| side.expect("GNUbg reports its engine cost"));
    let checker_turns = crate::import::sgf::parse_sgf_source_moves(&first.sgf)
        .unwrap()
        .1
        .iter()
        .filter(|turn| turn.kind == "checker")
        .count();
    assert_eq!(
        measured
            .iter()
            .map(|side| side.moves as usize)
            .sum::<usize>(),
        checker_turns
    );
    assert!(
        measured
            .iter()
            .all(|side| side.cost.cpu_us > 0 && side.cost.wall_us > 0)
    );
    let archived = crate::import::parse_sgf(&first.sgf).unwrap();
    assert_eq!(archived.games.len(), first.games as usize);
    let metadata = crate::databases::source_metadata(&first.sgf);
    assert_eq!(metadata.result_state, "completed");
    assert_eq!(metadata.white_score, Some(first.scores[0]));
    assert_eq!(metadata.black_score, Some(first.scores[1]));
    let first = crate::import::sgf::parse_sgf_source_moves(&first.sgf)
        .unwrap()
        .1;
    let second = crate::import::sgf::parse_sgf_source_moves(&second.sgf)
        .unwrap()
        .1;
    assert!(first.iter().any(|turn| turn.kind == "cube"));
    assert_eq!(
        first
            .iter()
            .map(|turn| (&turn.notation, turn.dice, turn.player))
            .collect::<Vec<_>>(),
        second
            .iter()
            .map(|turn| (&turn.notation, turn.dice, turn.player))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
#[ignore = "requires local GNUbg with embedded Python"]
async fn cubeless_money_block_plays_independent_games_without_cube_or_jacoby() {
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()));
    rules.check_installation().await.unwrap();
    let gnubg = AnalysisEngine::Gnubg(rules.clone());
    let seed = Uuid::from_u128(29);
    let schedule = |game| {
        Ok(GameDice {
            opening: dice::opening(seed, game)?,
            turns: dice::turns(seed, game),
        })
    };
    let unit = DuelUnit::MoneyCubeless { games: 12 };
    let first = engine_match::play(&rules, [&gnubg, &gnubg], [1, 1], unit, schedule)
        .await
        .unwrap();
    let second = engine_match::play(&rules, [&gnubg, &gnubg], [1, 1], unit, schedule)
        .await
        .unwrap();
    assert_eq!(first.games, 12);
    let outcomes = first.outcomes.unwrap();
    assert_eq!(outcomes.iter().flatten().sum::<i32>(), 12);
    assert_eq!(
        first.scores,
        outcomes.map(|side| side[0] + 2 * side[1] + 3 * side[2])
    );
    // Deterministic engines replay the same dice identically.
    assert_eq!(
        (first.scores, first.sgf.len()),
        (second.scores, second.sgf.len())
    );
    assert!(first.sgf.contains("RU[NoCube]"), "{}", &first.sgf[..300]);
    assert!(!first.sgf.contains("Jacoby"), "gammons must count");
    let turns = crate::import::sgf::parse_sgf_source_moves(&first.sgf)
        .unwrap()
        .1;
    assert!(turns.iter().all(|turn| turn.kind == "checker"));
    let archived = crate::import::parse_sgf(&first.sgf).unwrap();
    assert_eq!(archived.games.len(), 12);
    assert!(first.costs.iter().all(Option::is_some));
}

#[tokio::test]
#[ignore = "requires local GNUbg and the NeonGammon assets"]
async fn cubeless_neongammon_plays_a_money_block_against_gnubg() {
    let mut profile = crate::engines::NeonGammonSnapshot {
        cubeless: true,
        ..crate::engines::NeonGammonEngine::probe(2, 2).await.unwrap()
    };
    profile.plies = 2;
    let sage = crate::engines::NeonGammonEngine::new(profile).unwrap();
    assert!(sage.version().await.unwrap().contains("2ply cubeless"));
    let sage = AnalysisEngine::NeonGammon(sage);
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()));
    let gnubg = AnalysisEngine::Gnubg(rules.clone());
    let seed = Uuid::from_u128(31);
    let schedule = |game| {
        Ok(GameDice {
            opening: dice::opening(seed, game)?,
            turns: dice::turns(seed, game),
        })
    };
    let unit = DuelUnit::MoneyCubeless { games: 3 };
    for bots in [[&gnubg, &sage], [&sage, &gnubg]] {
        let finished = engine_match::play(&rules, bots, [1, 2], unit, schedule)
            .await
            .unwrap();
        assert_eq!(finished.outcomes.unwrap().iter().flatten().sum::<i32>(), 3);
        let turns = crate::import::sgf::parse_sgf_source_moves(&finished.sgf)
            .unwrap()
            .1;
        assert!(turns.iter().all(|turn| turn.kind == "checker"));
        let retained = crate::imported_analysis::extract(&finished.sgf).unwrap();
        let retained: Vec<_> = retained
            .iter()
            .filter(|record| record.engine == "NeonGammon")
            .collect();
        assert!(!retained.is_empty());
        for record in retained {
            assert_eq!(record.raw["cubeless"], true);
            assert_eq!(record.depth.as_deref(), Some("2-ply cubeless"));
            assert!(
                record
                    .candidates
                    .iter()
                    .all(|c| c.equity_kind == "cubeless")
            );
        }
        assert!(finished.costs.iter().all(Option::is_some));
    }
}

#[tokio::test]
#[ignore = "requires local GNUbg and a BGBlitz install"]
async fn tachiai_plays_cube_matches_and_money_blocks() {
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()));
    rules.check_installation().await.unwrap();
    let tachiai = AnalysisEngine::TachiAi(crate::engines::TachiEngine::new(
        crate::engines::TachiSnapshot::probe(2).await.unwrap(),
    ));
    let gnubg = AnalysisEngine::Gnubg(rules.clone());
    let seed = Uuid::from_u128(47);
    let schedule = |game| {
        Ok(GameDice {
            opening: dice::opening(seed, game)?,
            turns: dice::turns(seed, game),
        })
    };
    let mut cube_actions = 0;
    for bots in [[&gnubg, &tachiai], [&tachiai, &gnubg]] {
        let finished = engine_match::play(
            &rules,
            bots,
            [1, 2],
            DuelUnit::Match { length: 7 },
            schedule,
        )
        .await
        .unwrap();
        assert!(
            finished.scores.iter().any(|&score| score >= 7),
            "{:?}",
            finished.scores
        );
        let tachiai_side = usize::from(matches!(bots[1], AnalysisEngine::TachiAi(_)));
        // TachiAI reports no engine cost; GNUbg does.
        assert!(finished.costs[tachiai_side].is_none());
        let turns = crate::import::sgf::parse_sgf_source_moves(&finished.sgf)
            .unwrap()
            .1;
        cube_actions += turns
            .iter()
            .filter(|turn| turn.kind != "checker" && turn.player == tachiai_side as i32)
            .count();
    }
    assert!(
        cube_actions > 0,
        "TachiAI made no cube action in two 7-point matches"
    );
    let finished = engine_match::play(
        &rules,
        [&tachiai, &tachiai],
        [1, 2],
        DuelUnit::MoneyCubeless { games: 2 },
        schedule,
    )
    .await
    .unwrap();
    assert_eq!(finished.outcomes.unwrap().iter().flatten().sum::<i32>(), 2);
}

use super::{
    Competitor, DiceMode, DuelFormat, GameOutcomes, MatchCost, MatchResult, SeriesConfig,
    SideCostSummary, runner::match_plan, student_t_975, summarize,
};
use crate::play::engine_match::DuelUnit;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use tower::ServiceExt;

#[test]
fn seeds_follow_board_sides_and_pair_statistics_exclude_the_unpaired_match() {
    let profile = Competitor {
        engine_id: "gnubg".into(),
        plies: 1,
    };
    let mut config = SeriesConfig {
        a: profile.clone(),
        b: profile,
        format: DuelFormat::Match,
        block_games: None,
        mode: DiceMode::default(),
        match_length: 5,
        count: 20,
        seed: Uuid::nil(),
    };
    let first = match_plan(&config, 0);
    let second = match_plan(&config, 1);
    assert!(!first.swapped);
    assert!(second.swapped);
    assert_eq!(first.seed, second.seed);
    assert_ne!(first.seed, match_plan(&config, 2).seed);
    let mut results = (0..41)
        .map(|index| MatchResult {
            match_index: index,
            seed: match_plan(&config, index).seed,
            score_a: if index % 2 == 0 { 5 } else { 3 },
            score_b: if index % 2 == 0 { 3 } else { 5 },
            games: 5,
            cost: Default::default(),
            outcomes: None,
        })
        .collect::<Vec<_>>();
    let stats = summarize(DuelFormat::Match, config.mode, &results);
    assert_eq!(stats.complete_pairs, 20);
    assert_eq!((stats.wins_a, stats.wins_b), (20, 20));
    assert_eq!(stats.win_rate_a, Some(0.5));
    // Every pair splits 1–1, so the pair means have no variance.
    assert_eq!(stats.confidence_interval_a, Some([0.5, 0.5]));
    results.truncate(1);
    assert_eq!(
        summarize(DuelFormat::Match, config.mode, &results).win_rate_a,
        None
    );
    config.mode = DiceMode::Random;
    assert_ne!(match_plan(&config, 0).seed, match_plan(&config, 1).seed);
    assert!(!match_plan(&config, 1).swapped);
    assert_eq!(
        summarize(DuelFormat::Match, config.mode, &results).win_rate_a,
        Some(1.0)
    );
}

/// Pairs as (A wins both legs, B wins both legs, split 1–1).
fn paired_results(a_both: usize, b_both: usize, split: usize) -> Vec<MatchResult> {
    let outcomes = std::iter::repeat_n([true, true], a_both)
        .chain(std::iter::repeat_n([false, false], b_both))
        .chain(std::iter::repeat_n([true, false], split));
    outcomes
        .flatten()
        .enumerate()
        .map(|(index, a_wins)| MatchResult {
            match_index: index as i32,
            seed: Uuid::nil(),
            score_a: if a_wins { 5 } else { 2 },
            score_b: if a_wins { 2 } else { 5 },
            games: 3,
            cost: Default::default(),
            outcomes: None,
        })
        .collect()
}

fn assert_interval(results: &[MatchResult], expected: [f64; 2]) {
    let [lower, upper] = summarize(DuelFormat::Match, DiceMode::Paired, results)
        .confidence_interval_a
        .unwrap();
    assert!(
        (lower - expected[0]).abs() < 1e-4,
        "lower {lower} vs {}",
        expected[0]
    );
    assert!(
        (upper - expected[1]).abs() < 1e-4,
        "upper {upper} vs {}",
        expected[1]
    );
}

#[test]
fn student_t_quantile_matches_reference_values() {
    // scipy.stats.t.ppf(0.975, df)
    for (df, expected) in [
        (19, 2.093_024_054_408_308_7),
        (20, 2.085_963_447_265_864_4),
        (50, 2.008_559_112_100_760_7),
        (99, 1.984_216_951_586_417_2),
        (999, 1.962_341_461_133_449_5),
    ] {
        assert!((student_t_975(df) - expected).abs() < 1e-4, "df {df}");
    }
}

#[test]
fn pair_interval_uses_the_empirical_variance_of_pair_means() {
    // Reference: mean ± t(0.975, n−1) · s / √n with scipy, s the sample
    // standard deviation of the pair means.
    // 100 pairs: 23 won 2–0 by A, 16 by B, 61 split (a real GNUbg/NeonGammon series).
    assert_interval(&paired_results(23, 16, 61), [0.473_123_1, 0.596_876_9]);
    assert_interval(&paired_results(8, 2, 10), [0.496_269_7, 0.803_730_3]);
    // Bounds stay within [0, 1].
    assert_interval(&paired_results(18, 0, 2), [0.877_974_1, 1.0]);
    assert_interval(&paired_results(20, 0, 0), [1.0, 1.0]);
    // Below 20 complete pairs no interval is shown.
    assert_eq!(
        summarize(
            DuelFormat::Match,
            DiceMode::Paired,
            &paired_results(10, 0, 9)
        )
        .confidence_interval_a,
        None
    );
}

#[test]
fn engine_cost_is_summed_per_side_over_measured_counted_matches() {
    let mut results = paired_results(1, 1, 1);
    // Legacy matches without a measurement stay out of the cost summary.
    results[0].cost = MatchCost {
        cpu_us_a: Some(3_000_000),
        wall_us_a: Some(1_000_000),
        moves_a: Some(20),
        cpu_us_b: Some(500_000),
        wall_us_b: Some(400_000),
        moves_b: Some(25),
    };
    results[1].cost = MatchCost {
        cpu_us_a: Some(1_000_000),
        wall_us_a: Some(1_000_000),
        moves_a: Some(20),
        ..Default::default()
    };
    // The unpaired last match is not counted in paired mode.
    results.push(MatchResult {
        match_index: 6,
        seed: Uuid::nil(),
        score_a: 5,
        score_b: 0,
        games: 1,
        cost: MatchCost {
            cpu_us_a: Some(9_000_000_000),
            wall_us_a: Some(9_000_000_000),
            moves_a: Some(1),
            ..Default::default()
        },
        outcomes: None,
    });
    let stats = summarize(DuelFormat::Match, DiceMode::Paired, &results);
    assert_eq!(
        stats.cost_a,
        Some(SideCostSummary {
            measured_matches: 2,
            moves: 40,
            cpu_ms_per_move: 100.0,
            wall_ms_per_move: 50.0,
        })
    );
    assert_eq!(
        stats.cost_b,
        Some(SideCostSummary {
            measured_matches: 1,
            moves: 25,
            cpu_ms_per_move: 20.0,
            wall_ms_per_move: 16.0,
        })
    );
    assert_eq!(
        summarize(
            DuelFormat::Match,
            DiceMode::Paired,
            &paired_results(1, 0, 0)
        )
        .cost_a,
        None
    );
}

/// Two paired cubeless money blocks of 10 games each per pair index.
fn money_pairs(pairs: i32) -> Vec<MatchResult> {
    let points = |side: [i32; 3]| side[0] + 2 * side[1] + 3 * side[2];
    (0..pairs)
        .flat_map(|i| {
            let a1 = [4 + i % 3, i32::from(i % 5 == 0), i32::from(i % 7 == 0)];
            let gammon_b1 = i32::from(i % 2 == 0);
            let b1 = [10 - a1.iter().sum::<i32>() - gammon_b1, gammon_b1, 0];
            let a2 = [5 - i % 2, 0, 0];
            let (gammon_b2, backgammon_b2) = (i32::from(i % 3 == 0), i32::from(i % 4 == 0));
            let b2 = [
                10 - a2.iter().sum::<i32>() - gammon_b2 - backgammon_b2,
                gammon_b2,
                backgammon_b2,
            ];
            [(a1, b1), (a2, b2)]
        })
        .enumerate()
        .map(|(index, (a, b))| MatchResult {
            match_index: index as i32,
            seed: Uuid::nil(),
            score_a: points(a),
            score_b: points(b),
            games: 10,
            cost: Default::default(),
            outcomes: Some([a, b].concat()),
        })
        .collect()
}

#[test]
fn money_blocks_report_points_per_game_with_a_pair_interval() {
    // Reference: scipy t interval over the 20 pair means of net points per game.
    let stats = summarize(
        DuelFormat::MoneyCubeless,
        DiceMode::Paired,
        &money_pairs(20),
    );
    let money = stats.money.unwrap();
    assert_eq!(money.games, 400);
    assert_eq!(money.points_per_game_a, Some(-0.0625));
    let [lower, upper] = money.confidence_interval.unwrap();
    assert!((lower - -0.131_616_095_196_110_9).abs() < 1e-4, "{lower}");
    assert!((upper - 0.006_616_095_196_110_88).abs() < 1e-4, "{upper}");
    assert_eq!(
        (money.outcomes_a, money.outcomes_b),
        (
            GameOutcomes {
                single: 189,
                gammon: 4,
                backgammon: 3
            },
            GameOutcomes {
                single: 182,
                gammon: 17,
                backgammon: 5
            },
        )
    );
    // Games won replace match wins; the match win-rate interval does not apply.
    assert_eq!((stats.wins_a, stats.wins_b), (196, 204));
    assert_eq!(stats.win_rate_a, Some(0.49));
    assert_eq!(stats.confidence_interval_a, None);
    // Without enough pairs there is no interval; an unpaired leg is not counted.
    let mut few = money_pairs(19);
    few.truncate(37);
    let money = summarize(DuelFormat::MoneyCubeless, DiceMode::Paired, &few)
        .money
        .unwrap();
    assert_eq!(money.games, 360);
    assert_eq!(money.confidence_interval, None);
    // Without pairing every block is an observation.
    let random = summarize(
        DuelFormat::MoneyCubeless,
        DiceMode::Random,
        &money_pairs(10),
    );
    assert!(random.money.unwrap().confidence_interval.is_some());
}

#[test]
fn saved_configuration_selects_a_validated_duel_unit() {
    let match_config: SeriesConfig = serde_json::from_value(serde_json::json!({
        "a": {"engine_id": "gnubg", "plies": 2},
        "b": {"engine_id": "gnubg", "plies": 2},
        "format": "match",
        "match_length": 7, "count": 3, "mode": "paired", "seed": Uuid::nil(),
    }))
    .unwrap();
    assert_eq!(match_config.format, DuelFormat::Match);
    assert_eq!(match_config.unit().unwrap(), DuelUnit::Match { length: 7 });
    let mut money = match_config.clone();
    money.format = DuelFormat::MoneyCubeless;
    money.match_length = 0;
    money.block_games = Some(1000);
    assert_eq!(
        money.unit().unwrap(),
        DuelUnit::MoneyCubeless { games: 1000 }
    );
    for (length, games) in [(5, Some(100)), (0, None), (0, Some(0)), (0, Some(1001))] {
        money.match_length = length;
        money.block_games = games;
        assert!(money.unit().is_err(), "{length} {games:?}");
    }
}




async fn read_json(response: axum::response::Response) -> serde_json::Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
#[ignore = "requires local GNUbg and the NeonGammon assets"]
async fn neongammon_and_gnubg_complete_both_legs() {
    let sage = crate::engines::NeonGammonEngine::probe(2, 2).await.unwrap();
    let sage = AnalysisEngine::NeonGammon(crate::engines::NeonGammonEngine::new(sage).unwrap());
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()));
    let gnubg = AnalysisEngine::Gnubg(rules.clone());
    let seed = Uuid::nil();
    let schedule = |game| {
        Ok(GameDice {
            opening: dice::opening(seed, game)?,
            turns: dice::turns(seed, game),
        })
    };
    let first = engine_match::play(
        &rules,
        [&gnubg, &sage],
        [1, 2],
        DuelUnit::Match { length: 1 },
        schedule,
    )
    .await
    .unwrap();
    let second = engine_match::play(
        &rules,
        [&sage, &gnubg],
        [2, 1],
        DuelUnit::Match { length: 1 },
        schedule,
    )
    .await
    .unwrap();
    assert_eq!(first.games, 1);
    assert_eq!(second.games, 1);
    // Both the native GNUbg side and the external NeonGammon side are measured.
    for side in first.costs.iter().chain(&second.costs) {
        let side = side.expect("each engine reports its cost");
        assert!(side.moves > 0 && side.cost.cpu_us > 0 && side.cost.wall_us > 0);
    }
    let first = crate::import::sgf::parse_sgf_source_moves(&first.sgf)
        .unwrap()
        .1;
    let second = crate::import::sgf::parse_sgf_source_moves(&second.sgf)
        .unwrap()
        .1;
    for (a, b) in first.iter().zip(&second) {
        assert_eq!(a.player, b.player);
        assert_eq!(a.dice, b.dice);
    }
}

#[tokio::test]
#[ignore = "requires local GNUbg and the NeonGammon assets"]
async fn mixed_duel_preserves_legal_moves_for_retained_seed() {
    let sage = crate::engines::NeonGammonEngine::probe(3, 10)
        .await
        .unwrap();
    let sage = AnalysisEngine::NeonGammon(crate::engines::NeonGammonEngine::new(sage).unwrap());
    let rules = Engine::new(std::env::var("GNUBG_BIN").unwrap_or_else(|_| "gnubg".into()))
        .with_threads(Some(10));
    let gnubg = AnalysisEngine::Gnubg(rules.clone());
    let config = SeriesConfig {
        a: Competitor {
            engine_id: "gnubg".into(),
            plies: 3,
        },
        b: Competitor {
            engine_id: "neongammon".into(),
            plies: 3,
        },
        format: DuelFormat::Match,
        match_length: 5,
        block_games: None,
        count: 100,
        mode: DiceMode::Paired,
        seed: Uuid::parse_str("8c0a1bb0-90c3-444b-871a-492bcaca83ff").unwrap(),
    };
    let seed = match_plan(&config, 64).seed;
    engine_match::play(
        &rules,
        [&gnubg, &sage],
        [3, 3],
        DuelUnit::Match { length: 5 },
        |game| {
            Ok(GameDice {
                opening: dice::opening(seed, game)?,
                turns: dice::turns(seed, game),
            })
        },
    )
    .await
    .unwrap();
}

