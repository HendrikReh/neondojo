-- Rename the built-in NeonGammon display label from "NeonGammon (native)" to
-- "NeonGammon" now that the retired Python engine is gone.

CREATE OR REPLACE VIEW public.analysis_catalog_sources AS
 SELECT m.id AS match_id,
    ('job:'::text || (j.id)::text) AS analysis_id,
    'native'::text AS source,
        CASE
            WHEN (j.game_no IS NULL) THEN 'match'::text
            ELSE 'game'::text
        END AS scope,
    j.id AS job_id,
    j.created_at,
    j.status,
    ((j.status = 'completed'::text) AND (j.completed_games = j.total_games) AND (checkpoints.games >= j.total_games) AND (NOT m.collection_only)) AS complete,
    counts.checker_count,
    counts.cube_count,
    COALESCE(NULLIF((j.result ->> 'engine'::text), ''::text),
        CASE
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'neongammon'::text) THEN 'NeonGammon'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'tachiai'::text) THEN 'TachiAI'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'puretd'::text) THEN 'PureTD'::text
            ELSE 'GNU Backgammon'::text
        END) AS engine,
    ((j.plies)::text || '-ply cubeful'::text) AS depth,
    j.game_no,
    NULL::uuid AS position_id
   FROM (((public.matches m
     JOIN public.jobs j ON (((j.match_uuid = m.id) AND (j.source_revision = m.source_revision) AND (j.kind = 'match'::text))))
     JOIN LATERAL ( SELECT count(*) AS games
           FROM public.match_analysis_games c
          WHERE ((c.job_id = j.id) AND ((j.game_no IS NULL) OR (c.game_no = j.game_no)))) checkpoints ON ((checkpoints.games > 0)))
     LEFT JOIN LATERAL ( SELECT count(*) FILTER (WHERE (a.kind = 'checker'::text)) AS checker_count,
            count(*) FILTER (WHERE (a.kind = 'cube'::text)) AS cube_count
           FROM (public.move_analyses a
             JOIN public.match_analysis_games c ON (((c.job_id = a.job_id) AND (c.game_no = a.game_no))))
          WHERE ((a.job_id = j.id) AND ((j.game_no IS NULL) OR (c.game_no = j.game_no)))) counts ON (true))
  WHERE ((j.status = ANY (ARRAY['completed'::text, 'running'::text, 'failed'::text])) AND ((EXISTS ( SELECT 1
           FROM (public.move_analyses a
             JOIN public.match_analysis_games c ON (((c.job_id = a.job_id) AND (c.game_no = a.game_no))))
          WHERE ((a.job_id = j.id) AND ((j.game_no IS NULL) OR (c.game_no = j.game_no))))) OR (EXISTS ( SELECT 1
           FROM public.match_analysis_games c
          WHERE ((c.job_id = j.id) AND ((j.game_no IS NULL) OR (c.game_no = j.game_no)) AND ((c.summary ->> 'completed_games'::text) = '1'::text) AND ((c.summary ->> 'total_games'::text) = '1'::text))))) AND (NOT (EXISTS ( SELECT 1
           FROM public.play_sessions live
          WHERE ((live.library_match_id = m.id) AND (COALESCE((live.state ->> 'play_mode'::text), 'competition'::text) = 'competition'::text) AND ((live.state ->> 'phase'::text) <> 'match_over'::text) AND (NOT (((live.state ->> 'match_length'::text) = '0'::text) AND ((live.state ->> 'phase'::text) = 'game_over'::text))))))))
UNION ALL
 SELECT m.id AS match_id,
    ('job:'::text || (j.id)::text) AS analysis_id,
    'native'::text AS source,
    'position'::text AS scope,
    j.id AS job_id,
    j.created_at,
    j.status,
    true AS complete,
    (1)::bigint AS checker_count,
    (0)::bigint AS cube_count,
    COALESCE(NULLIF((j.result ->> 'engine'::text), ''::text),
        CASE
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'neongammon'::text) THEN 'NeonGammon'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'tachiai'::text) THEN 'TachiAI'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'puretd'::text) THEN 'PureTD'::text
            ELSE 'GNU Backgammon'::text
        END) AS engine,
    ((j.plies)::text || '-ply'::text) AS depth,
    p.game_no,
    p.id AS position_id
   FROM ((public.matches m
     JOIN public.positions p ON ((p.match_uuid = m.id)))
     JOIN public.jobs j ON (((j.position_uuid = p.id) AND (j.kind = 'analysis'::text) AND (j.source_revision = m.source_revision))))
  WHERE ((j.status = 'completed'::text) AND (jsonb_typeof((j.result -> 'candidates'::text)) = 'array'::text) AND (jsonb_array_length(
        CASE
            WHEN (jsonb_typeof((j.result -> 'candidates'::text)) = 'array'::text) THEN (j.result -> 'candidates'::text)
            ELSE '[]'::jsonb
        END) > 0) AND (NOT (EXISTS ( SELECT 1
           FROM public.play_sessions live
          WHERE ((live.library_match_id = m.id) AND (COALESCE((live.state ->> 'play_mode'::text), 'competition'::text) = 'competition'::text) AND ((live.state ->> 'phase'::text) <> 'match_over'::text) AND (NOT (((live.state ->> 'match_length'::text) = '0'::text) AND ((live.state ->> 'phase'::text) = 'game_over'::text))))))))
UNION ALL
 SELECT m.id AS match_id,
    ('imported:'::text || (m.id)::text) AS analysis_id,
    'imported'::text AS source,
    'match'::text AS scope,
    NULL::uuid AS job_id,
    m.created_at,
    'completed'::text AS status,
    false AS complete,
    imported.checker_count,
    imported.cube_count,
    imported.engine,
    imported.depth,
    NULL::integer AS game_no,
    NULL::uuid AS position_id
   FROM (public.matches m
     LEFT JOIN LATERAL ( SELECT count(*) FILTER (WHERE (a.kind = 'checker'::text)) AS checker_count,
            count(*) FILTER (WHERE (a.kind = 'cube'::text)) AS cube_count,
            COALESCE(string_agg(DISTINCT NULLIF(concat_ws(' '::text, (a.data ->> 'engine'::text), (a.data ->> 'engine_version'::text)), ''::text), ', '::text ORDER BY NULLIF(concat_ws(' '::text, (a.data ->> 'engine'::text), (a.data ->> 'engine_version'::text)), ''::text)), 'Imported'::text) AS engine,
            string_agg(DISTINCT (a.data ->> 'depth'::text), ', '::text ORDER BY (a.data ->> 'depth'::text)) AS depth
           FROM public.primary_imported_analyses a
          WHERE ((a.match_uuid = m.id) AND (a.kind = ANY (ARRAY['checker'::text, 'cube'::text])) AND public.imported_analysis_has_values(a.data))) imported ON (true))
  WHERE ((EXISTS ( SELECT 1
           FROM public.imported_analyses a
          WHERE ((a.match_uuid = m.id) AND (a.kind = ANY (ARRAY['checker'::text, 'cube'::text])) AND public.imported_analysis_has_values(a.data)))) AND (NOT (EXISTS ( SELECT 1
           FROM public.play_sessions live
          WHERE ((live.library_match_id = m.id) AND (COALESCE((live.state ->> 'play_mode'::text), 'competition'::text) = 'competition'::text) AND ((live.state ->> 'phase'::text) <> 'match_over'::text) AND (NOT (((live.state ->> 'match_length'::text) = '0'::text) AND ((live.state ->> 'phase'::text) = 'game_over'::text))))))));

-- Normalize previously persisted "NeonGammon (native)" labels in benchmarks,
-- jobs, play sessions and learning cards so historical records keep matching
-- time estimates and show the unified name.
CREATE OR REPLACE FUNCTION public.rename_neongammon_native_label() RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    UPDATE public.benchmark_runs
    SET
        engine_name = CASE
            WHEN engine_name = 'NeonGammon (native)' THEN 'NeonGammon'
            ELSE engine_name
        END,
        engine_path = CASE
            WHEN engine_path = 'NeonGammon (native)' THEN 'NeonGammon'
            ELSE engine_path
        END,
        engine_version = CASE
            WHEN engine_version LIKE 'NeonGammon (native)%'
                THEN 'NeonGammon' || substr(engine_version, length('NeonGammon (native)') + 1)
            ELSE engine_version
        END
    WHERE engine_id = 'neongammon'
      AND (
          engine_name = 'NeonGammon (native)'
          OR engine_path = 'NeonGammon (native)'
          OR engine_version LIKE 'NeonGammon (native)%'
      );

    UPDATE public.jobs
    SET result = jsonb_set(
        result,
        '{engine}',
        to_jsonb('NeonGammon' || substr(result ->> 'engine', length('NeonGammon (native)') + 1))
    )
    WHERE engine_snapshot ->> 'engine_id' = 'neongammon'
      AND jsonb_typeof(result) = 'object'
      AND result ->> 'engine' LIKE 'NeonGammon (native)%';

    UPDATE public.learning_cards
    SET payload = jsonb_set(
        payload,
        '{solution,engine}',
        to_jsonb('NeonGammon' || substr(payload #>> '{solution,engine}', length('NeonGammon (native)') + 1))
    )
    WHERE jsonb_typeof(payload -> 'solution') = 'object'
      AND payload #>> '{solution,engine}' LIKE 'NeonGammon (native)%';

    UPDATE public.play_sessions
    SET state = jsonb_set(
        state,
        '{engine,version}',
        to_jsonb('NeonGammon' || substr(state #>> '{engine,version}', length('NeonGammon (native)') + 1))
    )
    WHERE state #>> '{engine,id}' = 'neongammon'
      AND jsonb_typeof(state -> 'engine') = 'object'
      AND state #>> '{engine,version}' LIKE 'NeonGammon (native)%';

    DELETE FROM public.decision_index_matches x
    WHERE EXISTS (
        SELECT 1
        FROM public.jobs j
        WHERE j.match_uuid = x.match_id
          AND j.engine_snapshot ->> 'engine_id' = 'neongammon'
    );
END;
$$;

SELECT public.rename_neongammon_native_label();
