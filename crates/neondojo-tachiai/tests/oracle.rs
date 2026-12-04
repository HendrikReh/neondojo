//! Checks the port against reference evaluations from the BGBlitz engine.
//!
//! Needs a local BGBlitz install (weights) and an oracle file made with
//!
//!   cargo run -p neondojo-tachiai --example random_positions -- 30 7 \
//!     > local-data/tachiai-oracle/positions.txt
//!   tools/tachiai-oracle/run.sh < local-data/tachiai-oracle/positions.txt \
//!     > local-data/tachiai-oracle/raw.jsonl
//!
//! Neither is part of the repository, so without them the tests pass with a
//! note on stderr. Override the paths with `BGBLITZ_HOME` and
//! `TACHIAI_ORACLE_RAW`.

use std::path::PathBuf;

use neondojo_tachiai::{DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, NetKind, SigmoidTable, Weights};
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

fn oracle_rows() -> Option<Vec<Value>> {
    let path = std::env::var_os("TACHIAI_ORACLE_RAW")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../local-data/tachiai-oracle/raw.jsonl")
        });
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("skipped: no oracle file at {}", path.display());
        return None;
    };
    let rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("oracle line is JSON"))
        .collect();
    assert!(!rows.is_empty(), "oracle file is empty");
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
        let Some(net) = row["net"].as_i64().filter(|&n| n >= 0) else {
            continue;
        };
        let kind = NetKind::ALL[net as usize];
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
fn strict_exp_matches_java_on_the_table_knots() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../local-data/tachiai-oracle/table.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("skipped: no table dump at {}", path.display());
        return;
    };
    let table: Value = serde_json::from_str(&text).unwrap();
    let knots = floats(&table["f"]);
    let java = floats(&table["strict_exp"]);
    let wrong: Vec<_> = knots
        .iter()
        .zip(&java)
        .filter(|&(&x, &e)| neondojo_tachiai::strict_exp(-x) != e)
        .map(|(&x, &e)| (x, e, neondojo_tachiai::strict_exp(-x)))
        .collect();
    assert!(
        wrong.is_empty(),
        "{} knots differ, first {:?}",
        wrong.len(),
        wrong.first()
    );
}
