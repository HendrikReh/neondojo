-- Persist per-match rollout rules so retained saved positions from XG/OGXM
-- matches can still run rollouts after the source match's original bytes are dropped.
ALTER TABLE matches
    ADD COLUMN beaver_enabled boolean,
    ADD COLUMN max_cube_value integer CHECK (max_cube_value IS NULL OR max_cube_value > 0);
