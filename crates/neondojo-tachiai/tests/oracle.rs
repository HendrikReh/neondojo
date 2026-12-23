//! Checks the port against reference evaluations from the BGBlitz engine.
//!
//! Needs a local BGBlitz install (weights) and oracle files in
//! `local-data/tachiai-oracle/` (git-ignored), made with
//!
//!   cargo run -p neondojo-tachiai --example random_positions -- 150 2024 \
//!     | sort -u > local-data/tachiai-oracle/positions-large.txt
//!   tools/tachiai-oracle/run.sh < local-data/tachiai-oracle/positions-large.txt \
//!     > local-data/tachiai-oracle/raw-large.jsonl
//!
//! (likewise `raw.jsonl`, `extra.jsonl` and `probe.jsonl`; any `*.jsonl`
//! there is read). `cdf_table_bits.json` holds the raw bits of the arrays
//! `c`, `d`, `e` and `f` of BGBlitz's normal-CDF table `fbut.math.c`.
//! Without weights or oracle files the tests pass with a note on stderr.
//! Override the locations with `BGBLITZ_HOME` and `TACHIAI_ORACLE_DIR`.
//!
//! Each oracle line holds the XGID, the side on roll (`who`), optionally the
//! side whose view the equity reports (`y`, default `who`), the network that
//! ran (`net`, -1 when none did), its `inputs` (bias last), raw `outputs`,
//! the `adjusted` outputs and the resulting `equity`. Newer lines also record
//! whether Bebop was on (`bebop`), its tie-break flag (`tiebreak`) and the
//! forward pass (`forward`): lines made with `TACHIAI_ORACLE_FORWARD=app`
//! use BGBlitz's own, incremental forward pass and carry only the equity;
//! their network results are compared within 1e-12, everything else bit
//! for bit.
//!
//! Bebop fixtures (`bebop-*.jsonl`) come from
//!
//!   cargo run -p neondojo-tachiai --example bearoff_positions -- 3000 1 > bearoff.txt
//!   { echo "bebop on"; echo "bebop-tiebreak off"; cat bearoff.txt; } \
//!     | tools/tachiai-oracle/run.sh > local-data/tachiai-oracle/bebop-plain.jsonl
//!
//! (and `bebop-tiebreak on` for `bebop-tiebreak.jsonl`).

#![allow(
    clippy::unwrap_used,
    reason = "clippy.toml exempts only test functions, not their helpers"
)]

mod common;

use std::path::PathBuf;

use neondojo_tachiai::{
    Bebop, Board, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Equity, Evaluator, NetKind, Side,
    SigmoidTable, Source, Weights, cdf_table, postprocess,
};
use serde_json::Value;

fn bgblitz_home() -> PathBuf {
    std::env::var_os("BGBLITZ_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME))
}

fn weights() -> Option<Weights> {
    match Weights::load(&bgblitz_home(), DEFAULT_WEIGHT_SET) {
        Ok(weights) => Some(weights),
        Err(error) => {
            common::skipped(format_args!("no BGBlitz weights ({error})"));
            None
        }
    }
}

fn oracle_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
}

fn oracle_rows() -> Option<Vec<Value>> {
    let dir = oracle_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    files.sort();
    if files.is_empty() {
        common::skipped(format_args!("no oracle files in {}", dir.display()));
        return None;
    }
    let mut rows = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("readable oracle file");
        for line in text.lines() {
            let row: Value = serde_json::from_str(line).expect("oracle line is JSON");
            if row.get("error").is_none() {
                rows.push(row);
            }
        }
    }
    Some(rows)
}

fn floats(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|v| v.as_f64().expect("number"))
        .collect()
}

fn side(value: &Value) -> Side {
    if value.as_i64().expect("side") > 0 {
        Side::White
    } else {
        Side::Black
    }
}

/// The checker part of an XGID as an absolute board: char `i` is White's
/// point `i` (uppercase White, lowercase Black), char 0 Black's bar, char 25
/// White's bar.
fn board(row: &Value) -> Board {
    let xgid = row["xgid"].as_str().expect("xgid");
    let position = xgid.trim_start_matches("XGID=").split(':').next().unwrap();
    let mut absolute = [0; 26];
    for (i, ch) in position.chars().enumerate() {
        absolute[i] = match ch {
            '-' => 0,
            'A'..='O' => ch as i32 - 'A' as i32 + 1,
            'a'..='o' => -(ch as i32 - 'a' as i32 + 1),
            _ => panic!("bad XGID {xgid}"),
        };
    }
    Board::from_absolute(&absolute).expect("legal board")
}

fn net_of(row: &Value) -> Option<NetKind> {
    let net = row["net"].as_i64().expect("net");
    (net >= 0).then(|| NetKind::ALL[net as usize])
}

/// The line was made with BGBlitz's own forward pass: equity only.
fn app_forward(row: &Value) -> bool {
    row.get("forward").and_then(Value::as_str) == Some("app")
}

fn bebop_on(row: &Value) -> bool {
    row.get("bebop").and_then(Value::as_bool) == Some(true)
}

/// Bebop answered: it was on and neither a network ran nor the game is over.
fn bebop_answered(row: &Value) -> bool {
    bebop_on(row) && !app_forward(row) && net_of(row).is_none() && !board(row).is_game_over()
}

/// Lines with the network's inputs and outputs.
fn network_rows(rows: &[Value]) -> impl Iterator<Item = (&Value, NetKind)> {
    rows.iter()
        .filter(|row| !app_forward(row))
        .filter_map(|row| net_of(row).map(|kind| (row, kind)))
}

fn equity_fields(e: &Equity) -> [f64; 7] {
    [
        e.win,
        e.gammon,
        e.backgammon,
        e.lose,
        e.gammon_lost,
        e.backgammon_lost,
        e.equity,
    ]
}

fn expected_equity(row: &Value) -> [f64; 7] {
    let e = &row["equity"];
    [
        "win",
        "gammon",
        "backgammon",
        "lose",
        "gammon_lost",
        "backgammon_lost",
        "equity",
    ]
    .map(|key| e[key].as_f64().expect("equity field"))
}

#[test]
fn weight_files_have_the_expected_shapes() {
    let Some(weights) = weights() else { return };
    for kind in NetKind::ALL {
        let net = weights.net(kind);
        let inputs = if kind == NetKind::Race { 226 } else { 263 };
        assert_eq!(
            (net.inputs(), net.hidden(), net.outputs()),
            (inputs, 192, 5),
            "{}",
            kind.name()
        );
    }
}

#[test]
fn forward_pass_matches_bgblitz_bit_for_bit() {
    let (Some(weights), Some(rows)) = (weights(), oracle_rows()) else {
        return;
    };
    let table = SigmoidTable::tachiai();
    let mut checked = 0;
    for (row, kind) in network_rows(&rows) {
        let mut inputs = floats(&row["inputs"]);
        // BGBlitz keeps the bias unit (1.0) at the end of its input array.
        assert_eq!(inputs.pop(), Some(1.0), "{}", row["xgid"]);
        let expected = floats(&row["outputs"]);
        let actual = weights.net(kind).evaluate(&table, &inputs);
        assert_eq!(actual, expected, "{} with the {}", row["xgid"], kind.name());
        checked += 1;
    }
    assert!(checked > 0, "no oracle row used a network");
}

#[test]
fn network_selection_matches_bgblitz() {
    let Some(rows) = oracle_rows() else { return };
    let mut per_net = [0usize; 7];
    for row in rows
        .iter()
        .filter(|row| !app_forward(row) && !bebop_answered(row))
    {
        let expected = net_of(row);
        let actual = board(row).network(side(&row["who"]));
        assert_eq!(actual, expected, "{}", row["xgid"]);
        per_net[expected.map_or(6, NetKind::index)] += 1;
    }
    eprintln!("selection checked per net (race .. containment, game over): {per_net:?}");
}

#[test]
fn postprocessing_and_equity_match_bgblitz() {
    let Some(rows) = oracle_rows() else { return };
    for row in rows
        .iter()
        .filter(|row| !app_forward(row) && !bebop_answered(row))
    {
        let net = net_of(row);
        let raw: [f64; 5] = match net {
            Some(_) => floats(&row["outputs"]).try_into().expect("five outputs"),
            None => [0.0; 5],
        };
        let on_roll = side(&row["who"]);
        let view = row.get("y").map_or(on_roll, side);
        let (adjusted, equity) = postprocess(&board(row), on_roll, view, net, raw);
        if net.is_some() {
            assert_eq!(
                adjusted.to_vec(),
                floats(&row["adjusted"]),
                "{}",
                row["xgid"]
            );
        }
        assert_eq!(
            equity_fields(&equity),
            expected_equity(row),
            "{} (view {view:?})",
            row["xgid"]
        );
    }
}

#[test]
fn cdf_table_matches_bgblitz() {
    let path = oracle_dir().join("cdf_table_bits.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        common::skipped(format_args!("no {}", path.display()));
        return;
    };
    let dump: Value = serde_json::from_str(&text).expect("CDF dump is JSON");
    for (name, actual) in ["c", "d", "e", "f"].into_iter().zip(cdf_table()) {
        let expected: Vec<u64> = dump[name]
            .as_array()
            .expect("array")
            .iter()
            .map(|v| v.as_i64().expect("bits") as u64)
            .collect();
        let actual: Vec<u64> = actual.iter().map(|v| v.to_bits()).collect();
        assert_eq!(actual.len(), expected.len(), "fbut.math.c.{name}");
        for (i, (a, b)) in actual.iter().zip(&expected).enumerate() {
            assert_eq!(
                a,
                b,
                "fbut.math.c.{name}[{i}]: {} vs {}",
                f64::from_bits(*a),
                f64::from_bits(*b)
            );
        }
    }
}

#[test]
fn input_encoding_matches_bgblitz_bit_for_bit() {
    let Some(rows) = oracle_rows() else { return };
    let mut checked = 0;
    for (row, kind) in network_rows(&rows) {
        let mut actual = board(row).inputs(side(&row["who"]), kind);
        actual.push(1.0);
        let expected = floats(&row["inputs"]);
        assert_eq!(actual.len(), expected.len(), "{}", row["xgid"]);
        for (i, (a, b)) in actual.iter().zip(&expected).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "{} input {i} of the {}: {a} vs {b}",
                row["xgid"],
                kind.name()
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "no oracle row used a network");
}

#[test]
fn one_ply_evaluation_matches_bgblitz_end_to_end() {
    let (Some(plain_weights), Some(bebop_weights), Some(rows)) =
        (weights(), weights(), oracle_rows())
    else {
        return;
    };
    let without_bebop = Evaluator::new(plain_weights);
    let mut with_bebop = match Bebop::load(&bgblitz_home()) {
        Ok(bebop) => Some(Evaluator::new(bebop_weights).with_bebop(bebop)),
        Err(error) => {
            common::skipped(format_args!("Bebop rows: {error}"));
            None
        }
    };
    let mut per_source = [0usize; 3]; // network, Bebop, game over
    let mut app_rows = 0;
    for row in &rows {
        let evaluator = if bebop_on(row) {
            let Some(evaluator) = with_bebop.as_mut() else {
                continue;
            };
            let tiebreak = row.get("tiebreak").and_then(Value::as_bool);
            evaluator.set_bebop_tiebreak(tiebreak.expect("Bebop rows record the tie-break"));
            &*evaluator
        } else {
            &without_bebop
        };
        let board = board(row);
        let on_roll = side(&row["who"]);
        let view = row.get("y").map_or(on_roll, side);
        let evaluation = evaluator.evaluate(&board, on_roll, view);
        if app_forward(row) {
            app_rows += 1;
        } else {
            let expected = match net_of(row) {
                Some(kind) => Source::Net(kind),
                None if board.is_game_over() => Source::GameOver,
                None => Source::Bebop,
            };
            assert_eq!(evaluation.source, expected, "{}", row["xgid"]);
        }
        per_source[match evaluation.source {
            Source::Net(_) => 0,
            Source::Bebop => 1,
            Source::GameOver => 2,
        }] += 1;
        let (actual, expected) = (equity_fields(&evaluation.equity), expected_equity(row));
        if app_forward(row) && matches!(evaluation.source, Source::Net(_)) {
            // BGBlitz's own forward pass updates the previous position's
            // hidden sums with the changed inputs only (and recomputes every
            // 500 evaluations), so its last bits depend on what it evaluated
            // before. Seen: up to 3.5e-14.
            let diff = actual
                .iter()
                .zip(&expected)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(diff < 1e-12, "{}: off by {diff:e}", row["xgid"]);
            continue;
        }
        assert_eq!(
            actual, expected,
            "{} (view {view:?}, {:?})",
            row["xgid"], evaluation.source
        );
    }
    eprintln!(
        "evaluated end to end (network, Bebop, game over): {per_source:?}, \
         {app_rows} of them with BGBlitz's own forward pass"
    );
}
