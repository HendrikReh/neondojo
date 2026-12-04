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
//! the `adjusted` outputs and the resulting `equity`.

use std::path::PathBuf;

use neondojo_tachiai::{
    Board, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Equity, Evaluator, NetKind, Side,
    SigmoidTable, Weights, cdf_table, postprocess,
};
use serde_json::Value;

fn weights() -> Option<Weights> {
    let home = std::env::var_os("BGBLITZ_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME));
    match Weights::load(&home, DEFAULT_WEIGHT_SET) {
        Ok(weights) => Some(weights),
        Err(error) => {
            eprintln!("skipped: no BGBlitz weights ({error})");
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
        eprintln!("skipped: no oracle files in {}", dir.display());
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
    for row in &rows {
        let Some(kind) = net_of(row) else { continue };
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
    for row in &rows {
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
    for row in &rows {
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
        eprintln!("skipped: no {}", path.display());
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
    for row in &rows {
        let Some(kind) = net_of(row) else { continue };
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
    let (Some(weights), Some(rows)) = (weights(), oracle_rows()) else {
        return;
    };
    let evaluator = Evaluator::new(weights);
    for row in &rows {
        let on_roll = side(&row["who"]);
        let view = row.get("y").map_or(on_roll, side);
        let evaluation = evaluator.evaluate(&board(row), on_roll, view);
        assert_eq!(evaluation.net, net_of(row), "{}", row["xgid"]);
        assert_eq!(
            equity_fields(&evaluation.equity),
            expected_equity(row),
            "{} (view {view:?})",
            row["xgid"]
        );
    }
    eprintln!("evaluated {} positions end to end", rows.len());
}
