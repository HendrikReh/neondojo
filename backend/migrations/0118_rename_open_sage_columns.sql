-- Rename residual open_sage thread columns and check constraints on app_settings.
ALTER TABLE app_settings
    RENAME COLUMN open_sage_threads TO neongammon_threads;

ALTER TABLE app_settings
    RENAME COLUMN open_sage_play_threads TO neongammon_play_threads;

ALTER TABLE app_settings
    RENAME CONSTRAINT app_settings_open_sage_threads_check TO app_settings_neongammon_threads_check;

ALTER TABLE app_settings
    RENAME CONSTRAINT app_settings_open_sage_play_threads_check TO app_settings_neongammon_play_threads_check;
