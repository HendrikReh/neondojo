// SPDX-License-Identifier: MPL-2.0
//! Times 2–4 ply checker play and cube actions on the search threads:
//!
//! `cargo run --release -p neongammon-engine --example search_bench -- <models dir> <plies> <threads> [count]`
//!
//! It takes every n-th pre-roll position of the core fixture, scores its
//! checker play cubeful at money and then its cube action, and reports wall
//! and CPU time. `tools/neongammon-rs/bench_search.py` times the 4.1.1 wheel
//! on the same work.

use std::path::Path;
use std::time::Instant;

use neongammon_engine::bearoff::BearoffDb;
use neongammon_engine::{CubeContext, Engine, Stage11};

fn cpu_seconds() -> f64 {
    // SAFETY: getrusage writes only into the zeroed struct it is given.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
    seconds(usage.ru_utime) + seconds(usage.ru_stime)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let [_, dir, plies, threads, rest @ ..] = args.as_slice() else {
        eprintln!("usage: search_bench <models dir> <plies> <threads> [count]");
        std::process::exit(2);
    };
    let dir = Path::new(dir);
    let plies: u8 = plies.parse().expect("plies");
    let threads: usize = threads.parse().expect("threads");
    let count: usize = rest.first().map_or(20, |c| c.parse().expect("count"));

    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../tests/fixtures/core-4.1.1.json")).unwrap();
    let positions: Vec<([i32; 26], [i32; 2])> = fixture["positions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                serde_json::from_value(p["board"].clone()).unwrap(),
                serde_json::from_value(p["dice"].clone()).unwrap(),
            )
        })
        .collect();
    let chosen: Vec<_> = positions
        .iter()
        .step_by(positions.len() / count)
        .take(count)
        .collect();

    let model = Stage11::load(dir).unwrap();
    let db = BearoffDb::load(&dir.join("../data/bearoff_1sided.db")).unwrap();
    let engine = Engine::new(model, Some(db))
        .with_search_threads(threads)
        .unwrap();
    let cube = CubeContext::default();
    let (board, dice) = chosen[0];
    engine
        .checker_play(board, dice[0], dice[1], &cube, 1, &[])
        .unwrap();

    let (wall, cpu) = (Instant::now(), cpu_seconds());
    let moves: usize = chosen
        .iter()
        .map(|(board, dice)| {
            engine
                .checker_play(board, dice[0], dice[1], &cube, plies, &[])
                .unwrap()
                .len()
        })
        .sum();
    let (checker_wall, checker_cpu) = (wall.elapsed().as_secs_f64(), cpu_seconds() - cpu);
    let (wall, cpu) = (Instant::now(), cpu_seconds());
    for (board, _) in &chosen {
        engine.cube_action(board, &cube, plies).unwrap();
    }
    let (cube_wall, cube_cpu) = (wall.elapsed().as_secs_f64(), cpu_seconds() - cpu);
    println!(
        "native {plies}-ply threads={threads}: checker {count} positions ({moves} moves) \
         {checker_wall:.2} s (cpu {checker_cpu:.2} s), cube {cube_wall:.2} s (cpu {cube_cpu:.2} s)"
    );
}
