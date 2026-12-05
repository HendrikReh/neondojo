//! Checks the rollouts against BGBlitz.
//!
//! Reads `local-data/tachiai-oracle/rollout/` (git-ignored), made by the
//! rollout oracle from the command files that
//! `tools/tachiai-oracle/rollout_cmds.py` writes:
//!
//!   python3 tools/tachiai-oracle/rollout_cmds.py \
//!     local-data/tachiai-oracle/search/positions.txt local-data/tachiai-oracle/rollout
//!   TACHIAI_ORACLE_MAIN=RolloutOracle tools/tachiai-oracle/run.sh \
//!     < cmds_X.txt > ref_X.jsonl     # X = dice, money, match
//!
//! The oracle runs BGBlitz's rollout job with the evaluator cache off, the
//! plain forward pass, Bebop and its tie-break on and the asymmetric cube
//! model. Every candidate, count, mean, match equity and variance must
//! match bit for bit. Debug builds check a sample: every eighth row, if it is
//! 1-ply with at most 12 trials.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use neondojo_tachiai::{
    Board, CubeLine, CubeState, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Evaluator, Met, Rollout,
    RolloutControl, RolloutGame, RolloutPosition, RolloutSettings, RolloutStat, Side,
    rollout::rollout_dice,
};
use serde_json::Value;

fn rows(name: &str) -> Option<Vec<Value>> {
    let path = std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("rollout")
        .join(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        common::skipped(format_args!("no {}", path.display()));
        return None;
    };
    let rows: Vec<Value> = text
        .lines()
        .filter(|line| line.starts_with('{'))
        .map(|line| serde_json::from_str(line).expect("oracle line is JSON"))
        .collect();
    for row in &rows {
        assert!(row.get("error").is_none(), "oracle error: {row}");
    }
    Some(rows)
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

/// A JSON number, or Java's spelling of a non-finite one.
fn number(v: &Value) -> f64 {
    match v.as_str() {
        Some("NaN") => f64::NAN,
        Some("Infinity") => f64::INFINITY,
        Some("-Infinity") => f64::NEG_INFINITY,
        _ => v.as_f64().unwrap_or_else(|| panic!("not a number: {v}")),
    }
}

fn int(v: &Value) -> i32 {
    v.as_i64().unwrap_or_else(|| panic!("not an integer: {v}")) as i32
}

fn side(v: &Value) -> Side {
    if int(v) > 0 { Side::White } else { Side::Black }
}

fn board(value: &Value) -> Board {
    let counts: Vec<i32> = value.as_array().expect("board").iter().map(int).collect();
    Board::from_absolute(&counts.try_into().expect("26 counts")).expect("legal board")
}

/// A `position` object of the oracle: BGBlitz's red is White (+1).
fn position(p: &Value, met: &Arc<Met>) -> RolloutPosition {
    let length = int(&p["matchLength"]);
    let game = if length == 0 {
        RolloutGame::Money {
            jacoby: p["jacoby"] == true,
        }
    } else {
        RolloutGame::match_play(
            met.clone(),
            length - int(&p["scoreRed"]),
            length - int(&p["scoreGreen"]),
            p["crawford"] == true,
        )
    };
    RolloutPosition {
        board: board(&p["board"]),
        on_roll: side(&p["x"]),
        cube: CubeState {
            value: int(&p["cube"]),
            owner: match int(&p["cubeOwner"]) {
                0 => None,
                owner if owner > 0 => Some(Side::White),
                _ => Some(Side::Black),
            },
        },
        game,
    }
}

/// What differs between a statistic and BGBlitz's, as text.
fn stat_diff(name: &str, ours: Option<&RolloutStat>, theirs: &Value, out: &mut Vec<String>) {
    let (Some(ours), false) = (ours, theirs.is_null()) else {
        if ours.is_some() != !theirs.is_null() {
            out.push(format!(
                "{name}: present {} vs {}",
                ours.is_some(),
                !theirs.is_null()
            ));
        }
        return;
    };
    let mean = &theirs["mean"];
    let e = &ours.equity;
    let mut pairs = vec![
        ("equity", e.equity, number(&mean["equity"])),
        ("win", e.win, number(&mean["myWins"])),
        ("gammon", e.gammon, number(&mean["myGammon"])),
        ("backgammon", e.backgammon, number(&mean["myBackGammon"])),
        ("lose", e.lose, number(&mean["oppWins"])),
        ("gammon_lost", e.gammon_lost, number(&mean["oppGammon"])),
        (
            "backgammon_lost",
            e.backgammon_lost,
            number(&mean["oppBackGammon"]),
        ),
        ("variance", ours.variance, number(&theirs["variance"])),
    ];
    if mean["useMatchEquity"] == true || ours.match_equity.is_some() {
        pairs.push((
            "match_equity",
            ours.match_equity.unwrap_or(f64::NAN),
            if mean["useMatchEquity"] == true {
                number(&mean["matchEquity"])
            } else {
                f64::NAN
            },
        ));
    }
    if i64::from(ours.count) != theirs["count"].as_i64().expect("count") {
        out.push(format!(
            "{name}.count: {} vs {}",
            ours.count, theirs["count"]
        ));
    }
    for (field, a, b) in pairs {
        if a.to_bits() != b.to_bits() {
            out.push(format!("{name}.{field}: {a:?} vs {b:?}"));
        }
    }
}

fn rollout_diff(ours: &Rollout, theirs: &Value, out: &mut Vec<String>) {
    let p = &theirs["position"];
    if ours.position != board(&p["board"]) || ours.on_roll != side(&p["x"]) {
        out.push(format!("position of {}", theirs["move"]));
        return;
    }
    stat_diff("cubeless", Some(&ours.cubeless), &theirs["cubeless"], out);
    stat_diff("cubeful", ours.cubeful.as_ref(), &theirs["cubeful"], out);
    let cube = ours.cube.as_ref();
    stat_diff(
        "no_double",
        cube.map(|c| &c.no_double),
        &theirs["noDouble"],
        out,
    );
    stat_diff(
        "double_take",
        cube.map(|c| &c.double_take),
        &theirs["doubleTake"],
        out,
    );
    stat_diff(
        "double_pass",
        cube.map(|c| &c.double_pass),
        &theirs["doublePass"],
        out,
    );
    stat_diff(
        "cubeless2",
        cube.map(|c| &c.double_take_cubeless),
        &theirs["cubeless2"],
        out,
    );
    if let Some(cube) = cube {
        // BGBlitz's cubeful result is one of the three lines.
        let line = match cube.best {
            CubeLine::NoDouble => "noDouble",
            CubeLine::DoubleTake => "doubleTake",
            CubeLine::DoublePass => "doublePass",
        };
        if theirs["cubeful"] != theirs[line] {
            out.push(format!("best line {line}"));
        }
    }
}

fn check(name: &str) {
    let (Some(rows), Some(evaluator)) = (rows(name), evaluator()) else {
        return;
    };
    let met = Arc::new(Met::default());
    let mut failures = Vec::new();
    let mut checked = 0;
    for (index, row) in rows
        .iter()
        .filter(|row| row["cmd"] == "rollout")
        .enumerate()
    {
        let ply = int(&row["ply"]) as u32;
        // A debug build is some twenty times slower: it checks a sample.
        if cfg!(debug_assertions) && (ply > 1 || int(&row["trials"]) > 12 || index % 8 != 0) {
            continue;
        }
        let settings = RolloutSettings {
            trials: int(&row["trials"]) as u32,
            ply,
            seed: int(&row["seed"]),
            truncation: (row["truncated"] == true).then(|| int(&row["horizon"]) as u32),
            variance_reduction: row["vr"] == true,
            cubeful: row["cubeful"] == true,
        };
        let start = position(&row["position"], &met);
        let dice = (
            int(&row["position"]["diceRed"]),
            int(&row["position"]["diceGreen"]),
        );
        let control = RolloutControl::default();
        let theirs = row["candidates"].as_array().expect("candidates");
        let ours = if dice.0 > 0 {
            let after: Vec<Board> = evaluator
                .rollout_candidates(&start, dice)
                .iter()
                .map(|play| play.position)
                .collect();
            evaluator
                .rollout_plays(&start, &after, &settings, &control)
                .expect("rollout")
        } else {
            vec![
                evaluator
                    .rollout_position(&start, &settings, &control)
                    .expect("rollout"),
            ]
        };
        let mut diffs = Vec::new();
        if ours.len() != theirs.len() {
            diffs.push(format!("{} candidates vs {}", ours.len(), theirs.len()));
        } else {
            for (i, (a, b)) in ours.iter().zip(theirs).enumerate() {
                let mut d = Vec::new();
                rollout_diff(a, b, &mut d);
                diffs.extend(d.into_iter().map(|d| format!("[{i}] {d}")));
            }
        }
        checked += 1;
        if !diffs.is_empty() {
            failures.push(format!(
                "{} trials {} ply {} seed {} trunc {:?} vr {} cube {}:\n    {}",
                row["xgid"].as_str().unwrap_or("?"),
                settings.trials,
                settings.ply,
                settings.seed,
                settings.truncation,
                settings.variance_reduction,
                settings.cubeful,
                diffs.join("\n    ")
            ));
        }
    }
    eprintln!(
        "{name}: {checked} rollouts checked, {} differ",
        failures.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn dice_match_bgblitz() {
    let Some(rows) = rows("ref_dice.jsonl") else {
        return;
    };
    for row in rows.iter().filter(|row| row["cmd"] == "dice") {
        let theirs: Vec<Vec<(i32, i32)>> = row["rolls"]
            .as_array()
            .expect("rolls")
            .iter()
            .map(|trial| {
                trial
                    .as_array()
                    .expect("trial")
                    .iter()
                    .map(|roll| (int(&roll[0]), int(&roll[1])))
                    .collect()
            })
            .collect();
        let rolls = theirs.first().map_or(0, Vec::len);
        let ours = rollout_dice(
            int(&row["trials"]) as u32,
            int(&row["seed"]),
            theirs.len(),
            rolls,
        );
        assert_eq!(
            ours, theirs,
            "trials {} seed {}",
            row["trials"], row["seed"]
        );
    }
}

#[test]
fn money_rollouts_match_bgblitz() {
    check("ref_money.jsonl");
}

#[test]
fn match_rollouts_match_bgblitz() {
    check("ref_match.jsonl");
}
