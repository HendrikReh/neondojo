CREATE TABLE saved_positions (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    move_id BLOB NOT NULL UNIQUE REFERENCES match_moves(id)
) STRICT;
PRAGMA user_version=5;
