//! Offline paired money games. Exercise the versioned app adapter for every offer
//! and reply. Use the same stream of dice in both seats and in both policies.
mod opponent;
mod timing;

use super::*;
use neongammon_engine::board::{check_game_over, flip};
use opponent::{Opponent, Pair, Turn};
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::Deserialize;
use serde_json::json;

fn player(model: &str, depth: i32) -> Result<Runtime> {
    let mut profile = NeonGammonSnapshot::native(depth, 2);
    if model != "stage11r" {
        let version = STAGE12_MODELS
            .iter()
            .find(|m| m.name == model)
            .context("Unknown model")?;
        profile.package_version = version.version.into();
        profile.artifact_fingerprint = version.fingerprint().into();
    }
    Ok(Runtime::initialize(&profile)?.0)
}

fn request(board: Board, cube: CubeContext, reply: bool) -> CubeRequest {
    // All boards are already normalized to the doubler, including for take/pass.
    CubeRequest {
        board,
        scope: CubeScope::Decision,
        context: context::Context {
            cube_value: cube.cube_value,
            cube_owner: cube.owner,
            away1: 0,
            away2: 0,
            is_crawford: false,
            jacoby: true,
            player: 0,
            dice: [0; 2],
            pending_double: reply,
            beaver: false,
            max_cube_value: 0,
        },
    }
}

fn offer(
    bot: &Runtime,
    board: Board,
    cube: CubeContext,
    reply: bool,
) -> Result<NeonGammonCubeDecision> {
    let Response::CubeDecision(d) = bot.cube(&request(board, cube, reply))? else {
        bail!("Missing cube decision")
    };
    ensure!(!reply || d.jacoby_cash.is_none(), "Corrected a reply");
    Ok(d)
}

fn dice(seed: u64) -> impl Iterator<Item = [i32; 2]> {
    let mut rng = StdRng::seed_from_u64(seed);
    (0..512).map(move |turn| {
        loop {
            let x: i32 = rng.random_range(1..=6);
            let y: i32 = rng.random_range(1..=6);
            if turn != 0 || x != y {
                break [x.max(y), x.min(y)];
            }
        }
    })
}

fn payoff(cube: i32, result: i32) -> i32 {
    if cube == 1 {
        result.signum()
    } else {
        cube * result
    }
}

#[derive(Debug, PartialEq, serde::Serialize)]
struct Game {
    points: i32,
    turns: usize,
    cube: i32,
    dropped: bool,
    correction: Option<(usize, Board, bool)>,
    sample: Option<(usize, Board)>,
    #[serde(skip)]
    first_take: Option<usize>,
    trace: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    roots: Vec<Board>,
}

fn checker(bot: &Runtime, board: Board, cube: CubeContext, dice: [i32; 2]) -> Result<Board> {
    let moves = bot.checker_moves(&CheckerInput {
        board,
        dice,
        cube,
        forced: None,
        all_legal: false,
        top_two: false,
    })?;
    Ok(moves
        .first()
        .context("Missing play, including forced pass")?
        .board)
}

fn game(
    bot: &Runtime,
    other: &mut Pair<'_>,
    seed: u64,
    tested: usize,
    history: bool,
) -> Result<Game> {
    play_from(
        bot,
        other,
        seed,
        tested,
        STARTING_BOARD,
        dice(seed),
        history,
    )
}

// Turn zero has no offer. It is either the opening roll or a forced wait
// before the first roll of a continuation.
fn play_from(
    bot: &Runtime,
    other: &mut Pair<'_>,
    seed: u64,
    tested: usize,
    mut board: Board,
    rolls: impl Iterator<Item = [i32; 2]>,
    history: bool,
) -> Result<Game> {
    use sha2::{Digest, Sha256};
    let mut trace = Sha256::new();
    let mut roots = Vec::new();
    let mut first_take = None;
    let mut cube = CubeContext {
        beaver: false,
        ..Default::default()
    };
    let mut correction = None;
    // Reservoir sample on a separate stream, before consulting either policy.
    let mut rng = StdRng::seed_from_u64(seed ^ 0x7d14_ce92_831f_240a);
    let mut sample = None;
    let mut eligible = 0u32;
    let routes = neongammon_engine::routing::RoutingManifest::stage11_phased();
    for (turn, [a, b]) in rolls.take(512).enumerate() {
        // The exclusion audit needs every pre-roll root, including a final
        // double/pass. Keep the actual mover orientation until move generation.
        if history {
            roots.push(board);
        }
        let side = turn % 2;
        let sign = if side == 0 { 1 } else { -1 };
        if turn > 0 && cube.owner != CubeOwner::Opponent {
            if side == tested
                && cube.owner == CubeOwner::Centered
                && (1..=16).contains(&routes.select(&board))
            {
                eligible += 1;
                if rng.random_ratio(1, eligible) {
                    sample = Some((turn, board));
                }
            }
            let state = Turn { board, cube, side };
            let decision = (side == tested)
                .then(|| offer(bot, board, cube, false))
                .transpose()?;
            let double = match &decision {
                Some(d) => d.should_double(),
                None => other.decide(state, false)?,
            };
            if double {
                let take = if side == tested {
                    other.decide(state, true)?
                } else {
                    let response = offer(bot, board, cube, true)?;
                    response.take <= response.pass
                };
                if let Some(d) = decision.filter(|d| d.jacoby_cash.is_some()) {
                    ensure!(
                        correction.is_none()
                            && cube.cube_value == 1
                            && d.take > d.pass
                            && d.no_double == d.pass,
                        "Unexpected correction"
                    );
                    correction = Some((turn, board, take));
                }
                trace.update([if take { 2 } else { 1 }]);
                if !take {
                    return Ok(Game {
                        roots,
                        points: sign * cube.cube_value,
                        turns: turn,
                        cube: cube.cube_value,
                        dropped: true,
                        correction,
                        sample,
                        first_take,
                        trace: format!("{:x}", trace.finalize()),
                    });
                }
                first_take.get_or_insert(turn);
                cube.cube_value = cube.cube_value.checked_mul(2).context("Cube overflow")?;
                cube.owner = CubeOwner::Opponent;
            }
        }
        let after = if side == tested {
            checker(bot, board, cube, [a, b])?
        } else {
            other.play(Turn { board, cube, side }, [a, b])?
        };
        ensure!(
            possible_boards(&board, a, b)?.contains(&after),
            "Illegal move"
        );
        trace.update([0, a as u8, b as u8]);
        trace.update(after.map(|p| p as i8 as u8));
        let result = check_game_over(&after) as i32;
        if result != 0 {
            ensure!(result > 0, "Invalid terminal board");
            return Ok(Game {
                roots,
                points: sign * payoff(cube.cube_value, result),
                turns: turn + 1,
                cube: cube.cube_value,
                dropped: false,
                correction,
                sample,
                first_take,
                trace: format!("{:x}", trace.finalize()),
            });
        }
        board = flip(&after);
        cube.owner = cube.owner.flip();
    }
    bail!("Game exceeded 512 turns")
}

fn strength(
    opponent: &str,
    depth: i32,
    tested_depth: i32,
    seeds: Vec<u64>,
    history: bool,
) -> Result<()> {
    let old = player("stage12", tested_depth)?;
    let new = player("stage12-cash", tested_depth)?;
    let other = Opponent::new(opponent, depth)?;
    for seed in seeds {
        for seat in 0..=1 {
            let mut pair = Pair::new(&other);
            let baseline = game(&old, &mut pair, seed, seat, history)?;
            let candidate = game(&new, &mut pair, seed, seat, history)?;
            if seed.is_multiple_of(128) {
                let replay = game(&new, &mut Pair::new(&other), seed, seat, history)?;
                ensure!(candidate == replay, "Opponent replay drift");
            }
            ensure!(baseline.correction.is_none(), "Control received correction");
            if let Some((turn, _, _)) = candidate.correction {
                ensure!(
                    turn % 2 == seat && baseline.turns > turn,
                    "Wrong correction seat or turn"
                );
            } else {
                ensure!(baseline == candidate, "Divergence without correction");
            }
            println!(
                "{}",
                json!({"seed":seed,"seat":seat,"old":baseline,"new":candidate})
            );
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum Job {
    Overlap {
        roots: Vec<Board>,
        previous: Vec<Board>,
    },
    Timing {
        board: Board,
        seed: u64,
    },
    Games {
        opponent: String,
        depth: i32,
        tested_depth: i32,
        seeds: Vec<u64>,
        #[serde(default)]
        history: bool,
    },
    Search {
        depth: i32,
        roots: Vec<Board>,
    },
}

#[test]
#[ignore = "requires pinned assets and a frozen paired-game or depth job on stdin"]
fn cash_strength() -> Result<()> {
    match serde_json::from_reader(std::io::stdin().lock())? {
        Job::Overlap { roots, previous } => {
            println!(
                "{}",
                json!({"blocked": timing::overlap(&roots, &previous)?})
            );
            Ok(())
        }
        Job::Timing { board, seed } => timing::compare(board, seed),
        Job::Games {
            opponent,
            depth,
            tested_depth,
            seeds,
            history,
        } => strength(&opponent, depth, tested_depth, seeds, history),
        Job::Search { depth, roots } => {
            ensure!((1..=4).contains(&depth), "Unsupported depth");
            let old = player("stage12", depth)?;
            let new = player("stage12-cash", depth)?;
            let cube = CubeContext {
                beaver: false,
                ..Default::default()
            };
            for board in roots {
                let a = offer(&old, board, cube, false)?;
                let b = offer(&new, board, cube, false)?;
                let mut req = request(board, cube, false);
                req.scope = CubeScope::Evaluation;
                let Response::CubeEvaluation(e) = new.cube(&req)? else {
                    bail!("Missing analysis")
                };
                ensure!(
                    (
                        e.no_double,
                        e.take,
                        e.pass,
                        e.should_double(),
                        e.jacoby_cash
                    ) == (
                        b.no_double,
                        b.take,
                        b.pass,
                        b.should_double(),
                        b.jacoby_cash
                    ),
                    "Bot and analysis differ"
                );
                ensure!(
                    a.jacoby_cash.is_none() && a.take == b.take && a.pass == b.pass,
                    "Response drift"
                );
                if depth > 1 || b.jacoby_cash.is_none() {
                    ensure!(
                        b.jacoby_cash.is_none()
                            && a.no_double == b.no_double
                            && a.should_double() == b.should_double(),
                        "Profile drift"
                    );
                } else {
                    ensure!(
                        !a.should_double() && b.should_double(),
                        "Bad 1-ply correction"
                    );
                }
                println!(
                    "{}",
                    json!({"board":board,"depth":depth,"double":b.should_double(),"old":a.should_double(),"take":b.take<=b.pass,"values":[b.no_double,b.take,b.pass]})
                );
            }
            Ok(())
        }
    }
}

#[test]
fn money_payoffs_and_opening_dice() {
    for n in 1..=3 {
        assert_eq!(payoff(1, n), 1);
        assert_eq!(payoff(1, -n), -1);
        assert_eq!(payoff(4, n), 4 * n);
    }
    for seed in 0..100 {
        let [a, b] = dice(seed).next().unwrap();
        assert!(a > b && a <= 6 && b >= 1);
    }
}
