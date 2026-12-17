//! Cash now versus deferring just the current offer, conditional on a pass.
use super::*;
use std::collections::HashMap;

// Index the small development sample. Stream the larger archive through the
// index so that all legal successors need not be resident in memory.
fn visit(board: &Board, mut check: impl FnMut(Board)) -> Result<()> {
    let mut add = |b: Board| check(b.min(flip(&b)));
    add(*board);
    for a in 1..=6 {
        for b in 1..=a {
            for after in possible_boards(board, a, b)? {
                add(after);
            }
        }
    }
    Ok(())
}

pub(super) fn overlap(roots: &[Board], previous: &[Board]) -> Result<Vec<bool>> {
    let mut index: HashMap<Board, Vec<usize>> = HashMap::new();
    for (i, board) in roots.iter().enumerate() {
        visit(board, |key| index.entry(key).or_default().push(i))?;
    }
    let mut blocked = vec![false; roots.len()];
    for board in previous {
        visit(board, |key| {
            if let Some(matches) = index.remove(&key) {
                for i in matches {
                    blocked[i] = true;
                }
            }
        })?;
    }
    Ok(blocked)
}

fn first_roll(i: i32) -> [i32; 2] {
    let a = 1 + (i / 6) % 6;
    let b = 1 + i % 6;
    [a.max(b), a.min(b)]
}

fn outcome(game: &Game) -> serde_json::Value {
    json!({
        "points": game.points, "turns": game.turns, "dropped":game.dropped,
        "cube":game.cube, "first_take":game.first_take,
        "later_cash":game.correction.map(|(turn, _, taken)| (turn, taken)),
        "trace":game.trace,
    })
}

pub(super) fn compare(board: Board, seed: u64) -> Result<()> {
    let old = player("stage12", 1)?;
    let cash = player("stage12-cash", 1)?;
    let deep = player("stage12", 2)?;
    let cube = CubeContext {
        beaver: false,
        ..Default::default()
    };
    let a = offer(&old, board, cube, false)?;
    let b = offer(&cash, board, cube, false)?;
    let d = offer(&deep, board, cube, false)?;
    let reply = offer(&deep, board, cube, true)?;
    ensure!(
        !a.should_double()
            && b.should_double()
            && b.jacoby_cash.is_some()
            && a.take == b.take
            && a.pass == b.pass
            && b.pass == 1.0,
        "Expected a new centered offer"
    );
    ensure!(
        reply.take > reply.pass && reply.pass == 1.0,
        "Opponent must pass"
    );
    let other = Opponent::Neon(Box::new(deep));
    let mut rows = Vec::new();
    for i in 0..72 {
        let trial = seed.checked_add(i as u64).context("Seed overflow")?;
        let first = first_roll(i);
        // Only a game's opening disallows doubles. Each subsequent roll is
        // sampled normally, with the same stream for both continuation policies.
        let rolls = || std::iter::once(first).chain(dice(trial).skip(1));
        let mut pair = Pair::new(&other);
        let wait = play_from(&cash, &mut pair, trial, 0, board, rolls(), false)?;
        let baseline = play_from(&old, &mut pair, trial, 0, board, rolls(), false)?;
        ensure!(baseline.correction.is_none(), "Unexpected baseline cash");
        if wait.correction.is_none() {
            ensure!(
                wait == baseline,
                "Continuation drift without a later correction"
            );
        }
        rows.push(
            json!({"seed":trial,"dice":first,"wait":outcome(&wait),"original":outcome(&baseline)}),
        );
    }
    println!(
        "{}",
        json!({
            "board":board, "seed":seed, "cash":1, "raw":[a.no_double,a.take,a.pass],
            "deep":[d.no_double,d.take,d.pass],"deep_double":d.should_double(),
            "response":[reply.take,reply.pass],"trials":rows,
        })
    );
    Ok(())
}

#[test]
fn full_roll_blocks_include_doubles() {
    for block in [0, 36] {
        let mut counts = [[0; 7]; 7];
        for i in block..block + 36 {
            let [a, b] = first_roll(i);
            counts[a as usize][b as usize] += 1;
        }
        for (a, row) in counts.iter().enumerate().skip(1) {
            for (b, count) in row.iter().enumerate().take(a + 1).skip(1) {
                assert_eq!(*count, if a == b { 1 } else { 2 });
            }
        }
    }
}

#[test]
fn prior_root_and_successor_block_both_orientations() -> Result<()> {
    let moved = possible_boards(&STARTING_BOARD, 6, 3)?[0];
    let set = [STARTING_BOARD, flip(&STARTING_BOARD), moved, flip(&moved)];
    assert_eq!(overlap(&set, &[])?, [false; 4]);
    assert_eq!(overlap(&set, &[STARTING_BOARD])?, [true; 4]);
    assert_eq!(overlap(&[STARTING_BOARD], &[flip(&moved)])?, [true]);
    Ok(())
}
