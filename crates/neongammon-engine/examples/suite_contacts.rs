// SPDX-License-Identifier: MPL-2.0
//! Unlabelled Stage 11R games and exact intersections with historical play.
//! All records use the mover's orientation until after legal generation.
use neongammon_engine::board::{check_game_over, flip, validate_board};
use neongammon_engine::difficulty::PythonRandom;
use neongammon_engine::moves::{possible_boards, possible_boards_unsorted};
use neongammon_engine::{Assets, Board, Engine, GameResult, STARTING_BOARD};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Key = [i8; 26];

// Same signed ordering as stage12_archive.key. Compare before casting to u8.
fn key(board: &Board) -> Key {
    (*board).min(flip(board)).map(|n| n as i8)
}

#[derive(Serialize)]
struct Decision {
    turn: usize,
    board: Board,
    dice: [i32; 2],
    slot: usize,
    candidates: Vec<Board>,
}

// Reproduce stage126_screen, including its non-double opening and tie order.
// No model score or chosen-board label is exported.
fn walk(engine: &Engine, seed: u64, mut visit: impl FnMut(Decision)) -> Result<usize> {
    let mut random = PythonRandom::new(seed);
    let mut die = || (random.random() * 6.0) as i32 + 1;
    let mut board = STARTING_BOARD;
    for turn in 0..1024 {
        let (a, mut b) = (die(), die());
        while turn == 0 && a == b {
            b = die();
        }
        let dice = [a.max(b), a.min(b)];
        let candidates = possible_boards(&board, dice[0], dice[1])?;
        let slot = engine.model().select(&board);
        let best = if candidates.len() == 1 {
            0
        } else {
            engine.model().score_slot(&candidates, slot).best
        };
        let after = candidates[best];
        visit(Decision {
            turn,
            board,
            dice,
            slot,
            candidates,
        });
        if check_game_over(&after) != GameResult::NotOver {
            return Ok(turn + 1);
        }
        board = flip(&after);
    }
    Err(format!("Truncated game for seed {seed}").into())
}

fn engine() -> Result<Engine> {
    let dir = std::env::var("NEONDOJO_NEONGAMMON_ASSETS")?;
    Ok(Assets::load(Path::new(&dir))?.engine(false))
}

fn propose(start: u64, count: u64) -> Result<()> {
    #[derive(Serialize)]
    struct Game {
        game: u64,
        seed: u64,
        rows: Vec<Decision>,
    }
    let engine = engine()?;
    let mut out = BufWriter::new(io::stdout().lock());
    for first in (0..count).step_by(128) {
        let games = (first..count.min(first + 128))
            .into_par_iter()
            .map(|game| {
                let seed = start + game;
                let mut rows = vec![];
                walk(&engine, seed, |d| rows.push(d))?;
                Ok(Game { game, seed, rows })
            })
            .collect::<Result<Vec<_>>>()?;
        for game in games {
            serde_json::to_writer(&mut out, &game)?;
            out.write_all(b"\n")?;
        }
    }
    out.flush()?;
    Ok(())
}

fn read_keys(path: &str) -> Result<HashSet<Key>> {
    let bytes = std::fs::read(path)?;
    if bytes.is_empty() || !bytes.len().is_multiple_of(26) {
        return Err("Missing or truncated board keys".into());
    }
    bytes
        .as_chunks::<26>()
        .0
        .iter()
        .map(|row| {
            let k = row.map(|n| n as i8);
            validate_board(&k.map(i32::from))?;
            Ok(k)
        })
        .collect()
}

fn check(board: &Board, queries: &HashSet<Key>, hits: &mut HashSet<Key>) {
    let k = key(board);
    if queries.contains(&k) {
        hits.insert(k);
    }
}

// Probe the entire pre-roll scope, including passes, without materialising
// the union of billions of historical successors.
fn expand(roots: HashSet<Key>, queries: &HashSet<Key>) -> Result<HashSet<Key>> {
    eprintln!("{} distinct pre-roll boards", roots.len());
    roots
        .par_iter()
        .try_fold(HashSet::new, |mut hits, row| -> Result<_> {
            let board = row.map(i32::from);
            check(&board, queries, &mut hits);
            if check_game_over(&board) == GameResult::NotOver {
                let mut plays = Vec::with_capacity(32);
                for a in 1..=6 {
                    for b in 1..=a {
                        possible_boards_unsorted(&board, a, b, &mut plays)?;
                        for play in &plays {
                            check(play, queries, &mut hits);
                        }
                    }
                }
            }
            Ok(hits)
        })
        .try_reduce(HashSet::new, |mut a, b| {
            a.extend(b);
            Ok(a)
        })
}

fn screen(path: &str, queries: &HashSet<Key>) -> Result<HashSet<Key>> {
    let engine = engine()?;
    let mut archive = BufReader::new(std::fs::File::open(path)?).lines();
    let mut hits = HashSet::new();
    for first in (0..500_000_u64).step_by(512) {
        let games = (first..500_000.min(first + 512))
            .into_par_iter()
            .map(|game| -> Result<_> {
                let mut local = HashSet::new();
                let mut roots = vec![];
                let turns = walk(&engine, 12_620_261_217 + game, |d| {
                    check(&d.board, queries, &mut local);
                    for play in &d.candidates {
                        check(play, queries, &mut local);
                    }
                    if d.slot == 22 && d.candidates.len() > 1 {
                        roots.push(d);
                    }
                })?;
                Ok((json!({"game":game,"turns":turns,"roots":roots}), local))
            })
            .collect::<Result<Vec<_>>>()?;
        for (row, local) in games {
            let prior = archive.next().ok_or("Truncated screen")??;
            if serde_json::from_str::<serde_json::Value>(&prior)? != row {
                return Err(format!("Historical screen drift at game {}", row["game"]).into());
            }
            hits.extend(local);
        }
        if first.is_multiple_of(51200) {
            eprintln!("Verified through {first}, {} hits", hits.len());
        }
    }
    if archive.next().is_some() {
        return Err("Extra screen rows".into());
    }
    Ok(hits)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode, first, second] = args.as_slice() else {
        return Err("propose START COUNT | expand KEYS ROOTS | screen KEYS ARCHIVE".into());
    };
    if mode == "propose" {
        return propose(first.parse()?, second.parse()?);
    }
    let queries = read_keys(first)?;
    if queries.iter().any(|k| key(&k.map(i32::from)) != *k) {
        return Err("Noncanonical query key".into());
    }
    let hits = match mode.as_str() {
        "expand" => expand(read_keys(second)?, &queries)?,
        "screen" => screen(second, &queries)?,
        _ => return Err("Unknown mode".into()),
    };
    let mut hits: Vec<_> = hits.into_iter().collect();
    hits.sort_unstable();
    let mut out = BufWriter::new(io::stdout().lock());
    for hit in hits {
        out.write_all(&hit.map(|n| n as u8))?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_the_actual_roller_before_canonicalising() -> Result<()> {
        let board = possible_boards(&STARTING_BOARD, 3, 1)?[0];
        let mut expected = HashSet::from([key(&board)]);
        for a in 1..=6 {
            for b in 1..=a {
                for play in possible_boards(&board, a, b)? {
                    expected.insert(key(&flip(&play)));
                }
            }
        }
        let mut queries = expected.clone();
        for play in possible_boards(&flip(&board), 6, 6)? {
            queries.insert(key(&play));
        }
        assert!(queries.len() > expected.len());
        let roots = HashSet::from([board.map(|n| n as i8)]);
        assert_eq!(expand(roots, &queries)?, expected);
        Ok(())
    }

    #[test]
    fn pass_and_both_bars_keep_one_identity() -> Result<()> {
        let mut board = [0; 26];
        board[0] = 2;
        board[25] = 1;
        board[19..=24].fill(-2);
        let queries = HashSet::from([key(&flip(&board))]);
        let roots = HashSet::from([board.map(|n| n as i8)]);
        assert_eq!(expand(roots, &queries)?, queries);
        Ok(())
    }
}
