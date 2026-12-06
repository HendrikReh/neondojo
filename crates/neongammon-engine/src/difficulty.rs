// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's opponent presets
// (`python/neongammon/difficulty.py`: `DifficultyPolicy`) with CPython 3.12's
// `random.Random` (`_randommodule.c`: `random_seed`, `genrand_res53`;
// `random.py`: `Random.choices`), so a seed gives the wheel's choices.
// Original work Copyright (C) 2026 Mark Higgins.

//! Seeded opponents with bounded deviations from the engine's best play.
//!
//! Beginner, Casual and Intermediate pick among the plays within a loss
//! limit of the best 1-ply play, weighted by `exp(-loss / temperature)`, and
//! make the opposite double or take decision with a probability that falls
//! with the equity gap. Full Strength plays the engine's choices. The
//! random stream is the policy's own, independent of the game's dice.

use std::str::FromStr;

use crate::EngineError;
use crate::analysis::{CubeContext, Engine};
use crate::board::Board;
use crate::cube::{CubeDecision, can_double};
use crate::dice::Mt19937;
use crate::moves::possible_boards;

/// Python's `random.Random`: the Mersenne Twister seeded from all bits of
/// an integer.
pub struct PythonRandom {
    mt: Mt19937,
}

impl PythonRandom {
    pub fn new(seed: u64) -> Self {
        let key: Vec<u32> = if seed >> 32 == 0 {
            vec![seed as u32]
        } else {
            vec![seed as u32, (seed >> 32) as u32]
        };
        Self {
            mt: Mt19937::from_key(&key),
        }
    }

    /// `random()`: a double in `[0, 1)` from two 32-bit outputs.
    pub fn random(&mut self) -> f64 {
        let a = self.mt.next_u32() >> 5;
        let b = self.mt.next_u32() >> 6;
        (f64::from(a) * 67_108_864.0 + f64::from(b)) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// `choices(range(len(weights)), weights=weights)[0]`: one index drawn
    /// in proportion to the weights; `None` unless their total is positive
    /// and finite.
    pub fn choice(&mut self, weights: &[f64]) -> Option<usize> {
        let cumulative: Vec<f64> = weights
            .iter()
            .scan(None, |acc: &mut Option<f64>, &w| {
                let next = acc.map_or(w, |a| a + w);
                *acc = Some(next);
                Some(next)
            })
            .collect();
        let total = *cumulative.last()? + 0.0;
        if total <= 0.0 || !total.is_finite() {
            return None;
        }
        let x = self.random() * total;
        // bisect_right(cumulative, x, 0, n - 1)
        let (mut lo, mut hi) = (0, cumulative.len() - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if x < cumulative[mid] {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        Some(lo)
    }
}

/// Opponent presets in order of increasing strength.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Difficulty {
    Beginner,
    Casual,
    Intermediate,
    FullStrength,
}

impl Difficulty {
    /// The preset's name as NeonGammon spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Beginner => "beginner",
            Self::Casual => "casual",
            Self::Intermediate => "intermediate",
            Self::FullStrength => "full_strength",
        }
    }

    fn profile(self) -> Option<Profile> {
        match self {
            Self::Beginner => Some(Profile {
                checker_limit: 0.160,
                checker_temperature: 0.500,
                cube_limit: 0.060,
                cube_temperature: 0.025,
            }),
            Self::Casual => Some(Profile {
                checker_limit: 0.120,
                checker_temperature: 0.500,
                cube_limit: 0.040,
                cube_temperature: 0.016,
            }),
            Self::Intermediate => Some(Profile {
                checker_limit: 0.080,
                checker_temperature: 0.072,
                cube_limit: 0.025,
                cube_temperature: 0.009,
            }),
            Self::FullStrength => None,
        }
    }
}

impl FromStr for Difficulty {
    type Err = EngineError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        [
            Self::Beginner,
            Self::Casual,
            Self::Intermediate,
            Self::FullStrength,
        ]
        .into_iter()
        .find(|d| d.name() == s)
        .ok_or_else(|| EngineError::InvalidDifficulty(s.to_owned()))
    }
}

/// Loss limits and temperatures of a preset (`_Profile`).
#[derive(Clone, Copy)]
struct Profile {
    checker_limit: f64,
    checker_temperature: f64,
    cube_limit: f64,
    cube_temperature: f64,
}

/// Weights for a best-first list of non-negative equity losses
/// (`_choice_weights`).
fn choice_weights(losses: &[f64], limit: f64, temperature: f64) -> Vec<f64> {
    if temperature == 0.0 {
        let mut w = vec![0.0; losses.len()];
        if let Some(first) = w.first_mut() {
            *first = 1.0;
        }
        return w;
    }
    losses
        .iter()
        .map(|&loss| {
            if loss <= limit {
                (-loss / temperature).exp()
            } else {
                0.0
            }
        })
        .collect()
}

/// Probability of the wrong choice for an equity gap
/// (`_cube_error_probability`).
fn cube_error_probability(gap: f64, profile: &Profile) -> f64 {
    let w = choice_weights(&[0.0, gap], profile.cube_limit, profile.cube_temperature);
    w[1] / (w[0] + w[1])
}

/// One seeded opponent (`DifficultyPolicy`). Use a fresh policy with its own
/// seed for each player and match, or reseed it per decision.
pub struct DifficultyPolicy {
    difficulty: Difficulty,
    checker_plies: u8,
    cube_plies: u8,
    rng: PythonRandom,
}

impl DifficultyPolicy {
    /// The preset with NeonGammon's default depths: 1-ply checker play and
    /// cube decisions for the presets, 3-ply checker play and 2-ply cube
    /// decisions at Full Strength.
    pub fn new(difficulty: Difficulty, seed: u64) -> Self {
        let (checker_plies, cube_plies) = match difficulty {
            Difficulty::FullStrength => (3, 2),
            _ => (1, 1),
        };
        Self {
            difficulty,
            checker_plies,
            cube_plies,
            rng: PythonRandom::new(seed),
        }
    }

    /// The preset with the given search depths (1–4), as a caller injects
    /// its own analyzers.
    pub fn with_plies(
        difficulty: Difficulty,
        seed: u64,
        checker_plies: u8,
        cube_plies: u8,
    ) -> Result<Self, EngineError> {
        for plies in [checker_plies, cube_plies] {
            if !(1..=crate::nply::MAX_PLIES).contains(&plies) {
                return Err(EngineError::InvalidDepth(plies));
            }
        }
        Ok(Self {
            checker_plies,
            cube_plies,
            ..Self::new(difficulty, seed)
        })
    }

    pub fn difficulty(&self) -> Difficulty {
        self.difficulty
    }

    /// Restart the random stream.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = PythonRandom::new(seed);
    }

    /// The post-move board the opponent plays, mover's perspective
    /// (`select_checker_move`). A forced play draws nothing from the stream.
    pub fn select_checker_move(
        &mut self,
        engine: &Engine,
        board: &Board,
        die1: i32,
        die2: i32,
        cube: &CubeContext,
    ) -> Result<Board, EngineError> {
        let legal = possible_boards(board, die1, die2)?;
        if legal.len() <= 1 {
            return Ok(legal.first().copied().unwrap_or(*board));
        }
        let moves = engine.checker_play(board, die1, die2, cube, self.checker_plies, &[])?;
        let Some(profile) = self.difficulty.profile() else {
            return Ok(moves[0].board);
        };
        let best = moves[0].cubeful_equity;
        let losses: Vec<f64> = moves.iter().map(|m| best - m.cubeful_equity).collect();
        let weights = choice_weights(&losses, profile.checker_limit, profile.checker_temperature);
        let pick = self.rng.choice(&weights).ok_or_else(|| {
            EngineError::InvalidBoard("no play has a finite positive weight".into())
        })?;
        Ok(moves[pick].board)
    }

    /// The opponent's cube decision with the engine's equities
    /// (`cube_decision`). The equities and the board are the doubler's;
    /// a responder reads `should_take`. The presets flip the double and the
    /// take decision independently, more often the closer they are; a
    /// beaver or a position where the cube cannot be turned is left as the
    /// engine decides it.
    pub fn cube_decision(
        &mut self,
        engine: &Engine,
        board: &Board,
        cube: &CubeContext,
    ) -> Result<CubeDecision, EngineError> {
        let mut decision = engine.cube_action(board, cube, self.cube_plies)?.decision;
        let Some(profile) = self.difficulty.profile() else {
            return Ok(decision);
        };
        if decision.is_beaver || !can_double(&cube.cube_info(1)) {
            return Ok(decision);
        }
        let nd = f64::from(decision.equity_nd);
        let dt = f64::from(decision.equity_dt);
        let dp = f64::from(decision.equity_dp);
        let double_gap = (nd - if dp < dt { dp } else { dt }).abs();
        let take_gap = (dt - dp).abs();
        let flip_double = self.rng.random() < cube_error_probability(double_gap, &profile);
        let flip_take = self.rng.random() < cube_error_probability(take_gap, &profile);
        decision.should_double ^= flip_double;
        decision.should_take ^= flip_take;
        Ok(decision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_follow_the_profile() {
        let w = choice_weights(&[0.0, 0.05, 0.2], 0.16, 0.5);
        assert_eq!(w[0], 1.0);
        assert!((w[1] - (-0.1f64).exp()).abs() < 1e-15);
        assert_eq!(w[2], 0.0);
        assert_eq!(choice_weights(&[0.0, 0.0], 1.0, 0.0), vec![1.0, 0.0]);
    }

    #[test]
    fn names_round_trip() {
        for d in [
            Difficulty::Beginner,
            Difficulty::Casual,
            Difficulty::Intermediate,
            Difficulty::FullStrength,
        ] {
            assert_eq!(d.name().parse::<Difficulty>().unwrap(), d);
        }
        assert!("expert".parse::<Difficulty>().is_err());
    }
}
