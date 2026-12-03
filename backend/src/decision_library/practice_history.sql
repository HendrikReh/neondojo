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
