//! Prints random bearoff positions (every checker of both sides home or
//! borne off) as oracle commands, `raw <XGID>` and `flip <XGID>`, for
//! checking Bebop with `tools/tachiai-oracle/run.sh`.
//!
//!   cargo run -p neondojo-tachiai --example bearoff_positions -- <count> <seed>
//!
//! Each side keeps 1..=15 checkers on its home board, spread at random, so
//! the set covers gammon chances (15 left) and positions Bebop leaves to
//! the race net (one side off by 11 or more while the other has none off).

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

/// Up to 15 checkers on points 1..=6, gathered on a random number of points.
fn home_board(rng: &mut Rng) -> [i32; 6] {
    let checkers = 1 + rng.below(15);
    let spread = 1 + rng.below(6);
    let mut points = [0; 6];
    for _ in 0..checkers {
        points[rng.below(spread)] += 1;
    }
    // Shuffle which points those are.
    for i in (1..6).rev() {
        points.swap(i, rng.below(i + 1));
    }
    points
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let count: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let seed: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..count {
        let white = home_board(&mut rng);
        let black = home_board(&mut rng);
        // XGID: char p is White's point p; Black's point q is White's 25 - q.
        let mut chars = ['-'; 26];
        for p in 1..=6 {
            if white[p - 1] > 0 {
                chars[p] = (b'A' + white[p - 1] as u8 - 1) as char;
            }
            if black[p - 1] > 0 {
                chars[25 - p] = (b'a' + black[p - 1] as u8 - 1) as char;
            }
        }
        let position: String = chars.iter().collect();
        let turn = if rng.below(2) == 0 { 1 } else { -1 };
        let xgid = format!("XGID={position}:0:0:{turn}:00:0:0:0:0:10");
        println!("raw {xgid}");
        println!("flip {xgid}");
    }
}
