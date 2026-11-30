-- Invalidate stale derived decision_index and imported_analysis_projections rows
-- for matches whose per-game cube_enabled rule is FALSE or still unresolved (NULL).
DELETE FROM decision_index_matches x
WHERE EXISTS (
    SELECT 1 FROM match_games g
    WHERE g.match_uuid = x.match_id
      AND g.cube_enabled IS NOT TRUE
);

DELETE FROM imported_analysis_projections p
USING imported_analyses ia
WHERE p.imported_analysis_id = ia.id
  AND EXISTS (
      SELECT 1 FROM match_games g
      WHERE g.match_uuid = ia.match_uuid
        AND g.cube_enabled IS NOT TRUE
  );
