//! Prints pre-roll positions from random self-play as oracle commands
//! (`raw <XGID>`), for building reference fixtures with
//! `tools/tachiai-oracle/run.sh`.
//!
//!   cargo run -p neondojo-tachiai --example random_positions -- <games> <seed>
//!
//! Random play reaches races, crashed boards, backgames and primes far more
//! often than expert play does, which is what a coverage set wants.

use neondojo_rules::backgammon::{checker_paths, initial_board};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// XGID for a money position with a centred cube and no dice. The absolute
/// board's White (positive, moving 24 -> 1, bar at 25) is XG's bottom player.
fn xgid(board: &[i32; 26], player: usize) -> String {
    let position: String = board
        .iter()
        .map(|&n| match n {
            0 => '-',
            n if n > 0 => (b'A' + n as u8 - 1) as char,
            n => (b'a' + (-n) as u8 - 1) as char,
        })
        .collect();
    let turn = if player == 0 { 1 } else { -1 };
    format!("XGID={position}:0:0:{turn}:00:0:0:0:0:10")
}

fn finished(board: &[i32; 26]) -> bool {
    board.iter().all(|&n| n <= 0) || board.iter().all(|&n| n >= 0)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let games: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..games {
        let mut board = initial_board();
        let mut player = rng.below(2);
        while !finished(&board) {
            println!("raw {}", xgid(&board, player));
            let dice = [rng.below(6) as i32 + 1, rng.below(6) as i32 + 1];
            let paths = checker_paths(&board, player as i32, dice).expect("legal dice");
            if !paths.is_empty() {
                board = paths[rng.below(paths.len())].board;
            }
            player = 1 - player;
        }
    }
}
