//! Rules and engine access shared by interactive exercises.
use crate::{
    backgammon::{
        apply_checker_turn,
        ids::{self, Field},
    },
    model::Position,
    play::PlayStep,
};
use anyhow::{Context, Result, ensure};

pub mod evaluation;

pub(crate) fn checker_turn(position: &Position, steps: &[PlayStep]) -> Option<[i32; 26]> {
    if steps.len() > 4 || !matches!(position.player, 0 | 1) {
        return None;
    }
    let white = position.player == 0;
    let (bar, off) = if white { (25, -1) } else { (0, 26) };
    let relative = |point| {
        if white {
            point as usize
        } else {
            (25 - point) as usize
        }
    };
    let pairs = steps
        .iter()
        .map(|step| {
            let from = match step.from {
                from if from == bar => 25,
                from @ 1..=24 => relative(from),
                _ => return None,
            };
            let to = match step.to {
                to if to == off => 0,
                to @ 1..=24 => relative(to),
                _ => return None,
            };
            Some((from, to))
        })
        .collect::<Option<Vec<_>>>()?;
    apply_checker_turn(
        position.board.as_slice().try_into().ok()?,
        position.player,
        position.dice.as_slice().try_into().ok()?,
        &pairs,
    )
    .ok()
}

fn context(position: &Position) -> Result<ids::MatchId> {
    let id = ids::MatchId::decode(&position.gnubg_match_id).context("Invalid match ID")?;
    let length = id.get(Field::LENGTH);
    ensure!(
        matches!(position.player, 0 | 1)
            && id.get(Field::GAME_STATE) == 1
            && id.get(Field::RESIGNED) == 0
            && id.get(Field::CUBE_OWNER) != 2
            && (length == 0
                || [Field::SCORE_0, Field::SCORE_1]
                    .into_iter()
                    .all(|score| id.get(score) < length))
            && ids::decode_board(&position.position_id, &position.gnubg_match_id)?
                == position.board
            && position.board.iter().any(|&n| n > 0)
            && position.board.iter().any(|&n| n < 0),
        "Invalid stored decision position"
    );
    Ok(id)
}

pub(crate) fn validate_checker_context(position: &Position) -> Result<()> {
    let id = context(position)?;
    let first = id.get(Field::DIE_0);
    let second = id.get(Field::DIE_1);
    ensure!(
        id.get(Field::ON_ROLL) == position.player
            && id.get(Field::TURN) == position.player
            && id.get(Field::DOUBLED) == 0
            && (1..=6).contains(&first)
            && (1..=6).contains(&second)
            && (position.dice == [first, second] || position.dice == [second, first]),
        "Stored checker context does not match the roll and mover"
    );
    Ok(())
}

pub(crate) struct CubeContext {
    pub(crate) position_id: String,
    pub(crate) match_id: String,
}

/// Reconstruct the position before offering the cube. Older response cards
/// encode the responder as the mover, without an outstanding-offer bit.
pub(crate) fn cube_context(position: &Position, response: bool) -> Result<CubeContext> {
    ensure!(
        position.cube_enabled != Some(false),
        "The game was played without the doubling cube"
    );
    let id = context(position)?;
    let player = position.player;
    let doubler = if response { 1 - player } else { player };
    let pending = id.get(Field::DOUBLED) == 1;
    let length = id.get(Field::LENGTH);
    let scores = [id.get(Field::SCORE_0), id.get(Field::SCORE_1)];
    let cube = 1 << id.get(Field::CUBE_LOG2);
    let owner = id.get(Field::CUBE_OWNER);
    let crawford = id.get(Field::CRAWFORD) == 1;
    let jacoby = id.get(Field::NO_JACOBY) == 0;
    ensure!(
        id.get(Field::TURN) == player
            && if pending {
                response && id.get(Field::ON_ROLL) == doubler
            } else {
                id.get(Field::ON_ROLL) == player
            },
        "Stored cube context does not match the decision maker"
    );
    ensure!(
        position.dice == [0, 0]
            && (!response || (id.get(Field::DIE_0) == 0 && id.get(Field::DIE_1) == 0))
            && id.can_double(doubler),
        "Stored position does not permit this cube decision"
    );
    let board = position
        .board
        .as_slice()
        .try_into()
        .context("Invalid board length")?;
    Ok(CubeContext {
        position_id: ids::position_id(board, doubler),
        match_id: ids::match_id(
            length,
            scores,
            cube,
            owner,
            crawford,
            jacoby,
            doubler,
            [0, 0],
        ),
    })
}

pub(crate) fn cube_response_options(
    chosen: &str,
    no_double: f64,
    take: f64,
    pass: f64,
) -> Option<(&'static str, f64, f64)> {
    crate::match_analysis::cube_options(chosen, -no_double, -take, -pass)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{backgammon::initial_board, move_assessments::after_play};

    pub(crate) fn position(player: i32, dice: [i32; 2]) -> Position {
        let board = initial_board();
        Position {
            cube_enabled: None,
            id: uuid::Uuid::nil(),
            match_uuid: uuid::Uuid::nil(),
            ordinal: 1,
            game_no: 1,
            ply: 1,
            player,
            dice: dice.to_vec(),
            board: board.to_vec(),
            position_id: ids::position_id(&board, player),
            gnubg_match_id: ids::match_id(7, [1, 2], 2, -1, false, false, player, dice),
            notation: String::new(),
        }
    }

    #[test]
    fn checker_steps_resolve_complete_moves_for_both_colors() {
        for (player, a, b, c) in [(0, 13, 8, 7), (1, 12, 17, 18)] {
            let position = position(player, [6, 1]);
            let complete = [PlayStep { from: a, to: c }, PlayStep { from: b, to: c }];
            assert!(checker_turn(&position, &complete[..1]).is_none());
            assert_eq!(
                checker_turn(&position, &complete),
                after_play(&position, "13/7 8/7")
            );
            assert!(checker_turn(&position, &complete).is_some());
        }
    }

    #[test]
    fn final_bear_off_that_skips_a_hit_is_not_a_legal_answer() {
        // Last checker on the 3-point, 5-2, opposing blot on the 1-point.
        // GNUbg 1.08.003 lists only 3/1*/off; 3/off would leave the grader
        // without a matching engine candidate.
        for player in [0, 1] {
            let mut position = position(player, [5, 2]);
            let mut local = [0; 26];
            local[3] = 1;
            local[1] = -1;
            local[19] = -14;
            let board: [i32; 26] = if player == 0 {
                local
            } else {
                std::array::from_fn(|i| -local[25 - i])
            };
            position.board = board.to_vec();
            let point = |p: i32| if player == 0 { p } else { 25 - p };
            let off = if player == 0 { -1 } else { 26 };
            let one_die = [PlayStep {
                from: point(3),
                to: off,
            }];
            assert!(
                checker_turn(&position, &one_die).is_none(),
                "player {player}"
            );
            let both_dice = [
                PlayStep {
                    from: point(3),
                    to: point(1),
                },
                PlayStep {
                    from: point(1),
                    to: off,
                },
            ];
            let after = checker_turn(&position, &both_dice).unwrap();
            let opponent_bar = if player == 0 { 0 } else { 25 };
            assert_eq!(after[opponent_bar], if player == 0 { -1 } else { 1 });
        }
    }

    #[test]
    fn response_engine_context_restores_the_doubler_without_changing_score_or_cube() {
        let p = position(1, [0, 0]);
        let context = cube_context(&p, true).unwrap();
        assert_eq!(context.position_id, ids::position_id(&initial_board(), 0));
        assert_eq!(
            context.match_id,
            ids::match_id(7, [1, 2], 2, -1, false, false, 0, [0, 0])
        );
        assert_eq!(
            cube_response_options("take", 0.4, 1.1, 1.0),
            Some(("drop", -1.1, -1.0))
        );
        assert_eq!(
            cube_response_options("take", 0.4, 0.8, 1.0),
            Some(("take", -0.8, -0.8))
        );
    }

    #[test]
    fn cube_offers_keep_jacoby_hide_legacy_rolls_and_reject_crawford() {
        let mut p = position(1, [0, 0]);
        p.gnubg_match_id = ids::match_id(0, [0, 0], 2, 1, false, true, 1, [6, 3]);
        let context = cube_context(&p, false).unwrap();
        assert_eq!(
            context.match_id,
            ids::match_id(0, [0, 0], 2, 1, false, true, 1, [0, 0])
        );
        assert_eq!(ids::hide_dice(&p.gnubg_match_id).unwrap(), context.match_id);
        p.gnubg_match_id = ids::match_id(7, [6, 3], 1, -1, true, false, 1, [0, 0]);
        assert!(cube_context(&p, false).is_err());
        assert!(cube_context(&p, true).is_err());
    }

    #[test]
    fn cube_context_rejects_dead_cube_offers_and_responses() {
        // Post-Crawford at 6-2 in a 7-point match: White (player 0) is 1-away (dead 1-cube),
        // while Black (player 1) is 5-away and can still offer a double.
        let mut white_offer = position(0, [0, 0]);
        white_offer.gnubg_match_id = ids::match_id(7, [6, 2], 1, -1, false, false, 0, [0, 0]);
        assert!(cube_context(&white_offer, false).is_err());

        let mut black_offer = position(1, [0, 0]);
        black_offer.gnubg_match_id = ids::match_id(7, [6, 2], 1, -1, false, false, 1, [0, 0]);
        assert!(cube_context(&black_offer, false).is_ok());

        // Black responding to an impossible White double at 6-2 (1-away) must be rejected.
        let mut black_response = position(1, [0, 0]);
        black_response.gnubg_match_id = ids::match_id(7, [6, 2], 1, -1, false, false, 1, [0, 0]);
        assert!(cube_context(&black_response, true).is_err());

        // 5-2 in a 7-point match with a 2-cube owned by White: dead cube (5 + 2 == 7).
        let mut dead_two_offer = position(0, [0, 0]);
        dead_two_offer.gnubg_match_id = ids::match_id(7, [5, 2], 2, 0, false, false, 0, [0, 0]);
        assert!(cube_context(&dead_two_offer, false).is_err());

        let mut dead_two_response = position(1, [0, 0]);
        dead_two_response.gnubg_match_id =
            ids::with_offer_from(&dead_two_offer.gnubg_match_id, 0).unwrap();
        assert!(cube_context(&dead_two_response, true).is_err());
    }

    #[test]
    fn checker_pass_requires_a_blocked_bar_and_checker_can_hit_on_entry() {
        let mut p = position(0, [6, 1]);
        p.board.fill(0);
        p.board[25] = 1;
        p.board[24] = -2;
        p.board[19] = -2;
        assert_eq!(checker_turn(&p, &[]).unwrap().as_slice(), p.board);
        assert!(checker_turn(&p, &[PlayStep { from: 25, to: 24 }]).is_none());
        p.board[24] = -1;
        let after_hit = checker_turn(
            &p,
            &[PlayStep { from: 25, to: 24 }, PlayStep { from: 24, to: 18 }],
        )
        .unwrap();
        assert_eq!(after_hit[0], -1);
        assert_eq!(after_hit[18], 1);
    }

    #[test]
    fn checker_turn_respects_higher_die_and_can_bear_off_with_an_oversized_roll() {
        let mut p = position(0, [6, 1]);
        p.board.fill(0);
        p.board[25] = 1;
        p.board[18] = -2;
        assert!(checker_turn(&p, &[PlayStep { from: 25, to: 24 }]).is_none());
        assert!(checker_turn(&p, &[PlayStep { from: 25, to: 19 }]).is_some());
        p.board.fill(0);
        p.board[1] = 1;
        p.board[7] = -1;
        assert!(checker_turn(&p, &[]).is_none());
        assert_eq!(
            checker_turn(&p, &[PlayStep { from: 1, to: -1 }]).unwrap()[1],
            0
        );
    }
}
