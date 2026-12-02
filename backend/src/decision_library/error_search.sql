CREATE TABLE review_errors (
    move_id BLOB NOT NULL REFERENCES match_moves(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL CHECK(kind IN (0,1)),
    player_name TEXT NOT NULL,
    loss_key REAL NOT NULL CHECK(loss_key < 0),
    source_hash BLOB NOT NULL CHECK(length(source_hash)=32),
    game_no INTEGER NOT NULL,
    move_no INTEGER NOT NULL,
    PRIMARY KEY (move_id,kind)
) STRICT, WITHOUT ROWID;
CREATE INDEX review_errors_player_loss ON review_errors(player_name,loss_key,source_hash,game_no,move_no,kind);
PRAGMA user_version=8;
