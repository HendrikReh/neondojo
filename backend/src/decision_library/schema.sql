CREATE TABLE matches (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16), filename TEXT NOT NULL, hash BLOB NOT NULL UNIQUE,
    original BLOB NOT NULL, sgf TEXT NOT NULL, white TEXT NOT NULL, black TEXT NOT NULL,
    games TEXT NOT NULL, decision_count INTEGER NOT NULL CHECK(decision_count > 0)
) STRICT;
CREATE TABLE decisions (
    id BLOB NOT NULL PRIMARY KEY CHECK(length(id)=16), match_id BLOB NOT NULL REFERENCES matches(id),
    ordinal INTEGER NOT NULL, position TEXT NOT NULL, comment TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 0, UNIQUE(match_id, ordinal)
) STRICT;
CREATE TABLE resume (
    slot INTEGER PRIMARY KEY CHECK(slot=1), decision_id BLOB NOT NULL REFERENCES decisions(id)
) STRICT;
