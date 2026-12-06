-- PureTD plays: the playing engine may select it at 1-3 ply (PureTD 0-2 ply),
-- matching its verified play and duel depths.
ALTER TABLE app_settings
    DROP CONSTRAINT app_settings_play_engine_check,
    ADD CONSTRAINT app_settings_play_engine_check
        CHECK (play_engine = ANY (ARRAY['gnubg'::text, 'neongammon'::text, 'tachiai'::text, 'puretd'::text])),
    ADD CONSTRAINT app_settings_puretd_play_depth_check
        CHECK ((play_engine <> 'puretd'::text) OR ((play_plies >= 1) AND (play_plies <= 3)));
