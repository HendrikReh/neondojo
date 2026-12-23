//! Checks that `neondojo-rules` generates the same plays as BGBlitz, which
//! the TachiAI search relies on.
//!
//! Reads `local-data/tachiai-oracle/moves/*.jsonl` (git-ignored), lines of
//! the oracle's `moves <XGID> <d1> <d2>` command, made with
//!
//!   sed 's/^raw //' local-data/tachiai-oracle/positions.txt | while read x; do
//!     for a in 1 2 3 4 5 6; do for b in $(seq $a 6); do echo "moves $x $b $a"; done; done
//!   done | tools/tachiai-oracle/run.sh > local-data/tachiai-oracle/moves/moves.jsonl
//!
//! BGBlitz lists a play once per order of its checker moves, so the
//! comparison is between the sets of resulting positions. Without oracle
//! files the test passes with a note on stderr.

#![allow(
    clippy::unwrap_used,
    reason = "clippy.toml exempts only test functions, not their helpers"
)]

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;

use neondojo_rules::backgammon::checker_paths;
use serde_json::Value;

fn moves_dir() -> PathBuf {
    std::env::var_os("TACHIAI_ORACLE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../local-data/tachiai-oracle")
        })
        .join("moves")
}

fn absolute_board(xgid: &str) -> [i32; 26] {
    let position = xgid.trim_start_matches("XGID=").split(':').next().unwrap();
    let mut board = [0; 26];
    for (i, ch) in position.chars().enumerate() {
        board[i] = match ch {
            '-' => 0,
            'A'..='O' => ch as i32 - 'A' as i32 + 1,
            'a'..='o' => -(ch as i32 - 'a' as i32 + 1),
            _ => panic!("bad XGID {xgid}"),
        };
    }
    board
}

#[test]
fn legal_plays_match_bgblitz() {
    let dir = moves_dir();
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
        .collect();
    files.sort();
    if files.is_empty() {
        common::skipped(format_args!("no move lists in {}", dir.display()));
        return;
    }
    let (mut rolls, mut plays, mut listed, mut no_play) = (0, 0, 0, 0);
    for file in files {
        let text = std::fs::read_to_string(&file).expect("readable oracle file");
        for line in text.lines() {
            let row: Value = serde_json::from_str(line).expect("oracle line is JSON");
            let xgid = row["xgid"].as_str().expect("xgid");
            let board = absolute_board(xgid);
            let player = if row["who"].as_i64() == Some(1) { 0 } else { 1 };
            let dice = [0, 1].map(|i| row["dice"][i].as_i64().expect("die") as i32);
            let expected: Vec<[i32; 26]> = row["moves"]
                .as_array()
                .expect("moves")
                .iter()
                .map(|m| {
                    let v: Vec<i32> = m
                        .as_array()
                        .expect("board")
                        .iter()
                        .map(|n| n.as_i64().expect("count") as i32)
                        .collect();
                    v.try_into().expect("26 counts")
                })
                .collect();
            let actual: BTreeSet<[i32; 26]> = checker_paths(&board, player, dice)
                .expect("legal position")
                .into_iter()
                .map(|path| path.board)
                .collect();
            let expected_set: BTreeSet<[i32; 26]> = expected.iter().copied().collect();
            assert_eq!(actual, expected_set, "{xgid} with {dice:?}");
            rolls += 1;
            plays += actual.len();
            listed += expected.len();
            no_play += usize::from(actual.is_empty());
        }
    }
    eprintln!(
        "{rolls} rolls: {plays} distinct plays ({listed} as BGBlitz lists them), \
         {no_play} rolls without a play"
    );
}
