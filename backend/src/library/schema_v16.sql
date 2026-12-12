-- The decision index is derived data: rebuild it with the tactical theme of
-- each checker error. Every match is indexed again on its next use.
DELETE FROM decision_index_matches;
DROP TABLE decision_index;
CREATE TABLE decision_index (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    seq INTEGER NOT NULL,
    game_no INTEGER NOT NULL,
    decision_no INTEGER NOT NULL,
    player_name TEXT NOT NULL,
    question_kind TEXT NOT NULL,
    game_plan TEXT NOT NULL,
    opportunity TEXT,
    mistake_kind TEXT NOT NULL,
    equity_loss REAL NOT NULL,
    match_length INTEGER NOT NULL,
    away_own INTEGER,
    away_opponent INTEGER,
    cube_value INTEGER NOT NULL,
    cube_owner TEXT NOT NULL,
    -- Main tactical theme of a checker error, from the best and played boards.
    theme TEXT,
    -- Coach's notes of a checker error, one bit per note.
    theme_notes INTEGER NOT NULL DEFAULT 0 CHECK (theme_notes >= 0),
    played_on TEXT NOT NULL CHECK (played_on IS date(played_on) OR played_on GLOB '[0-9][0-9][0-9][0-9]'),
    hit TEXT NOT NULL CHECK (json_valid(hit)),
    PRIMARY KEY (match_id, seq),
    CONSTRAINT decision_index_match_id_fkey FOREIGN KEY (match_id) REFERENCES decision_index_matches(match_id) ON DELETE CASCADE,
    CONSTRAINT decision_index_cube_owner_check CHECK (cube_owner IN ('self', 'opponent', 'centered')),
    CONSTRAINT decision_index_question_kind_check CHECK (question_kind IN ('checker', 'cube_offer', 'cube_response')),
    CONSTRAINT decision_index_theme_check CHECK (theme IN ('hitting', 'making_points', 'back_checkers', 'safety', 'flexibility', 'race', 'other'))
) STRICT;
CREATE INDEX decision_index_player_group ON decision_index (player_name, game_plan, mistake_kind);
CREATE INDEX decision_index_player_loss ON decision_index (player_name, equity_loss DESC, match_id, game_no, decision_no, seq, question_kind, mistake_kind, game_plan, away_own, away_opponent, cube_value, cube_owner);
CREATE INDEX decision_index_player_theme ON decision_index (player_name, theme, equity_loss DESC) WHERE theme IS NOT NULL;

-- Luck of each roll of a match, summed per side: the best play's equity
-- after the roll minus the average over all rolls. Derived from the match
-- record; `source_revision` names the record it was calculated from.
CREATE TABLE match_luck (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    source_revision INTEGER NOT NULL,
    method TEXT NOT NULL,
    engine_fingerprint TEXT NOT NULL,
    -- Rolls evaluated per side, and rolls left out (unsupported scores or rules).
    white_rolls INTEGER NOT NULL CHECK (white_rolls >= 0),
    black_rolls INTEGER NOT NULL CHECK (black_rolls >= 0),
    skipped_rolls INTEGER NOT NULL CHECK (skipped_rolls >= 0),
    white_luck REAL NOT NULL,
    black_luck REAL NOT NULL,
    computed_at INTEGER NOT NULL,
    -- Per game: [game_no, white luck, black luck].
    games TEXT NOT NULL CHECK (json_type(games) = 'array'),
    PRIMARY KEY (match_id),
    CONSTRAINT match_luck_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE
) STRICT;
