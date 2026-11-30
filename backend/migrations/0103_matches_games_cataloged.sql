-- Track whether match_games rows have been cataloged so browse index maintenance
-- avoids scanning matches with a NOT EXISTS anti-join against match_games.
ALTER TABLE matches ADD COLUMN games_cataloged boolean NOT NULL DEFAULT false;

UPDATE matches
SET games_cataloged = true
WHERE EXISTS (
    SELECT 1 FROM match_games g WHERE g.match_uuid = matches.id
);

CREATE INDEX matches_pending_browse_catalogs
    ON matches (id)
    WHERE NOT collection_only
      AND (NOT moves_cataloged OR NOT imported_analysis_loaded OR NOT games_cataloged);
