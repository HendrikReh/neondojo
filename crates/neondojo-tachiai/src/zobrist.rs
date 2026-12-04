//! `bgblitz.Board.hashCode()`, which TachiAI uses to skip plays that lead to
//! a position already seen for the same roll. BGBlitz builds its table at
//! class load from `fbut.math.e(2147483647, -82692869)`, a
//! `java.util.Random` seeded with -82692869 drawing `nextInt(2147483647)`,
//! so the table is computed here rather than stored.

use std::sync::OnceLock;

use crate::board::Board;

/// `java.util.Random`: the 48-bit linear congruential generator.
struct JavaRandom(u64);

impl JavaRandom {
    const MULTIPLIER: u64 = 0x5_DEEC_E66D;
    const MASK: u64 = (1 << 48) - 1;

    fn new(seed: i64) -> Self {
        Self((seed as u64 ^ Self::MULTIPLIER) & Self::MASK)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.0 = (self.0.wrapping_mul(Self::MULTIPLIER).wrapping_add(0xB)) & Self::MASK;
        (self.0 >> (48 - bits)) as i32
    }

    /// `nextInt(bound)` for a bound that is not a power of two.
    fn next_int(&mut self, bound: i32) -> i32 {
        let m = bound - 1;
        let mut u = self.next(31);
        loop {
            let r = u % bound;
            if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                return r;
            }
            u = self.next(31);
        }
    }
}

/// `Board.b`: 32 values for each of the 28 cells, indexed by count + 15.
fn table() -> &'static [i32; 896] {
    static TABLE: OnceLock<[i32; 896]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut random = JavaRandom::new(-82_692_869);
        std::array::from_fn(|_| random.next_int(i32::MAX))
    })
}

/// `Board.hashCode()` without its `^ cube ^ cubeOwner` terms, which are the
/// same for every play of a roll.
pub(crate) fn hash(board: &Board) -> i32 {
    let table = table();
    board
        .cells()
        .iter()
        .enumerate()
        .fold(0, |h, (i, &v)| h ^ table[(i << 5) + (v + 15) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_random_matches_the_jdk() {
        // new java.util.Random(42).nextInt(100), five times, on JDK 21.
        let mut random = JavaRandom::new(42);
        let draws: Vec<i32> = (0..5).map(|_| random.next_int(100)).collect();
        assert_eq!(draws, [30, 63, 48, 84, 70]);
    }

    #[test]
    fn table_starts_like_bgblitz() {
        // The first entries of BGBlitz's Board.b.
        assert_eq!(table()[..4], [1829612157, 165365526, 890020168, 1277704911]);
    }
}
