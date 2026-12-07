-- PureTD now supports 4-ply analysis (PureTD native 3-ply threshold-gated cube
-- search via AnalysisPreset::Analysis3PlyCube, with checker plays capped at
-- 3-ply / PureTD native 2-ply). Bot play and duels remain 1-3 ply.
ALTER TABLE public.app_settings
    DROP CONSTRAINT app_settings_puretd_analysis_depth_check,
    ADD CONSTRAINT app_settings_puretd_analysis_depth_check
        CHECK ((analysis_engine <> 'puretd'::text) OR ((analysis_plies >= 1) AND (analysis_plies <= 4)));
