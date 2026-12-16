-- Retain all v20 settings and extend the engine and depth constraints.
CREATE TABLE app_settings_v21 (
    singleton INTEGER NOT NULL DEFAULT 1 CHECK (singleton IN (0, 1)),
    version INTEGER NOT NULL DEFAULT 0,
    player_name TEXT NOT NULL DEFAULT '',
    analysis_engine TEXT NOT NULL DEFAULT 'neongammon',
    analysis_plies INTEGER NOT NULL DEFAULT 3,
    play_engine TEXT NOT NULL DEFAULT 'neongammon',
    play_plies INTEGER NOT NULL DEFAULT 1,
    gnubg_path TEXT NOT NULL,
    gnubg_version TEXT,
    bearoff_direction TEXT NOT NULL DEFAULT 'right',
    default_play_mode TEXT NOT NULL DEFAULT 'coach',
    tutor_threshold REAL NOT NULL DEFAULT 0.04,
    training_auto_analysis INTEGER NOT NULL DEFAULT 1 CHECK (training_auto_analysis IN (0, 1)),
    gnubg_threads INTEGER,
    neongammon_threads INTEGER,
    gnubg_play_threads INTEGER,
    neongammon_play_threads INTEGER,
    parallel_analysis_jobs INTEGER,
    play_top_two INTEGER NOT NULL DEFAULT 0 CHECK (play_top_two IN (0, 1)),
    PRIMARY KEY (singleton),
    CONSTRAINT app_settings_analysis_engine_check CHECK (analysis_engine IN ('gnubg', 'neongammon', 'tachiai', 'tachiai_enhanced', 'puretd')),
    CONSTRAINT app_settings_analysis_plies_check CHECK ((analysis_plies >= 1) AND (analysis_plies <= 5)),
    CONSTRAINT app_settings_bearoff_direction_check CHECK (bearoff_direction IN ('right', 'left')),
    CONSTRAINT app_settings_default_play_mode_check CHECK (default_play_mode IN ('competition', 'training', 'coach', 'tutor')),
    CONSTRAINT app_settings_gnubg_play_threads_check CHECK (gnubg_play_threads >= 1),
    CONSTRAINT app_settings_gnubg_threads_check CHECK (gnubg_threads >= 1),
    CONSTRAINT app_settings_neongammon_play_threads_check CHECK (neongammon_play_threads >= 2),
    CONSTRAINT app_settings_neongammon_threads_check CHECK (neongammon_threads >= 2),
    CONSTRAINT app_settings_parallel_analysis_jobs_check CHECK (parallel_analysis_jobs >= 1),
    CONSTRAINT app_settings_play_engine_check CHECK (play_engine IN ('gnubg', 'neongammon', 'tachiai', 'tachiai_enhanced', 'puretd')),
    CONSTRAINT app_settings_play_plies_check CHECK ((play_plies >= 1) AND ((play_plies <= 3) OR ((play_engine IN ('tachiai', 'tachiai_enhanced')) AND (play_plies <= 4)))),
    CONSTRAINT app_settings_play_top_two_profile CHECK ((NOT play_top_two) OR ((play_engine = 'neongammon') AND (play_plies = 2))),
    CONSTRAINT app_settings_neongammon_analysis_depth_check CHECK ((analysis_engine <> 'neongammon') OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_neongammon_play_depth_check CHECK ((play_engine <> 'neongammon') OR (play_plies IN (1, 2))),
    CONSTRAINT app_settings_tachiai_analysis_depth_check CHECK ((analysis_engine NOT IN ('tachiai', 'tachiai_enhanced')) OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_tachiai_play_depth_check CHECK ((play_engine NOT IN ('tachiai', 'tachiai_enhanced')) OR ((play_plies >= 1) AND (play_plies <= 4))),
    CONSTRAINT app_settings_puretd_analysis_depth_check CHECK ((analysis_engine <> 'puretd') OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_puretd_play_depth_check CHECK ((play_engine <> 'puretd') OR ((play_plies >= 1) AND (play_plies <= 3))),
    CONSTRAINT app_settings_singleton_check CHECK (singleton),
    CONSTRAINT app_settings_tutor_threshold_check CHECK ((tutor_threshold > 0) AND (tutor_threshold <= 1)),
    CONSTRAINT app_settings_version_check CHECK (version >= 0)
) STRICT;
INSERT INTO app_settings_v21 SELECT * FROM app_settings;
DROP TABLE app_settings;
ALTER TABLE app_settings_v21 RENAME TO app_settings;

-- Retain the distinct display name even when an engine version is unavailable.
DROP VIEW analysis_catalog_match_jobs;
DROP VIEW analysis_catalog_position_jobs;
CREATE VIEW analysis_catalog_match_jobs AS
SELECT m.id AS match_id,
    'job:' || nd_uuid(j.id) AS analysis_id,
    'native' AS source,
    CASE WHEN j.game_no IS NULL THEN 'match' ELSE 'game' END AS scope,
    j.id AS job_id,
    j.created_at AS created_at,
    j.status AS status,
    j.status = 'completed' AND j.completed_games = j.total_games
        AND (SELECT count(*) FROM match_analysis_games c
             WHERE c.job_id = j.id AND (j.game_no IS NULL OR c.game_no = j.game_no)) >= j.total_games
        AND NOT m.collection_only AS complete,
    (SELECT count(*) FROM move_analyses a
     JOIN match_analysis_games c ON c.job_id = a.job_id AND c.game_no = a.game_no
     WHERE a.job_id = j.id AND (j.game_no IS NULL OR a.game_no = j.game_no) AND a.kind = 'checker') AS checker_count,
    (SELECT count(*) FROM move_analyses a
     JOIN match_analysis_games c ON c.job_id = a.job_id AND c.game_no = a.game_no
     WHERE a.job_id = j.id AND (j.game_no IS NULL OR a.game_no = j.game_no) AND a.kind = 'cube') AS cube_count,
    coalesce(nullif(CAST(j.result ->> 'engine' AS TEXT), ''),
        CASE j.engine_snapshot ->> 'engine_id' WHEN 'neongammon' THEN 'NeonGammon' WHEN 'tachiai' THEN 'TachiAI' WHEN 'tachiai_enhanced' THEN 'TachiAI Enhanced' WHEN 'puretd' THEN 'PureTD' ELSE 'GNU Backgammon' END) AS engine,
    j.plies || '-ply cubeful' AS depth,
    j.game_no AS game_no,
    NULL AS position_id
FROM matches m
JOIN jobs j ON j.match_uuid = m.id AND j.source_revision = m.source_revision AND j.kind = 'match'
WHERE j.status IN ('completed', 'running', 'failed')
  AND EXISTS (SELECT 1 FROM match_analysis_games c
              WHERE c.job_id = j.id AND (j.game_no IS NULL OR c.game_no = j.game_no))
  AND (EXISTS (SELECT 1 FROM move_analyses a
               JOIN match_analysis_games c ON c.job_id = a.job_id AND c.game_no = a.game_no
               WHERE a.job_id = j.id AND (j.game_no IS NULL OR a.game_no = j.game_no))
       OR EXISTS (SELECT 1 FROM match_analysis_games c
                  WHERE c.job_id = j.id AND (j.game_no IS NULL OR c.game_no = j.game_no)
                    AND CAST(c.summary ->> 'completed_games' AS TEXT) = '1'
                    AND CAST(c.summary ->> 'total_games' AS TEXT) = '1'))
  AND NOT EXISTS (SELECT 1 FROM play_sessions live
                  WHERE live.library_match_id = m.id
                    AND coalesce(live.state ->> 'play_mode', 'competition') = 'competition'
                    AND live.state ->> 'phase' <> 'match_over'
                    AND NOT (CAST(live.state ->> 'match_length' AS TEXT) = '0'
                             AND live.state ->> 'phase' = 'game_over'));

-- Position analyses with candidates.
CREATE VIEW analysis_catalog_position_jobs AS
SELECT m.id AS match_id,
    'job:' || nd_uuid(j.id) AS analysis_id,
    'native' AS source,
    'position' AS scope,
    j.id AS job_id,
    j.created_at AS created_at,
    j.status AS status,
    1 AS complete,
    1 AS checker_count,
    0 AS cube_count,
    coalesce(nullif(CAST(j.result ->> 'engine' AS TEXT), ''),
        CASE j.engine_snapshot ->> 'engine_id' WHEN 'neongammon' THEN 'NeonGammon' WHEN 'tachiai' THEN 'TachiAI' WHEN 'tachiai_enhanced' THEN 'TachiAI Enhanced' WHEN 'puretd' THEN 'PureTD' ELSE 'GNU Backgammon' END) AS engine,
    j.plies || '-ply' AS depth,
    p.game_no AS game_no,
    p.id AS position_id
FROM matches m
JOIN positions p ON p.match_uuid = m.id
JOIN jobs j ON j.position_uuid = p.id AND j.kind = 'analysis' AND j.source_revision = m.source_revision
WHERE j.status = 'completed'
  -- Implied by the next line; stated so jobs_catalog_position applies.
  AND j.result IS NOT NULL
  AND json_type(j.result, '$.candidates') = 'array'
  AND json_array_length(j.result, '$.candidates') > 0
  AND NOT EXISTS (SELECT 1 FROM play_sessions live
                  WHERE live.library_match_id = m.id
                    AND coalesce(live.state ->> 'play_mode', 'competition') = 'competition'
                    AND live.state ->> 'phase' <> 'match_over'
                    AND NOT (CAST(live.state ->> 'match_length' AS TEXT) = '0'
                             AND live.state ->> 'phase' = 'game_over'));
