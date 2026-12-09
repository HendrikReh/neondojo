CREATE TABLE match_pr_overrides (
    match_id BLOB PRIMARY KEY NOT NULL REFERENCES matches(id) ON DELETE CASCADE
        CHECK (length(match_id) = 16),
    white_pr REAL CHECK (white_pr BETWEEN 0.0 AND 1.7976931348623157e308),
    black_pr REAL CHECK (black_pr BETWEEN 0.0 AND 1.7976931348623157e308)
) STRICT;
