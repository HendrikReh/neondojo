// SPDX-License-Identifier: MPL-2.0
//! Export every legal opponent reply and exclude development branches that
//! intersect the blind set, including flipped positions and second moves.
use std::collections::{HashMap, HashSet};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use neongammon_engine::board::{flip, is_race};
use neongammon_engine::moves::{possible_boards, possible_boards_unsorted};
use neongammon_engine::{Assets, Board};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone, Deserialize)]
struct Root {
    board: Board,
    dice: [i32; 2],
    seed: u64,
    split: String,
}

#[derive(Deserialize)]
struct Pair {
    root: Root,
    arms: [Plays; 1],
}

#[derive(Deserialize)]
struct Plays {
    plays: [Board; 2],
}

fn rows<T: serde::de::DeserializeOwned>(path: &Path) -> Vec<T> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

fn rolls(board: &Board, mut visit: impl FnMut(i32, i32, &[Board])) {
    let opponent = flip(board);
    let mut replies = Vec::new();
    for a in 1..=6 {
        for b in a..=6 {
            possible_boards_unsorted(&opponent, a, b, &mut replies).unwrap();
            assert!(!replies.is_empty());
            visit(a, b, &replies);
        }
    }
}

fn visit(root: &Root, endpoints: Option<&[Board]>, mut record: impl FnMut(Board)) {
    let [a, b] = root.dice;
    let legal = possible_boards(&root.board, a, b).unwrap();
    record(root.board);
    legal.iter().copied().for_each(&mut record);
    for board in endpoints.unwrap_or(&legal) {
        rolls(board, |_, _, replies| {
            replies.iter().copied().for_each(&mut record)
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(std::env::args_os().nth(1).expect("run directory"));
    let v3 = PathBuf::from(std::env::args_os().nth(2).expect("v3 directory"));
    let mut bank: Vec<Pair> = rows(&dir.join("train/choices.jsonl"));
    // Reuse only earlier training pairs with full-game labels. Generate
    // their reply trees anew and apply the same overlap exclusions.
    bank.extend(rows::<Pair>(&v3.join("train/choices.jsonl")));
    bank.extend(rows::<Pair>(&dir.join("valid/choices.jsonl")));
    let test: Vec<Root> = rows(&dir.join("benchmark/roots.jsonl"));
    assert!(
        bank.iter()
            .all(|r| matches!(r.root.split.as_str(), "train" | "valid"))
    );
    assert_eq!(
        bank.iter()
            .map(|r| r.root.seed)
            .collect::<HashSet<_>>()
            .len(),
        bank.len()
    );
    let mut index: HashMap<Board, Vec<u64>> = HashMap::new();
    let mut skip = HashSet::new();
    for row in &bank {
        // After a complete escape, the next turn uses the scalar money network.
        if row.arms[0].plays.iter().any(is_race) {
            skip.insert(row.root.seed);
            continue;
        }
        visit(&row.root, Some(&row.arms[0].plays), |b| {
            let ids = index.entry(b.min(flip(&b))).or_default();
            if ids.last() != Some(&row.root.seed) {
                ids.push(row.root.seed);
            }
        });
    }
    eprintln!("{} race pairs", skip.len());
    for r in &test {
        visit(r, None, |b| {
            if let Some(ids) = index.get(&b.min(flip(&b))) {
                skip.extend(ids.iter().copied());
            }
        });
    }
    eprintln!("{} excluded after test", skip.len());
    let valid: HashSet<_> = bank
        .iter()
        .filter(|r| r.root.split == "valid" && !skip.contains(&r.root.seed))
        .map(|r| r.root.seed)
        .collect();
    for ids in index.values() {
        if ids.iter().any(|id| valid.contains(id)) {
            skip.extend(ids.iter().filter(|id| !valid.contains(id)).copied());
        }
    }
    let assets = Assets::load_stage12(
        &PathBuf::from(std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?),
        &PathBuf::from(std::env::var("NEONDOJO_PURETD_HOME")?),
    )?;
    let engine = assets.engine(true);
    for split in ["train", "valid"] {
        let mut out = BufWriter::new(std::fs::File::create(
            dir.join(split).join("replies.jsonl"),
        )?);
        let mut kept = 0;
        for row in bank
            .iter()
            .filter(|r| r.root.split == split && !skip.contains(&r.root.seed))
        {
            let mut turns = Vec::new();
            for board in &row.arms[0].plays {
                rolls(board, |a, b, replies| {
                    let races = replies
                        .iter()
                        .enumerate()
                        .filter(|(_, r)| is_race(r))
                        .map(|(i, r)| (i, engine.evaluate_probs(r, r)))
                        .collect::<Vec<_>>();
                    turns.push(json!({"dice":[a,b],"replies":replies,"races":races}));
                });
            }
            writeln!(
                out,
                "{}",
                json!({"seed":row.root.seed,"plays":row.arms[0].plays,"turns":turns})
            )?;
            kept += 1;
        }
        eprintln!("{split}: {kept} retained");
    }
    Ok(())
}
