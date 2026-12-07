use neondojo::domain_error::{DomainError, ErrorKind};
use serde_json::{Value, json};

async fn turns(board: [i32; 26], player: i32, dice: [i32; 2]) -> Result<Value, DomainError> {
    let (_directory, library, facade) = super::open_library().await;
    let result = facade.checker_turns(&board, player, dice);
    library.close().await.unwrap();
    result.map(|turns| serde_json::to_value(turns).unwrap())
}

#[tokio::test]
async fn returns_absolute_black_bar_entry_with_the_only_legal_die() {
    let mut board = [0; 26];
    board[0] = -1;
    board[5] = 2;
    board[6] = 2;
    let paths = turns(board, 1, [5, 6]).await.unwrap();
    assert_eq!(paths, json!([]));

    board[6] = 1;
    board[11] = 2;
    let paths = turns(board, 1, [5, 6]).await.unwrap();
    assert_eq!(
        paths,
        json!([{ "steps": [{ "from": 0, "to": 6 }], "dice": [6] }])
    );
}

#[tokio::test]
async fn preserves_alternate_paths_to_the_same_end_board() {
    let mut board = [0; 26];
    board[24] = 1;
    board[1] = -1;
    let paths = turns(board, 0, [3, 2]).await.unwrap();
    assert_eq!(
        paths,
        json!([
            { "steps": [{ "from": 24, "to": 21 }, { "from": 21, "to": 19 }], "dice": [3, 2] },
            { "steps": [{ "from": 24, "to": 22 }, { "from": 22, "to": 19 }], "dice": [2, 3] }
        ])
    );
}

#[tokio::test]
async fn invalid_counts_are_errors_and_never_a_pass() {
    let mut board = [0; 26];
    board[24] = i32::MAX;
    board[1] = i32::MIN;
    assert_eq!(
        turns(board, 0, [3, 2]).await.unwrap_err().kind,
        ErrorKind::UnprocessableEntity
    );
}

#[tokio::test]
async fn returns_individual_double_steps_and_preserves_immediate_bearoff() {
    let mut board = [0; 26];
    board[13] = 1;
    board[24] = -1;
    let paths = turns(board, 0, [3, 3]).await.unwrap();
    assert_eq!(
        paths,
        json!([{
            "steps": [{"from":13,"to":10},{"from":10,"to":7},{"from":7,"to":4},{"from":4,"to":1}],
            "dice": [3, 3, 3, 3],
        }])
    );

    board[13] = 0;
    board[2] = 1;
    let paths = turns(board, 0, [1, 3]).await.unwrap();
    assert_eq!(
        paths,
        json!([
            {"steps": [{"from":2,"to":1},{"from":1,"to":-1}], "dice": [1, 3]},
            {"steps": [{"from":2,"to":-1}], "dice": [3]},
        ])
    );
}
