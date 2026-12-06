CREATE TABLE matches (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16), filename TEXT NOT NULL, hash BLOB NOT NULL UNIQUE,
    original BLOB NOT NULL, sgf TEXT NOT NULL, white TEXT NOT NULL, black TEXT NOT NULL,
    games TEXT NOT NULL, decision_count INTEGER NOT NULL CHECK(decision_count > 0)
, collection_only INTEGER NOT NULL DEFAULT 0 CHECK(collection_only IN (0,1))) STRICT;
CREATE TABLE decisions (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16), match_id BLOB NOT NULL REFERENCES matches(id),
    ordinal INTEGER NOT NULL, position TEXT NOT NULL, comment TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 0, UNIQUE(match_id, ordinal)
) STRICT;
CREATE TABLE match_moves (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16),
    match_uuid BLOB NOT NULL REFERENCES matches(id),
    game_no INTEGER NOT NULL, move_no INTEGER NOT NULL,
    position_uuid BLOB REFERENCES decisions(id), data TEXT NOT NULL, kind TEXT GENERATED ALWAYS AS (json_extract(data,'$.kind')) VIRTUAL,
    UNIQUE (match_uuid, game_no, move_no)
) STRICT;
CREATE UNIQUE INDEX match_move_occurrence ON match_moves(position_uuid) WHERE position_uuid IS NOT NULL;
CREATE INDEX review_navigation ON match_moves(match_uuid,kind,game_no,move_no);
CREATE TABLE imported_analyses (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16),
    match_uuid BLOB NOT NULL REFERENCES matches(id),
    source_ordinal INTEGER NOT NULL, game_no INTEGER NOT NULL, source_move_no INTEGER NOT NULL,
    position_uuid BLOB REFERENCES decisions(id), data TEXT NOT NULL,
    UNIQUE (match_uuid, source_ordinal),
    FOREIGN KEY (match_uuid, game_no, source_move_no) REFERENCES match_moves(match_uuid, game_no, move_no)
) STRICT;
CREATE INDEX occurrence_analysis ON imported_analyses(position_uuid,source_ordinal);
CREATE INDEX event_analysis ON imported_analyses(match_uuid,game_no,source_move_no,source_ordinal);
CREATE TABLE cube_notes (
    move_id BLOB PRIMARY KEY REFERENCES match_moves(id), comment TEXT NOT NULL, version INTEGER NOT NULL
) STRICT;
CREATE TABLE resume (
    slot INTEGER PRIMARY KEY CHECK(slot=1), move_id BLOB NOT NULL REFERENCES match_moves(id)
) STRICT;
CREATE VIRTUAL TABLE match_search USING fts5(match_id UNINDEXED, search_text, tokenize='trigram');
CREATE TABLE saved_positions (
    sequence INTEGER PRIMARY KEY AUTOINCREMENT,
    move_id BLOB NOT NULL UNIQUE REFERENCES match_moves(id)
) STRICT;
CREATE TABLE match_details (
    match_id BLOB NOT NULL PRIMARY KEY REFERENCES matches(id),
    display_name TEXT NOT NULL,
    played_on TEXT,
    tournament TEXT,
    version INTEGER NOT NULL CHECK(version > 0)
) STRICT;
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
CREATE TABLE practice_attempts (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id) = 16),
    day TEXT NOT NULL,
    player TEXT NOT NULL,
    answer TEXT NOT NULL,
    best INTEGER NOT NULL CHECK(best IN (0, 1)),
    equity_loss REAL NOT NULL CHECK(equity_loss >= 0 AND equity_loss <= 1.7976931348623157e308)
) STRICT;
CREATE INDEX practice_attempts_day_player ON practice_attempts(day DESC, player);
PRAGMA user_version=9;
