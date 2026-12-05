//! Checks the multi-ply search against BGBlitz.
//!
//! Reads `local-data/tachiai-oracle/search/ref_*.jsonl` (git-ignored), made
//! by the search oracle from the command files next to them; for each
//! `cmds_X.txt`:
//!
//!   TACHIAI_ORACLE_MAIN=SearchOracle tools/tachiai-oracle/run.sh \
//!     < cmds_X.txt > ref_X.jsonl
//!
//! except `ref_eval12.jsonl`, made from `cmds_eval1.txt` and
//! `cmds_eval2.txt` together.
//! The oracle runs money play with BGBlitz's cache off, noise 0, Bebop and
//! its tie-break on, and the plain forward pass. `ref_filterN.jsonl` uses
//! `setMultiSearchFilter(N)`. Every Equity field, the standard deviation
//! included, must match bit for bit. In debug builds rows above 2-ply are
//! skipped (they take minutes there); run `cargo test --release` for them.
//! Without the files or a BGBlitz install the tests pass with a note.

mod common;

use std::path::PathBuf;

use neondojo_tachiai::{
    Board, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator, Play, SearchEquity, SearchFilter,
    Side, bgblitz_plays,
};
use serde_json::Value;

fn search_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("search")
}

fn evaluator() -> Option<Evaluator> {
    let home = std::env::var_os("BGBLITZ_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME));
    match Evaluator::load(&home, DEFAULT_WEIGHT_SET) {
        Ok(evaluator) => Some(evaluator),
        Err(error) => {
            common::skipped(format_args!("{error}"));
            None
        }
    }
}

fn rows(name: &str) -> Option<Vec<Value>> {
    let path = search_dir().join(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        common::skipped(format_args!("no {}", path.display()));
        return None;
    };
    Some(
        text.lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("oracle line is JSON"))
            .filter(|row| row.get("error").is_none())
            .collect(),
    )
}

fn board(value: &Value) -> Board {
    let counts: Vec<i32> = value
        .as_array()
        .expect("board")
        .iter()
        .map(|n| n.as_i64().expect("count") as i32)
        .collect();
    Board::from_absolute(&counts.try_into().expect("26 counts")).expect("legal board")
}

fn side(value: &Value) -> Side {
    if value.as_i64().expect("side") > 0 {
        Side::White
    } else {
        Side::Black
    }
}

fn dice(row: &Value) -> (i32, i32) {
    let die = |i: usize| row["dice"][i].as_i64().expect("die") as i32;
    (die(0), die(1))
}

const FIELDS: [&str; 8] = [
    "equity",
    "myWins",
    "myGammon",
    "myBackGammon",
    "oppWins",
    "oppGammon",
    "oppBackGammon",
    "stdDeviation",
];

fn fields(e: &SearchEquity) -> [u64; 8] {
    let q = &e.equity;
    [
        q.equity,
        q.win,
        q.gammon,
        q.backgammon,
        q.lose,
        q.gammon_lost,
        q.backgammon_lost,
        e.std_dev,
    ]
    .map(f64::to_bits)
}

fn expected_fields(eq: &Value) -> [u64; 8] {
    FIELDS.map(|name| eq[name].as_f64().expect("Equity field").to_bits())
}

/// Plies a row needs; rows above 2-ply only run in release builds.
fn affordable(row: &Value) -> bool {
    !cfg!(debug_assertions) || row["ply"].as_i64().unwrap_or(1) <= 2
}

fn check_evaluations(evaluator: &Evaluator, rows: &[Value]) -> usize {
    let mut checked = 0;
    for row in rows
        .iter()
        .filter(|row| row["cmd"] == "eval" && affordable(row))
    {
        let ply = row["ply"].as_u64().expect("ply") as u32;
        let (x, y) = (side(&row["x"]), side(&row["y"]));
        let actual = evaluator.evaluate_ply(&board(&row["board"]), x, y, ply, None);
        assert_eq!(
            fields(&actual),
            expected_fields(&row["eq"]),
            "{} at {ply}-ply, view {y:?}: {actual:?}",
            row["xgid"]
        );
        checked += 1;
    }
    checked
}

fn check_choices(evaluator: &Evaluator, rows: &[Value]) -> usize {
    let mut checked = 0;
    for row in rows
        .iter()
        .filter(|row| (row["cmd"] == "choose" || row["cmd"] == "choose1") && affordable(row))
    {
        let (x, y) = (side(&row["x"]), side(&row["y"]));
        let position = board(&row["board"]);
        let n = row["n"].as_u64().expect("n") as usize;
        let actual: Vec<Play> = if row["cmd"] == "choose1" {
            evaluator.choose_move_1ply(&position, x, y, dice(row), n, None)
        } else {
            let ply = row["ply"].as_u64().expect("ply") as u32;
            evaluator.choose_move(&position, x, y, dice(row), ply, n, None)
        };
        let expected: Vec<&Value> = row["plays"]
            .as_array()
            .map(|plays| plays.iter().filter(|p| !p.is_null()).collect())
            .unwrap_or_default();
        let context = format!(
            "{} {} ply {} n {n} dice {:?} view {y:?}",
            row["cmd"],
            row["xgid"],
            row["ply"],
            dice(row)
        );
        assert_eq!(actual.len(), expected.len(), "{context}");
        for (k, (play, want)) in actual.iter().zip(&expected).enumerate() {
            assert_eq!(play.position, board(&want["board"]), "{context}: play {k}");
            assert_eq!(
                fields(&play.equity),
                expected_fields(&want["eq"]),
                "{context}: play {k}"
            );
        }
        checked += 1;
    }
    checked
}

fn run(name: &str, filter: Option<i32>) {
    let (Some(mut evaluator), Some(rows)) = (evaluator(), rows(name)) else {
        return;
    };
    if let Some(index) = filter {
        evaluator.set_search_filter(SearchFilter::bgblitz(index));
    }
    let evaluations = check_evaluations(&evaluator, &rows);
    let choices = check_choices(&evaluator, &rows);
    eprintln!("{name}: {evaluations} evaluations and {choices} move choices match");
}

#[test]
fn one_and_two_ply_evaluations_match_bgblitz() {
    run("ref_eval12.jsonl", None);
}

#[test]
fn three_ply_evaluations_match_bgblitz() {
    run("ref_eval3.jsonl", None);
}

#[test]
fn four_ply_searches_match_bgblitz() {
    run("ref_ply4.jsonl", None);
}

#[test]
fn move_choices_match_bgblitz() {
    run("ref_choose.jsonl", None);
}

/// Positions from `examples/random_positions` (seed 98765), which the
/// search port was not developed against.
#[test]
fn fresh_positions_match_bgblitz() {
    run("ref_fresh.jsonl", None);
}

#[test]
fn move_choices_with_other_filters_match_bgblitz() {
    for index in [0, 1, 3] {
        run(&format!("ref_filter{index}.jsonl"), Some(index));
    }
}

/// BGBlitz's play order decides exact ties; its position hash decides which
/// of two plays reaching the same position is kept.
#[test]
fn play_order_and_hashes_match_bgblitz() {
    let Some(rows) = rows("ref_moves.jsonl") else {
        return;
    };
    let mut plays = 0;
    for row in &rows {
        let actual = bgblitz_plays(&board(&row["board"]), side(&row["x"]), dice(row));
        let expected: Vec<(Board, i32)> = row["moves"]
            .as_array()
            .expect("moves")
            .iter()
            .map(|m| (board(&m["board"]), m["hash"].as_i64().expect("hash") as i32))
            .collect();
        assert_eq!(actual, expected, "{} with {:?}", row["xgid"], dice(row));
        plays += actual.len();
    }
    eprintln!("{} rolls, {plays} plays in BGBlitz's order", rows.len());
}
