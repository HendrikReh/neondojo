// SPDX-License-Identifier: MPL-2.0
// Match score, doubling cube state, and cube decisions for NeonGammon 6.0.0.
// Original work Copyright (C) 2026 Mark Higgins.

//! Match score, doubling cube state, and cube decisions.

use crate::EngineError;

/// Largest external cube value NeonGammon accepts (`MAX_CUBE_VALUE`).
pub const MAX_CUBE_VALUE: i32 = 32768;

/// Who owns the doubling cube (`CubeOwner`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CubeOwner {
    #[default]
    Centered,
    Player,
    Opponent,
}

impl CubeOwner {
    pub fn flip(self) -> Self {
        match self {
            Self::Centered => Self::Centered,
            Self::Player => Self::Opponent,
            Self::Opponent => Self::Player,
        }
    }

    pub(crate) fn to_c(self) -> i32 {
        match self {
            Self::Centered => 0,
            Self::Player => 1,
            Self::Opponent => 2,
        }
    }
}

/// Match score from the player on roll's perspective (`MatchInfo`).
///
/// `(0, 0)` is a money game. Positive pairs `(away1, away2)` represent match
/// play; NeonGammon 6.0.0 supports arbitrary positive away scores via its
/// analytic `>25-away` match-equity tail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MatchInfo {
    pub away1: i32,
    pub away2: i32,
    pub is_crawford: bool,
}

impl MatchInfo {
    pub fn money() -> Self {
        Self::default()
    }

    /// Validate a money (`0, 0`) or match (`>= 1, >= 1`) score.
    pub fn new(away1: i32, away2: i32, is_crawford: bool) -> Result<Self, EngineError> {
        if away1 == 0 && away2 == 0 {
            if is_crawford {
                return Err(EngineError::InvalidMatch(
                    "Crawford cannot be set in a money game".into(),
                ));
            }
            return Ok(Self::default());
        }
        if away1 < 1 || away2 < 1 {
            return Err(EngineError::InvalidMatch(format!(
                "away scores must both be 0 (money) or both >= 1, got ({away1}, {away2})"
            )));
        }
        if is_crawford && away1 != 1 && away2 != 1 {
            return Err(EngineError::InvalidMatch(format!(
                "Crawford requires one player to be 1-away, got ({away1}, {away2})"
            )));
        }
        Ok(Self {
            away1,
            away2,
            is_crawford,
        })
    }

    pub fn is_money(self) -> bool {
        self.away1 == 0 && self.away2 == 0
    }

    pub fn flip(self) -> Self {
        Self {
            away1: self.away2,
            away2: self.away1,
            is_crawford: self.is_crawford,
        }
    }
}

/// Cube and match rules for one evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CubeContext {
    pub cube_value: i32,
    pub owner: CubeOwner,
    pub match_info: MatchInfo,
    pub jacoby: bool,
    pub beaver: bool,
    /// `0` = uncapped, `1` = cubeless (dead cube), power of two `>= cube_value` otherwise.
    pub max_cube_value: i32,
    /// Unlimited gammonless mode (Stage 13 money play only).
    pub gammonless: bool,
}

impl Default for CubeContext {
    fn default() -> Self {
        Self {
            cube_value: 1,
            owner: CubeOwner::Centered,
            match_info: MatchInfo::money(),
            jacoby: true,
            beaver: true,
            max_cube_value: 0,
            gammonless: false,
        }
    }
}

impl CubeContext {
    /// Validate cube value, ownership, cap, and match context.
    pub fn validate(&self) -> Result<(), EngineError> {
        if self.cube_value < 1
            || self.cube_value > MAX_CUBE_VALUE
            || (self.cube_value & (self.cube_value - 1)) != 0
        {
            return Err(EngineError::InvalidCube(format!(
                "cube_value must be a power of 2 in [1, {MAX_CUBE_VALUE}], got {}",
                self.cube_value
            )));
        }
        if self.max_cube_value < 0
            || (self.max_cube_value > 0 && (self.max_cube_value & (self.max_cube_value - 1)) != 0)
        {
            return Err(EngineError::InvalidCube(format!(
                "max_cube_value must be 0 or a power of 2, got {}",
                self.max_cube_value
            )));
        }
        if self.max_cube_value > 0 && self.cube_value > self.max_cube_value {
            return Err(EngineError::InvalidCube(format!(
                "cube_value {} exceeds max_cube_value {}",
                self.cube_value, self.max_cube_value
            )));
        }
        MatchInfo::new(
            self.match_info.away1,
            self.match_info.away2,
            self.match_info.is_crawford,
        )?;
        if self.match_info.is_crawford
            && (self.cube_value != 1 || self.owner != CubeOwner::Centered)
        {
            return Err(EngineError::InvalidCube(
                "Crawford game requires a centered 1-cube".into(),
            ));
        }
        Ok(())
    }

    pub fn flip(self) -> Self {
        Self {
            owner: self.owner.flip(),
            match_info: self.match_info.flip(),
            ..self
        }
    }

    /// Whether the player on roll can legally double (`can_double`).
    pub fn can_double(&self) -> bool {
        if self.cube_value < 1 || self.cube_value > (1 << 27) {
            return false;
        }
        if self.max_cube_value > 0 && self.cube_value > self.max_cube_value / 2 {
            return false;
        }
        if !self.match_info.is_money() {
            if self.match_info.is_crawford {
                return false;
            }
            if self.owner == CubeOwner::Opponent {
                return false;
            }
            if self.match_info.away1 <= self.cube_value {
                return false;
            }
            return true;
        }
        self.owner == CubeOwner::Centered || self.owner == CubeOwner::Player
    }
}

/// Equities and recommendation of a cube decision (`DirectCubeDecision`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CubeDecision {
    pub equity_nd: f32,
    pub equity_dt: f32,
    pub equity_dt_unbeavered: f32,
    pub equity_dp: f32,
    pub should_double: bool,
    pub should_take: bool,
    pub is_beaver: bool,
    pub optimal_equity: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_info_accepts_long_matches_above_25_away() {
        assert!(MatchInfo::new(0, 0, false).is_ok());
        assert!(MatchInfo::new(26, 26, false).is_ok());
        assert!(MatchInfo::new(31, 1, true).is_ok());
        assert!(MatchInfo::new(31, 2, true).is_err());
        assert!(MatchInfo::new(0, 5, false).is_err());
        assert!(MatchInfo::new(0, 0, true).is_err());
    }

    #[test]
    fn can_double_respects_ownership_crawford_and_cap() {
        let mut ctx = CubeContext::default();
        assert!(ctx.can_double());
        ctx.owner = CubeOwner::Opponent;
        assert!(!ctx.can_double());
        ctx.owner = CubeOwner::Centered;
        ctx.max_cube_value = 1;
        assert!(!ctx.can_double());
        ctx.max_cube_value = 0;
        ctx.match_info = MatchInfo::new(1, 5, false).unwrap();
        assert!(!ctx.can_double());
        ctx.match_info = MatchInfo::new(5, 1, true).unwrap();
        assert!(!ctx.can_double());
        ctx.match_info = MatchInfo::new(5, 1, false).unwrap();
        assert!(ctx.can_double());
    }
}
