// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 4.1.0 `cpp/src/encoding.cpp` (the arm64 scalar path;
// the AVX2 kernels exist only for the Linux x86-64 cloud image).
// Original work Copyright (C) 2026 Mark Higgins.

//! Network input encodings: 196 Tesauro inputs for the race network and 244
//! extended contact inputs (Tesauro points plus 26 GNUbg-style features per
//! side) for every contact network.

use std::sync::LazyLock;

use crate::board::{Board, flip, opponent_borne_off, player_borne_off};

pub const TESAURO_INPUTS: usize = 196;
pub const EXTENDED_CONTACT_INPUTS: usize = 244;
const P2_OFFSET: usize = 122;

struct Tables {
    escapes: Box<[i32; 0x1000]>,
    escapes1: Box<[i32; 0x1000]>,
    back_escapes: Box<[[u8; 4096]; 6]>,
    entry_losses: [[i32; 64]; 2],
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut escapes = Box::new([0; 0x1000]);
    for (i, slot) in escapes.iter_mut().enumerate() {
        let mut c = 0;
        for n0 in 0..=5 {
            for n1 in 0..=n0 {
                if i & (1 << (n0 + n1 + 1)) == 0 && !((i & (1 << n0)) != 0 && (i & (1 << n1)) != 0)
                {
                    c += if n0 == n1 { 1 } else { 2 };
                }
            }
        }
        *slot = c;
    }
    let mut escapes1 = Box::new([0; 0x1000]);
    for i in 1..0x1000usize {
        let low = i.trailing_zeros() as usize;
        let mut c = 0;
        for n0 in 0..=5 {
            for n1 in 0..=n0 {
                if n0 + n1 + 1 > low
                    && i & (1 << (n0 + n1 + 1)) == 0
                    && !((i & (1 << n0)) != 0 && (i & (1 << n1)) != 0)
                {
                    c += if n0 == n1 { 1 } else { 2 };
                }
            }
        }
        escapes1[i] = c;
    }
    let mut back_escapes = Box::new([[0u8; 4096]; 6]);
    for back in 19..=24 {
        for mask in 0..4096u32 {
            back_escapes[(back - 19) as usize][mask as usize] = back_escapes_entry(back, mask);
        }
    }
    let mut entry_losses = [[0; 64]; 2];
    for (two, row) in entry_losses.iter_mut().enumerate() {
        for (mask, slot) in row.iter_mut().enumerate() {
            *slot = entry_loss_entry(two != 0, mask as u32);
        }
    }
    Tables {
        escapes,
        escapes1,
        back_escapes,
        entry_losses,
    }
});

fn back_escapes_entry(back: i32, mask: u32) -> u8 {
    let blocked = |pt: i32| {
        let bit = pt - (back - 12);
        (0..12).contains(&bit) && mask & (1 << bit) != 0
    };
    let mut n = 0;
    for d1 in 1..=6 {
        for d2 in 1..=d1 {
            if d1 != d2 {
                if back - d1 - d2 > 15
                    || (blocked(back - d1) && blocked(back - d2))
                    || blocked(back - d1 - d2)
                {
                    continue;
                }
                n += 2;
            } else {
                if back - 4 * d1 > 15 || blocked(back - d1) || blocked(back - 2 * d1) {
                    continue;
                }
                if back - 2 * d1 <= 15
                    || (back - 3 * d1 <= 15 && back - 3 * d1 > 0 && !blocked(back - 3 * d1))
                    || (back - 4 * d1 <= 15
                        && back - 4 * d1 > 0
                        && !blocked(back - 3 * d1)
                        && !blocked(back - 4 * d1))
                {
                    n += 1;
                }
            }
        }
    }
    n as u8
}

fn entry_loss_entry(two_on_bar: bool, mask: u32) -> i32 {
    let mut loss = 0;
    for i in 0..6 {
        if mask & (1 << i) != 0 {
            loss += 4 * (i + 1);
            for j in i + 1..6 {
                if mask & (1 << j) != 0 {
                    loss += 2 * (i + j + 2);
                } else if two_on_bar {
                    loss += 2 * (i + 1);
                }
            }
        } else if two_on_bar {
            for j in i + 1..6 {
                if mask & (1 << j) != 0 {
                    loss += 2 * (j + 1);
                }
            }
        }
    }
    loss
}

/// `x / c` as the wheel computes it: built with `-funsafe-math-optimizations`,
/// clang turns division by a constant into multiplication by its `f32`
/// reciprocal, which can differ from true division in the last bit.
#[inline]
fn div(x: f32, c: f32) -> f32 {
    x * (1.0 / c)
}

const POINT_FEATURES: [[f32; 4]; 16] = {
    let mut rows = [[0.0; 4]; 16];
    let mut n = 1;
    while n < 16 {
        rows[n][0] = 1.0;
        if n >= 2 {
            rows[n][1] = 1.0;
        }
        if n >= 3 {
            rows[n][2] = 1.0;
        }
        if n >= 4 {
            rows[n][3] = (n as f32 - 3.0) / 2.0;
        }
        n += 1;
    }
    rows
};

fn point_row(n: i32) -> &'static [f32; 4] {
    &POINT_FEATURES[n.clamp(0, 15) as usize]
}

/// The 196 Tesauro inputs for the player on roll.
pub fn tesauro_inputs(board: &Board) -> [f32; TESAURO_INPUTS] {
    let mut inputs = [0.0; TESAURO_INPUTS];
    for i in 0..24 {
        let n = board[i + 1];
        inputs[4 * i..4 * i + 4].copy_from_slice(point_row(n));
        inputs[4 * i + 98..4 * i + 102].copy_from_slice(point_row(-n));
    }
    inputs[96] = div(board[25] as f32, 2.0);
    inputs[194] = div(board[0] as f32, 2.0);
    inputs[97] = div(player_borne_off(board) as f32, 15.0);
    inputs[195] = div(opponent_borne_off(board) as f32, 15.0);
    inputs
}

fn backg(board: &Board) -> f32 {
    let anchors = (19..=24).filter(|&p| board[p] >= 2).count();
    if anchors > 1 {
        let tot = board[25] + (19..=24).map(|p| board[p].max(0)).sum::<i32>();
        div((tot - 3) as f32, 4.0)
    } else {
        0.0
    }
}

fn backg1(board: &Board) -> f32 {
    let anchors = (19..=24).filter(|&p| board[p] >= 2).count();
    if anchors == 1 {
        let tot = board[25] + (19..=24).map(|p| board[p].max(0)).sum::<i32>();
        div(tot as f32, 8.0)
    } else {
        0.0
    }
}

fn moment2(board: &Board) -> i32 {
    let mut checkers = [0i32; 25];
    for (i, slot) in checkers.iter_mut().enumerate().take(24) {
        *slot = board[i + 1].max(0);
    }
    checkers[24] = board[25].max(0);
    let total: i32 = checkers.iter().sum();
    let weighted: i32 = checkers
        .iter()
        .enumerate()
        .map(|(i, &c)| i as i32 * c)
        .sum();
    let mean = if total > 0 {
        (weighted + total - 1) / total
    } else {
        0
    };
    let mut k = 0;
    let mut j = 0;
    for i in (mean + 1)..25 {
        let c = checkers[i as usize];
        j += c;
        k += c * (i - mean) * (i - mean);
    }
    if j > 0 {
        k = (k + j - 1) / j;
    }
    k
}

fn break_contact(board: &Board, opp_back: i32) -> i32 {
    if opp_back == 0 {
        return 0;
    }
    let mut n = 0;
    for pt in (opp_back + 1)..=24 {
        let c = board[pt as usize];
        if c > 0 {
            n += (pt - opp_back) * c;
        }
    }
    if board[25] > 0 {
        n += (25 - opp_back) * board[25];
    }
    n
}

fn free_pip(board: &Board, opp_back: i32) -> i32 {
    if opp_back == 0 {
        return 0;
    }
    (1..opp_back).map(|pt| pt * board[pt as usize].max(0)).sum()
}

fn timing(board: &Board, opp_back: i32) -> i32 {
    let gnubg_opp_back = if opp_back > 0 { opp_back - 1 } else { -1 };
    let mut t = 24 * board[25];
    let mut no = board[25];
    let mut pt = 24;
    while pt >= 13 && (pt - 1) > gnubg_opp_back {
        let c = board[pt as usize].max(0);
        if c > 0 && c != 2 {
            let n = if c > 2 { c - 2 } else { 1 };
            no += n;
            t += (pt - 1) * n;
        }
        pt -= 1;
    }
    let start = if 13 > opp_back { 12 } else { opp_back };
    for pt in (7..=start).rev() {
        let c = board[pt as usize].max(0);
        if c > 0 {
            no += c;
            t += (pt - 1) * c;
        }
    }
    for pt in (1..=6).rev() {
        let c = board[pt as usize].max(0);
        if c > 2 {
            t += (pt - 1) * (c - 2);
            no += c - 2;
        } else if c < 2 {
            let deficit = 2 - c;
            if no >= deficit {
                t -= (pt - 1) * deficit;
                no -= deficit;
            }
        }
    }
    t.max(0)
}

fn acontainment(t: &Tables, player_blocks: u32, opp_back: i32) -> f32 {
    let gnubg_opp_back = if opp_back > 0 { opp_back - 1 } else { -1 };
    let limit = if gnubg_opp_back >= 0 {
        24 - gnubg_opp_back
    } else {
        24
    };
    let mut n = 36;
    for i in 15..limit {
        n = n.min(t.escapes[((player_blocks >> (24 - i)) & 4095) as usize]);
    }
    36.0 - n as f32
}

fn containment(t: &Tables, player_blocks: u32) -> f32 {
    let mut n = 36;
    for i in 15..24 {
        n = n.min(t.escapes[((player_blocks >> (24 - i)) & 4095) as usize]);
    }
    36.0 - n as f32
}

fn mobility(t: &Tables, board: &Board, opp_blocks: u32) -> i32 {
    let mut n = 0;
    for i in 6..25usize {
        let checkers = if i < 24 {
            board[i + 1].max(0)
        } else {
            board[25]
        };
        if checkers > 0 {
            n += (i as i32 - 5) * checkers * t.escapes[((opp_blocks >> (24 - i)) & 4095) as usize];
        }
    }
    n
}

fn back_rescue_escapes(t: &Tables, player_blocks: u32, opp_back: i32) -> i32 {
    let gnubg_opp_back = if opp_back > 0 { opp_back - 1 } else { -1 };
    if gnubg_opp_back < 0 {
        return 36;
    }
    let escape_point = 23 - gnubg_opp_back;
    if escape_point < 0 {
        return 0;
    }
    t.escapes1[((player_blocks >> (24 - escape_point)) & 4095) as usize]
}

/// Point 1 is bit 0.
#[derive(Clone, Copy, Default)]
struct Masks {
    occupied: u32,
    made: u32,
    enemy_blots: u32,
    enemy_blocks: u32,
    pip_loss_sources: u32,
    pip_loss_targets: u32,
}

fn point_masks(board: &Board) -> Masks {
    let mut m = Masks::default();
    for i in 0..24 {
        let c = board[i + 1];
        m.occupied |= u32::from(c > 0) << i;
        m.made |= u32::from(c >= 2) << i;
        m.enemy_blots |= u32::from(c == -1) << i;
        m.enemy_blocks |= u32::from(c <= -2) << i;
    }
    let mut occupied_home = 0;
    let mut twos = 0u32;
    for i in 0..6 {
        occupied_home += i32::from(board[i + 1] > 0);
        twos |= u32::from(board[i + 1] == 2) << i;
    }
    // GNUbg's pip-loss feature preserves two-checker home points; with at most
    // two occupied home points it also ignores enemy blots on points 1–2.
    m.pip_loss_sources = m.occupied & !twos;
    m.pip_loss_targets = if occupied_home > 2 {
        m.enemy_blots
    } else {
        m.enemy_blots & !3
    };
    m
}

/// One-based point number of the highest set bit; zero for an empty mask.
fn highest(mask: u32) -> i32 {
    if mask == 0 {
        0
    } else {
        32 - mask.leading_zeros() as i32
    }
}

fn forward_anchor(made: u32) -> i32 {
    let far = made >> 12;
    if far == 0 {
        0
    } else {
        13 - highest(far.isolate_lowest_one())
    }
}

fn blocked_entry_probability(enemy_blocks: u32) -> f32 {
    let blocked = ((enemy_blocks >> 18) & 63).count_ones() as i32;
    div((blocked * blocked) as f32, 36.0)
}

fn backbone(board: &Board, made: u32) -> f32 {
    let mut made = made & !1;
    let mut previous = 0;
    let mut weighted = 0;
    let mut count = 0;
    while made != 0 {
        let point = highest(made);
        made ^= 1 << (point - 1);
        if previous != 0 {
            let gap = previous - point;
            let weight = if gap <= 6 {
                11
            } else if gap <= 11 {
                13 - gap
            } else {
                0
            };
            weighted += weight * board[previous as usize];
            count += board[previous as usize];
        }
        previous = point;
    }
    if count == 0 {
        0.0
    } else {
        1.0 - weighted as f32 / (11 * count) as f32
    }
}

fn double_roll_targets(sources: u32, blots: u32, die: u32, b1: u32, b2: u32, b3: u32) -> u32 {
    let indirect = !b1
        & ((sources >> (2 * die))
            | (!b2 & ((sources >> (3 * die)) | (!b3 & (sources >> (4 * die))))));
    blots & ((sources >> die) | indirect)
}

fn different_targets(first: u32, second: u32) -> bool {
    let both = first | second;
    first != 0 && second != 0 && both & both.wrapping_sub(1) != 0
}

fn two_hits_on_doubles(
    m: &Masks,
    sources: u32,
    direct: u32,
    die: u32,
    b1: u32,
    b2: u32,
    b3: u32,
) -> bool {
    let blots = m.enemy_blots;
    let after_two = blots & !b1 & (sources >> (2 * die));
    let after_three = blots & !b1 & !b2 & (sources >> (3 * die));
    if different_targets(direct, direct | after_two | after_three) {
        return true;
    }
    let lower = (blots << die)
        | (!(m.enemy_blocks << die)
            & ((blots << (2 * die)) | (!(m.enemy_blocks << (2 * die)) & (blots << (3 * die)))));
    if direct & lower != 0 {
        return true;
    }
    let higher_one = blots >> die;
    let higher_two = blots >> (2 * die);
    let from_two = m.occupied >> (2 * die);
    let from_three = m.occupied >> (3 * die);
    let from_four = m.occupied >> (4 * die);
    let via_blot = (higher_one & from_two)
        | (!b2 & (higher_one | higher_two) & (from_three | (!b3 & from_four)));
    blots & !b1 & via_blot != 0
}

fn two_hits_from_separate_checkers(
    mut high_targets: u32,
    low_targets: u32,
    high: u32,
    low: u32,
    stacked: u32,
) -> bool {
    if low_targets == 0 {
        return false;
    }
    while high_targets != 0 {
        let target = high_targets.isolate_lowest_one();
        let source = target << high;
        let same_checker = if source & stacked != 0 {
            0
        } else {
            source >> low
        };
        if low_targets & !(target | same_checker) != 0 {
            return true;
        }
        high_targets ^= target;
    }
    false
}

fn entry_pip_loss(board: &Board, m: &Masks) -> i32 {
    const BAR: u32 = 1 << 24;
    let targets = m.pip_loss_targets;
    if targets == 0 {
        return 0;
    }
    let blocks = m.enemy_blocks;
    let mut direct = [0u32; 7];
    let mut entered = [0u32; 7];
    let one_on_bar = board[25] == 1;
    let mut total = 0;
    for die in 1..=6u32 {
        entered[die as usize] = (BAR >> die) & targets;
        direct[die as usize] = (m.pip_loss_sources >> die) & targets;
        let mut hits = entered[die as usize];
        if one_on_bar {
            hits = double_roll_targets(
                BAR,
                targets,
                die,
                blocks >> die,
                blocks >> (2 * die),
                blocks >> (3 * die),
            );
            if blocks & (BAR >> (2 * die)) == 0 {
                hits |= direct[die as usize];
            }
        }
        total += highest(hits);
    }
    for high in 2..=6u32 {
        for low in 1..high {
            let mut hits = entered[low as usize] | entered[high as usize];
            if one_on_bar {
                let enter_high = blocks & (BAR >> high) == 0;
                let enter_low = blocks & (BAR >> low) == 0;
                if enter_high || enter_low {
                    hits |= (BAR >> (high + low)) & targets;
                }
                if enter_high && direct[low as usize] != 0 {
                    hits |= direct[low as usize];
                } else if enter_low {
                    hits |= direct[high as usize];
                }
            }
            total += 2 * highest(hits);
        }
    }
    total
}

#[derive(Default)]
struct Shots {
    single: i32,
    double: i32,
    pip_loss: i32,
}

fn shot_features(board: &Board, m: &Masks) -> Shots {
    let on_bar = board[25] != 0;
    let mut counts = Shots::default();
    let mut blots = m.enemy_blots;
    if !on_bar && blots != 0 {
        if m.occupied == 0 {
            return counts;
        }
        blots &= (1u32 << (highest(m.occupied) - 1)) - 1;
    }
    if blots == 0 {
        return counts;
    }
    let multiple = blots & (blots - 1) != 0;
    let sources = m.occupied | if on_bar { 1 << 24 } else { 0 };
    let stacked = m.made | (u32::from(board[25] > 1) << 24);
    let mut direct = [0u32; 7];
    let mut direct_with_bar = [0u32; 7];
    let mut pip_direct = [0u32; 7];
    for die in 1..=6u32 {
        let b1 = m.enemy_blocks >> die;
        let b2 = m.enemy_blocks >> (2 * die);
        let b3 = m.enemy_blocks >> (3 * die);
        let d = die as usize;
        direct[d] = blots & (m.occupied >> die);
        direct_with_bar[d] = blots & (sources >> die);
        counts.single += i32::from(double_roll_targets(m.occupied, blots, die, b1, b2, b3) != 0);
        if multiple {
            counts.double += i32::from(two_hits_on_doubles(
                m,
                sources,
                direct_with_bar[d],
                die,
                b1,
                b2,
                b3,
            ));
        }
        if !on_bar {
            pip_direct[d] = m.pip_loss_targets & (m.pip_loss_sources >> die);
            counts.pip_loss += highest(double_roll_targets(
                m.pip_loss_sources,
                m.pip_loss_targets,
                die,
                b1,
                b2,
                b3,
            ));
        }
    }
    for high in 2..=6u32 {
        for low in 1..high {
            let (h, l) = (high as usize, low as usize);
            let open = !((m.enemy_blocks >> high) & (m.enemy_blocks >> low));
            let combined = blots & open & (m.occupied >> (high + low));
            counts.single += 2 * i32::from(direct[h] | direct[l] | combined != 0);
            if multiple {
                let step_through = direct_with_bar[h] & (blots << low) != 0
                    || direct_with_bar[l] & (blots << high) != 0;
                counts.double += 2 * i32::from(
                    step_through
                        || two_hits_from_separate_checkers(
                            direct_with_bar[h],
                            direct_with_bar[l],
                            high,
                            low,
                            stacked,
                        ),
                );
            }
            if !on_bar {
                let pip_combined = m.pip_loss_targets & open & (m.pip_loss_sources >> (high + low));
                counts.pip_loss += 2 * highest(pip_direct[h] | pip_direct[l] | pip_combined);
            }
        }
    }
    if on_bar {
        counts.pip_loss = entry_pip_loss(board, m);
    }
    counts
}

/// The 26 one-side features of the extended encoding.
fn contact_half(t: &Tables, board: &Board, side: &Masks, other_made: u32, out: &mut [f32]) {
    let back = highest(side.occupied);
    let opp_back = highest(side.enemy_blots | side.enemy_blocks);
    let off = player_borne_off(board);
    let forward = forward_anchor(side.made);
    let contain = containment(t, side.made);
    out[0] = div(board[25] as f32, 2.0);
    out[1] = if off >= 5 { 1.0 } else { div(off as f32, 5.0) };
    out[2] = if off >= 10 {
        1.0
    } else if off <= 5 {
        0.0
    } else {
        div((off - 5) as f32, 5.0)
    };
    out[3] = if off <= 10 {
        0.0
    } else {
        div((off - 10) as f32, 5.0)
    };
    out[5] = if forward == 0 {
        2.0
    } else {
        div(forward as f32, 6.0)
    };
    out[9] = div(back as f32, 24.0);
    out[10] = div(highest(side.made) as f32, 24.0);
    out[16] = contain * (1.0 / 36.0);
    out[17] = (contain * contain) * (1.0 / 1296.0);
    out[19] = div(moment2(board) as f32, 400.0);
    out[22] = backbone(board, side.made);
    out[23] = backg(board);
    out[24] = backg1(board);

    let acontain = acontainment(t, side.made, opp_back);
    out[11] = div(break_contact(board, opp_back) as f32, 167.0);
    out[12] = div(free_pip(board, opp_back) as f32, 100.0);
    out[14] = acontain * (1.0 / 36.0);
    out[15] = (acontain * acontain) * (1.0 / 1296.0);
    out[21] = div(timing(board, opp_back) as f32, 100.0);
    out[25] = div(back_rescue_escapes(t, side.made, opp_back) as f32, 36.0);

    let shots = shot_features(board, side);
    let escapes = if back < 19 {
        36
    } else {
        i32::from(
            t.back_escapes[(back - 19) as usize]
                [((side.enemy_blocks >> (back - 13)) & 4095) as usize],
        )
    };
    let entry_loss = if board[25] != 0 {
        t.entry_losses[usize::from(board[25] > 1)][(other_made & 63) as usize]
    } else {
        0
    };
    out[4] = blocked_entry_probability(side.enemy_blocks);
    out[6] = div(shots.single as f32, 36.0);
    out[7] = div(shots.double as f32, 36.0);
    out[8] = div(escapes as f32, 36.0);
    out[13] = div(shots.pip_loss as f32, 12.0 * 36.0);
    out[18] = div(mobility(t, board, other_made) as f32, 3600.0);
    out[20] = div(entry_loss as f32, 36.0 * (49.0 / 6.0));
}

/// The 244 extended contact inputs for the player on roll.
pub fn extended_contact_inputs(board: &Board) -> [f32; EXTENDED_CONTACT_INPUTS] {
    let t = &*TABLES;
    let mut inputs = [0.0; EXTENDED_CONTACT_INPUTS];
    for i in 0..24 {
        let n = board[i + 1];
        inputs[4 * i..4 * i + 4].copy_from_slice(point_row(n));
        inputs[P2_OFFSET + 4 * i..P2_OFFSET + 4 * i + 4].copy_from_slice(point_row(-n));
    }
    let flipped = flip(board);
    let player = point_masks(board);
    let opponent = point_masks(&flipped);
    contact_half(t, board, &player, opponent.made, &mut inputs[96..122]);
    contact_half(
        t,
        &flipped,
        &opponent,
        player.made,
        &mut inputs[P2_OFFSET + 96..],
    );
    inputs
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::STARTING_BOARD;

    #[test]
    fn opening_encoding_is_symmetric() {
        // Both halves number points from the player's side, so only the
        // 26 one-side features coincide in the symmetric opening.
        let x = extended_contact_inputs(&STARTING_BOARD);
        assert_eq!(x[96..P2_OFFSET], x[P2_OFFSET + 96..]);
    }

    #[test]
    fn escape_tables_match_gnubg_extremes() {
        let t = &*TABLES;
        assert_eq!(t.escapes[0], 36);
        assert_eq!(t.escapes1[0], 0);
    }
}
