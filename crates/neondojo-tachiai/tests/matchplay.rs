//! Checks the match equity tables and the match-play search against BGBlitz.
//!
//! Reads `local-data/tachiai-oracle/match/` (git-ignored). In that
//! directory, with `O='TACHIAI_ORACLE_MAIN=MatchOracle tools/tachiai-oracle/run.sh'`
//! (paths shortened):
//!
//!   python3 tools/tachiai-oracle/match_cmds.py ../search/positions.txt
//!   (for t in FRIEDMAN WOOLSEY SZABO JACOBS; do echo "metraw $t"; done) | $O > ref_metraw.jsonl
//!   (for t in default DYNAMIC CUBELESS XG ROCKWELL_KAZAROSS GNUBG_11 KAZAROSS_XG2 \
//!       PR2 SNOWIE TUDOSE WOOLSEY FRIEDMAN SZABO JACOBS; do echo "met $t 25"; done
//!    echo "met default 40"; echo "met CUBELESS 33"; echo "met KAZAROSS_XG2 31"
//!    echo "met PR2 36"; echo "met FRIEDMAN 30") | $O > ref_met.jsonl
//!   cat cmds_pos.txt cmds_mwc.txt cmds_eval1.txt | $O > ref_basic.jsonl
//!   cat cmds_eval2.txt cmds_eval3.txt | $O > ref_eval23.jsonl
//!   $O < cmds_X.txt > ref_X.jsonl      # X = choose, target, ply4, othermet
//!
//! The oracle runs BGBlitz's evaluator with its cache off, noise 0, Bebop and
//! its tie-break on and the plain forward pass, scoring from the XGID.
//! Tables: BGBlitz's own (dynamic, cubeless), the `.met` files of the
//! install and the four tables built into BGBlitz, as `metraw` dumps them.
//! Every Equity field, the match equity included, must match bit for bit.
//! In debug builds rows above 2-ply are skipped.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use neondojo_tachiai::{
    Board, DEFAULT_BGBLITZ_HOME, DEFAULT_WEIGHT_SET, Equity, Evaluator, MatchContext, Met,
    MetSource, Play, SearchEquity, Side,
};
use serde_json::Value;

fn oracle_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("match")
}

fn bgblitz_home() -> PathBuf {
    std::env::var_os("BGBLITZ_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_BGBLITZ_HOME))
}

fn rows(name: &str) -> Option<Vec<Value>> {
    let path = oracle_dir().join(name);
    let Ok(text) = std::fs::read_to_string(&path) else {
        common::skipped(format_args!("no {}", path.display()));
        return None;
    };
    let rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("oracle line is JSON"))
        .collect();
    assert!(
        rows.iter().all(|row| row.get("error").is_none()),
        "oracle errors in {name}"
    );
    Some(rows)
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn side(v: &Value) -> Side {
    if v.as_i64().expect("side") > 0 {
        Side::White
    } else {
        Side::Black
    }
}

fn board(v: &Value) -> Board {
    let counts: Vec<i32> = v
        .as_array()
        .expect("board")
        .iter()
        .map(|n| n.as_i64().expect("count") as i32)
        .collect();
    Board::from_absolute(&counts.try_into().expect("26 counts")).expect("legal board")
}

/// The tables of the BGBlitz install and those dumped from its jar.
struct Tables {
    default: Arc<Met>,
    builtin: BTreeMap<String, MetSource>,
}

impl Tables {
    fn load() -> Option<Self> {
        let mut builtin = BTreeMap::new();
        for row in rows("ref_metraw.jsonl")? {
            let values: Vec<f64> = row["values"]
                .as_array()
                .expect("values")
                .iter()
                .map(number)
                .collect();
            let name = row["type"].as_str().expect("type");
            let size = row["size"].as_u64().expect("size") as usize;
            builtin.insert(name.to_string(), MetSource::from_rows(name, size, &values));
        }
        Some(Self {
            default: Arc::new(Met::default()),
            builtin,
        })
    }

    /// A table by BGBlitz's `METType` name.
    fn get(&self, name: &str) -> Met {
        let file = match name {
            "default" | "DYNAMIC" => return (*self.default).clone(),
            "CUBELESS" => return Met::cubeless(Met::DEFAULT_GAMMON_RATE),
            "XG" => "eXtremeGammon.met",
            "ROCKWELL_KAZAROSS" => "Rockwell-Kazaross.met",
            "GNUBG_11" => "GnuBG_11_point.met",
            "KAZAROSS_XG2" => "Kazaross_XG2.met",
            "PR2" => "PR2.met",
            "SNOWIE" => "Snowie.met",
            "TUDOSE" => "Tudose.met",
            _ => {
                let source = self
                    .builtin
                    .get(name)
                    .unwrap_or_else(|| panic!("no table {name}"));
                return Met::wrapping(source.clone(), Met::DEFAULT_GAMMON_RATE);
            }
        };
        let source = MetSource::read(&bgblitz_home().join("system/met").join(file))
            .unwrap_or_else(|e| panic!("{e}"));
        Met::wrapping(source, Met::DEFAULT_GAMMON_RATE)
    }

    /// The match of a row's XGID (`pos:cubeExp:owner:turn:dice:scoreWhite:
    /// scoreBlack:crawford:length:maxCube`), `None` for money play.
    fn game(&self, row: &Value) -> Option<MatchContext> {
        let xgid = row["xgid"].as_str().expect("xgid");
        let f: Vec<i32> = xgid
            .trim_start_matches("XGID=")
            .split(':')
            .skip(1)
            .map(|n| n.parse().expect("XGID field"))
            .collect();
        let (cube, white, black, crawford, length) = (1 << f[0], f[4], f[5], f[6] != 0, f[7]);
        if length == 0 {
            assert!(row["mec"].is_null(), "{xgid}: money row with a match");
            return None;
        }
        let met = match row.get("met").and_then(Value::as_str) {
            Some(name) => Arc::new(self.get(name)),
            None => self.default.clone(),
        };
        let game = MatchContext::new(met, length - white, length - black, cube, crawford);
        // BGBlitz's MatchEquityCalculator for the same XGID.
        let mec = &row["mec"];
        let (d, e) = game.aways(side(&mec["i"]));
        assert_eq!(
            (mec["d"].as_i64(), mec["e"].as_i64(), mec["c"].as_i64()),
            (Some(d as i64), Some(e as i64), Some(cube as i64)),
            "{xgid}"
        );
        Some(game)
    }
}

fn evaluator() -> Option<Evaluator> {
    match Evaluator::load(&bgblitz_home(), DEFAULT_WEIGHT_SET) {
        Ok(evaluator) => Some(evaluator),
        Err(error) => {
            common::skipped(format_args!("{error}"));
            None
        }
    }
}

const FIELDS: [&str; 9] = [
    "equity",
    "myWins",
    "myGammon",
    "myBackGammon",
    "oppWins",
    "oppGammon",
    "oppBackGammon",
    "stdDeviation",
    "matchEquity",
];

fn fields(e: &SearchEquity) -> ([u64; 9], bool) {
    let q = &e.equity;
    let bits = [
        q.equity,
        q.win,
        q.gammon,
        q.backgammon,
        q.lose,
        q.gammon_lost,
        q.backgammon_lost,
        e.std_dev,
        e.match_equity.unwrap_or(-999.0),
    ]
    .map(f64::to_bits);
    (bits, e.match_equity.is_some())
}

fn expected(eq: &Value) -> ([u64; 9], bool) {
    (
        FIELDS.map(|name| number(&eq[name]).to_bits()),
        eq["useMatchEquity"].as_bool().expect("useMatchEquity"),
    )
}

/// The EMG of the row's view on BGBlitz's own pruning value.
fn check_emg(row: &Value, game: Option<&MatchContext>, view: Side, context: &str) {
    if let (Some(game), Some(mwc)) = (game, row.get("mwcB")) {
        let emg = game.emg(view).to_money(number(mwc));
        assert_eq!(
            emg.to_bits(),
            number(&row["emgB"]).to_bits(),
            "{context}: EMG"
        );
    }
}

fn affordable(row: &Value) -> bool {
    !cfg!(debug_assertions) || row["ply"].as_i64().unwrap_or(1) <= 2
}

fn check_file(evaluator: &Evaluator, tables: &Tables, name: &str) {
    let Some(rows) = rows(name) else {
        return;
    };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut skipped = 0;
    for row in &rows {
        let cmd = row["cmd"].as_str().expect("cmd");
        let context = format!("{cmd} {} {}", row["xgid"], row["met"]);
        match cmd {
            "pos" => {
                let game = tables.game(row);
                if let Some(game) = &game {
                    let x = side(&row["x"]);
                    for (key, view) in [("emg_x", x), ("emg_o", x.opponent())] {
                        let emg = game.emg(view);
                        let want = &row[key];
                        assert_eq!(
                            (emg.win_single.to_bits(), emg.lose_single.to_bits()),
                            (number(&want[0]).to_bits(), number(&want[1]).to_bits()),
                            "{context}: {key}"
                        );
                    }
                }
            }
            "mwc" => {
                let game = tables.game(row).expect("a match");
                let y = side(&row["y"]);
                let p: Vec<f64> = row["in"]
                    .as_array()
                    .expect("in")
                    .iter()
                    .map(number)
                    .collect();
                let mut equity = SearchEquity {
                    equity: Equity {
                        win: p[0],
                        gammon: p[1],
                        backgammon: p[2],
                        lose: p[3],
                        gammon_lost: p[4],
                        backgammon_lost: p[5],
                        equity: p[0] + p[1] + p[2] - p[3] - p[4] - p[5],
                    },
                    std_dev: 0.0,
                    match_equity: None,
                };
                equity.match_equity = Some(game.match_equity(&equity.equity, y));
                assert_eq!(fields(&equity), expected(&row["eq"]), "{context}");
                check_emg(row, Some(&game), y, &context);
            }
            "eval" if affordable(row) => {
                let game = tables.game(row);
                let (x, y) = (side(&row["x"]), side(&row["y"]));
                let ply = row["ply"].as_u64().expect("ply") as u32;
                let actual =
                    evaluator.evaluate_ply(&board(&row["board"]), x, y, ply, game.as_ref());
                assert_eq!(
                    fields(&actual),
                    expected(&row["eq"]),
                    "{context} ply {ply}: {actual:?}"
                );
                check_emg(row, game.as_ref(), y, &context);
            }
            "choose" | "choose1" if affordable(row) => {
                let game = tables.game(row);
                let (x, y) = (side(&row["x"]), side(&row["y"]));
                let n = row["n"].as_u64().expect("n") as usize;
                let dice = &row["dice"];
                let dice = (
                    dice[0].as_i64().expect("die") as i32,
                    dice[1].as_i64().expect("die") as i32,
                );
                let position = board(&row["board"]);
                let actual: Vec<Play> = if cmd == "choose1" {
                    evaluator.choose_move_1ply(&position, x, y, dice, n, game.as_ref())
                } else {
                    let ply = row["ply"].as_u64().expect("ply") as u32;
                    evaluator.choose_move(&position, x, y, dice, ply, n, game.as_ref())
                };
                let want: Vec<&Value> = row["plays"]
                    .as_array()
                    .map(|plays| plays.iter().filter(|p| !p.is_null()).collect())
                    .unwrap_or_default();
                let context = format!("{context} ply {} n {n} dice {dice:?}", row["ply"]);
                assert_eq!(actual.len(), want.len(), "{context}");
                for (k, (play, want)) in actual.iter().zip(&want).enumerate() {
                    assert_eq!(play.position, board(&want["board"]), "{context}: play {k}");
                    assert_eq!(
                        fields(&play.equity),
                        expected(&want["eq"]),
                        "{context}: play {k}"
                    );
                    check_emg(want, game.as_ref(), y, &context);
                }
            }
            "eval" | "choose" | "choose1" => {
                skipped += 1;
                continue;
            }
            other => panic!("unexpected row {other}"),
        }
        *counts.entry(cmd.to_string()).or_default() += 1;
    }
    eprintln!("{name}: {counts:?} match, {skipped} above 2-ply skipped");
}

fn run(name: &str) {
    let (Some(mut evaluator), Some(tables)) = (evaluator(), Tables::load()) else {
        return;
    };
    // The oracle searches on one thread; results do not depend on it, but
    // the tests run in parallel already.
    evaluator.set_threads(2);
    check_file(&evaluator, &tables, name);
}

#[test]
fn tables_match_bgblitz() {
    let (Some(tables), Some(rows)) = (Tables::load(), rows("ref_met.jsonl")) else {
        return;
    };
    for row in &rows {
        let name = row["type"].as_str().expect("type");
        let me = row["me"].as_array().expect("me");
        let met = tables.get(name).with_size(me.len());
        let bits = |v: &Value| number(v).to_bits();
        for (x, entries) in me.iter().enumerate() {
            for (y, want) in entries.as_array().expect("row").iter().enumerate() {
                let (x, y) = (x as i32 + 1, y as i32 + 1);
                assert_eq!(
                    met.pre_crawford(x, y).to_bits(),
                    bits(want),
                    "{name} {x}/{y}"
                );
            }
        }
        for (k, want) in row["pc_x1"].as_array().expect("pc_x1").iter().enumerate() {
            let x = k as i32 + 1;
            assert_eq!(
                met.post_crawford(x, 1).to_bits(),
                bits(want),
                "{name} post {x}/1"
            );
        }
        for (k, want) in row["pc_1y"].as_array().expect("pc_1y").iter().enumerate() {
            let y = k as i32 + 1;
            assert_eq!(
                met.post_crawford(1, y).to_bits(),
                bits(want),
                "{name} post 1/{y}"
            );
        }
    }
    eprintln!("{} tables match", rows.len());
}

#[test]
fn match_equities_and_one_ply_match_bgblitz() {
    run("ref_basic.jsonl");
}

#[test]
fn two_and_three_ply_match_bgblitz() {
    run("ref_eval23.jsonl");
}

#[test]
fn match_move_choices_match_bgblitz() {
    run("ref_choose.jsonl");
}

/// Positions picked to exercise the tie pass and the EMG pruning.
#[test]
fn targeted_move_choices_match_bgblitz() {
    run("ref_target.jsonl");
}

#[test]
fn four_ply_match_bgblitz() {
    run("ref_ply4.jsonl");
}

/// The search and match equities on the other tables BGBlitz offers.
#[test]
fn other_tables_match_bgblitz() {
    run("ref_othermet.jsonl");
}

#[test]
fn met_files_parse() {
    let dir = bgblitz_home().join("system/met");
    if !dir.is_dir() {
        common::skipped(format_args!("no {}", dir.display()));
        return;
    }
    for file in ["eXtremeGammon.met", "PR2.met", "Tudose.met"] {
        let source = MetSource::read(&Path::new(&dir).join(file)).expect("a .met file");
        assert!(source.size() > 0, "{file}");
    }
}
