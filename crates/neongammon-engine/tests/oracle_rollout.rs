// SPDX-License-Identifier: MPL-2.0
//! Bit-exact comparison of rollouts with golden fixtures from the
//! NeonGammon 5.0.0 wheel (`tools/neongammon-rs/generate_rollout_fixtures.py`):
//! cubeful and cubeless post-move rollouts and cube-action rollouts, with
//! one thread and with eight, and the single-threaded progress reports, and
//! cubeful post-move rollouts of finished games.
//!
//! Needs the model files: set `NEONGAMMON_MODELS_DIR` to the wheel's
//! `neongammon/_assets/models`.

mod common;

use std::path::PathBuf;
use std::sync::Mutex;

use common::{Context, Mismatches, board, f64s, read_fixture};
use neongammon_engine::bearoff::BearoffDb;
use neongammon_engine::nn::nested_probs;
use neongammon_engine::{Engine, RolloutConfig, RolloutControl, Stage11};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    /// (decision ply, truncation depth, trials, bearoff database)
    configs: Vec<(u8, usize, usize, bool)>,
    cases: Vec<Case>,
    terminal: Vec<Terminal>,
}

/// A finished game rolled out from the winner's post-move perspective.
#[derive(Deserialize)]
struct Terminal {
    board: Vec<i32>,
    context: Context,
    values: String,
}

#[derive(Deserialize)]
struct Case {
    config: usize,
    seed: u32,
    operation: String,
    board: Vec<i32>,
    ctx: usize,
    serial: String,
    threaded: String,
    flags: Vec<bool>,
    progress: Vec<(usize, usize)>,
}

#[derive(Deserialize)]
struct Contexts {
    contexts: Vec<Context>,
}

/// Engines with and without the bearoff database.
fn engines() -> Option<[Engine; 2]> {
    let Some(dir) = std::env::var_os("NEONGAMMON_MODELS_DIR") else {
        eprintln!("NEONGAMMON_MODELS_DIR not set: rollout comparison skipped");
        return None;
    };
    let dir = PathBuf::from(dir);
    let db = BearoffDb::load(&dir.join("../data/bearoff_1sided.db")).unwrap();
    Some([
        Engine::new(Stage11::load(&dir).unwrap(), None),
        Engine::new(Stage11::load(&dir).unwrap(), Some(db)),
    ])
}

/// The facade's values of one case and the decision flags.
fn run(
    engine: &Engine,
    case: &Case,
    ctx: &Context,
    config: &RolloutConfig,
    control: &RolloutControl<'_>,
) -> (Vec<f64>, Vec<bool>) {
    let b = board(&case.board);
    let nested = |p: [f32; 5]| nested_probs(p.map(f64::from));
    match case.operation.as_str() {
        "cube" => {
            let r = engine
                .rollout_cube_action(&b, &ctx.cube_context(), config, control)
                .unwrap();
            let d = r.decision;
            let mut values = nested(r.probs).to_vec();
            values.extend([
                r.cubeless_equity,
                f64::from(d.equity_nd),
                f64::from(d.equity_dt),
                f64::from(d.equity_dp),
                f64::from(d.optimal_equity),
                f64::from(d.equity_dt_unbeavered),
                r.cubeless_se,
                r.nd_se,
                r.dt_se,
                r.dt_unbeavered_se,
            ]);
            (values, vec![d.should_double, d.should_take, d.is_beaver])
        }
        op => {
            let cube = (op == "post_cubeful").then(|| ctx.cube_context());
            let r = engine
                .rollout_post_move(&b, cube.as_ref(), config, control)
                .unwrap();
            let mut values = nested(r.probs).to_vec();
            values.extend([
                r.cubeless_equity,
                r.cubeful_equity,
                r.cubeless_se,
                r.cubeful_se.unwrap_or(f64::NAN),
            ]);
            (values, Vec::new())
        }
    }
}

fn compare(threads: usize) {
    let Some(engines) = engines() else { return };
    let fixture: Fixture = read_fixture("rollout-5.0.0.json");
    let contexts = read_fixture::<Contexts>("cube-1ply-5.0.0.json").contexts;
    let mut m = Mismatches::default();
    for (i, case) in fixture.cases.iter().enumerate() {
        let (ply, depth, trials, bearoff) = fixture.configs[case.config];
        let config = RolloutConfig {
            trials,
            truncation_depth: depth,
            decision_ply: ply,
            truncation_ply: ply,
            late_ply: ply,
            seed: case.seed,
            threads,
            ..RolloutConfig::default()
        };
        let reports = Mutex::new(Vec::new());
        let progress = |done: usize, total: usize| reports.lock().unwrap().push((done, total));
        let control = RolloutControl {
            progress: Some(&progress),
            cancel: None,
        };
        let engine = &engines[usize::from(bearoff)];
        let (values, flags) = run(engine, case, &contexts[case.ctx], &config, &control);
        let what = || {
            format!(
                "case {i} {} config {:?} board {:?} ctx {}",
                case.operation, fixture.configs[case.config], case.board, case.ctx
            )
        };
        let want = if threads == 1 {
            &case.serial
        } else {
            &case.threaded
        };
        m.bits64(what, &values, &f64s(want));
        m.check(what, flags, case.flags.clone());
        if threads == 1 {
            m.check(what, reports.into_inner().unwrap(), case.progress.clone());
        }
    }
    m.assert_none(if threads == 1 {
        "serial rollouts"
    } else {
        "threaded rollouts"
    });
}

/// Finished games need no trials: the result decides the equities, and a
/// money cube that is dead no longer applies the Jacoby rule.
#[test]
fn finished_games_match_wheel() {
    let Some([engine, _]) = engines() else { return };
    let fixture: Fixture = read_fixture("rollout-5.0.0.json");
    assert!(
        fixture
            .terminal
            .iter()
            .any(|t| t.context.jacoby && t.context.max_cube_value > 0),
        "fixture has no dead Jacoby cubes"
    );
    let mut m = Mismatches::default();
    for t in &fixture.terminal {
        let r = engine
            .rollout_post_move(
                &board(&t.board),
                Some(&t.context.cube_context()),
                &RolloutConfig::default(),
                &RolloutControl::default(),
            )
            .unwrap();
        let mut values = nested_probs(r.probs.map(f64::from)).to_vec();
        values.extend([
            r.cubeless_equity,
            r.cubeful_equity,
            r.cubeless_se,
            r.cubeful_se.unwrap_or(f64::NAN),
        ]);
        let ctx = &t.context;
        m.bits64(
            || {
                format!(
                    "board {:?} cube {} {} cap {} jacoby {} away {}/{}",
                    t.board,
                    ctx.cube_value,
                    ctx.owner,
                    ctx.max_cube_value,
                    ctx.jacoby,
                    ctx.away1,
                    ctx.away2
                )
            },
            &values,
            &f64s(&t.values),
        );
    }
    m.assert_none("finished games");
}

#[test]
fn serial_rollouts_match_wheel() {
    compare(1);
}

#[test]
fn threaded_rollouts_match_wheel() {
    compare(8);
}

#[test]
fn cancellation_stops_a_rollout() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use neongammon_engine::{CubeContext, EngineError, STARTING_BOARD};

    let Some([_, engine]) = engines() else { return };
    let config = RolloutConfig {
        trials: 72,
        truncation_depth: 2,
        ..RolloutConfig::default()
    };
    for threads in [1, 4] {
        let cancel = AtomicBool::new(false);
        let reports = Mutex::new(Vec::new());
        // Cancel from the first progress report.
        let progress = |done: usize, total: usize| {
            reports.lock().unwrap().push((done, total));
            cancel.store(true, Ordering::Relaxed);
        };
        let control = RolloutControl {
            progress: Some(&progress),
            cancel: Some(&cancel),
        };
        let config = RolloutConfig { threads, ..config };
        let result =
            engine.rollout_cube_action(&STARTING_BOARD, &CubeContext::default(), &config, &control);
        assert!(
            matches!(result, Err(EngineError::Cancelled)),
            "{threads} threads"
        );
        let reports = reports.into_inner().unwrap();
        assert!(
            !reports.is_empty() && reports.len() < 72,
            "{threads} threads: {reports:?}"
        );
        assert!(reports.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
