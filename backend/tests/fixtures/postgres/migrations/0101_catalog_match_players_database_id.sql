-- Re-evaluate match_players whenever a match's database_id changes so moving
-- matches into or out of Engine Duels keeps PR exclusion consistent.
DROP TRIGGER catalog_match_players ON matches;
CREATE TRIGGER catalog_match_players
    AFTER INSERT OR UPDATE OF white, black, collection_only, play_mode, play_human_side,
        player_source_platform, database_id
    ON matches FOR EACH ROW EXECUTE FUNCTION catalog_match_players();

-- Remove stale match_players entries for matches currently in Engine Duels.
DELETE FROM match_players mp
USING matches m
WHERE mp.match_id = m.id
  AND m.database_id = '00000000-0000-0000-0000-000000000005';

-- Backfill match_players for matches outside Engine Duels that lost cataloging.
UPDATE matches
SET database_id = database_id
WHERE NOT collection_only
  AND database_id <> '00000000-0000-0000-0000-000000000005'
  AND (play_mode IS NULL OR play_human_side IS NOT NULL)
  AND (btrim(white) <> '' OR btrim(black) <> '')
  AND NOT EXISTS (
      SELECT 1 FROM match_players mp WHERE mp.match_id = matches.id
  );
