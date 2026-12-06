-- Tighten legacy configuration and job/checkpoint invariants (issue #540):
-- 1. Drop unused configuration_state.legacy_preferences_imported and seed the
--    default 'Standard' profile + configuration_state row directly.
-- 2. Require jobs.engine_snapshot NOT NULL and drop the legacy 'legacy' default
--    on jobs.engine_config.
-- 3. Require match_analysis_games.summary NOT NULL.

ALTER TABLE public.configuration_state
    DROP COLUMN legacy_preferences_imported;

INSERT INTO public.configuration_profiles (id, name, name_key, configuration)
SELECT
    '00000000-0000-0000-0000-000000000001'::uuid,
    'Standard',
    'standard',
    '{
      "schema_version": 1,
      "general": {
        "player_name": "",
        "locale": "en",
        "play_sounds": true
      },
      "analysis": {
        "engine": "neongammon",
        "plies": 3,
        "scope": "game",
        "search_filter": "engine_default",
        "error_thresholds": {
          "questionable": 0.005,
          "error": 0.02,
          "blunder": 0.08,
          "large_blunder": 0.12
        }
      },
      "play": {
        "engine": "neongammon",
        "plies": 1,
        "top_two": false,
        "default_mode": "coach",
        "tutor_threshold": 0.04,
        "training_auto_analysis": true,
        "human_player": 0,
        "match_length": 7
      },
      "appearance": {
        "ui_theme": "graphite",
        "mode": "system",
        "board_theme": "forest",
        "checker_theme": null,
        "dice_theme": "match-board",
        "cube_theme": null,
        "move_preview_arrow_color": "orange",
        "move_preview_arrow_opacity": 100,
        "bearoff_direction": "right",
        "board_view": "arrows",
        "analysis_board_width": null,
        "analysis_overview_board_width": null,
        "analysis_errors_board_width": null,
        "analysis_statistics_board_width": null,
        "analysis_notes_board_width": null
      },
      "opening_book": {
        "provider": "automatic",
        "path": "",
        "xg_path": ""
      },
      "library": {
        "database_id": "",
        "filters": {
          "q": "",
          "player": "",
          "date_from": "",
          "date_to": "",
          "date_field": "played",
          "tag": "",
          "comment": "",
          "position_id": "",
          "tournament": "",
          "round": "",
          "match_name": "",
          "match_type": "",
          "result": "",
          "match_points_min": "",
          "match_points_max": ""
        },
        "sort": "created_at",
        "direction": "desc",
        "visible_columns": [
          "id",
          "white",
          "white_pr",
          "black",
          "black_pr",
          "play_mode",
          "match_length",
          "score",
          "played_at",
          "created_at",
          "tournament",
          "position_count",
          "analysis_status",
          "tags",
          "comment"
        ],
        "column_order": [
          "id",
          "white",
          "white_pr",
          "black",
          "black_pr",
          "play_mode",
          "match_length",
          "score",
          "played_at",
          "created_at",
          "tournament",
          "position_count",
          "analysis_status",
          "tags",
          "comment"
        ],
        "column_widths": null
      },
      "positions": {
        "definition": {
          "schema_version": 1,
          "sort": "match"
        },
        "show_played": false,
        "column_widths": null,
        "visible_columns": [
          "origin",
          "game",
          "ply",
          "player",
          "dice",
          "score",
          "loss"
        ]
      },
      "learning": {
        "deck_id": "__all__",
        "filters": {
          "q": "",
          "player": "",
          "tag": "",
          "comment": "",
          "position_id": "",
          "kind": "",
          "status": ""
        },
        "generation": {
          "min_loss": 0.04,
          "player": ""
        }
      },
      "annotations": {
        "filters": null
      },
      "review": {
        "player": "",
        "kind": "",
        "severity": "",
        "errors_only": true
      }
    }'::jsonb
WHERE NOT EXISTS (SELECT 1 FROM public.configuration_state)
ON CONFLICT (name_key) DO NOTHING;

INSERT INTO public.configuration_state (singleton, active_profile_id, current_configuration)
SELECT true, p.id, p.configuration
FROM public.configuration_profiles p
WHERE p.name_key = 'standard'
  AND NOT EXISTS (SELECT 1 FROM public.configuration_state);

DELETE FROM public.jobs
WHERE engine_snapshot IS NULL;

ALTER TABLE public.jobs
    ALTER COLUMN engine_snapshot SET NOT NULL,
    ALTER COLUMN engine_config DROP DEFAULT;

DELETE FROM public.match_analysis_games
WHERE summary IS NULL;

ALTER TABLE public.match_analysis_games
    ALTER COLUMN summary SET NOT NULL;
