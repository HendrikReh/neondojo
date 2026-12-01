ALTER TABLE match_moves ADD COLUMN kind TEXT GENERATED ALWAYS AS (json_extract(data,'$.kind')) VIRTUAL;
CREATE INDEX review_navigation ON match_moves(match_uuid,kind,game_no,move_no);
CREATE INDEX event_analysis ON imported_analyses(match_uuid,game_no,source_move_no,source_ordinal);

CREATE TABLE cube_notes (
    move_id BLOB PRIMARY KEY REFERENCES match_moves(id), comment TEXT NOT NULL, version INTEGER NOT NULL
) STRICT;
ALTER TABLE resume RENAME TO checker_resume;
CREATE TABLE resume (
    slot INTEGER PRIMARY KEY CHECK(slot=1), move_id BLOB NOT NULL REFERENCES match_moves(id)
) STRICT;
INSERT INTO resume SELECT slot,(SELECT id FROM match_moves WHERE position_uuid=decision_id) FROM checker_resume;
DROP TABLE checker_resume;
PRAGMA user_version=3;
