-- Retire the Python NeonGammon engine (`bgsage`). NeonGammon (native), the
-- in-process Rust port of release 4.1.0 (`neongammon`), replaces it and is
-- the default analysis and playing engine of new libraries.
--
-- Work saved on the Python engine is not supported any more and is deleted:
-- its analysis jobs with their results, benchmark runs, engine duels with
-- their archived matches, play sessions and cached score-practice profiles.
-- The library match of an unfinished bot session and the archived matches
-- of a duel are deleted too, except a match that holds saved positions.
-- Finished bot matches stay in the library.
-- Settings and configurations that chose the Python engine choose the native
-- one. Learning cards and their review history are kept.
--
-- `retire_bgsage()` also runs after a database restore, so archives written
-- before this migration arrive in the same state.

CREATE FUNCTION public.retire_bgsage() RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    retired_jobs uuid[];
    retired_duels uuid[];
    retired_matches uuid[];
BEGIN
    SELECT coalesce(array_agg(id), '{}') INTO retired_jobs
    FROM public.jobs WHERE engine_snapshot->>'engine_id' = 'bgsage';
    DELETE FROM public.analysis_selections
    WHERE analysis_id = ANY (SELECT 'job:' || id FROM unnest(retired_jobs) id);
    DELETE FROM public.review_hit_sets
    WHERE analysis_id = ANY (SELECT 'job:' || id FROM unnest(retired_jobs) id);
    -- Results, checkpoints, events and timings cascade with the jobs.
    DELETE FROM public.jobs WHERE id = ANY (retired_jobs);

    DELETE FROM public.benchmark_runs WHERE engine_id = 'bgsage';

    SELECT coalesce(array_agg(id), '{}') INTO retired_duels
    FROM public.engine_match_runs
    WHERE 'bgsage' IN (engines#>>'{a,engine_id}', engines#>>'{b,engine_id}');
    -- Archived duel matches: those of the retired runs, which
    -- `runner::archive_filename` names, and those whose run is already gone,
    -- which `runner::prepare_archive` names their sides after
    -- ("A bgsage 2-ply") in the Engine Duels collection.
    SELECT coalesce(array_agg(m.id), '{}') INTO retired_matches
    FROM public.matches m
    WHERE EXISTS (SELECT 1 FROM unnest(retired_duels) run(id)
                  WHERE m.filename LIKE 'Engine duel ' || run.id || ' #%')
       OR (m.database_id = '00000000-0000-0000-0000-000000000005'
           AND m.filename LIKE 'Engine duel %'
           AND (m.white ~ '^[AB] bgsage [0-9]+-ply$'
                OR m.black ~ '^[AB] bgsage [0-9]+-ply$'));
    DELETE FROM public.engine_match_runs WHERE id = ANY (retired_duels);

    -- Unfinished as `player_match_sides` counts it: a session that ended
    -- neither its match nor its money game.
    WITH retired AS (
        DELETE FROM public.play_sessions
        WHERE 'bgsage' IN (state#>>'{engine,id}',
                           state#>>'{engine_snapshots,bot,engine_id}',
                           state#>>'{engine_snapshots,analysis,engine_id}')
        RETURNING library_match_id, state
    )
    SELECT retired_matches || coalesce(array_agg(library_match_id), '{}')
    INTO retired_matches
    FROM retired
    WHERE library_match_id IS NOT NULL
      AND state->>'phase' <> 'match_over'
      AND NOT (state->>'match_length' = '0' AND state->>'phase' = 'game_over');

    IF cardinality(retired_matches) > 0 THEN
        -- Each deleted position checks `move_analyses` for rows of its own,
        -- and no index serves that lookup: duel matches hold thousands of
        -- positions, which would take minutes. Index it for the deletion.
        CREATE INDEX retire_bgsage_move_analyses_position
            ON public.move_analyses (position_uuid);
        DELETE FROM public.matches m
        WHERE m.id = ANY (retired_matches)
          AND NOT EXISTS (SELECT 1 FROM public.positions p
                          JOIN public.saved_positions s ON s.position_uuid = p.id
                          WHERE p.match_uuid = m.id);
        DROP INDEX public.retire_bgsage_move_analyses_position;
    END IF;

    DELETE FROM public.score_practice_profiles WHERE engine->>'engine_id' = 'bgsage';

    UPDATE public.app_settings SET analysis_engine = 'neongammon'
    WHERE analysis_engine = 'bgsage';
    UPDATE public.app_settings SET play_engine = 'neongammon'
    WHERE play_engine = 'bgsage';
    UPDATE public.configuration_profiles
    SET configuration = jsonb_set(configuration, '{analysis,engine}', '"neongammon"')
    WHERE configuration#>>'{analysis,engine}' = 'bgsage';
    UPDATE public.configuration_profiles
    SET configuration = jsonb_set(configuration, '{play,engine}', '"neongammon"')
    WHERE configuration#>>'{play,engine}' = 'bgsage';
    UPDATE public.configuration_state
    SET current_configuration = jsonb_set(current_configuration, '{analysis,engine}', '"neongammon"')
    WHERE current_configuration#>>'{analysis,engine}' = 'bgsage';
    UPDATE public.configuration_state
    SET current_configuration = jsonb_set(current_configuration, '{play,engine}', '"neongammon"')
    WHERE current_configuration#>>'{play,engine}' = 'bgsage';
END;
$$;

SELECT public.retire_bgsage();

-- Restores copy archived settings rows before `retire_bgsage()` runs; map
-- the retired engine as each row arrives so the checks below accept it.
CREATE FUNCTION public.app_settings_retire_bgsage() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    IF NEW.analysis_engine = 'bgsage' THEN
        NEW.analysis_engine := 'neongammon';
    END IF;
    IF NEW.play_engine = 'bgsage' THEN
        NEW.play_engine := 'neongammon';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER app_settings_retire_bgsage
    BEFORE INSERT OR UPDATE ON public.app_settings
    FOR EACH ROW EXECUTE FUNCTION public.app_settings_retire_bgsage();

ALTER TABLE public.app_settings
    ALTER COLUMN analysis_engine SET DEFAULT 'neongammon',
    ALTER COLUMN play_engine SET DEFAULT 'neongammon',
    DROP CONSTRAINT app_settings_analysis_engine_check,
    ADD CONSTRAINT app_settings_analysis_engine_check
        CHECK (analysis_engine = ANY (ARRAY['gnubg'::text, 'neongammon'::text, 'tachiai'::text])),
    DROP CONSTRAINT app_settings_play_engine_check,
    ADD CONSTRAINT app_settings_play_engine_check
        CHECK (play_engine = ANY (ARRAY['gnubg'::text, 'neongammon'::text, 'tachiai'::text])),
    DROP CONSTRAINT app_settings_play_top_two_profile,
    ADD CONSTRAINT app_settings_play_top_two_profile
        CHECK ((NOT play_top_two) OR ((play_engine = 'neongammon'::text) AND (play_plies = 2))),
    DROP CONSTRAINT app_settings_sage_analysis_depth_check,
    DROP CONSTRAINT app_settings_sage_play_depth_check;

-- It held the Python interpreter path; the native engine needs none.
DROP TABLE public.engine_installations;
