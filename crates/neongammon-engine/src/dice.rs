// SPDX-License-Identifier: MPL-2.0
// Rust port of NeonGammon 5.0.0's stratified rollout dice
// (`cpp/src/rollout_dice.cpp`: `PerArray::init`, `generate_stratified_dice`)
// with the libc++ `std::mt19937` and `std::uniform_int_distribution` the
// wheel is built against.
// Original work Copyright (C) 2026 Mark Higgins.

//! Quasi-random dice for rollouts, after GNUbg's rotating permutations.
//!
//! The first 128 half-moves of trial `t` compose six levels of per-turn
//! permutations of the 36 ordered rolls, so for `36^n` trials the first `n`
//! rolls are jointly stratified. Later half-moves draw from a per-trial
//! Mersenne Twister.

/// The 32-bit Mersenne Twister (`std::mt19937`).
pub(crate) struct Mt19937 {
    state: [u32; 624],
    index: usize,
}

impl Mt19937 {
    pub(crate) fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            let prev = state[i - 1];
            state[i] = 1_812_433_253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        Self { state, index: 624 }
    }

    /// The reference `init_by_array`, as Python's `random.seed` uses it.
    pub(crate) fn from_key(key: &[u32]) -> Self {
        let mut mt = Self::new(19_650_218);
        let s = &mut mt.state;
        let (mut i, mut j) = (1usize, 0usize);
        for _ in 0..624.max(key.len()) {
            let prev = s[i - 1];
            s[i] = (s[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_664_525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= 624 {
                s[0] = s[623];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
        }
        for _ in 0..623 {
            let prev = s[i - 1];
            s[i] =
                (s[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1_566_083_941)).wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                s[0] = s[623];
                i = 1;
            }
        }
        s[0] = 0x8000_0000;
        mt
    }

    fn twist(&mut self) {
        for i in 0..624 {
            let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
            let mut next = self.state[(i + 397) % 624] ^ (y >> 1);
            if y & 1 != 0 {
                next ^= 0x9908_b0df;
            }
            self.state[i] = next;
        }
        self.index = 0;
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            self.twist();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }

    /// libc++ `uniform_int_distribution<int>(1, 6)`: rejection sampling on
    /// the low three bits.
    fn die(&mut self) -> i32 {
        loop {
            let u = self.next_u32() & 7;
            if u < 6 {
                return u as i32 + 1;
            }
        }
    }
}

/// Half-moves covered by the permutation array.
const STRATIFIED_MOVES: usize = 128;

/// The hierarchical permutation array: six levels by 128 turns of
/// permutations of the 36 ordered rolls (`PerArray`).
struct PerArray {
    perm: Vec<[[u8; 36]; STRATIFIED_MOVES]>,
}

impl PerArray {
    fn new(seed: u32) -> Self {
        let mut rng = Mt19937::new(seed);
        let mut perm = vec![[[0u8; 36]; STRATIFIED_MOVES]; 6];
        for (i, level) in perm.iter_mut().enumerate() {
            // Levels above the turn are never read: the array starts at the diagonal.
            for row in &mut level[i..] {
                for (k, slot) in row.iter_mut().enumerate() {
                    *slot = k as u8;
                }
                for k in 0..35 {
                    let r = (rng.next_u32() % (36 - k as u32)) as usize;
                    row.swap(k, k + r);
                }
            }
        }
        Self { perm }
    }
}

/// The dice of every trial: `max_moves` ordered `(die1, die2)` pairs per trial
/// (`generate_stratified_dice`).
pub fn stratified_dice(n_trials: usize, max_moves: usize, seed: u32) -> Vec<Vec<(i32, i32)>> {
    let pa = PerArray::new(seed);
    (0..n_trials)
        .map(|t| {
            let mut trial_rng = Mt19937::new(
                seed.wrapping_add((t as u32).wrapping_mul(1_000_003))
                    .wrapping_add(7),
            );
            (0..max_moves)
                .map(|m| {
                    if m < STRATIFIED_MOVES {
                        let mut j = 0u32;
                        let mut k = 1u32;
                        for i in 0..=m.min(5) {
                            j = u32::from(pa.perm[i][m][((t as u32 / k + j) % 36) as usize]);
                            k = k.wrapping_mul(36);
                        }
                        ((j / 6) as i32 + 1, (j % 6) as i32 + 1)
                    } else {
                        let a = trial_rng.die();
                        let b = trial_rng.die();
                        (a, b)
                    }
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mersenne_twister_matches_the_standard() {
        // The 10000th output of a default-seeded mt19937 (C++ [rand.predef]).
        let mut rng = Mt19937::new(5489);
        let mut last = 0;
        for _ in 0..10_000 {
            last = rng.next_u32();
        }
        assert_eq!(last, 4_123_659_995);
    }
}
