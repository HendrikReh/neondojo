-- TachiAI plays: the playing engine may select it, at the depths the
-- configuration verifies for it (1-4 ply). Other engines keep 1-3 ply.
ALTER TABLE app_settings
    DROP CONSTRAINT app_settings_play_engine_check,
    ADD CONSTRAINT app_settings_play_engine_check
        CHECK (play_engine = ANY (ARRAY['gnubg'::text, 'bgsage'::text, 'neongammon'::text, 'tachiai'::text])),
    DROP CONSTRAINT app_settings_play_plies_check,
    ADD CONSTRAINT app_settings_play_plies_check
        CHECK ((play_plies >= 1) AND ((play_plies <= 3) OR ((play_engine = 'tachiai'::text) AND (play_plies <= 4)))),
    ADD CONSTRAINT app_settings_tachiai_play_depth_check
        CHECK ((play_engine <> 'tachiai'::text) OR ((play_plies >= 1) AND (play_plies <= 4)));
