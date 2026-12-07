// SPDX-License-Identifier: MPL-2.0
// Rust port of the 1-ply parts of NeonGammon 5.0.0 `cpp/src/cube.cpp` and
// `cpp/include/bgbot/cube.h`, and of the cube validation of 4.1.1's
// `cpp/src/neongammon_c.cpp` (removed in 5.0.0).
// Original work Copyright (C) 2026 Mark Higgins.

//! Cube state, Janowski cubeless-to-cubeful conversion and the 1-ply cube
//! decision.
//!
//! The wheel's clang build (`-O3 -funsafe-math-optimizations`) contracts and
//! reassociates several of the source formulas, and inlines `cubeless_equity`
//! with a different summation order at each call site. The functions below
//! follow the machine code; comments name the places where it differs from
//! the C++ source.

use crate::EngineError;
use crate::board::{Board, pip_counts};
use crate::match_equity::{
    MatchInfo, cubeless_mwc, dp_mwc, get_met_after, mwc2eq, validate_met_away_scores,
};
use crate::nn::Probs;

/// Largest cube value a caller may pass.
pub const MAX_CUBE_VALUE: i32 = 32768;

/// Average pip count around which the contact cube life is anchored.
pub const CONTACT_X_PIP_PIVOT: f32 = 120.0;

/// Who may turn the cube next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CubeOwner {
    Centered = 0,
    Player = 1,
    Opponent = 2,
}

impl CubeOwner {
    pub fn flip(self) -> Self {
        match self {
            Self::Player => Self::Opponent,
            Self::Opponent => Self::Player,
            Self::Centered => Self::Centered,
        }
    }
}

/// A cube value in `[1, MAX_CUBE_VALUE]` that is a power of two.
pub fn validate_cube_value(cube_value: i32) -> Result<(), EngineError> {
    if !(1..=MAX_CUBE_VALUE).contains(&cube_value) || cube_value & (cube_value - 1) != 0 {
        return Err(EngineError::InvalidCube(format!(
            "cube_value must be a power of 2 in [1, {MAX_CUBE_VALUE}], got {cube_value}"
        )));
    }
    Ok(())
}

/// `max_cube_value` must be 0 (unlimited) or a power of two `>= cube_value`.
pub fn validate_max_cube_value(cube_value: i32, max_cube_value: i32) -> Result<(), EngineError> {
    if max_cube_value < 0 {
        return Err(EngineError::InvalidCube(format!(
            "max_cube_value must be >= 0, got {max_cube_value}"
        )));
    }
    if max_cube_value > 0
        && ((max_cube_value & (max_cube_value - 1)) != 0 || max_cube_value < cube_value)
    {
        return Err(EngineError::InvalidCube(format!(
            "max_cube_value must be 0 or a power of 2 >= cube_value ({cube_value}), got {max_cube_value}"
        )));
    }
    Ok(())
}

/// A Crawford game requires match play with one side 1-away and a centered 1-cube.
pub fn validate_crawford(
    match_info: MatchInfo,
    cube_value: i32,
    owner: CubeOwner,
) -> Result<(), EngineError> {
    if match_info.is_crawford
        && (match_info.away1 <= 0
            || match_info.away2 <= 0
            || (match_info.away1 != 1 && match_info.away2 != 1)
            || cube_value != 1
            || owner != CubeOwner::Centered)
    {
        return Err(EngineError::InvalidCube("invalid Crawford context".into()));
    }
    Ok(())
}

/// The cube and the score from the perspective of the player on roll.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeInfo {
    pub cube_value: i32,
    pub owner: CubeOwner,
    pub match_info: MatchInfo,
    /// Fixed Janowski cube life when `>= 0`.
    pub cube_x_override: f32,
    /// Jacoby rule (money only).
    pub jacoby: bool,
    /// Beaver rule (money only).
    pub beaver: bool,
    /// Cube cap; 0 = unlimited, 1 = cubeless.
    pub max_cube_value: i32,
    /// Money contact cube life when `>= 0`.
    pub contact_x: f32,
    /// Slope of the contact cube life per average pip around 120.
    pub contact_x_pip_slope: f32,
}

impl Default for CubeInfo {
    fn default() -> Self {
        Self {
            cube_value: 1,
            owner: CubeOwner::Centered,
            match_info: MatchInfo::MONEY,
            cube_x_override: -1.0,
            jacoby: false,
            beaver: false,
            max_cube_value: 0,
            contact_x: -1.0,
            contact_x_pip_slope: 0.0,
        }
    }
}

impl CubeInfo {
    /// Checks the cube value, away scores, cube cap, Crawford context and
    /// finite cube-life parameters validated by the C++ entry points.
    pub fn validate(&self) -> Result<(), EngineError> {
        validate_cube_value(self.cube_value)?;
        let m = self.match_info;
        validate_met_away_scores(m.away1, m.away2)?;
        validate_max_cube_value(self.cube_value, self.max_cube_value)?;
        validate_crawford(m, self.cube_value, self.owner)?;
        if !self.cube_x_override.is_finite()
            || !self.contact_x.is_finite()
            || !self.contact_x_pip_slope.is_finite()
        {
            return Err(EngineError::InvalidCube(
                "cube_x_override, contact_x and contact_x_pip_slope must be finite".into(),
            ));
        }
        Ok(())
    }

    pub fn is_money(&self) -> bool {
        self.match_info.is_money()
    }

    pub fn jacoby_active(&self) -> bool {
        self.jacoby && self.is_money() && self.owner == CubeOwner::Centered
    }

    /// The opponent's view of the same cube.
    pub fn flip(&self) -> Self {
        Self {
            owner: self.owner.flip(),
            match_info: self.match_info.flip(),
            ..*self
        }
    }
}

fn can_double_match(
    away1: i32,
    away2: i32,
    cube_value: i32,
    owner: CubeOwner,
    crawford: bool,
) -> bool {
    if crawford || away1 <= cube_value {
        return false;
    }
    let post_crawford = away1 == 1 || away2 == 1;
    if post_crawford && away1 == 1 {
        return false;
    }
    matches!(owner, CubeOwner::Centered | CubeOwner::Player)
}

/// Whether the player on roll may double.
pub fn can_double(ci: &CubeInfo) -> bool {
    if ci.cube_value < 1 || ci.cube_value > 1 << 27 {
        return false;
    }
    if ci.max_cube_value > 0 && ci.cube_value > ci.max_cube_value / 2 {
        return false;
    }
    if !ci.is_money() {
        let m = ci.match_info;
        return can_double_match(m.away1, m.away2, ci.cube_value, ci.owner, m.is_crawford);
    }
    matches!(ci.owner, CubeOwner::Centered | CubeOwner::Player)
}

pub(crate) fn can_beaver_after_double(ci: &CubeInfo) -> bool {
    ci.is_money()
        && ci.beaver
        && (1..=1 << 26).contains(&ci.cube_value)
        && (ci.max_cube_value == 0 || ci.cube_value <= ci.max_cube_value / 4)
}

pub(crate) fn beaver_cube_is_dead(ci: &CubeInfo) -> bool {
    can_beaver_after_double(ci)
        && ci.max_cube_value > 0
        && 4 * ci.cube_value > ci.max_cube_value / 2
}

/// The cube has reached its cap.
pub fn cube_is_dead(ci: &CubeInfo) -> bool {
    ci.max_cube_value > 0 && ci.cube_value > ci.max_cube_value / 2
}

/// No side can usefully turn the cube: capped, Crawford, or every possible
/// doubler already wins the match with a single game.
pub fn is_dead_cube_for_eval(ci: &CubeInfo) -> bool {
    if cube_is_dead(ci) {
        return true;
    }
    if ci.is_money() {
        return false;
    }
    let m = ci.match_info;
    if m.is_crawford {
        return true;
    }
    let player =
        matches!(ci.owner, CubeOwner::Centered | CubeOwner::Player) && m.away1 > ci.cube_value;
    let opponent =
        matches!(ci.owner, CubeOwner::Centered | CubeOwner::Opponent) && m.away2 > ci.cube_value;
    !player && !opponent
}

/// Post-Crawford, the trailer doubles at the first opportunity.
pub fn is_post_crawford_auto_double(ci: &CubeInfo) -> bool {
    let m = ci.match_info;
    if ci.is_money() || m.is_crawford {
        return false;
    }
    let player_trails = m.away2 == 1 && m.away1 > 1;
    let opponent_trails = m.away1 == 1 && m.away2 > 1;
    if !player_trails && !opponent_trails {
        return false;
    }
    let (trailer_away, trailer_owns) = if player_trails {
        (m.away1, CubeOwner::Player)
    } else {
        (m.away2, CubeOwner::Opponent)
    };
    if ci.owner != CubeOwner::Centered && ci.owner != trailer_owns {
        return false;
    }
    if trailer_away <= ci.cube_value {
        return false;
    }
    !(ci.max_cube_value > 0 && ci.cube_value > ci.max_cube_value / 2)
}

/// `cubeless_equity` as inlined in `cl2cf_raw`, `cube_decision_1ply` and the
/// search tree.
pub(crate) fn cubeless_equity_raw(p: &Probs) -> f32 {
    (((p[0] + p[0]) + (-1.0 + p[1])) + p[2]) - (p[3] + p[4])
}

/// `cubeless_equity` as inlined in `cl2cf_money`.
fn cubeless_equity_money(p: &Probs) -> f32 {
    (((p[0] + p[0]) + -1.0) - (p[3] + p[4])) + (p[1] + p[2])
}

/// Average values of a win (`W`) and a loss (`L`) in points.
fn compute_wl(p: &Probs) -> (f32, f32) {
    let w = if p[0] > 1e-7 {
        (p[1] + p[2]) / p[0] + 1.0
    } else {
        1.0
    };
    let lose = 1.0 - p[0];
    let l = if lose > 1e-7 {
        (p[4] + p[3]) / lose + 1.0
    } else {
        1.0
    };
    (w, l)
}

/// Janowski money equity at cube life `cube_x`, normalised to cube 1.
///
/// Under an active Jacoby rule the dead-cube equity ignores gammons and the
/// live-cube line is clamped to ±1 outside the doubling window.
pub fn cl2cf_money(probs: &Probs, owner: CubeOwner, cube_x: f32, jacoby_active: bool) -> f32 {
    let (w, l) = compute_wl(probs);
    let p = probs[0];
    let e_dead = if jacoby_active {
        (p + p) + -1.0
    } else {
        cubeless_equity_money(probs)
    };
    // The inlined denominator is `(W + 0.5) + L` (source: `W + L + 0.5`).
    let denom = (w + 0.5) + l;
    let tp = (l + -0.5) / denom;
    let cp = (l + 1.0) / denom;
    let below_tp = || ((l + -1.0) * p) / tp - l;
    let above_cp = || ((p - cp) * (w + -1.0)) / (1.0 - cp) + 1.0;
    let e_live = match owner {
        CubeOwner::Centered => {
            if p < tp {
                if jacoby_active { -1.0 } else { below_tp() }
            } else if p < cp {
                ((p - tp) + (p - tp)) / (cp - tp) + -1.0
            } else if jacoby_active {
                1.0
            } else {
                above_cp()
            }
        }
        CubeOwner::Player => {
            if p < cp {
                ((l + 1.0) * p) / cp - l
            } else {
                above_cp()
            }
        }
        CubeOwner::Opponent => {
            if p < tp {
                below_tp()
            } else {
                ((p - tp) * (w + 1.0)) / (1.0 - tp) + -1.0
            }
        }
    };
    // Source: `e_dead * (1 - x) + e_live * x`.
    (e_live - e_dead).mul_add(cube_x, e_dead)
}

/// Contact cube life `contact_x + slope * (average pips - 120)`, clamped to
/// `[0.5, 1.0]`; `contact_x` unchanged when the slope is 0.
pub fn contact_cube_x(contact_x: f32, slope: f32, player_pips: i32, opponent_pips: i32) -> f32 {
    if slope == 0.0 {
        return contact_x;
    }
    let avg = (player_pips + opponent_pips) as f32 * 0.5;
    slope
        .mul_add(avg + -CONTACT_X_PIP_PIVOT, contact_x)
        .clamp(0.5, 1.0)
}

/// Default cube life: 0.68 in contact, `0.55 + 0.00125 * average pips`
/// clamped to `[0.6, 0.7]` in a race.
pub fn cube_efficiency(is_race: bool, player_pips: i32, opponent_pips: i32) -> f32 {
    if !is_race {
        return 0.68;
    }
    // Folded to `fma(pp + op, 0.000625, 0.55)`.
    let x = ((player_pips + opponent_pips) as f32).mul_add(0.000625, 0.55);
    x.clamp(0.6, 0.7)
}

/// The cube life a conversion uses: the override, the money contact life,
/// or the default efficiency.
pub fn resolve_cube_x(ci: &CubeInfo, is_race: bool, player_pips: i32, opponent_pips: i32) -> f32 {
    if ci.cube_x_override >= 0.0 {
        return ci.cube_x_override;
    }
    if ci.is_money() && !is_race && ci.contact_x >= 0.0 {
        return contact_cube_x(
            ci.contact_x,
            ci.contact_x_pip_slope,
            player_pips,
            opponent_pips,
        );
    }
    cube_efficiency(is_race, player_pips, opponent_pips)
}

/// Live-cube cash points of player and opponent for a match score (GNUbg's
/// recursive `GetPoints`). Gammon and backgammon ratios are those of the
/// player's wins (`r_g0`, `r_bg0`) and losses (`r_g1`, `r_bg1`).
#[allow(clippy::too_many_arguments)]
pub fn get_match_points(
    away1: i32,
    away2: i32,
    cube_value: i32,
    crawford: bool,
    r_g0: f32,
    r_bg0: f32,
    r_g1: f32,
    r_bg1: f32,
    max_cube_value: i32,
) -> (f32, f32) {
    const MAX_LEVELS: usize = 16;
    let idx = [away1 - 1, away2 - 1];
    let away = [away1, away2];
    let gammon = [r_g0, r_g1];
    let backgammon = [r_bg0, r_bg1];
    // Machine order: `1 - (g + bg)` per side.
    let single = [1.0 - (r_g0 + r_bg0), 1.0 - (r_g1 + r_bg1)];
    let capped = |two_n: i32| max_cube_value <= 0 || two_n < max_cube_value;

    let mut dead = cube_value;
    let mut levels = 0usize;
    while idx[0] >= 2 * dead && idx[1] >= 2 * dead && capped(2 * dead) {
        levels += 1;
        dead *= 2;
    }

    let mut cp = [[0.0f32; MAX_LEVELS]; 2];
    let mut n = levels;
    let mut cube = dead;
    loop {
        let can_auto_redouble = max_cube_value <= 0 || cube <= max_cube_value / 4;
        let prime = [
            if can_auto_redouble && idx[0] < 2 * cube && idx[1] >= 2 * cube {
                2 * cube
            } else {
                cube
            },
            if can_auto_redouble && idx[1] < 2 * cube && idx[0] >= 2 * cube {
                2 * cube
            } else {
                cube
            },
        ];
        let capped_dead = max_cube_value > 0 && cube >= max_cube_value / 2;
        for k in 0..2 {
            let (doubler, taker) = (away[k], away[1 - k]);
            let met = |points, wins| get_met_after(doubler, taker, points, wins, crawford);
            // Weighted MWC over single, gammon and backgammon results at `c`.
            let weighted = |c: i32, wins: bool, side: usize| {
                let acc = met(c, wins) * single[side];
                let acc = met(2 * c, wins).mul_add(gammon[side], acc);
                met(3 * c, wins).mul_add(backgammon[side], acc)
            };
            let r_dp = met(cube, true);
            let value = if capped_dead || idx[k] < 2 * cube || idx[1 - k] < 2 * cube {
                // Dead cube: the doubler's own prime (auto-redouble) for both
                // outcomes after the take.
                let dp = 2 * prime[k];
                let r_dtw = weighted(dp, true, k);
                let r_dtl = weighted(dp, false, 1 - k);
                if (r_dtl - r_dtw).abs() < 1e-10 {
                    0.5
                } else {
                    ((r_dtl - r_dp) / (r_dtl - r_dtw)).clamp(0.0, 1.0)
                }
            } else {
                let dcv = 2 * cube;
                let r_rdp = met(dcv, false);
                let r_dtw = weighted(dcv, true, k);
                if (r_rdp - r_dtw).abs() < 1e-10 {
                    0.5
                } else {
                    // Source: `1 - cp * (rDP - rDTW) / denom`.
                    ((cp[1 - k][n + 1] * (r_dtw - r_dp)) / (r_rdp - r_dtw) + 1.0).clamp(0.0, 1.0)
                }
            };
            cp[k][n] = value;
        }
        if n == 0 {
            break;
        }
        n -= 1;
        cube >>= 1;
    }
    (cp[0][0], cp[1][0])
}

fn post_crawford_auto_double_mwc(probs: &Probs, ci: &CubeInfo) -> Option<f32> {
    if !is_post_crawford_auto_double(ci) {
        return None;
    }
    let m = ci.match_info;
    let player_trails = m.away2 == 1 && m.away1 > 1;
    let cv = ci.cube_value;
    let play_on = cubeless_mwc(probs, m.away1, m.away2, cv, false);
    let take = cubeless_mwc(probs, m.away1, m.away2, 2 * cv, false);
    let pass = get_met_after(m.away1, m.away2, cv, player_trails, false);
    // std::min / std::max with their exact tie behaviour.
    let min = |a: f32, b: f32| if b < a { b } else { a };
    let max = |a: f32, b: f32| if a < b { b } else { a };
    Some(if player_trails {
        max(play_on, min(take, pass))
    } else {
        min(play_on, max(take, pass))
    })
}

fn cl2cf_match_live(probs: &Probs, ci: &CubeInfo, cube_x: f32) -> f32 {
    let MatchInfo {
        away1,
        away2,
        is_crawford: craw,
    } = ci.match_info;
    let cv = ci.cube_value;
    let p = probs[0];
    let (r_g0, r_bg0) = if p > 1e-7 {
        ((probs[1] - probs[2]) / p, probs[2] / p)
    } else {
        (0.0, 0.0)
    };
    let (r_g1, r_bg1) = if p < 1.0 - 1e-7 {
        let lose = 1.0 - p;
        ((probs[3] - probs[4]) / lose, probs[4] / lose)
    } else {
        (0.0, 0.0)
    };
    let mwc_dead = cubeless_mwc(probs, away1, away2, cv, craw);
    let met = |points, wins| get_met_after(away1, away2, points, wins, craw);
    let (win_s, win_g, win_b) = (met(cv, true), met(2 * cv, true), met(3 * cv, true));
    let (lose_s, lose_g, lose_b) = (met(cv, false), met(2 * cv, false), met(3 * cv, false));
    let cash = win_s;
    let opp_cash = lose_s;
    let win_all = win_b.mul_add(r_bg0, win_g.mul_add(r_g0, win_s * (1.0 - (r_bg0 + r_g0))));
    let lose_all = lose_b.mul_add(r_bg1, lose_g.mul_add(r_g1, lose_s * (1.0 - (r_bg1 + r_g1))));

    let (player_cp, opp_cp) = get_match_points(
        away1,
        away2,
        cv,
        craw,
        r_g0,
        r_bg0,
        r_g1,
        r_bg1,
        ci.max_cube_value,
    );
    let opp_tg = 1.0 - opp_cp;
    let player_tg = player_cp;

    let up_to = |anchor: f32, tg: f32| {
        if tg > 1e-10 {
            ((anchor - lose_all) * p) / tg + lose_all
        } else {
            lose_all
        }
    };
    let from = |anchor: f32, tg: f32, range: f32| {
        if range > 1e-10 {
            ((p - tg) * (win_all - anchor)) / range + anchor
        } else {
            win_all
        }
    };
    let mwc_live = match ci.owner {
        CubeOwner::Centered => {
            if p <= opp_tg {
                up_to(opp_cash, opp_tg)
            } else if p < player_tg {
                let range = player_tg - opp_tg;
                if range > 1e-10 {
                    ((p - opp_tg) * (cash - opp_cash)) / range + opp_cash
                } else {
                    opp_cash
                }
            } else {
                from(cash, player_tg, 1.0 - player_tg)
            }
        }
        CubeOwner::Player => {
            if p <= player_tg {
                up_to(cash, player_tg)
            } else {
                from(cash, player_tg, 1.0 - player_tg)
            }
        }
        CubeOwner::Opponent => {
            if p <= opp_tg {
                up_to(opp_cash, opp_tg)
            } else {
                // The compiler folds `1 - (1 - opp_cp)` to `opp_cp`.
                from(opp_cash, opp_tg, opp_cp)
            }
        }
    };
    (mwc_live - mwc_dead).mul_add(cube_x, mwc_dead)
}

/// Janowski match conversion in MWC space.
pub fn cl2cf_match(probs: &Probs, ci: &CubeInfo, cube_x: f32) -> f32 {
    let m = ci.match_info;
    if is_dead_cube_for_eval(ci) {
        return cubeless_mwc(probs, m.away1, m.away2, ci.cube_value, m.is_crawford);
    }
    if let Some(mwc) = post_crawford_auto_double_mwc(probs, ci) {
        return mwc;
    }
    cl2cf_match_live(probs, ci, cube_x)
}

/// Cubeful value in the cube's own unit: equity for money, MWC for a match.
pub fn cl2cf_raw(probs: &Probs, ci: &CubeInfo, cube_x: f32) -> f32 {
    if cube_is_dead(ci) {
        return if ci.is_money() {
            cubeless_equity_raw(probs)
        } else {
            let m = ci.match_info;
            cubeless_mwc(probs, m.away1, m.away2, ci.cube_value, m.is_crawford)
        };
    }
    if ci.is_money() {
        return cl2cf_money(probs, ci.owner, cube_x, ci.jacoby_active());
    }
    cl2cf_match(probs, ci, cube_x)
}

/// Cubeful equity normalised to the current cube.
pub fn cl2cf(probs: &Probs, ci: &CubeInfo, cube_x: f32) -> f32 {
    let raw = cl2cf_raw(probs, ci, cube_x);
    if ci.is_money() {
        return raw;
    }
    let m = ci.match_info;
    mwc2eq(raw, m.away1, m.away2, ci.cube_value, m.is_crawford)
}

/// The three cube equities and the optimal actions, normalised to the
/// current cube.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CubeDecision {
    pub equity_nd: f32,
    /// Double/Take, or Double/Beaver when `is_beaver`.
    pub equity_dt: f32,
    pub equity_dp: f32,
    pub should_double: bool,
    pub should_take: bool,
    pub optimal_equity: f32,
    pub is_beaver: bool,
    pub equity_dt_unbeavered: f32,
}

/// The decision from No Double and Double/Take values in the cube's unit
/// (`dt_raw` at the doubled cube unless `dt_is_basis_scaled`). When
/// `beaver_raw` is `Some` (capped dead-beaver `4*cv` branch), it follows the
/// same convention: per `4*cv` cube unless `dt_is_basis_scaled`.
pub fn decision_from_raw_equities(
    ci: &CubeInfo,
    nd_raw: f32,
    dt_raw: f32,
    dt_is_basis_scaled: bool,
    beaver_raw: Option<f32>,
) -> CubeDecision {
    let mut d = CubeDecision::default();
    let m = ci.match_info;
    let money = ci.is_money();
    if money {
        d.equity_nd = nd_raw;
        let actual_dt = if dt_is_basis_scaled {
            dt_raw
        } else {
            dt_raw + dt_raw
        };
        d.equity_dt_unbeavered = actual_dt;
        d.equity_dp = 1.0;
        if can_beaver_after_double(ci) {
            let beaver_take_eq = match beaver_raw {
                Some(b) => {
                    if dt_is_basis_scaled {
                        b
                    } else {
                        b * 4.0
                    }
                }
                None => actual_dt + actual_dt,
            };
            let beaver_eq = if -2.0 < beaver_take_eq {
                beaver_take_eq
            } else {
                -2.0
            };
            if beaver_eq < actual_dt {
                d.equity_dt = beaver_eq;
                d.is_beaver = true;
            } else {
                d.equity_dt = actual_dt;
                d.is_beaver = false;
            }
        } else {
            d.equity_dt = actual_dt;
            d.is_beaver = false;
        }
    } else {
        let dp = dp_mwc(m.away1, m.away2, ci.cube_value, m.is_crawford);
        let conv = |mwc| mwc2eq(mwc, m.away1, m.away2, ci.cube_value, m.is_crawford);
        d.equity_nd = conv(nd_raw);
        d.equity_dt = conv(dt_raw);
        d.equity_dt_unbeavered = d.equity_dt;
        d.equity_dp = conv(dp);
    }

    if !can_double(ci) {
        d.should_double = false;
        d.should_take = true;
        d.optimal_equity = d.equity_nd;
        return d;
    }
    let min = |a: f32, b: f32| if b < a { b } else { a };
    if money {
        let best = min(d.equity_dt, d.equity_dp);
        d.should_double = best > d.equity_nd;
        d.should_take = d.equity_dt <= d.equity_dp;
        d.optimal_equity = if d.should_double { best } else { d.equity_nd };
    } else {
        let dp = dp_mwc(m.away1, m.away2, ci.cube_value, m.is_crawford);
        let best = min(dt_raw, dp);
        // Prefer doubling on a post-Crawford tie: the leader may also pass.
        let trailer = !m.is_crawford && m.away1 > 1 && m.away2 == 1;
        d.should_take = dt_raw <= dp;
        d.should_double = best > nd_raw || (trailer && nd_raw - best <= f32::EPSILON);
        d.optimal_equity = if d.should_double {
            min(d.equity_dt, d.equity_dp)
        } else {
            d.equity_nd
        };
    }
    d
}

/// 1-ply cube decision from pre-roll probabilities at cube life `cube_x`.
pub fn cube_decision_1ply(probs: &Probs, ci: &CubeInfo, cube_x: f32) -> CubeDecision {
    if cube_is_dead(ci) {
        let m = ci.match_info;
        let (eq, dp) = if ci.is_money() {
            (cubeless_equity_raw(probs), 1.0)
        } else {
            let conv = |mwc| mwc2eq(mwc, m.away1, m.away2, ci.cube_value, m.is_crawford);
            (
                conv(cubeless_mwc(
                    probs,
                    m.away1,
                    m.away2,
                    ci.cube_value,
                    m.is_crawford,
                )),
                conv(dp_mwc(m.away1, m.away2, ci.cube_value, m.is_crawford)),
            )
        };
        return CubeDecision {
            equity_nd: eq,
            equity_dt: eq,
            equity_dp: dp,
            should_double: false,
            should_take: true,
            optimal_equity: eq,
            is_beaver: false,
            equity_dt_unbeavered: eq,
        };
    }
    let nd_raw = cl2cf_raw(probs, ci, cube_x);
    let doubled = |factor: i32| CubeInfo {
        cube_value: factor * ci.cube_value,
        owner: CubeOwner::Opponent,
        ..*ci
    };
    let dt_raw = cl2cf_raw(probs, &doubled(2), cube_x);
    let beaver_raw = beaver_cube_is_dead(ci).then(|| cl2cf_raw(probs, &doubled(4), cube_x));
    decision_from_raw_equities(ci, nd_raw, dt_raw, false, beaver_raw)
}

/// 1-ply cube decision with the cube life resolved for `board`.
pub fn cube_decision_1ply_for_board(
    probs: &Probs,
    ci: &CubeInfo,
    board: &Board,
    is_race: bool,
) -> CubeDecision {
    let (pp, op) = pip_counts(board);
    cube_decision_1ply(probs, ci, resolve_cube_x(ci, is_race, pp, op))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn money_beaver(cube_value: i32, max_cube_value: i32) -> CubeInfo {
        CubeInfo {
            cube_value,
            owner: CubeOwner::Centered,
            beaver: true,
            max_cube_value,
            ..CubeInfo::default()
        }
    }

    #[test]
    fn optimal_beaver_rule_prevents_suboptimal_and_too_good_beavers() {
        let uncapped = money_beaver(1, 0);

        // Normal beaverable take: -1.0 < actual_dt < 0.0 -> 2x equity, is_beaver = true.
        let normal = decision_from_raw_equities(&uncapped, -0.1, -0.3, false, None);
        assert!(normal.is_beaver);
        assert_eq!(normal.equity_dt_unbeavered, -0.6);
        assert_eq!(normal.equity_dt, -1.2);

        // Dropped beaver: -2.0 < actual_dt < -1.0 -> clamped to -2.0, is_beaver = true.
        let dropped = decision_from_raw_equities(&uncapped, -0.5, -0.7, false, None);
        assert!(dropped.is_beaver);
        assert_eq!(dropped.equity_dt_unbeavered, -1.4);
        assert_eq!(dropped.equity_dt, -2.0);

        // Too good to beaver: actual_dt <= -2.0 -> beavering would let doubler drop at -2.0.
        let too_good = decision_from_raw_equities(&uncapped, -1.5, -1.25, false, None);
        assert!(!too_good.is_beaver);
        assert_eq!(too_good.equity_dt_unbeavered, -2.5);
        assert_eq!(too_good.equity_dt, -2.5);
    }

    #[test]
    fn dead_beaver_branch_uses_optimal_rule_and_respects_basis_scaling() {
        let capped = money_beaver(1, 4);
        assert!(beaver_cube_is_dead(&capped));

        // Non-basis-scaled (N-ply / 1-ply): beaver_raw is per 4*cv cube (multiplied by 4).
        // Here 4 * (-0.15) = -0.60 > actual_dt (-0.80), so taking live 2-cube beats dead 4-cube.
        let no_beaver = decision_from_raw_equities(&capped, -0.2, -0.4, false, Some(-0.15));
        assert!(!no_beaver.is_beaver);
        assert_eq!(no_beaver.equity_dt_unbeavered, -0.8);
        assert_eq!(no_beaver.equity_dt, -0.8);

        // Here 4 * (-0.30) = -1.20 < actual_dt (-0.80), so dead 4-cube beaver is strictly better.
        let do_beaver = decision_from_raw_equities(&capped, -0.2, -0.4, false, Some(-0.30));
        assert!(do_beaver.is_beaver);
        assert_eq!(do_beaver.equity_dt_unbeavered, -0.8);
        assert_eq!(do_beaver.equity_dt, -1.2);

        // Basis-scaled (rollout): beaver_raw is ALREADY in current-cube units (not multiplied by 4).
        let rollout_beaver = decision_from_raw_equities(&capped, -0.2, -0.8, true, Some(-1.2));
        assert!(rollout_beaver.is_beaver);
        assert_eq!(rollout_beaver.equity_dt_unbeavered, -0.8);
        assert_eq!(rollout_beaver.equity_dt, -1.2);

        let rollout_no_beaver = decision_from_raw_equities(&capped, -0.2, -0.8, true, Some(-0.6));
        assert!(!rollout_no_beaver.is_beaver);
        assert_eq!(rollout_no_beaver.equity_dt, -0.8);

        // Basis-scaled dead-beaver drop clamps to -2.0.
        let rollout_drop = decision_from_raw_equities(&capped, -0.2, -1.3, true, Some(-2.4));
        assert!(rollout_drop.is_beaver);
        assert_eq!(rollout_drop.equity_dt, -2.0);
    }

    #[test]
    fn cube_info_validation_matches_411_rules() {
        assert!(CubeInfo::default().validate().is_ok());

        // Invalid max_cube_value.
        assert!(
            CubeInfo {
                max_cube_value: -2,
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                max_cube_value: 3,
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                cube_value: 4,
                max_cube_value: 2,
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                cube_value: 4,
                max_cube_value: 4,
                ..CubeInfo::default()
            }
            .validate()
            .is_ok()
        );

        // Invalid Crawford contexts.
        assert!(
            CubeInfo {
                match_info: MatchInfo {
                    away1: 0,
                    away2: 0,
                    is_crawford: true,
                },
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                match_info: MatchInfo {
                    away1: 3,
                    away2: 3,
                    is_crawford: true,
                },
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                cube_value: 2,
                match_info: MatchInfo {
                    away1: 3,
                    away2: 1,
                    is_crawford: true,
                },
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                owner: CubeOwner::Player,
                match_info: MatchInfo {
                    away1: 3,
                    away2: 1,
                    is_crawford: true,
                },
                ..CubeInfo::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            CubeInfo {
                match_info: MatchInfo {
                    away1: 3,
                    away2: 1,
                    is_crawford: true,
                },
                ..CubeInfo::default()
            }
            .validate()
            .is_ok()
        );

        // Non-finite cube-life parameters.
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(
                CubeInfo {
                    contact_x: bad,
                    ..CubeInfo::default()
                }
                .validate()
                .is_err()
            );
            assert!(
                CubeInfo {
                    contact_x_pip_slope: bad,
                    ..CubeInfo::default()
                }
                .validate()
                .is_err()
            );
            assert!(
                CubeInfo {
                    cube_x_override: bad,
                    ..CubeInfo::default()
                }
                .validate()
                .is_err()
            );
        }
    }
}
