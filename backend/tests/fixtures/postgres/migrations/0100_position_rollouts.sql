-- Immutable decision and completed candidate checkpoints are stored together in jobs.result.
ALTER TABLE jobs DROP CONSTRAINT jobs_kind_check, DROP CONSTRAINT jobs_target_check;
ALTER TABLE jobs ADD CONSTRAINT jobs_kind_check CHECK (kind IN ('analysis','dice','match','rollout')),
    ADD CONSTRAINT jobs_target_check CHECK (
        (kind IN ('match','rollout') AND match_uuid IS NOT NULL AND position_uuid IS NULL) OR
        (kind IN ('analysis','dice') AND position_uuid IS NOT NULL AND match_uuid IS NULL)
    );
DROP INDEX jobs_one_active;
CREATE UNIQUE INDEX jobs_one_active ON jobs(position_uuid,kind,plies,engine_config)
    WHERE kind <> 'rollout' AND status IN ('queued','running');
CREATE UNIQUE INDEX jobs_active_rollout ON jobs(engine_config)
    WHERE kind = 'rollout' AND status IN ('queued','running');
CREATE INDEX jobs_rollout_occurrence ON jobs(match_uuid,(result->>'occurrence_id'),created_at DESC,id DESC)
    WHERE kind = 'rollout';
