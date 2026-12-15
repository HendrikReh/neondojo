// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0 `cpp/src/game_plan.cpp` and the routing parts
// of `cpp/src/neural_net_routing.cpp` (RoutedStrategy::select_nn_idx and its
// region rules).
// Original work Copyright (C) 2026 Mark Higgins.

//! Network selection for the Stage 11 phased layout.

use crate::board::{Board, flip, is_race, opponent_borne_off, pip_counts, player_borne_off};

/// The game plan of the player on roll. The discriminants are the C++ values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamePlan {
    PureRace = 0,
    Racing = 1,
    Attacking = 2,
    Priming = 3,
    Anchoring = 4,
}

/// Game plan of the player on roll; pure race when contact is broken.
pub fn classify_game_plan(board: &Board) -> GamePlan {
    if is_race(board) {
        return GamePlan::PureRace;
    }
    let (p, o) = pip_counts(board);
    classify_contact_game_plan(board, p, o)
}

fn player_back(board: &Board) -> i32 {
    board[25] + (19..=24).map(|i| board[i].max(0)).sum::<i32>()
}

/// Game plan for a contact position with precomputed pip counts.
pub fn classify_contact_game_plan(board: &Board, player_pips: i32, opponent_pips: i32) -> GamePlan {
    use GamePlan::*;
    let opp_back = board[0] - (1..=6).map(|i| board[i].min(0)).sum::<i32>();
    if opp_back == 0 {
        if player_pips < opponent_pips {
            return Racing;
        }
        if player_back(board) > 1 {
            return Anchoring;
        }
        let opp_offside = board[0] - (1..=13).map(|i| board[i].min(0)).sum::<i32>();
        if opponent_borne_off(board) > player_borne_off(board) && opp_offside == 0 {
            return Attacking;
        }
        return Racing;
    }

    if player_pips < opponent_pips {
        let n_out: i32 = (7..=12).map(|i| board[i].max(0)).sum();
        let n_rest = board[25] + (13..=24).map(|i| board[i].max(0)).sum::<i32>();
        if n_rest == 0 && n_out < 4 {
            return Racing;
        }
        let n_zone: i32 = (1..=12).map(|i| board[i].max(0)).sum();
        if n_zone < 8 {
            return Racing;
        }
        if (1..=6).filter(|&i| board[i] < -1).count() >= 2 {
            return Racing;
        }
        if board[0] > 0 {
            return Attacking;
        }
        if let Some(blot) = (1..=6).find(|&i| board[i] == -1) {
            let above = (blot + 1..=6).any(|i| board[i] > 0);
            return if above { Attacking } else { Racing };
        }
        if player_back(board) < 2 {
            let mut opp_max: i32 = if board[0] > 0 { 0 } else { -1 };
            for i in 1..=5 {
                if board[i] < 0 {
                    opp_max = i as i32;
                }
            }
            if opp_max != -1 {
                let (mut best, mut run) = (0, 0);
                for i in (opp_max + 1)..=11 {
                    if board[i as usize] > 1 {
                        run += 1;
                        best = best.max(run);
                    } else {
                        run = 0;
                    }
                }
                if best >= 3 {
                    return Priming;
                }
            }
            return Racing;
        }
        return Attacking;
    }

    let player_offside = board[25] + (13..=24).map(|i| board[i].max(0)).sum::<i32>();
    if player_borne_off(board) > opponent_borne_off(board) && player_offside == 0 {
        return Racing;
    }
    let home_anchors = (1..=6).filter(|&i| board[i] > 1).count();
    let deep_point = (1..=3).any(|i| board[i] >= 2);
    let gap = (4..=6).any(|i| board[i] <= 0);
    let ratio = if player_pips + opponent_pips > 0 {
        2.0 * f64::from(player_pips - opponent_pips) / f64::from(player_pips + opponent_pips)
    } else {
        0.0
    };
    if home_anchors < 4 && deep_point && gap {
        if ratio <= 0.1 {
            return Attacking;
        }
        return if player_back(board) < 2 {
            Racing
        } else {
            Anchoring
        };
    }
    let opp_blots =
        || i32::from(board[0] > 0) + (1..=12).filter(|&i| board[i] == -1).count() as i32;
    if (4..=6).any(|i| board[i] <= -2) {
        if player_back(board) >= 2 {
            return Anchoring;
        }
        if opp_blots() > 0 && ratio <= 0.1 {
            return Attacking;
        }
        return Racing;
    }
    let primers = (4..=12).filter(|&i| board[i] >= 1).count();
    let primers_bar = (5..=8).filter(|&i| board[i] >= 1).count();
    if primers >= 4 || primers_bar >= 3 {
        return Priming;
    }
    if opp_blots() > 0 && ratio <= 0.1 {
        return Attacking;
    }
    if player_back(board) >= 2 {
        Anchoring
    } else {
        Priming
    }
}

/// Index 0–15 of an ordered pair of contact plans.
pub fn game_plan_pair_index(player: GamePlan, opponent: GamePlan) -> usize {
    (player as usize - 1) * 4 + (opponent as usize - 1)
}

const SNAKE_PRIME_MIN_POINTS: i32 = 4;
const SNAKE_MIN_HOME: i32 = 10;
const CONTAINMENT_E_OFF_MIN: i32 = 3;
const CONTAINMENT_STRAGGLERS_MAX: i32 = 3;
const MASSIVE_MIN_ANCHORS: i32 = 2;
const MASSIVE_ALT_ANCHORS: i32 = 3;
const MASSIVE_BACK_MIN: i32 = 7;

/// The opponent is the escaper of a containment game.
fn p2_is_escaper(b: &Board) -> bool {
    let on_board = b[0] - (1..=24).map(|i| b[i].min(0)).sum::<i32>();
    if 15 - on_board < CONTAINMENT_E_OFF_MIN {
        return false;
    }
    let p1_max = (1..=25).rev().find(|&i| b[i] > 0).map_or(-1, |i| i as i32);
    let mut stragglers = if p1_max > 0 { b[0] } else { 0 };
    for i in 1..=18 {
        if b[i] < 0 && p1_max > i as i32 {
            stragglers -= b[i];
        }
    }
    (1..=CONTAINMENT_STRAGGLERS_MAX).contains(&stragglers)
}

/// The player holds a far-side prime with an opponent straggler behind it.
pub(crate) fn p1_holds_snake(b: &Board) -> bool {
    let (mut run, mut best, mut best_lo) = (0, 0, 25);
    for i in 13..=24 {
        run = if b[i] >= 2 { run + 1 } else { 0 };
        if run > best {
            best = run;
            best_lo = i - run as usize + 1;
        }
    }
    if best < SNAKE_PRIME_MIN_POINTS {
        return false;
    }
    let straggler = b[0] - (1..best_lo).map(|i| b[i].min(0)).sum::<i32>();
    if straggler < 1 {
        return false;
    }
    let home = -(19..=24).map(|i| b[i].min(0)).sum::<i32>();
    home >= SNAKE_MIN_HOME
}

fn p1_has_massive_structure(b: &Board) -> bool {
    let anchors = (19..=24).filter(|&i| b[i] >= 2).count() as i32;
    let back = b[25] + (19..=24).map(|i| b[i].max(0)).sum::<i32>();
    anchors >= MASSIVE_MIN_ANCHORS && (anchors >= MASSIVE_ALT_ANCHORS || back >= MASSIVE_BACK_MIN)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackgameCategory {
    Deep = 0,
    Middle = 1,
    DoubleAnchor = 2,
}

fn category_from_anchor_mask(mask: i32) -> Option<BackgameCategory> {
    let (mut n, mut deep, mut min_depth) = (0, 0, 7);
    for d in 1..=6 {
        if mask & (1 << d) != 0 {
            n += 1;
            if d <= 3 {
                deep += 1;
            }
            min_depth = min_depth.min(d);
        }
    }
    if n < 2 {
        None
    } else if deep >= 2 {
        Some(BackgameCategory::Deep)
    } else if n == 2 && min_depth >= 3 {
        Some(BackgameCategory::DoubleAnchor)
    } else {
        Some(BackgameCategory::Middle)
    }
}

fn backgame_category(
    board: &Board,
    pg: GamePlan,
    og: GamePlan,
    pp: i32,
    op: i32,
) -> Option<BackgameCategory> {
    if pg == GamePlan::Anchoring && og == GamePlan::Racing && pp > op {
        let mask = (19..=24)
            .filter(|&pt| board[pt] >= 2)
            .fold(0, |m, pt| m | 1 << (25 - pt));
        return category_from_anchor_mask(mask);
    }
    if pg == GamePlan::Racing && og == GamePlan::Anchoring && op > pp {
        let mask = (1..=6)
            .filter(|&pt| board[pt] <= -2)
            .fold(0, |m, pt| m | 1 << pt);
        return category_from_anchor_mask(mask);
    }
    None
}

fn is_early_containment(board: &Board, p1_pips: i32, p2_pips: i32) -> bool {
    let a1 = (19..=24).filter(|&pt| board[pt] >= 2).count();
    let a2 = (1..=6).filter(|&pt| board[pt] <= -2).count();
    let holder_p1 = if a1 >= 2 && p1_pips > p2_pips {
        true
    } else if a2 >= 2 && p2_pips > p1_pips {
        false
    } else {
        return false;
    };
    let (r_bar, mut r_in_b_home, mut r_on_board) = if holder_p1 {
        (board[0], 0, board[0])
    } else {
        (board[25], 0, board[25])
    };
    for pt in 1..=24 {
        let n = if holder_p1 { -board[pt] } else { board[pt] };
        if n <= 0 {
            continue;
        }
        r_on_board += n;
        if (holder_p1 && pt <= 6) || (!holder_p1 && pt >= 19) {
            r_in_b_home += n;
        }
    }
    let r_off = 15 - r_on_board;
    r_bar + r_in_b_home >= 1 && r_off <= 2
}

/// Slot assignment of the Stage 11 phased 24-network layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutingManifest {
    pub contact_pairs: [usize; 16],
    pub backgame_categories: [usize; 3],
    pub early_containment: usize,
    pub containment: usize,
    pub snake: usize,
    pub massive: usize,
    pub root_pins: Vec<usize>,
}

impl RoutingManifest {
    /// The `stage11r` routing: pairs at 1–16, trio 17–19, early containment 20,
    /// containment 21, snake 22 (also the root pin) and massive 23.
    pub fn stage11_phased() -> Self {
        Self {
            contact_pairs: std::array::from_fn(|i| i + 1),
            backgame_categories: [17, 18, 19],
            early_containment: 20,
            containment: 21,
            snake: 22,
            massive: 23,
            root_pins: vec![22],
        }
    }

    /// Network slot for a board; slot 0 is the pure-race network.
    pub fn select(&self, board: &Board) -> usize {
        if is_race(board) {
            return 0;
        }
        let opponent = flip(board);
        if p1_holds_snake(board) || p1_holds_snake(&opponent) {
            return self.snake;
        }
        if p2_is_escaper(board) || p2_is_escaper(&opponent) {
            return self.containment;
        }
        let (pp, op) = pip_counts(board);
        if (pp > op && p1_has_massive_structure(board))
            || (op > pp && p1_has_massive_structure(&opponent))
        {
            return self.massive;
        }
        let pg = classify_contact_game_plan(board, pp, op);
        let og = classify_contact_game_plan(&opponent, op, pp);
        if let Some(category) = backgame_category(board, pg, og, pp, op) {
            return self.backgame_categories[category as usize];
        }
        if is_early_containment(board, pp, op) {
            return self.early_containment;
        }
        self.contact_pairs[game_plan_pair_index(pg, og)]
    }

    /// The pinned slot when the search root is owned by a root-pinned network.
    pub fn root_pin_for(&self, root: &Board) -> Option<usize> {
        let slot = self.select(root);
        self.root_pins.contains(&slot).then_some(slot)
    }
}
