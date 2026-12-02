CREATE TABLE match_moves (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16),
    match_uuid BLOB NOT NULL REFERENCES matches(id),
    game_no INTEGER NOT NULL, move_no INTEGER NOT NULL,
    position_uuid BLOB REFERENCES decisions(id), data TEXT NOT NULL,
    UNIQUE (match_uuid, game_no, move_no)
) STRICT;
CREATE UNIQUE INDEX match_move_occurrence ON match_moves(position_uuid) WHERE position_uuid IS NOT NULL;

CREATE TABLE imported_analyses (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16),
    match_uuid BLOB NOT NULL REFERENCES matches(id),
    source_ordinal INTEGER NOT NULL, game_no INTEGER NOT NULL, source_move_no INTEGER NOT NULL,
    position_uuid BLOB REFERENCES decisions(id), data TEXT NOT NULL,
    UNIQUE (match_uuid, source_ordinal),
    FOREIGN KEY (match_uuid, game_no, source_move_no) REFERENCES match_moves(match_uuid, game_no, move_no)
) STRICT;
CREATE INDEX occurrence_analysis ON imported_analyses(position_uuid,source_ordinal);
