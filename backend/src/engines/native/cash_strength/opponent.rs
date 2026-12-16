//! The fixed opponent in a pair of money games. The board and cube are
//! relative to the roller, even when the opponent answers a double.
use super::*;
use crate::engines::tachiai::{TachiEngine, bgblitz_home};
use neondojo_tachiai::{self as tachi, CubeResponse, CubeState, Evaluator, Scoring, Side};

pub(super) enum Opponent {
    Neon(Box<Runtime>),
    Tachi(Box<Evaluator>, u32),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Turn {
    pub board: Board,
    pub cube: CubeContext,
    pub side: usize,
}

impl Turn {
    fn absolute(self) -> Result<(tachi::Board, Side)> {
        let (mut points, roller) = if self.side == 0 {
            (self.board, Side::White)
        } else {
            (flip(&self.board), Side::Black)
        };
        // Black's bar is negative in the absolute convention.
        points[0] = -points[0];
        Ok((tachi::Board::from_absolute(&points)?, roller))
    }

    fn scoring(self, roller: Side) -> Scoring {
        let owner = match self.cube.owner {
            CubeOwner::Centered => None,
            CubeOwner::Player => Some(roller),
            CubeOwner::Opponent => Some(roller.opponent()),
        };
        Scoring::Money {
            cube: CubeState {
                value: self.cube.cube_value,
                owner,
            },
            jacoby: true,
        }
    }
}

fn relative(board: tachi::Board, roller: Side) -> Board {
    let mut points = board.to_absolute();
    points[0] = -points[0];
    if roller == Side::White {
        points
    } else {
        flip(&points)
    }
}

impl Opponent {
    pub(super) fn new(model: &str, depth: i32) -> Result<Self> {
        ensure!((1..=4).contains(&depth), "Unsupported opponent depth");
        match model {
            "stage11r" | "stage12" => Ok(Self::Neon(Box::new(player(model, depth)?))),
            "tachiai" => {
                let depth = TachiEngine::check_play_depth(depth)?;
                let mut bot = Evaluator::load(&bgblitz_home(), tachi::DEFAULT_WEIGHT_SET)
                    .map_err(|error| anyhow::anyhow!("Loading TachiAI: {error}"))?;
                bot.set_threads(1);
                Ok(Self::Tachi(Box::new(bot), depth))
            }
            _ => bail!("Unknown strength opponent"),
        }
    }
}

// Only reuse deterministic opponent decisions within one seed and seat.
// The tested bot still plays every turn on both passes.
pub(super) struct Pair<'a> {
    bot: &'a Opponent,
    cubes: Vec<(Turn, bool, bool)>,
    plays: Vec<(Turn, [i32; 2], Board)>,
}

impl<'a> Pair<'a> {
    pub(super) fn new(bot: &'a Opponent) -> Self {
        Self {
            bot,
            cubes: Vec::new(),
            plays: Vec::new(),
        }
    }

    pub(super) fn decide(&mut self, turn: Turn, reply: bool) -> Result<bool> {
        if let Some((_, _, yes)) = self
            .cubes
            .iter()
            .find(|(t, r, _)| *t == turn && *r == reply)
        {
            return Ok(*yes);
        }
        let yes = match self.bot {
            Opponent::Neon(bot) => {
                let d = offer(bot, turn.board, turn.cube, reply)?;
                if reply {
                    d.take <= d.pass
                } else {
                    d.should_double()
                }
            }
            Opponent::Tachi(bot, depth) => {
                let (board, roller) = turn.absolute()?;
                let d = bot.analyze_cube(&board, roller, *depth, &turn.scoring(roller))?;
                ensure!(
                    [d.no_double, d.double_take, d.double_pass]
                        .into_iter()
                        .all(|v| v.is_some_and(f64::is_finite)),
                    "Missing TachiAI cube line"
                );
                if reply {
                    d.decision.response == CubeResponse::Take
                } else {
                    d.decision.is_double()
                }
            }
        };
        self.cubes.push((turn, reply, yes));
        Ok(yes)
    }

    pub(super) fn play(&mut self, turn: Turn, dice: [i32; 2]) -> Result<Board> {
        if let Some((_, _, after)) = self.plays.iter().find(|(t, d, _)| *t == turn && *d == dice) {
            return Ok(*after);
        }
        let after = match self.bot {
            Opponent::Neon(bot) => checker(bot, turn.board, turn.cube, dice)?,
            Opponent::Tachi(bot, depth) => {
                let (board, roller) = turn.absolute()?;
                // Match TachiEngine::choose_checker for money play. The game loop
                // independently verifies legality, including a forced pass.
                let plays =
                    bot.choose_move(&board, roller, roller, (dice[0], dice[1]), *depth, 1, None);
                plays
                    .first()
                    .map_or(turn.board, |p| relative(p.position, roller))
            }
        };
        self.plays.push((turn, dice, after));
        Ok(after)
    }
}

#[test]
fn absolute_bars_and_cube_follow_the_roller() -> Result<()> {
    let mut board = STARTING_BOARD;
    board[1] += 1;
    board[0] = 1;
    board[24] -= 2;
    board[25] = 2;
    for (side, expected, bar) in [(0, Side::White, -1), (1, Side::Black, -2)] {
        let mut turn = Turn {
            board,
            cube: CubeContext::default(),
            side,
        };
        let (abs, roller) = turn.absolute()?;
        assert_eq!(roller, expected);
        assert_eq!(abs.to_absolute()[0], bar);
        assert_eq!(relative(abs, roller), board);
        for (owner, absolute) in [
            (CubeOwner::Centered, None),
            (CubeOwner::Player, Some(expected)),
            (CubeOwner::Opponent, Some(expected.opponent())),
        ] {
            turn.cube.owner = owner;
            turn.cube.cube_value = if absolute.is_none() { 1 } else { 4 };
            let Scoring::Money { cube, jacoby } = turn.scoring(roller) else {
                bail!("Expected money scoring")
            };
            assert!(jacoby);
            assert_eq!(cube.owner, absolute);
            assert_eq!(cube.value, turn.cube.cube_value);
        }
    }
    Ok(())
}
