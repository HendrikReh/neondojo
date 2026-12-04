// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 4.1.0's move notation
// (`python/neongammon/text_export.py`: `compute_move_notation`,
// `_resolve_legal_steps`, `_legal_single_die_moves`, `_pair_by_board_diff`).
// Original work Copyright (C) 2026 Mark Higgins.

//! Checker-play notation such as `13/7 8/7`, `bar/20*` or `6/off(2)`.

use std::collections::BTreeSet;

use crate::EngineError;
use crate::board::Board;

/// One checker journey: origin (25 = bar), destination (0 = off) and hit.
type Step = (i32, i32, bool);

/// The notation of the play that takes `before` to `after` with this roll,
/// both from the mover's perspective. Equal boards give an empty string.
pub fn move_notation(
    before: &Board,
    after: &Board,
    die1: i32,
    die2: i32,
) -> Result<String, EngineError> {
    for die in [die1, die2] {
        if !(1..=6).contains(&die) {
            return Err(EngineError::InvalidDie(die));
        }
    }
    let mut moves = resolve_legal_steps(before, after, die1, die2)
        .unwrap_or_else(|| pair_by_board_diff(before, after, die1, die2));
    // Highest origin first; among identical moves the hit leads (bar/23* bar/23).
    moves.sort_by_key(|&(from, to, hit)| (-from, -to, !hit));
    let mut combined: Vec<(Step, usize)> = Vec::new();
    for step in moves {
        match combined.last_mut() {
            Some((last, count)) if *last == step => *count += 1,
            _ => combined.push((step, 1)),
        }
    }
    let parts: Vec<String> = combined
        .into_iter()
        .map(|((from, to, hit), count)| {
            let from = if from == 25 {
                "bar".to_owned()
            } else {
                from.to_string()
            };
            let to = if to == 0 {
                "off".to_owned()
            } else {
                to.to_string()
            };
            let hit = if hit { "*" } else { "" };
            if count > 1 {
                format!("{from}/{to}{hit}({count})")
            } else {
                format!("{from}/{to}{hit}")
            }
        })
        .collect();
    Ok(parts.join(" "))
}

/// Legal single-die moves for the mover: `(from, to, board_after)`.
fn legal_single_die_moves(board: &Board, die: i32) -> Vec<(i32, i32, Board)> {
    let step = |from: usize, target: usize| {
        let mut after = *board;
        after[from] -= 1;
        if after[target] == -1 {
            after[target] = 1;
            after[0] += 1;
        } else {
            after[target] += 1;
        }
        after
    };
    let mut moves = Vec::new();
    if board[25] > 0 {
        let target = (25 - die) as usize;
        if board[target] >= -1 {
            moves.push((25, target as i32, step(25, target)));
        }
        return moves;
    }
    let bearoff = (7..25).all(|p| board[p] <= 0);
    let highest = if bearoff {
        (1..=6).rev().find(|&p| board[p] > 0).unwrap_or(0)
    } else {
        0
    };
    for p in 1..25usize {
        if board[p] <= 0 {
            continue;
        }
        let target = p as i32 - die;
        if target >= 1 {
            if board[target as usize] >= -1 {
                moves.push((p as i32, target, step(p, target as usize)));
            }
        } else if bearoff && (target == 0 || p == highest) {
            let mut after = *board;
            after[p] -= 1;
            moves.push((p as i32, 0, after));
        }
    }
    moves
}

/// The checker journeys of a legal play from `before` to `after`, found by
/// searching sequences of single-die moves; `None` when no legal sequence
/// reaches `after`. Chained steps merge into one journey except across a hit.
fn resolve_legal_steps(before: &Board, after: &Board, die1: i32, die2: i32) -> Option<Vec<Step>> {
    if before == after {
        return Some(Vec::new());
    }
    fn search(board: &Board, dice: &[i32], target: &Board) -> Option<Vec<Step>> {
        let mut tried = Vec::new();
        for (i, &die) in dice.iter().enumerate() {
            if tried.contains(&die) {
                continue;
            }
            tried.push(die);
            let rest: Vec<i32> = dice[..i].iter().chain(&dice[i + 1..]).copied().collect();
            for (from, to, next) in legal_single_die_moves(board, die) {
                // Only a point holding more checkers than it ends with can lose one.
                if board[from as usize] <= target[from as usize] {
                    continue;
                }
                let step = (from, to, (1..=24).contains(&to) && board[to as usize] == -1);
                if next == *target {
                    return Some(vec![step]);
                }
                if rest.is_empty() {
                    continue;
                }
                if let Some(tail) = search(&next, &rest, target) {
                    let mut steps = vec![step];
                    steps.extend(tail);
                    return Some(steps);
                }
            }
        }
        None
    }
    let dice = if die1 == die2 {
        vec![die1; 4]
    } else {
        vec![die1, die2]
    };
    let plays = search(before, &dice, after)?;
    // Checkers are indistinguishable: a step from a point an earlier step
    // reached continues that journey (the latest one, when several could).
    let mut steps: Vec<Step> = Vec::new();
    for (from, to, hit) in plays {
        match steps
            .iter_mut()
            .rev()
            .find(|(_, prior_to, prior_hit)| *prior_to == from && !prior_hit)
        {
            Some(prior) => *prior = (prior.0, to, hit),
            None => steps.push((from, to, hit)),
        }
    }
    Some(steps)
}

/// The fallback for boards no legal play connects: pair the points that lost
/// checkers with those that gained them, by die value first.
fn pair_by_board_diff(before: &Board, after: &Board, die1: i32, die2: i32) -> Vec<Step> {
    let mut hit_points: BTreeSet<i32> = (1..25)
        .filter(|&i| before[i] < 0 && (after[i] >= 0 || after[i] > before[i]))
        .map(|i| i as i32)
        .collect();
    let mut from_pts: Vec<i32> = Vec::new();
    let mut to_pts: Vec<i32> = Vec::new();
    let bar_diff = after[25] - before[25];
    if bar_diff < 0 {
        from_pts.extend(std::iter::repeat_n(25, (-bar_diff) as usize));
    }
    for i in 1..25 {
        let (mut wb, mut wa) = (before[i].max(0), after[i].max(0));
        if before[i] < 0 && after[i] > 0 {
            wa = after[i];
            wb = 0;
        } else if before[i] > 0 && after[i] < 0 {
            wb = before[i];
            wa = 0;
        }
        let diff = wa - wb;
        if diff > 0 {
            to_pts.extend(std::iter::repeat_n(i as i32, diff as usize));
        } else if diff < 0 {
            from_pts.extend(std::iter::repeat_n(i as i32, (-diff) as usize));
        }
    }
    let on_board = |b: &Board| b[25] + b[1..25].iter().filter(|&&v| v > 0).sum::<i32>();
    let borne_off = on_board(before) - on_board(after);
    if borne_off > 0 {
        to_pts.extend(std::iter::repeat_n(0, borne_off as usize));
    }
    from_pts.sort_unstable_by(|a, b| b.cmp(a));
    to_pts.sort_unstable_by(|a, b| b.cmp(a));

    let dice = if die1 == die2 {
        vec![die1; 4]
    } else {
        vec![die1, die2]
    };
    let mut moves: Vec<Step> = Vec::new();
    let mut used_from = vec![false; from_pts.len()];
    let mut used_to = vec![false; to_pts.len()];
    let mut used_die = vec![false; dice.len()];
    for (di, &d) in dice.iter().enumerate() {
        if used_die[di] {
            continue;
        }
        for (fi, &f) in from_pts.iter().enumerate() {
            if used_from[fi] {
                continue;
            }
            let expected = if f == 25 { 25 - d } else { f - d };
            for (ti, &t) in to_pts.iter().enumerate() {
                if used_to[ti] {
                    continue;
                }
                if t == expected || (expected <= 0 && t == 0) {
                    let hit = hit_points.remove(&t);
                    moves.push((f, t, hit));
                    used_from[fi] = true;
                    used_to[ti] = true;
                    used_die[di] = true;
                    break;
                }
                if used_die[di] {
                    break;
                }
            }
        }
    }
    for (fi, &f) in from_pts.iter().enumerate() {
        if used_from[fi] {
            continue;
        }
        if let Some(ti) = (0..to_pts.len()).find(|&ti| !used_to[ti]) {
            let t = to_pts[ti];
            let hit = hit_points.remove(&t);
            moves.push((f, t, hit));
            used_from[fi] = true;
            used_to[ti] = true;
        }
    }

    // Split journeys spanning several dice through intermediate hit points.
    if die1 == die2 {
        let die = die1;
        for mi in (0..moves.len()).rev() {
            let (f, t, h) = moves[mi];
            let dist = if f == 25 { 25 - t } else { f - t };
            if dist <= die || dist % die != 0 {
                continue;
            }
            let hit_mids: Vec<i32> = (1..dist / die)
                .map(|i| if f == 25 { 25 - i * die } else { f - i * die })
                .filter(|mid| (1..=24).contains(mid) && hit_points.contains(mid))
                .collect();
            if hit_mids.is_empty() {
                continue;
            }
            for hm in &hit_mids {
                hit_points.remove(hm);
            }
            let mut sub = Vec::with_capacity(hit_mids.len() + 1);
            let mut prev = f;
            for &hm in &hit_mids {
                sub.push((prev, hm, true));
                prev = hm;
            }
            sub.push((prev, t, h));
            moves.splice(mi..=mi, sub);
        }
    } else {
        for mi in (0..moves.len()).rev() {
            let (f, t, h) = moves[mi];
            let dist = if f == 25 { 25 - t } else { f - t };
            if dist != die1 + die2 {
                continue;
            }
            for d in [die1, die2] {
                let mid = if f == 25 { 25 - d } else { f - d };
                if (1..=24).contains(&mid) && hit_points.remove(&mid) {
                    moves.splice(mi..=mi, [(f, mid, true), (mid, t, h)]);
                    break;
                }
            }
        }
    }
    moves
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;
    use crate::moves::possible_boards;

    #[test]
    fn opening_plays_read_as_the_wheel_writes_them() {
        let first = possible_boards(&STARTING_BOARD, 3, 1).unwrap()[0];
        assert_eq!(
            move_notation(&STARTING_BOARD, &first, 3, 1).unwrap(),
            "24/23 24/21"
        );
        assert_eq!(
            move_notation(&STARTING_BOARD, &STARTING_BOARD, 3, 1).unwrap(),
            ""
        );
        assert!(move_notation(&STARTING_BOARD, &first, 0, 1).is_err());
    }
}
