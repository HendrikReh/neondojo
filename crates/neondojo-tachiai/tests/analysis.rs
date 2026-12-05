//! Checks the checker-play analysis against BGBlitz.
//!
//! Reads `local-data/tachiai-oracle/analysis/` (git-ignored), made by the
//! analysis oracle from the command files that
//! `tools/tachiai-oracle/analysis_cmds.py` writes:
//!
//!   python3 tools/tachiai-oracle/analysis_cmds.py \
//!     local-data/tachiai-oracle/search/positions.txt \
//!     local-data/tachiai-oracle/positions-large.txt local-data/tachiai-oracle/analysis
//!   TACHIAI_ORACLE_MAIN=AnalysisOracle tools/tachiai-oracle/run.sh \
//!     < cmds_X.txt | grep '^{' > ref_X.jsonl     # X = money, match
//!
//! The oracle calls `TachiAIPosEvaluator.getBestMoves`, the list a BGBlitz
//! analysis shows, with the cache off, noise 0, Bebop and its tie-break on
//! and the plain forward pass. `plays` rows must give the same plays in the
//! same order with the same cubeless evaluation and the same value, bit for
//! bit: the cubeful equity in money play, the EMG in match play, cubeless
//! in the rows asked without the cube. `played` rows value a play the list
//! leaves out ([`Evaluator::rank_position`]). In debug builds rows above
//! 2-ply are skipped.
//!
//! The search hands BGBlitz its plays ordered by cubeless value already, so
//! those lists do not show how plays of equal cubeful value are ordered.
//! `ref_order.jsonl` (from `cmds_order.txt`) does: made-up values, sorted by
//! the comparator BGBlitz sorts its list with ([`list_order`]).

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use neondojo_tachiai::{
    Board, CubeState, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator, MatchContext, Met,
    RankedPlay, Scoring, SearchEquity, Side, list_order,
};
use serde_json::Value;

/// `PosEvaluator.MODE_CUBEFUL`.
const MODE_CUBEFUL: u64 = 1;

fn analysis_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("analysis")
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

fn read(name: &str) -> Option<String> {
    let path = analysis_dir().join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(_) => {
            common::skipped(format_args!("no {}", path.display()));
            None
        }
    }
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

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

/// The cubeless evaluation as BGBlitz holds it, with the match equity when
/// it has one.
fn expected_bits(eq: &Value) -> ([u64; 8], Option<u64>) {
    (
        [
            "equity",
            "myWins",
            "myGammon",
            "myBackGammon",
            "oppWins",
            "oppGammon",
            "oppBackGammon",
            "stdDeviation",
        ]
        .map(|name| number(&eq[name]).to_bits()),
        (eq["useMatchEquity"] == true).then(|| number(&eq["matchEquity"]).to_bits()),
    )
}

fn equity_bits(e: &SearchEquity) -> ([u64; 8], Option<u64>) {
    let q = &e.equity;
    (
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
        .map(f64::to_bits),
        e.match_equity.map(f64::to_bits),
    )
}

/// The value BGBlitz shows for a play of the row.
fn expected_value(row: &Value, play: &Value) -> f64 {
    let cubeful = row["mode"].as_u64().expect("mode") & MODE_CUBEFUL != 0;
    if row["money"] == false {
        number(&play["emg"])
    } else if cubeful {
        number(&play["cubeful"])
    } else {
        number(&play["eq"]["equity"])
    }
}

fn assert_play(context: &str, row: &Value, expected: &Value, actual: &RankedPlay) {
    assert_eq!(
        actual.play.position,
        board(&expected["board"]),
        "{context}: play {}",
        expected["move"]
    );
    assert_eq!(
        equity_bits(&actual.play.equity),
        expected_bits(&expected["eq"]),
        "{context}: cubeless of {}: {:?}",
        expected["move"],
        actual.play.equity
    );
    let value = expected_value(row, expected);
    assert_eq!(
        actual.equity.to_bits(),
        value.to_bits(),
        "{context}: value of {}: {} for {value}, decision {}",
        expected["move"],
        actual.equity,
        expected["cd"]
    );
}

fn check(file: &str) {
    let (Some(evaluator), Some(text)) = (evaluator(), read(file)) else {
        return;
    };
    let met = Arc::new(Met::default());
    let (mut lists, mut plays, mut played, mut skipped) = (0, 0, 0, 0);
    for (index, line) in text.lines().enumerate() {
        let row: Value = serde_json::from_str(line).expect("oracle line is JSON");
        assert!(row.get("error").is_none(), "oracle error: {row}");
        let ply = row["ply"].as_u64().expect("ply") as u32;
        if cfg!(debug_assertions) && ply > 2 {
            skipped += 1;
            continue;
        }
        let x = if row["x"].as_i64() == Some(1) {
            Side::White
        } else {
            Side::Black
        };
        let cube = CubeState {
            value: row["cube"].as_i64().expect("cube") as i32,
            owner: match row["owner"].as_str().expect("owner") {
                "0" => None,
                "x" => Some(x),
                _ => Some(x.opponent()),
            },
        };
        let scoring = if row["money"] == true {
            Scoring::Money {
                cube,
                jacoby: row["jacoby"].as_bool().expect("jacoby"),
            }
        } else {
            let away = |key: &str| row[key].as_i64().expect("away") as i32;
            let (white, black) = match x {
                Side::White => (away("awayX"), away("awayY")),
                Side::Black => (away("awayY"), away("awayX")),
            };
            let crawford = row["gameState"] == "CRAWFORD_GAME";
            Scoring::Match {
                game: MatchContext::new(met.clone(), white, black, cube.value, crawford),
                owner: cube.owner,
            }
        };
        let cubeful = row["mode"].as_u64().expect("mode") & MODE_CUBEFUL != 0;
        let start = board(&row["board"]);
        let dice = (
            row["dice"][0].as_i64().expect("die") as i32,
            row["dice"][1].as_i64().expect("die") as i32,
        );
        let results = row["n"].as_u64().expect("n") as usize;
        let context = format!("{file}:{} {} {}", index + 1, row["cmd"], row["xgid"]);
        let actual = evaluator
            .best_plays(&start, x, dice, ply, results, &scoring, cubeful)
            .unwrap_or_else(|e| panic!("{context}: {e}"));
        let expected: &[Value] = row["plays"].as_array().map_or(&[], Vec::as_slice);

        if row["cmd"] == "plays" {
            assert_eq!(actual.len(), expected.len(), "{context}: number of plays");
            for (actual, expected) in actual.iter().zip(expected) {
                assert_play(&context, &row, expected, actual);
                plays += 1;
            }
            lists += 1;
            continue;
        }
        // `played`: the play made takes the list's last place unless the
        // list already holds it.
        if row["playedBoard"].is_null() {
            assert!(actual.is_empty(), "{context}: no play to make");
            continue;
        }
        let after = board(&row["playedBoard"]);
        if actual.iter().any(|ranked| ranked.play.position == after) {
            continue;
        }
        let expected = expected
            .iter()
            .find(|play| board(&play["board"]) == after)
            .unwrap_or_else(|| panic!("{context}: the play made is not in BGBlitz's list"));
        let mut ranked = evaluator
            .rank_position(&after, x, ply, &scoring, cubeful)
            .unwrap_or_else(|e| panic!("{context}: {e}"));
        // BGBlitz evaluates the play made at the requested depth even where
        // the search stops early.
        ranked.play.ply = ply;
        assert_play(&context, &row, expected, &ranked);
        played += 1;
    }
    eprintln!(
        "{file}: {plays} plays of {lists} lists and {played} plays made match, \
         {skipped} rows above 2-ply skipped"
    );
}

#[test]
fn list_order_matches_bgblitz() {
    let Some(text) = read("ref_order.jsonl") else {
        return;
    };
    let (mut lists, mut tied) = (0, 0);
    for (index, line) in text.lines().enumerate() {
        let row: Value = serde_json::from_str(line).expect("oracle line is JSON");
        assert!(row.get("error").is_none(), "oracle error: {row}");
        let bits = |v: &Value| f64::from_bits(v.as_u64().expect("IEEE bits"));
        let values: Vec<(f64, f64)> = row["values"]
            .as_array()
            .expect("values")
            .iter()
            .map(|pair| (bits(&pair[0]), bits(&pair[1])))
            .collect();
        let expected: Vec<usize> = row["order"]
            .as_array()
            .expect("order")
            .iter()
            .map(|n| n.as_u64().expect("index") as usize)
            .collect();
        assert_eq!(
            list_order(&values),
            expected,
            "ref_order.jsonl:{}: {values:?}",
            index + 1
        );
        // Lists in which the cubeless value decides between two plays.
        let decided = expected.windows(2).any(|pair| {
            let (a, b) = (values[pair[0]], values[pair[1]]);
            a.0 == b.0 && a.1 != b.1
        });
        tied += usize::from(decided);
        lists += 1;
    }
    assert!(tied > 0, "no list has plays of equal cubeful value");
    eprintln!("ref_order.jsonl: {lists} lists match, {tied} decided by the cubeless value");
}

#[test]
fn money_analysis_matches_bgblitz() {
    check("ref_money.jsonl");
}

#[test]
fn match_analysis_matches_bgblitz() {
    check("ref_match.jsonl");
}
