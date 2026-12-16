use super::*;
use neongammon_engine::{CubeDecision, GameResult, routing::RoutingManifest};

fn request(board: Board) -> CubeRequest {
    CubeRequest {
        board,
        scope: CubeScope::Evaluation,
        context: context::Context {
            cube_value: 1,
            cube_owner: CubeOwner::Centered,
            away1: 0,
            away2: 0,
            is_crawford: false,
            jacoby: true,
            player: 0,
            dice: [0; 2],
            pending_double: false,
            beaver: false,
            max_cube_value: 0,
        },
    }
}

#[test]
fn cash_only_at_an_eligible_direct_money_leaf() {
    let cash = NeonGammonSnapshot {
        package_version: CASH_VERSION.into(),
        ..NeonGammonSnapshot::native(1, 2)
    };
    let cube = CubeContext {
        beaver: false,
        ..Default::default()
    };
    let mut board = STARTING_BOARD;
    board[8] -= 1;
    board[6] -= 1;
    board[5] += 2;
    let mut req = request(board);
    let mut d = CubeDecision {
        equity_nd: 1.04,
        equity_dt: 1.25,
        equity_dp: 1.,
        ..Default::default()
    };
    assert_eq!(
        centered_cash(&cash, &req, &cube, &d).unwrap().raw_no_double,
        f64::from(d.equity_nd)
    );
    d.equity_nd = 1.;
    assert!(centered_cash(&cash, &req, &cube, &d).is_some());
    for excluded in [
        CubeContext {
            beaver: true,
            ..cube
        },
        CubeContext {
            jacoby: false,
            ..cube
        },
        CubeContext {
            max_cube_value: 8,
            ..cube
        },
        CubeContext {
            owner: CubeOwner::Player,
            cube_value: 2,
            ..cube
        },
        CubeContext {
            owner: CubeOwner::Opponent,
            cube_value: 2,
            ..cube
        },
        CubeContext {
            match_info: MatchInfo::new(3, 5, false).unwrap(),
            ..cube
        },
        CubeContext {
            match_info: MatchInfo::new(1, 3, true).unwrap(),
            ..cube
        },
    ] {
        assert!(centered_cash(&cash, &req, &excluded, &d).is_none());
    }
    for plies in 2..=4 {
        assert!(
            centered_cash(
                &NeonGammonSnapshot {
                    plies,
                    ..cash.clone()
                },
                &req,
                &cube,
                &d
            )
            .is_none()
        );
    }
    for version in std::iter::once(PACKAGE_VERSION).chain(
        STAGE12_MODELS
            .iter()
            .map(|m| m.version)
            .filter(|v| *v != CASH_VERSION),
    ) {
        assert!(
            centered_cash(
                &NeonGammonSnapshot {
                    package_version: version.into(),
                    ..cash.clone()
                },
                &req,
                &cube,
                &d
            )
            .is_none()
        );
    }
    req.context.pending_double = true;
    assert!(centered_cash(&cash, &req, &cube, &d).is_none());
    let snake = [
        0, 0, 0, -1, 0, 0, 0, 0, 0, 1, 1, 2, 3, 2, 2, 2, 2, 0, 0, 0, 0, 0, -6, -6, -2, 0,
    ];
    let mut race = [0; 26];
    race[9] = 15;
    race[16] = -15;
    let mut bearoff = [0; 26];
    bearoff[3] = 3;
    bearoff[22] = -3;
    assert_eq!(RoutingManifest::stage11_phased().select(&snake), 22);
    for b in [STARTING_BOARD, snake, race, bearoff] {
        assert_eq!(
            neongammon_engine::board::check_game_over(&b),
            GameResult::NotOver
        );
        assert!(centered_cash(&cash, &request(b), &cube, &d).is_none());
    }
    d.equity_dt = 1.;
    d.should_take = true;
    assert!(centered_cash(&cash, &request(board), &cube, &d).is_none());
}
