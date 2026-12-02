CREATE TABLE match_details (
    match_id BLOB NOT NULL PRIMARY KEY REFERENCES matches(id),
    display_name TEXT NOT NULL,
    played_on TEXT,
    tournament TEXT,
    version INTEGER NOT NULL CHECK(version > 0)
) STRICT;
PRAGMA user_version=6;
