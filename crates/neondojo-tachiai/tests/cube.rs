//! Checks the cube decisions against BGBlitz.
//!
//! Reads `local-data/tachiai-oracle/cube/` (git-ignored), made by the cube
//! oracle from the command files that `tools/tachiai-oracle/cube_cmds.py`
//! writes:
//!
//!   python3 tools/tachiai-oracle/cube_cmds.py \
//!     local-data/tachiai-oracle/search/positions.txt \
//!     local-data/tachiai-oracle/positions-large.txt local-data/tachiai-oracle/cube
//!   TACHIAI_ORACLE_MAIN=CubeOracle tools/tachiai-oracle/run.sh \
//!     < cmds_X.txt | grep '^{' > ref_X.jsonl     # X = money, match, synth
//!
//! The oracle runs BGBlitz's evaluator with its cache off, noise 0, Bebop and
//! its tie-break on and the plain forward pass. `ref_money` rows are checked
//! end to end: the cubeless equity is recomputed with `evaluate_ply`, then
//! the decision; `ref_match` rows likewise with the match-play search on
//! BGBlitz's default table ([`Met::default`]). The synthetic `ref_synth`
//! rows take made-up probabilities and match equities as input. Every
//! equity must match bit for bit, with the action, the response and the
//! closeness flag. In debug builds rows above 2-ply are skipped.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use neondojo_tachiai::{
    Board, CubeAction, CubeDecision, CubeParams, CubeResponse, CubeState, DEFAULT_BGBLITZ_HOME,
    DEFAULT_WEIGHT_SET, Equity, Evaluator, MatchContext, Met, SearchEquity, Side,
};
use serde_json::Value;

fn cube_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("cube")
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
    let path = cube_dir().join(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(_) => {
            common::skipped(format_args!("no {}", path.display()));
            None
        }
    }
}

/// A JSON number, or Java's spelling of a non-finite one.
fn number(v: &Value) -> f64 {
    match v.as_str() {
        Some("NaN") => f64::NAN,
        Some("Infinity") => f64::INFINITY,
        Some("-Infinity") => f64::NEG_INFINITY,
        _ => v.as_f64().unwrap_or_else(|| panic!("not a number: {v}")),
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

fn search_equity(eq: &Value) -> SearchEquity {
    SearchEquity {
        equity: Equity {
            win: number(&eq["myWins"]),
            gammon: number(&eq["myGammon"]),
            backgammon: number(&eq["myBackGammon"]),
            lose: number(&eq["oppWins"]),
            gammon_lost: number(&eq["oppGammon"]),
            backgammon_lost: number(&eq["oppBackGammon"]),
            equity: number(&eq["equity"]),
        },
        std_dev: number(&eq["stdDeviation"]),
        match_equity: (eq["useMatchEquity"] == true).then(|| number(&eq["matchEquity"])),
    }
}

fn equity_bits(e: &SearchEquity) -> [u64; 8] {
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

/// The decision as BGBlitz prints it: equities (-999.9 when not computed),
/// then the enums and the flag.
fn printed(d: &CubeDecision) -> ([u64; 5], &'static str, &'static str, bool) {
    let unset = |v: Option<f64>| v.unwrap_or(-999.9);
    (
        [
            unset(d.no_double),
            unset(d.double_take),
            unset(d.double_pass),
            d.cubeless,
            d.cubeful,
        ]
        .map(f64::to_bits),
        match d.action {
            CubeAction::NoDouble => "NO_DOUBLE",
            CubeAction::Double => "DOUBLE",
            CubeAction::Redouble => "RE_DOUBLE",
            CubeAction::TooGood => "TO_GOOD",
        },
        match d.response {
            CubeResponse::Take => "ACCEPT",
            CubeResponse::Pass => "REJECT",
        },
        d.close,
    )
}

fn expected(cd: &Value) -> ([u64; 5], &str, &str, bool) {
    (
        [
            "noDouble",
            "doubleTake",
            "doublePass",
            "cubeless",
            "cubeful",
        ]
        .map(|name| number(&cd[name]).to_bits()),
        cd["action"].as_str().expect("action"),
        cd["response"].as_str().expect("response"),
        cd["close"].as_bool().expect("close"),
    )
}

fn check(file: &str) {
    let (Some(mut evaluator), Some(text)) = (evaluator(), read(file)) else {
        return;
    };
    let met = Arc::new(Met::default());
    let (mut checked, mut skipped) = (0, 0);
    for line in text.lines() {
        let row: Value = serde_json::from_str(line).expect("oracle line is JSON");
        if let Some(model) = row.get("model") {
            evaluator.set_cube_params(if model == "simple" {
                CubeParams::SIMPLE
            } else {
                CubeParams::ASYMMETRIC
            });
            continue;
        }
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
        let position = board(&row["board"]);
        let cube = CubeState {
            value: row["cube"].as_i64().expect("cube") as i32,
            owner: match row["owner"].as_str().expect("owner") {
                "0" => None,
                "x" => Some(x),
                _ => Some(x.opponent()),
            },
        };
        let mut equity = search_equity(&row["eq"]);
        let context = format!("{} {} {}", row["cmd"], row["xgid"], line.len());
        let decision = if row["money"] == true {
            if row["cmd"] == "cube" {
                let actual = evaluator.evaluate_ply(&position, x, x, ply, None);
                assert_eq!(
                    equity_bits(&actual),
                    equity_bits(&equity),
                    "{context}: cubeless {actual:?}"
                );
                equity = actual;
            }
            let jacoby = row["jacoby"].as_bool().expect("jacoby");
            evaluator.money_cube_decision(&position, x, &equity, cube, jacoby)
        } else {
            let away = |key: &str| row[key].as_i64().expect("away") as i32;
            let (white, black) = match x {
                Side::White => (away("awayX"), away("awayY")),
                Side::Black => (away("awayY"), away("awayX")),
            };
            let crawford = row["gameState"] == "CRAWFORD_GAME";
            let game = MatchContext::new(met.clone(), white, black, cube.value, crawford);
            if row["cmd"] == "cube" {
                let actual = evaluator.evaluate_ply(&position, x, x, ply, Some(&game));
                assert_eq!(
                    (equity_bits(&actual), actual.match_equity.map(f64::to_bits)),
                    (equity_bits(&equity), equity.match_equity.map(f64::to_bits)),
                    "{context}: cubeless {actual:?}"
                );
                equity = actual;
            }
            evaluator
                .match_cube_decision(&position, x, &equity, &game, cube.owner)
                .unwrap_or_else(|e| panic!("{context}: {e}"))
        };
        assert_eq!(
            printed(&decision),
            expected(&row["cd"]),
            "{context}: {decision:?}"
        );
        checked += 1;
    }
    eprintln!("{file}: {checked} cube decisions match, {skipped} above 2-ply skipped");
}

#[test]
fn money_cube_decisions_match_bgblitz() {
    check("ref_money.jsonl");
}

#[test]
fn match_cube_decisions_match_bgblitz() {
    check("ref_match.jsonl");
}

#[test]
fn synthetic_cube_decisions_match_bgblitz() {
    check("ref_synth.jsonl");
}
