-- NeonGammon (native), internal ID `neongammon`: NeonDojo's Rust port of
-- NeonGammon 4.1.0, run in process from bundled assets. It analyses, plays
-- and duels like the wheel (`bgsage`), at the same verified depths, and
-- shares its thread settings and Top-2 play.
ALTER TABLE app_settings
    DROP CONSTRAINT app_settings_analysis_engine_check,
    ADD CONSTRAINT app_settings_analysis_engine_check
        CHECK (analysis_engine = ANY (ARRAY['gnubg'::text, 'bgsage'::text, 'neongammon'::text])),
    DROP CONSTRAINT app_settings_play_engine_check,
    ADD CONSTRAINT app_settings_play_engine_check
        CHECK (play_engine = ANY (ARRAY['gnubg'::text, 'bgsage'::text, 'neongammon'::text])),
    DROP CONSTRAINT app_settings_play_top_two_profile,
    ADD CONSTRAINT app_settings_play_top_two_profile
        CHECK ((NOT play_top_two) OR ((play_engine = ANY (ARRAY['bgsage'::text, 'neongammon'::text])) AND (play_plies = 2))),
    ADD CONSTRAINT app_settings_neongammon_analysis_depth_check
        CHECK ((analysis_engine <> 'neongammon'::text) OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    ADD CONSTRAINT app_settings_neongammon_play_depth_check
        CHECK ((play_engine <> 'neongammon'::text) OR (play_plies = ANY (ARRAY[1, 2])));

-- Catalog rows of native jobs without a recorded engine name (running or
-- failed) name the native engine instead of falling back to GNU Backgammon.
-- The view is otherwise the baseline's.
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
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'bgsage'::text) THEN 'NeonGammon'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'neongammon'::text) THEN 'NeonGammon (native)'::text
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
          WHERE ((a.job_id = j.id) AND ((j.game_no IS NULL) OR (a.game_no = j.game_no)))) counts ON (true))
  WHERE ((j.status = ANY (ARRAY['completed'::text, 'running'::text, 'failed'::text])) AND ((EXISTS ( SELECT 1
           FROM (public.move_analyses a
             JOIN public.match_analysis_games c ON (((c.job_id = a.job_id) AND (c.game_no = a.game_no))))
          WHERE ((a.job_id = j.id) AND ((j.game_no IS NULL) OR (a.game_no = j.game_no))))) OR (EXISTS ( SELECT 1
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
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'bgsage'::text) THEN 'NeonGammon'::text
            WHEN ((j.engine_snapshot ->> 'engine_id'::text) = 'neongammon'::text) THEN 'NeonGammon (native)'::text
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
