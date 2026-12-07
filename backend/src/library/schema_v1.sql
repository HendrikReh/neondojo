-- NeonDojo main library, schema version 1.
--
-- One table per PostgreSQL table at migration 0108, with the same names,
-- columns and constraints. Column encodings follow `sqlite_store::codec`:
--
--   uuid         BLOB, 16 bytes          timestamptz  INTEGER, UTC microseconds
--   boolean      INTEGER, 0 or 1         date         TEXT, YYYY-MM-DD
--   jsonb        TEXT, valid JSON        text[]       TEXT, JSON array
--   board        BLOB, 26 signed bytes   dice         die1 and die2
--
-- The store supplies identifiers and instants, so those columns carry no
-- default. `nd_*` functions are registered on every connection by
-- `library::functions`; their results are stored in generated columns and
-- indexes, so their behavior is part of this file format.
--
-- Version 1 stays editable until the cutover release. Views, triggers and
-- search indexes arrive with the area that owns them.

-- Numbers that PostgreSQL drew from sequences and that are not a rowid.
-- `value` is the last number handed out.
CREATE TABLE counters (
    name TEXT NOT NULL,
    value INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (name),
    CONSTRAINT counters_value_check CHECK (value >= 0)
) STRICT, WITHOUT ROWID;
INSERT INTO counters (name) VALUES ('benchmark_runs.queue_no'), ('matches.match_no');

CREATE TABLE analysis_selections (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    source_revision INTEGER NOT NULL DEFAULT 0,
    analysis_id TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (match_id),
    CONSTRAINT analysis_selections_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT analysis_selections_analysis_id_check CHECK ((analysis_id GLOB 'job:*' AND length(analysis_id) = 40 AND substr(analysis_id, 5) NOT GLOB '*[^0-9a-f-]*') OR (analysis_id GLOB 'imported:*' AND length(analysis_id) = 45 AND substr(analysis_id, 10) NOT GLOB '*[^0-9a-f-]*')),
    CONSTRAINT analysis_selections_source_revision_check CHECK (source_revision >= 0)
) STRICT;
CREATE INDEX analysis_selections_lookup ON analysis_selections (match_id, analysis_id, source_revision);

CREATE TABLE anki_auto_sync (
    deck_id BLOB NOT NULL CHECK (length(deck_id) = 16),
    link_id BLOB NOT NULL CHECK (length(link_id) = 16),
    profile TEXT NOT NULL,
    collection_key TEXT NOT NULL,
    next_attempt_at INTEGER NOT NULL,
    last_synced_at INTEGER,
    last_received_at INTEGER,
    last_outcome TEXT,
    received_reviews INTEGER NOT NULL DEFAULT 0,
    sent_reviews INTEGER NOT NULL DEFAULT 0,
    last_problem TEXT,
    paused INTEGER NOT NULL DEFAULT 0 CHECK (paused IN (0, 1)),
    running_until INTEGER,
    PRIMARY KEY (deck_id),
    CONSTRAINT anki_auto_sync_deck_id_fkey FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE CASCADE,
    CONSTRAINT anki_auto_sync_last_outcome_check CHECK (last_outcome IN ('synced', 'no_matches', 'failed')),
    CONSTRAINT anki_auto_sync_last_problem_check CHECK (last_problem IN ('unreachable', 'invalid_deck', 'conflict', 'timeout', 'anki_error', 'internal_error')),
    CONSTRAINT anki_auto_sync_received_reviews_check CHECK (received_reviews >= 0),
    CONSTRAINT anki_auto_sync_sent_reviews_check CHECK (sent_reviews >= 0)
) STRICT;
CREATE INDEX anki_auto_sync_due ON anki_auto_sync (collection_key, next_attempt_at, deck_id);

CREATE TABLE anki_card_faces (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    package TEXT NOT NULL,
    css TEXT NOT NULL,
    front TEXT NOT NULL,
    back TEXT NOT NULL,
    template_number INTEGER NOT NULL,
    PRIMARY KEY (card_id),
    CONSTRAINT anki_card_faces_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT anki_card_faces_template_number_check CHECK (template_number > 0)
) STRICT;

-- A package hash namespaces Anki's source IDs. Several packages can reuse an
-- ID for different definitions. Rendered-only cards acquire a source on re-import.
CREATE TABLE anki_source_packages (
    package TEXT NOT NULL PRIMARY KEY
) STRICT;

CREATE TABLE anki_note_types (
    package TEXT NOT NULL,
    source_id INTEGER NOT NULL,
    definition TEXT NOT NULL CHECK (json_type(definition) = 'object'),
    PRIMARY KEY (package, source_id),
    FOREIGN KEY (package) REFERENCES anki_source_packages(package)
) STRICT;

-- Modern packages store additional settings in protobuf, including unknown
-- fields. Keep their original bytes for each part alongside the JSON projection.
CREATE TABLE anki_note_type_configs (
    package TEXT NOT NULL,
    model_id INTEGER NOT NULL,
    part TEXT NOT NULL CHECK (part IN ('model', 'field', 'template')),
    ordinal INTEGER NOT NULL,
    name TEXT NOT NULL,
    modified_secs INTEGER,
    usn INTEGER,
    config BLOB NOT NULL,
    PRIMARY KEY (package, model_id, part, ordinal),
    FOREIGN KEY (package) REFERENCES anki_source_packages(package)
) STRICT;

CREATE TABLE anki_notes (
    package TEXT NOT NULL,
    guid TEXT NOT NULL,
    source_id INTEGER NOT NULL,
    model_id INTEGER NOT NULL,
    modified_secs INTEGER NOT NULL,
    usn INTEGER NOT NULL,
    checksum INTEGER NOT NULL,
    flags INTEGER NOT NULL,
    sort_value ANY NOT NULL,
    data TEXT NOT NULL,
    tags TEXT NOT NULL,
    fields TEXT NOT NULL,
    PRIMARY KEY (package, guid),
    UNIQUE (package, source_id),
    FOREIGN KEY (package, model_id) REFERENCES anki_note_types(package, source_id)
) STRICT;
CREATE INDEX anki_notes_model ON anki_notes(package, model_id);

CREATE TABLE anki_card_notes (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    package TEXT NOT NULL,
    guid TEXT NOT NULL,
    FOREIGN KEY (package, guid) REFERENCES anki_notes(package, guid)
) STRICT;
CREATE INDEX anki_card_notes_note ON anki_card_notes(package, guid);

CREATE TABLE anki_media (
    package TEXT NOT NULL,
    name TEXT NOT NULL,
    content_type TEXT NOT NULL,
    content BLOB NOT NULL,
    PRIMARY KEY (package, name)
) STRICT;

CREATE TABLE anki_received_reviews (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    review_id INTEGER NOT NULL,
    rating TEXT NOT NULL,
    PRIMARY KEY (card_id, review_id),
    CONSTRAINT anki_received_reviews_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT anki_received_reviews_rating_check CHECK (rating IN ('again', 'hard', 'good', 'easy')),
    CONSTRAINT anki_received_reviews_review_id_check CHECK (review_id > 0)
) STRICT;

CREATE TABLE anki_review_exports (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    request_id BLOB NOT NULL CHECK (length(request_id) = 16),
    review_id INTEGER NOT NULL,
    PRIMARY KEY (card_id, request_id),
    CONSTRAINT anki_review_exports_review_id_key UNIQUE (review_id),
    CONSTRAINT anki_review_exports_card_id_request_id_fkey FOREIGN KEY (card_id, request_id) REFERENCES card_reviews(card_id, request_id) ON DELETE CASCADE,
    CONSTRAINT anki_review_exports_review_id_check CHECK (review_id > 0)
) STRICT;

CREATE TABLE anki_source_decks (
    source_name TEXT NOT NULL,
    deck_id BLOB NOT NULL CHECK (length(deck_id) = 16),
    PRIMARY KEY (source_name),
    CONSTRAINT anki_source_decks_deck_id_key UNIQUE (deck_id),
    CONSTRAINT anki_source_decks_deck_id_fkey FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE anki_sync_history (
    id BLOB NOT NULL CHECK (length(id) = 16),
    deck_id BLOB NOT NULL CHECK (length(deck_id) = 16),
    profile TEXT NOT NULL,
    finished_at INTEGER NOT NULL,
    received_reviews INTEGER NOT NULL,
    sent_reviews INTEGER NOT NULL,
    outcome TEXT NOT NULL,
    problem TEXT,
    error_detail TEXT,
    resolved_at INTEGER,
    PRIMARY KEY (id),
    CONSTRAINT anki_sync_history_deck_id_fkey FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE CASCADE,
    CONSTRAINT anki_sync_history_check CHECK ((outcome = 'failed') = ((problem IS NOT NULL) AND (error_detail IS NOT NULL))),
    CONSTRAINT anki_sync_history_check1 CHECK ((resolved_at IS NULL) OR ((outcome = 'failed') AND (resolved_at >= finished_at))),
    CONSTRAINT anki_sync_history_error_detail_check CHECK (length(error_detail) <= 300),
    CONSTRAINT anki_sync_history_outcome_check CHECK (outcome IN ('synced', 'no_matches', 'failed')),
    CONSTRAINT anki_sync_history_problem_check CHECK (problem IN ('unreachable', 'invalid_deck', 'conflict', 'timeout', 'anki_error', 'internal_error')),
    CONSTRAINT anki_sync_history_received_reviews_check CHECK (received_reviews >= 0),
    CONSTRAINT anki_sync_history_sent_reviews_check CHECK (sent_reviews >= 0)
) STRICT;
CREATE INDEX anki_sync_history_recent ON anki_sync_history (deck_id, finished_at DESC, id DESC);

CREATE TABLE annotations (
    id BLOB NOT NULL CHECK (length(id) = 16),
    match_uuid BLOB CHECK (length(match_uuid) = 16),
    position_uuid BLOB CHECK (length(position_uuid) = 16),
    tags TEXT NOT NULL DEFAULT '[]' CHECK (json_type(tags) = 'array'),
    comment TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    search_text TEXT NOT NULL DEFAULT '',
    game_uuid BLOB CHECK (length(game_uuid) = 16),
    move_uuid BLOB CHECK (length(move_uuid) = 16),
    target_kind TEXT GENERATED ALWAYS AS (CASE WHEN (match_uuid IS NOT NULL) THEN 'match' WHEN (position_uuid IS NOT NULL) THEN 'position' WHEN (game_uuid IS NOT NULL) THEN 'game' ELSE 'move' END) STORED,
    target_id BLOB GENERATED ALWAYS AS (COALESCE(match_uuid, position_uuid, game_uuid, move_uuid)) STORED,
    PRIMARY KEY (id),
    CONSTRAINT annotations_target_kind_target_id_key UNIQUE (target_kind, target_id),
    CONSTRAINT annotations_game_uuid_fkey FOREIGN KEY (game_uuid) REFERENCES match_games(id) ON DELETE CASCADE,
    CONSTRAINT annotations_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT annotations_move_uuid_fkey FOREIGN KEY (move_uuid) REFERENCES match_moves(id) ON DELETE CASCADE,
    CONSTRAINT annotations_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE CASCADE,
    CONSTRAINT annotations_comment_check CHECK (length(comment) <= 20000),
    CONSTRAINT annotations_one_target CHECK ((match_uuid IS NOT NULL) + (position_uuid IS NOT NULL) + (game_uuid IS NOT NULL) + (move_uuid IS NOT NULL) = 1),
    CONSTRAINT annotations_tags_check CHECK (json_array_length(tags) <= 30),
    CONSTRAINT annotations_version_check CHECK (version > 0)
) STRICT;
CREATE INDEX annotations_game ON annotations (game_uuid) WHERE game_uuid IS NOT NULL;
CREATE INDEX annotations_match ON annotations (match_uuid) WHERE match_uuid IS NOT NULL;
CREATE INDEX annotations_move ON annotations (move_uuid) WHERE move_uuid IS NOT NULL;
CREATE INDEX annotations_position ON annotations (position_uuid) WHERE position_uuid IS NOT NULL;

CREATE TABLE app_settings (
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
    CONSTRAINT app_settings_analysis_engine_check CHECK (analysis_engine IN ('gnubg', 'neongammon', 'tachiai', 'puretd')),
    CONSTRAINT app_settings_analysis_plies_check CHECK ((analysis_plies >= 1) AND (analysis_plies <= 5)),
    CONSTRAINT app_settings_bearoff_direction_check CHECK (bearoff_direction IN ('right', 'left')),
    CONSTRAINT app_settings_default_play_mode_check CHECK (default_play_mode IN ('competition', 'training', 'coach', 'tutor')),
    CONSTRAINT app_settings_gnubg_play_threads_check CHECK (gnubg_play_threads >= 1),
    CONSTRAINT app_settings_gnubg_threads_check CHECK (gnubg_threads >= 1),
    CONSTRAINT app_settings_neongammon_play_threads_check CHECK (neongammon_play_threads >= 2),
    CONSTRAINT app_settings_neongammon_threads_check CHECK (neongammon_threads >= 2),
    CONSTRAINT app_settings_parallel_analysis_jobs_check CHECK (parallel_analysis_jobs >= 1),
    CONSTRAINT app_settings_play_engine_check CHECK (play_engine IN ('gnubg', 'neongammon', 'tachiai', 'puretd')),
    CONSTRAINT app_settings_play_plies_check CHECK ((play_plies >= 1) AND ((play_plies <= 3) OR ((play_engine = 'tachiai') AND (play_plies <= 4)))),
    CONSTRAINT app_settings_play_top_two_profile CHECK ((NOT play_top_two) OR ((play_engine = 'neongammon') AND (play_plies = 2))),
    CONSTRAINT app_settings_neongammon_analysis_depth_check CHECK ((analysis_engine <> 'neongammon') OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_neongammon_play_depth_check CHECK ((play_engine <> 'neongammon') OR (play_plies IN (1, 2))),
    CONSTRAINT app_settings_tachiai_analysis_depth_check CHECK ((analysis_engine <> 'tachiai') OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_tachiai_play_depth_check CHECK ((play_engine <> 'tachiai') OR ((play_plies >= 1) AND (play_plies <= 4))),
    CONSTRAINT app_settings_puretd_analysis_depth_check CHECK ((analysis_engine <> 'puretd') OR ((analysis_plies >= 1) AND (analysis_plies <= 4))),
    CONSTRAINT app_settings_puretd_play_depth_check CHECK ((play_engine <> 'puretd') OR ((play_plies >= 1) AND (play_plies <= 3))),
    CONSTRAINT app_settings_singleton_check CHECK (singleton),
    CONSTRAINT app_settings_tutor_threshold_check CHECK ((tutor_threshold > 0) AND (tutor_threshold <= 1)),
    CONSTRAINT app_settings_version_check CHECK (version >= 0)
) STRICT;

CREATE TABLE benchmark_machine (
    singleton INTEGER NOT NULL DEFAULT 1 CHECK (singleton IN (0, 1)),
    id BLOB NOT NULL CHECK (length(id) = 16),
    PRIMARY KEY (singleton),
    CONSTRAINT benchmark_machine_id_key UNIQUE (id),
    CONSTRAINT benchmark_machine_singleton_check CHECK (singleton)
) STRICT;

CREATE TABLE benchmark_runs (
    id BLOB NOT NULL CHECK (length(id) = 16),
    queue_no INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    created_at INTEGER NOT NULL,
    started_at INTEGER,
    finished_at INTEGER,
    machine TEXT NOT NULL CHECK (json_valid(machine)),
    engine_id TEXT NOT NULL,
    engine_name TEXT NOT NULL,
    engine_version TEXT NOT NULL,
    engine_path TEXT NOT NULL,
    plies INTEGER NOT NULL,
    reference TEXT CHECK (json_valid(reference)),
    protocol TEXT CHECK (json_valid(protocol)),
    reference_sgf TEXT,
    total_elapsed_ms REAL,
    average_move_ms REAL,
    completed_games INTEGER NOT NULL DEFAULT 0,
    analyzed_moves INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    worker_token BLOB CHECK (length(worker_token) = 16),
    lease_until INTEGER,
    play_reference TEXT CHECK (json_valid(play_reference)),
    completed_turns INTEGER NOT NULL DEFAULT 0,
    average_turn_ms REAL,
    engine_snapshot TEXT CHECK (json_valid(engine_snapshot)),
    startup_elapsed_ms REAL,
    PRIMARY KEY (id),
    CONSTRAINT benchmark_runs_queue_no_key UNIQUE (queue_no),
    CONSTRAINT benchmark_result CHECK (((status = 'completed') AND (finished_at IS NOT NULL) AND (total_elapsed_ms IS NOT NULL) AND (total_elapsed_ms > 0) AND (total_elapsed_ms < 9e999) AND (((play_reference IS NULL) AND (completed_games = 10) AND (analyzed_moves = 460) AND (average_move_ms IS NOT NULL) AND (average_move_ms > 0) AND (average_move_ms < 9e999)) OR ((play_reference IS NOT NULL) AND (completed_turns = ((play_reference ->> 'total_turns'))) AND (average_turn_ms IS NOT NULL) AND (average_turn_ms > 0) AND (average_turn_ms < 9e999)))) OR ((status <> 'completed') AND (total_elapsed_ms IS NULL) AND (average_move_ms IS NULL) AND (average_turn_ms IS NULL))),
    CONSTRAINT benchmark_runs_analyzed_moves_check CHECK ((analyzed_moves >= 0) AND (analyzed_moves <= 460)),
    CONSTRAINT benchmark_runs_completed_games_check CHECK ((completed_games >= 0) AND (completed_games <= 10)),
    CONSTRAINT benchmark_runs_plies_check CHECK ((plies >= 1) AND (plies <= 5)),
    CONSTRAINT benchmark_runs_startup_elapsed_ms_check CHECK (startup_elapsed_ms >= 0),
    CONSTRAINT benchmark_runs_status_check CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
    CONSTRAINT benchmark_workload CHECK (((play_reference IS NULL) AND (reference IS NOT NULL) AND (protocol IS NOT NULL) AND (reference_sgf IS NOT NULL) AND (completed_turns = 0) AND (average_turn_ms IS NULL)) OR ((play_reference IS NOT NULL) AND (reference IS NULL) AND (protocol IS NULL) AND (reference_sgf IS NULL) AND ((plies >= 1) AND (plies <= 4)) AND (completed_games = 0) AND (analyzed_moves = 0) AND (average_move_ms IS NULL) AND (((play_reference ->> 'total_turns')) IS NOT NULL) AND ((completed_turns >= 0) AND (completed_turns <= ((play_reference ->> 'total_turns'))))))
) STRICT;
CREATE UNIQUE INDEX benchmark_one_running ON benchmark_runs (status) WHERE status = 'running';
CREATE INDEX benchmark_runs_history ON benchmark_runs (created_at DESC, queue_no DESC);
CREATE INDEX benchmark_runs_queue ON benchmark_runs (created_at, queue_no) WHERE status = 'queued';

CREATE TABLE card_practice_items (
    round_id BLOB NOT NULL CHECK (length(round_id) = 16),
    pass INTEGER NOT NULL,
    ordinal INTEGER NOT NULL,
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    answered_by BLOB CHECK (length(answered_by) = 16),
    submitted TEXT CHECK (json_valid(submitted)),
    result TEXT CHECK (json_valid(result)),
    marked INTEGER NOT NULL DEFAULT 0 CHECK (marked IN (0, 1)),
    advanced INTEGER NOT NULL DEFAULT 0 CHECK (advanced IN (0, 1)),
    question TEXT CHECK (json_valid(question)),
    diagnosis TEXT,
    lesson TEXT,
    PRIMARY KEY (round_id, pass, ordinal),
    CONSTRAINT card_practice_items_round_id_pass_card_id_key UNIQUE (round_id, pass, card_id),
    CONSTRAINT card_practice_items_round_id_fkey FOREIGN KEY (round_id) REFERENCES card_practice_rounds(id) ON DELETE CASCADE,
    CONSTRAINT card_practice_items_check CHECK ((answered_by IS NULL) = (result IS NULL)),
    CONSTRAINT card_practice_items_check1 CHECK ((NOT marked) OR (result IS NOT NULL)),
    CONSTRAINT card_practice_items_ordinal_check CHECK (ordinal >= 0),
    CONSTRAINT card_practice_items_pass_check CHECK (pass IN (1, 2))
) STRICT;

CREATE TABLE card_practice_rounds (
    id BLOB NOT NULL CHECK (length(id) = 16),
    version INTEGER NOT NULL DEFAULT 0,
    pass INTEGER NOT NULL DEFAULT 1,
    transfer TEXT CHECK (json_valid(transfer)),
    completed_at INTEGER,
    started_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT card_practice_rounds_pass_check CHECK (pass IN (1, 2)),
    CONSTRAINT card_practice_rounds_version_check CHECK (version >= 0)
) STRICT;

CREATE TABLE card_reviews (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    request_id BLOB NOT NULL CHECK (length(request_id) = 16),
    session_id BLOB NOT NULL CHECK (length(session_id) = 16),
    rating TEXT NOT NULL,
    result TEXT NOT NULL CHECK (json_valid(result)),
    reviewed_at INTEGER NOT NULL,
    PRIMARY KEY (card_id, request_id),
    CONSTRAINT card_reviews_session_id_key UNIQUE (session_id),
    CONSTRAINT card_reviews_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT card_reviews_session_id_fkey FOREIGN KEY (session_id) REFERENCES review_sessions(id),
    CONSTRAINT card_reviews_rating_check CHECK (rating IN ('again', 'hard', 'good', 'easy'))
) STRICT;
CREATE INDEX card_reviews_history ON card_reviews (card_id, reviewed_at);

CREATE TABLE card_topics (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    filter TEXT NOT NULL CHECK (json_valid(filter)),
    PRIMARY KEY (id),
    CONSTRAINT card_topics_name_check CHECK ((length(name) >= 1) AND (length(name) <= 120))
) STRICT;
CREATE UNIQUE INDEX card_topics_name ON card_topics (nd_lower(name));

CREATE TABLE configuration_profiles (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    name_key TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1,
    configuration TEXT NOT NULL CHECK (json_valid(configuration)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT configuration_profiles_name_key_key UNIQUE (name_key),
    CONSTRAINT configuration_profiles_configuration_check CHECK (json_type(configuration) = 'object'),
    CONSTRAINT configuration_profiles_name_check CHECK ((length(name) >= 1) AND (length(name) <= 80)),
    CONSTRAINT configuration_profiles_revision_check CHECK (revision > 0)
) STRICT;

CREATE TABLE configuration_state (
    singleton INTEGER NOT NULL DEFAULT 1 CHECK (singleton IN (0, 1)),
    revision INTEGER NOT NULL DEFAULT 1,
    active_profile_id BLOB NOT NULL CHECK (length(active_profile_id) = 16),
    current_configuration TEXT NOT NULL CHECK (json_valid(current_configuration)),
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (singleton),
    CONSTRAINT configuration_state_active_profile_id_fkey FOREIGN KEY (active_profile_id) REFERENCES configuration_profiles(id) ON DELETE RESTRICT,
    CONSTRAINT configuration_state_current_configuration_check CHECK (json_type(current_configuration) = 'object'),
    CONSTRAINT configuration_state_revision_check CHECK (revision > 0),
    CONSTRAINT configuration_state_singleton_check CHECK (singleton)
) STRICT;

CREATE TABLE databases (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 1,
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    collection_only INTEGER NOT NULL DEFAULT 0 CHECK (collection_only IN (0, 1)),
    is_system INTEGER GENERATED ALWAYS AS (is_default OR (id IN (x'00000000000000000000000000000003', x'00000000000000000000000000000004', x'00000000000000000000000000000005'))) STORED,
    PRIMARY KEY (id),
    CONSTRAINT databases_collection_identity CHECK ((collection_only = (id = x'00000000000000000000000000000002')) AND (NOT (collection_only AND is_default))),
    CONSTRAINT databases_description_check CHECK (length(description) <= 2000),
    CONSTRAINT databases_engine_duels_name CHECK ((id <> x'00000000000000000000000000000005') OR (name = 'Engine Duels')),
    CONSTRAINT databases_name_check CHECK ((length(trim(name)) >= 1) AND (length(trim(name)) <= 120)),
    CONSTRAINT databases_paused_matches_name CHECK ((id <> x'00000000000000000000000000000004') OR (name = 'Paused Matches')),
    CONSTRAINT databases_system_names CHECK (((NOT is_default) OR (name = 'Unsorted')) AND ((id <> x'00000000000000000000000000000003') OR (name = 'Bot Matches'))),
    CONSTRAINT databases_version_check CHECK (version > 0)
) STRICT;
CREATE UNIQUE INDEX databases_single_default ON databases (is_default) WHERE is_default;
-- databases_protect_system: the built-in collections keep their identity.
CREATE TRIGGER databases_protect_system_delete BEFORE DELETE ON databases
    WHEN OLD.is_system
    BEGIN SELECT RAISE(ABORT, 'System databases cannot be deleted'); END;
CREATE TRIGGER databases_protect_system_update BEFORE UPDATE OF id, is_default ON databases
    WHEN OLD.is_system AND (NEW.id <> OLD.id OR NEW.is_default <> OLD.is_default)
    BEGIN SELECT RAISE(ABORT, 'System database identities cannot be changed'); END;

CREATE TABLE decision_index (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    seq INTEGER NOT NULL,
    game_no INTEGER NOT NULL,
    decision_no INTEGER NOT NULL,
    player_name TEXT NOT NULL,
    question_kind TEXT NOT NULL,
    game_plan TEXT NOT NULL,
    opportunity TEXT,
    mistake_kind TEXT NOT NULL,
    equity_loss REAL NOT NULL,
    match_length INTEGER NOT NULL,
    away_own INTEGER,
    away_opponent INTEGER,
    cube_value INTEGER NOT NULL,
    cube_owner TEXT NOT NULL,
    played_on TEXT NOT NULL CHECK (played_on IS date(played_on)),
    hit TEXT NOT NULL CHECK (json_valid(hit)),
    PRIMARY KEY (match_id, seq),
    CONSTRAINT decision_index_match_id_fkey FOREIGN KEY (match_id) REFERENCES decision_index_matches(match_id) ON DELETE CASCADE,
    CONSTRAINT decision_index_cube_owner_check CHECK (cube_owner IN ('self', 'opponent', 'centered')),
    CONSTRAINT decision_index_question_kind_check CHECK (question_kind IN ('checker', 'cube_offer', 'cube_response'))
) STRICT;
CREATE INDEX decision_index_player_group ON decision_index (player_name, game_plan, mistake_kind);
CREATE INDEX decision_index_player_loss ON decision_index (player_name, equity_loss DESC, match_id, game_no, decision_no, seq, question_kind, mistake_kind, game_plan, away_own, away_opponent, cube_value, cube_owner);

CREATE TABLE decision_index_matches (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    fingerprint TEXT NOT NULL,
    indexed_at INTEGER NOT NULL,
    PRIMARY KEY (match_id),
    CONSTRAINT decision_index_matches_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE deck_cards (
    deck_id BLOB NOT NULL CHECK (length(deck_id) = 16),
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    PRIMARY KEY (deck_id, card_id),
    CONSTRAINT deck_cards_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT deck_cards_deck_id_fkey FOREIGN KEY (deck_id) REFERENCES decks(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX deck_cards_card ON deck_cards (card_id);

CREATE TABLE decks (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    version INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    CONSTRAINT decks_name_check CHECK ((length(name) >= 1) AND (length(name) <= 120)),
    CONSTRAINT decks_version_check CHECK (version >= 0)
) STRICT;

CREATE TABLE engine_match_game_checkpoints (
    run_id BLOB NOT NULL CHECK (length(run_id) = 16),
    unit_index INTEGER NOT NULL,
    game_number INTEGER NOT NULL,
    sgf_prefix_bytes INTEGER NOT NULL,
    sgf_suffix TEXT NOT NULL,
    state BLOB NOT NULL,
    PRIMARY KEY (run_id, unit_index, game_number),
    CONSTRAINT engine_match_game_checkpoints_run_id_fkey FOREIGN KEY (run_id) REFERENCES engine_match_runs(id) ON DELETE CASCADE,
    CONSTRAINT engine_match_game_checkpoints_game_number_check CHECK ((game_number >= 1) AND (game_number <= 1000)),
    CONSTRAINT engine_match_game_checkpoints_sgf_prefix_bytes_check CHECK (sgf_prefix_bytes >= 0),
    CONSTRAINT engine_match_game_checkpoints_unit_index_check CHECK ((unit_index >= 0) AND (unit_index <= 1999))
) STRICT;

CREATE TABLE engine_match_progress (
    run_id BLOB NOT NULL CHECK (length(run_id) = 16),
    lease_token BLOB NOT NULL CHECK (length(lease_token) = 16),
    unit_number INTEGER NOT NULL,
    game_number INTEGER NOT NULL,
    completed_games INTEGER NOT NULL,
    score_a INTEGER NOT NULL,
    score_b INTEGER NOT NULL,
    estimated_remaining_seconds INTEGER,
    PRIMARY KEY (run_id),
    CONSTRAINT engine_match_progress_run_id_fkey FOREIGN KEY (run_id) REFERENCES engine_match_runs(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE engine_match_results (
    run_id BLOB NOT NULL CHECK (length(run_id) = 16),
    match_index INTEGER NOT NULL,
    seed BLOB NOT NULL CHECK (length(seed) = 16),
    score_a INTEGER NOT NULL,
    score_b INTEGER NOT NULL,
    games INTEGER NOT NULL,
    sgf TEXT NOT NULL,
    cpu_us_a INTEGER,
    wall_us_a INTEGER,
    moves_a INTEGER,
    cpu_us_b INTEGER,
    wall_us_b INTEGER,
    moves_b INTEGER,
    outcomes TEXT CHECK (json_type(outcomes) = 'array'),
    PRIMARY KEY (run_id, match_index),
    CONSTRAINT engine_match_results_run_id_fkey FOREIGN KEY (run_id) REFERENCES engine_match_runs(id) ON DELETE CASCADE,
    CONSTRAINT engine_match_results_check CHECK ((score_b >= 0) AND ((outcomes IS NOT NULL) OR (score_a <> score_b))),
    CONSTRAINT engine_match_results_cost_a CHECK (((cpu_us_a IS NULL) AND (wall_us_a IS NULL) AND (moves_a IS NULL)) OR ((cpu_us_a >= 0) AND (wall_us_a >= 0) AND (moves_a >= 0))),
    CONSTRAINT engine_match_results_cost_b CHECK (((cpu_us_b IS NULL) AND (wall_us_b IS NULL) AND (moves_b IS NULL)) OR ((cpu_us_b >= 0) AND (wall_us_b >= 0) AND (moves_b >= 0))),
    CONSTRAINT engine_match_results_games_check CHECK (games > 0),
    CONSTRAINT engine_match_results_match_index_check CHECK (match_index >= 0),
    CONSTRAINT engine_match_results_outcomes CHECK ((outcomes IS NULL) OR ((json_array_length(outcomes) = 6) AND (outcomes ->> 0) >= 0 AND (outcomes ->> 1) >= 0 AND (outcomes ->> 2) >= 0 AND (outcomes ->> 3) >= 0 AND (outcomes ->> 4) >= 0 AND (outcomes ->> 5) >= 0 AND typeof(outcomes ->> 0) = 'integer' AND typeof(outcomes ->> 1) = 'integer' AND typeof(outcomes ->> 2) = 'integer' AND typeof(outcomes ->> 3) = 'integer' AND typeof(outcomes ->> 4) = 'integer' AND typeof(outcomes ->> 5) = 'integer' AND (score_a = (outcomes ->> 0) + 2 * (outcomes ->> 1) + 3 * (outcomes ->> 2)) AND (score_b = (outcomes ->> 3) + 2 * (outcomes ->> 4) + 3 * (outcomes ->> 5)) AND (games = (outcomes ->> 0) + (outcomes ->> 1) + (outcomes ->> 2) + (outcomes ->> 3) + (outcomes ->> 4) + (outcomes ->> 5)))),
    CONSTRAINT engine_match_results_score_a_check CHECK (score_a >= 0),
    CONSTRAINT engine_match_results_sgf_check CHECK (sgf <> '')
) STRICT;

CREATE TABLE engine_match_runs (
    id BLOB NOT NULL CHECK (length(id) = 16),
    configuration TEXT NOT NULL CHECK (json_valid(configuration)),
    engines TEXT NOT NULL CHECK (json_valid(engines)),
    dice_version TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued',
    total_matches INTEGER NOT NULL,
    completed_matches INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_token BLOB CHECK (length(lease_token) = 16),
    lease_until INTEGER,
    error TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT engine_match_runs_check CHECK ((completed_matches >= 0) AND (completed_matches <= total_matches)),
    CONSTRAINT engine_match_runs_status_check CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
    CONSTRAINT engine_match_runs_total_matches_check CHECK ((total_matches >= 1) AND (total_matches <= 2000))
) STRICT;
CREATE INDEX engine_match_runs_created ON engine_match_runs (created_at DESC, id DESC);
CREATE UNIQUE INDEX engine_match_runs_one_worker ON engine_match_runs (status) WHERE status = 'running';
CREATE INDEX engine_match_runs_queue ON engine_match_runs (created_at, id) WHERE status = 'queued';

CREATE TABLE imported_analyses (
    id BLOB NOT NULL CHECK (length(id) = 16),
    match_uuid BLOB NOT NULL CHECK (length(match_uuid) = 16),
    position_uuid BLOB CHECK (length(position_uuid) = 16),
    source_ordinal INTEGER NOT NULL,
    game_no INTEGER NOT NULL,
    source_move_no INTEGER NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    PRIMARY KEY (id),
    CONSTRAINT imported_analyses_match_uuid_source_ordinal_key UNIQUE (match_uuid, source_ordinal),
    CONSTRAINT imported_analyses_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT imported_analyses_match_uuid_game_no_fkey FOREIGN KEY (match_uuid, game_no) REFERENCES match_games(match_uuid, game_no) ON DELETE CASCADE,
    CONSTRAINT imported_analyses_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE SET NULL,
    CONSTRAINT imported_analyses_source_move_no_check CHECK (source_move_no >= 0),
    CONSTRAINT imported_analyses_source_ordinal_check CHECK (source_ordinal >= 0)
) STRICT;
CREATE INDEX imported_analyses_move ON imported_analyses (match_uuid, game_no, source_move_no);
CREATE INDEX imported_analyses_position ON imported_analyses (position_uuid) WHERE position_uuid IS NOT NULL;
CREATE INDEX imported_analyses_reviewable_match ON imported_analyses (match_uuid) WHERE (kind IN ('checker', 'cube')) AND nd_analysis_has_values(data);

CREATE TABLE imported_analysis_projections (
    imported_analysis_id BLOB NOT NULL CHECK (length(imported_analysis_id) = 16),
    revision INTEGER NOT NULL,
    source_revision INTEGER NOT NULL DEFAULT 0,
    projection TEXT CHECK (json_valid(projection)),
    PRIMARY KEY (imported_analysis_id),
    CONSTRAINT imported_analysis_projections_imported_analysis_id_fkey FOREIGN KEY (imported_analysis_id) REFERENCES imported_analyses(id) ON DELETE CASCADE,
    CONSTRAINT imported_analysis_projections_source_revision_check CHECK (source_revision >= 0)
) STRICT;

CREATE TABLE imported_analysis_revisions (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    revision TEXT NOT NULL,
    PRIMARY KEY (match_id),
    CONSTRAINT imported_analysis_revisions_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE job_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id BLOB NOT NULL CHECK (length(job_id) = 16),
    event TEXT NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    created_at INTEGER NOT NULL,
    CONSTRAINT job_events_job_id_fkey FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX job_events_replay ON job_events (job_id, id);

CREATE TABLE jobs (
    id BLOB NOT NULL CHECK (length(id) = 16),
    position_uuid BLOB CHECK (length(position_uuid) = 16),
    kind TEXT NOT NULL,
    plies INTEGER NOT NULL,
    status TEXT NOT NULL,
    progress INTEGER NOT NULL DEFAULT 0,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    lease_token BLOB CHECK (length(lease_token) = 16),
    lease_until INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    match_uuid BLOB CHECK (length(match_uuid) = 16),
    total_games INTEGER NOT NULL DEFAULT 0,
    completed_games INTEGER NOT NULL DEFAULT 0,
    game_no INTEGER,
    engine_config TEXT NOT NULL,
    engine_snapshot TEXT NOT NULL CHECK (json_valid(engine_snapshot)),
    source_revision INTEGER NOT NULL DEFAULT -1,
    -- Large values last, as in matches.
    result TEXT CHECK (json_valid(result)),
    PRIMARY KEY (id),
    CONSTRAINT jobs_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT jobs_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE CASCADE,
    CONSTRAINT jobs_check CHECK ((completed_games >= 0) AND (completed_games <= total_games)),
    CONSTRAINT jobs_game_scope_check CHECK ((game_no IS NULL) OR ((kind = 'match') AND (game_no > 0) AND (total_games = 1))),
    CONSTRAINT jobs_kind_check CHECK (kind IN ('analysis', 'dice', 'match', 'rollout')),
    CONSTRAINT jobs_plies_check CHECK ((plies >= 1) AND (plies <= 5)),
    CONSTRAINT jobs_progress_check CHECK ((progress >= 0) AND (progress <= 100)),
    CONSTRAINT jobs_source_revision_nonnegative CHECK (source_revision >= 0),
    CONSTRAINT jobs_status_check CHECK (status IN ('queued', 'running', 'completed', 'failed')),
    CONSTRAINT jobs_target_check CHECK (((kind IN ('match', 'rollout')) AND (match_uuid IS NOT NULL) AND (position_uuid IS NULL)) OR ((kind IN ('analysis', 'dice')) AND (position_uuid IS NOT NULL) AND (match_uuid IS NULL))),
    CONSTRAINT jobs_total_games_check CHECK (total_games >= 0)
) STRICT;
CREATE INDEX jobs_active_claim ON jobs (status, created_at) WHERE status IN ('queued', 'running');
CREATE UNIQUE INDEX jobs_active_rollout ON jobs (engine_config) WHERE (kind = 'rollout') AND (status IN ('queued', 'running'));
CREATE INDEX jobs_browser_position_ready ON jobs (position_uuid, plies DESC, created_at DESC, id DESC) WHERE (kind = 'analysis') AND (status = 'completed') AND (result IS NOT NULL);
CREATE INDEX jobs_catalog_match ON jobs (match_uuid, created_at DESC, id DESC) WHERE kind = 'match';
CREATE INDEX jobs_catalog_position ON jobs (position_uuid, created_at DESC, id DESC) WHERE (kind = 'analysis') AND (status = 'completed') AND (result IS NOT NULL);
CREATE INDEX jobs_engine_match_current ON jobs (match_uuid, COALESCE((engine_snapshot ->> 'engine_id'), 'gnubg'), source_revision, plies DESC, created_at DESC, id DESC) WHERE (kind = 'match') AND (status = 'completed');
CREATE INDEX jobs_engine_position_ready ON jobs (position_uuid, COALESCE((engine_snapshot ->> 'engine_id'), 'gnubg'), plies DESC, created_at DESC, id DESC) WHERE (kind = 'analysis') AND (status = 'completed') AND (result IS NOT NULL);
CREATE INDEX jobs_match_history ON jobs (match_uuid, COALESCE(game_no, 0), created_at DESC, id DESC) WHERE kind = 'match';
-- Foreign-key cascades look up children by the key alone: an index whose
-- condition names `kind` cannot serve them.
CREATE INDEX jobs_match_key ON jobs (match_uuid) WHERE match_uuid IS NOT NULL;
CREATE INDEX jobs_position_key ON jobs (position_uuid) WHERE position_uuid IS NOT NULL;
CREATE UNIQUE INDEX jobs_one_active ON jobs (position_uuid, kind, plies, engine_config) WHERE (kind <> 'rollout') AND (status IN ('queued', 'running'));
CREATE UNIQUE INDEX jobs_one_active_match ON jobs (match_uuid, COALESCE(game_no, 0), plies, engine_config) WHERE (kind = 'match') AND (status IN ('queued', 'running'));
CREATE INDEX jobs_recurring_current ON jobs (match_uuid, source_revision, plies DESC, created_at DESC, id DESC) WHERE (kind = 'match') AND (status = 'completed');
CREATE INDEX jobs_rollout_occurrence ON jobs (match_uuid, ((result ->> 'occurrence_id')), created_at DESC, id DESC) WHERE kind = 'rollout';

CREATE TABLE learning_card_exports (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    fingerprint TEXT NOT NULL,
    modified INTEGER NOT NULL,
    PRIMARY KEY (card_id),
    CONSTRAINT learning_card_exports_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT learning_card_exports_fingerprint_check CHECK (length(fingerprint) = 64),
    CONSTRAINT learning_card_exports_modified_check CHECK (modified > 0)
) STRICT;

CREATE TABLE learning_card_game_plans (
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    classifier TEXT NOT NULL,
    game_plan TEXT,
    PRIMARY KEY (card_id, classifier),
    CONSTRAINT learning_card_game_plans_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX learning_card_game_plan_filter ON learning_card_game_plans (classifier, game_plan, card_id);

CREATE TABLE learning_cards (
    id BLOB NOT NULL CHECK (length(id) = 16),
    signature TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    stability REAL,
    difficulty REAL,
    last_review INTEGER,
    due_at INTEGER NOT NULL,
    version INTEGER NOT NULL DEFAULT 0,
    review_count INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    tags TEXT NOT NULL DEFAULT '[]' CHECK (json_type(tags) = 'array'),
    tags_version INTEGER NOT NULL DEFAULT 0,
    anki_review_count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    CONSTRAINT learning_cards_signature_key UNIQUE (signature),
    CONSTRAINT learning_cards_anki_review_count_check CHECK (anki_review_count >= 0),
    CONSTRAINT learning_cards_check CHECK (((stability IS NULL) AND (difficulty IS NULL) AND (last_review IS NULL)) OR ((stability IS NOT NULL) AND (difficulty IS NOT NULL) AND (last_review IS NOT NULL))),
    CONSTRAINT learning_cards_difficulty_check CHECK ((difficulty >= 1) AND (difficulty <= 10)),
    CONSTRAINT learning_cards_review_count_check CHECK (review_count >= 0),
    CONSTRAINT learning_cards_stability_check CHECK ((stability > 0) AND (stability < 9e999)),
    CONSTRAINT learning_cards_tags_version_check CHECK (tags_version >= 0),
    CONSTRAINT learning_cards_version_check CHECK (version >= 0)
) STRICT;
CREATE INDEX learning_cards_due ON learning_cards (due_at, id);

CREATE TABLE learning_preferences (
    id INTEGER NOT NULL DEFAULT 1 CHECK (id IN (0, 1)),
    new_cards_per_day INTEGER NOT NULL DEFAULT 10,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT learning_preferences_id_check CHECK (id),
    CONSTRAINT learning_preferences_new_cards_per_day_check CHECK ((new_cards_per_day >= 0) AND (new_cards_per_day <= 1000))
) STRICT;

CREATE TABLE match_analysis_games (
    job_id BLOB NOT NULL CHECK (length(job_id) = 16),
    game_no INTEGER NOT NULL,
    summary TEXT NOT NULL CHECK (json_valid(summary)),
    PRIMARY KEY (job_id, game_no),
    CONSTRAINT match_analysis_games_job_id_fkey FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    CONSTRAINT match_analysis_games_game_no_check CHECK (game_no > 0)
) STRICT;

CREATE TABLE match_analysis_timing (
    job_id BLOB NOT NULL CHECK (length(job_id) = 16),
    total_moves INTEGER NOT NULL,
    completed_moves INTEGER NOT NULL,
    timed_moves INTEGER NOT NULL DEFAULT 0,
    measured_elapsed_ms REAL NOT NULL DEFAULT 0,
    benchmark_id BLOB CHECK (length(benchmark_id) = 16),
    benchmark_average_move_ms REAL,
    lease_token BLOB NOT NULL CHECK (length(lease_token) = 16),
    attempt INTEGER NOT NULL,
    active_elapsed_ms REAL NOT NULL DEFAULT 0,
    active_started_at INTEGER,
    PRIMARY KEY (job_id),
    CONSTRAINT match_analysis_timing_benchmark_id_fkey FOREIGN KEY (benchmark_id) REFERENCES benchmark_runs(id) ON DELETE SET NULL,
    CONSTRAINT match_analysis_timing_job_id_fkey FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    CONSTRAINT match_analysis_timing_active_elapsed_ms_check CHECK ((active_elapsed_ms >= 0) AND (active_elapsed_ms < 9e999)),
    CONSTRAINT match_analysis_timing_benchmark_average_move_ms_check CHECK ((benchmark_average_move_ms > 0) AND (benchmark_average_move_ms < 9e999)),
    CONSTRAINT match_analysis_timing_check CHECK ((completed_moves >= 0) AND (completed_moves <= total_moves)),
    CONSTRAINT match_analysis_timing_check1 CHECK ((timed_moves >= 0) AND (timed_moves <= completed_moves)),
    CONSTRAINT match_analysis_timing_measured_elapsed_ms_check CHECK ((measured_elapsed_ms >= 0) AND (measured_elapsed_ms < 9e999)),
    CONSTRAINT match_analysis_timing_total_moves_check CHECK (total_moves >= 0)
) STRICT;
CREATE INDEX match_analysis_timing_benchmark_key ON match_analysis_timing (benchmark_id) WHERE benchmark_id IS NOT NULL;

CREATE TABLE match_assessments (
    id BLOB NOT NULL CHECK (length(id) = 16),
    report_id BLOB NOT NULL CHECK (length(report_id) = 16),
    report_version INTEGER NOT NULL,
    language TEXT NOT NULL,
    prompt_version INTEGER NOT NULL,
    model TEXT NOT NULL,
    status TEXT NOT NULL,
    result TEXT CHECK (json_valid(result)),
    error_code TEXT,
    lease_token BLOB CHECK (length(lease_token) = 16),
    lease_until INTEGER,
    created_at INTEGER NOT NULL,
    provider_base_url TEXT NOT NULL DEFAULT 'https://api.openai.com/v1',
    reasoning_effort TEXT,
    PRIMARY KEY (id),
    CONSTRAINT match_assessments_report_id_report_version_language_prompt__key UNIQUE (report_id, report_version, language, prompt_version),
    CONSTRAINT match_assessments_check CHECK ((status = 'completed') = (result IS NOT NULL)),
    CONSTRAINT match_assessments_check1 CHECK ((status = 'failed') = (error_code IS NOT NULL)),
    CONSTRAINT match_assessments_check2 CHECK ((status = 'running') = ((lease_token IS NOT NULL) AND (lease_until IS NOT NULL))),
    CONSTRAINT match_assessments_language_check CHECK (language IN ('de', 'en', 'es', 'fr', 'it', 'pl')),
    CONSTRAINT match_assessments_reasoning_effort_check CHECK (reasoning_effort IN ('low', 'medium', 'high', 'xhigh', 'max')),
    CONSTRAINT match_assessments_status_check CHECK (status IN ('queued', 'running', 'completed', 'failed'))
) STRICT;
CREATE INDEX match_assessments_queue ON match_assessments (created_at, id) WHERE status IN ('queued', 'running');

CREATE TABLE match_games (
    match_uuid BLOB NOT NULL CHECK (length(match_uuid) = 16),
    game_no INTEGER NOT NULL,
    position_count INTEGER NOT NULL,
    white_score INTEGER NOT NULL,
    black_score INTEGER NOT NULL,
    crawford INTEGER NOT NULL CHECK (crawford IN (0, 1)),
    id BLOB NOT NULL CHECK (length(id) = 16),
    cube_enabled INTEGER DEFAULT 1 CHECK (cube_enabled IN (0, 1)),
    PRIMARY KEY (match_uuid, game_no),
    CONSTRAINT match_games_id_key UNIQUE (id),
    CONSTRAINT match_games_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT match_games_black_score_check CHECK (black_score >= 0),
    CONSTRAINT match_games_game_no_check CHECK (game_no > 0),
    CONSTRAINT match_games_position_count_check CHECK (position_count >= 0),
    CONSTRAINT match_games_white_score_check CHECK (white_score >= 0)
) STRICT;
CREATE INDEX match_games_pending_cube_rules ON match_games (match_uuid) WHERE cube_enabled IS NULL;

CREATE TABLE match_moves (
    id BLOB NOT NULL CHECK (length(id) = 16),
    match_uuid BLOB NOT NULL CHECK (length(match_uuid) = 16),
    game_no INTEGER NOT NULL,
    move_no INTEGER NOT NULL,
    kind TEXT NOT NULL,
    player INTEGER NOT NULL,
    notation TEXT NOT NULL,
    position_uuid BLOB CHECK (length(position_uuid) = 16),
    board BLOB NOT NULL CHECK (length(board) = 26),
    die1 INTEGER NOT NULL,
    die2 INTEGER NOT NULL,
    position_id TEXT NOT NULL,
    gnubg_match_id TEXT NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT match_moves_match_uuid_game_no_move_no_key UNIQUE (match_uuid, game_no, move_no),
    CONSTRAINT match_moves_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT match_moves_match_uuid_game_no_fkey FOREIGN KEY (match_uuid, game_no) REFERENCES match_games(match_uuid, game_no) ON DELETE CASCADE,
    CONSTRAINT match_moves_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE SET NULL,
    CONSTRAINT match_moves_kind_check CHECK (kind IN ('checker', 'cube', 'resign')),
    CONSTRAINT match_moves_move_no_check CHECK (move_no > 0),
    CONSTRAINT match_moves_player_check CHECK (player IN (0, 1))
) STRICT;
CREATE INDEX match_moves_position ON match_moves (position_uuid) WHERE position_uuid IS NOT NULL;

CREATE TABLE match_players (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    side INTEGER NOT NULL,
    alias_id BLOB NOT NULL CHECK (length(alias_id) = 16),
    PRIMARY KEY (match_id, side),
    CONSTRAINT match_players_alias_id_fkey FOREIGN KEY (alias_id) REFERENCES player_aliases(id),
    CONSTRAINT match_players_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT match_players_side_check CHECK (side IN (0, 1))
) STRICT;
CREATE INDEX match_players_alias ON match_players (alias_id, match_id);

CREATE TABLE matches (
    id BLOB NOT NULL CHECK (length(id) = 16),
    filename TEXT NOT NULL,
    format TEXT NOT NULL,
    sha256 TEXT NOT NULL,
    white TEXT NOT NULL,
    black TEXT NOT NULL,
    match_length INTEGER NOT NULL,
    position_count INTEGER NOT NULL,
    search_text TEXT GENERATED ALWAYS AS (nd_lower(((((white || ' ') || black) || ' ') || filename))) STORED,
    created_at INTEGER NOT NULL,
    database_id BLOB NOT NULL DEFAULT x'81a18d0f38c14db881c0a743adbc4480' CHECK (length(database_id) = 16),
    display_name TEXT NOT NULL DEFAULT '',
    played_on TEXT CHECK (played_on IS date(played_on)),
    tournament TEXT,
    round TEXT,
    place TEXT,
    result_state TEXT NOT NULL DEFAULT 'unknown',
    white_score INTEGER,
    black_score INTEGER,
    metadata_version INTEGER NOT NULL DEFAULT 0,
    match_no INTEGER NOT NULL,
    collection_only INTEGER NOT NULL DEFAULT 0 CHECK (collection_only IN (0, 1)),
    source_match_id BLOB CHECK (length(source_match_id) = 16),
    source_match_no INTEGER,
    source_database_id BLOB CHECK (length(source_database_id) = 16),
    source_database_name TEXT,
    source_revision INTEGER NOT NULL DEFAULT 0,
    play_mode TEXT,
    play_assisted INTEGER NOT NULL DEFAULT 0 CHECK (play_assisted IN (0, 1)),
    player_source_platform TEXT,
    play_human_side INTEGER,
    played_record_fingerprint BLOB,
    import_warnings TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(import_warnings)),
    beaver_enabled INTEGER CHECK (beaver_enabled IN (0, 1)),
    max_cube_value INTEGER,
    -- Large values last: SQLite walks a row's overflow pages to reach any
    -- column stored after them.
    original BLOB NOT NULL,
    sgf TEXT NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT matches_database_sha256_key UNIQUE (database_id, sha256),
    CONSTRAINT matches_match_no_key UNIQUE (match_no),
    CONSTRAINT matches_database_id_fkey FOREIGN KEY (database_id) REFERENCES databases(id),
    CONSTRAINT matches_black_score_check CHECK (black_score >= 0),
    CONSTRAINT matches_collection_source CHECK ((collection_only = (database_id = x'00000000000000000000000000000002')) AND ((NOT collection_only) OR ((source_match_id IS NOT NULL) AND (source_match_no > 0) AND (source_database_id IS NOT NULL) AND (source_database_name IS NOT NULL) AND (length(original) = 0) AND (length(sgf) = 0)))),
    CONSTRAINT matches_display_name_check CHECK (length(display_name) <= 240),
    CONSTRAINT matches_format_check CHECK (format IN ('mat', 'sgf', 'xg', 'bgf', 'ogxm')),
    CONSTRAINT matches_import_warnings_check CHECK (json_type(import_warnings) = 'array'),
    CONSTRAINT matches_match_length_check CHECK (match_length >= 0),
    CONSTRAINT matches_max_cube_value_check CHECK ((max_cube_value IS NULL) OR (max_cube_value > 0)),
    CONSTRAINT matches_metadata_version_check CHECK (metadata_version >= 0),
    CONSTRAINT matches_place_check CHECK (length(place) <= 240),
    CONSTRAINT matches_play_human_side_check CHECK (play_human_side IN (0, 1)),
    CONSTRAINT matches_player_source_platform_check CHECK (player_source_platform IN ('', 'backgammongalaxy.com', 'opengammon.com')),
    CONSTRAINT matches_result_state_check CHECK (result_state IN ('unknown', 'ongoing', 'completed')),
    CONSTRAINT matches_round_check CHECK (length(round) <= 120),
    CONSTRAINT matches_tournament_check CHECK (length(tournament) <= 240),
    CONSTRAINT matches_white_score_check CHECK (white_score >= 0)
) STRICT;
CREATE INDEX matches_created ON matches (created_at, id);
CREATE INDEX matches_database_black_sort ON matches (database_id, nd_lower(black), id);
CREATE INDEX matches_database_created ON matches (database_id, created_at, id);
CREATE INDEX matches_database_length ON matches (database_id, match_length, id);
CREATE INDEX matches_database_name ON matches (database_id, nd_lower(COALESCE(NULLIF(display_name, ''), filename)), id);
CREATE INDEX matches_database_played ON matches (database_id, played_on, id);
CREATE INDEX matches_database_players ON matches (database_id, white, black, id);
CREATE INDEX matches_database_result ON matches (database_id, result_state, id);
CREATE INDEX matches_database_white_sort ON matches (database_id, nd_lower(white), id);
CREATE INDEX matches_effective_database_idx ON matches (COALESCE(source_database_id, database_id), id);
CREATE INDEX matches_library_black_player ON matches (nd_lower(trim(black))) WHERE NOT collection_only;
CREATE INDEX matches_library_database_recent ON matches (database_id, created_at DESC, id) WHERE NOT collection_only;
CREATE INDEX matches_library_recent ON matches (created_at DESC, id) WHERE NOT collection_only;
CREATE INDEX matches_library_white_player ON matches (nd_lower(trim(white))) WHERE NOT collection_only;
CREATE INDEX matches_played ON matches (played_on, id);
CREATE INDEX matches_played_record_idx ON matches (match_length, played_record_fingerprint, match_no, id, sha256, database_id) WHERE (played_record_fingerprint IS NOT NULL) AND (NOT collection_only);

CREATE TABLE mistake_practice_attempts (
    id BLOB NOT NULL CHECK (length(id) = 16),
    attempted_at INTEGER NOT NULL,
    player TEXT NOT NULL,
    game_plan TEXT NOT NULL,
    mistake_kind TEXT NOT NULL,
    verdict TEXT NOT NULL,
    equity_loss REAL NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT mistake_practice_attempts_equity_loss_check CHECK (equity_loss >= 0),
    CONSTRAINT mistake_practice_attempts_verdict_check CHECK (verdict IN ('best', 'playable', 'error', 'forced'))
) STRICT;
CREATE INDEX mistake_practice_attempts_time ON mistake_practice_attempts (attempted_at DESC);

CREATE TABLE move_analyses (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    job_id BLOB NOT NULL CHECK (length(job_id) = 16),
    position_uuid BLOB CHECK (length(position_uuid) = 16),
    game_no INTEGER NOT NULL,
    decision_no INTEGER NOT NULL,
    player INTEGER NOT NULL,
    kind TEXT NOT NULL,
    equity_loss REAL NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    CONSTRAINT move_analyses_job_id_game_no_decision_no_key UNIQUE (job_id, game_no, decision_no),
    CONSTRAINT move_analyses_job_id_fkey FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE,
    CONSTRAINT move_analyses_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE CASCADE,
    CONSTRAINT move_analyses_decision_no_check CHECK (decision_no > 0),
    CONSTRAINT move_analyses_equity_loss_check CHECK ((equity_loss >= 0) AND (equity_loss < 9e999)),
    CONSTRAINT move_analyses_game_no_check CHECK (game_no > 0),
    CONSTRAINT move_analyses_kind_check CHECK (kind IN ('checker', 'cube')),
    CONSTRAINT move_analyses_player_check CHECK (player IN (0, 1))
) STRICT;
CREATE INDEX move_analyses_errors ON move_analyses (job_id, id) WHERE equity_loss >= 0.04;
CREATE INDEX move_analyses_game_page ON move_analyses (job_id, game_no, id);
CREATE INDEX move_analyses_page ON move_analyses (job_id, id);
CREATE INDEX move_analyses_player ON move_analyses (job_id, player, id);
CREATE INDEX move_analyses_position_checker ON move_analyses (position_uuid, job_id) WHERE (kind = 'checker') AND (position_uuid IS NOT NULL);
CREATE INDEX move_analyses_position_key ON move_analyses (position_uuid) WHERE position_uuid IS NOT NULL;

CREATE TABLE native_analysis_revisions (
    job_id BLOB NOT NULL CHECK (length(job_id) = 16),
    revision TEXT NOT NULL,
    PRIMARY KEY (job_id),
    CONSTRAINT native_analysis_revisions_job_id_fkey FOREIGN KEY (job_id) REFERENCES jobs(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE opening_book_settings (
    singleton INTEGER NOT NULL DEFAULT 1 CHECK (singleton IN (0, 1)),
    version INTEGER NOT NULL DEFAULT 0,
    provider TEXT NOT NULL DEFAULT 'automatic',
    path TEXT NOT NULL,
    xg_path TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (singleton),
    CONSTRAINT opening_book_settings_provider_check CHECK (provider IN ('off', 'backgammondb', 'automatic', 'xg')),
    CONSTRAINT opening_book_settings_singleton_check CHECK (singleton),
    CONSTRAINT opening_book_settings_version_check CHECK (version >= 0)
) STRICT;

CREATE TABLE play_sessions (
    id BLOB NOT NULL CHECK (length(id) = 16),
    version INTEGER NOT NULL DEFAULT 0,
    gnubg_path TEXT NOT NULL,
    native_id TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    library_match_id BLOB CHECK (length(library_match_id) = 16),
    library_archived INTEGER NOT NULL DEFAULT 0 CHECK (library_archived IN (0, 1)),
    paused_from_database_id BLOB CHECK (length(paused_from_database_id) = 16),
    -- Large values last, as in matches.
    state TEXT NOT NULL CHECK (json_valid(state)),
    sgf TEXT NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT play_sessions_library_match_id_key UNIQUE (library_match_id),
    CONSTRAINT play_sessions_library_match_id_fkey FOREIGN KEY (library_match_id) REFERENCES matches(id) ON DELETE SET NULL,
    CONSTRAINT play_sessions_version_check CHECK (version >= 0)
) STRICT;
CREATE INDEX play_sessions_recent ON play_sessions (updated_at DESC);
CREATE INDEX play_sessions_study_reports_recent ON play_sessions (updated_at DESC, id DESC) WHERE ((state ->> 'phase') = 'match_over') AND (json_type((state -> 'review')) = 'object');

CREATE TABLE player_aliases (
    id BLOB NOT NULL CHECK (length(id) = 16),
    platform TEXT NOT NULL,
    name TEXT NOT NULL,
    profile_id BLOB NOT NULL CHECK (length(profile_id) = 16),
    PRIMARY KEY (id),
    CONSTRAINT player_aliases_platform_name_key UNIQUE (platform, name),
    CONSTRAINT player_aliases_profile_id_fkey FOREIGN KEY (profile_id) REFERENCES player_profiles(id),
    CONSTRAINT player_aliases_name_check CHECK (name <> ''),
    CONSTRAINT player_aliases_platform_check CHECK (platform IN ('', 'backgammongalaxy.com', 'opengammon.com', 'neondojo'))
) STRICT;
CREATE INDEX player_aliases_profile ON player_aliases (profile_id, id);

CREATE TABLE player_profiles (
    id BLOB NOT NULL CHECK (length(id) = 16),
    source_name TEXT NOT NULL,
    first_name TEXT NOT NULL DEFAULT '',
    last_name TEXT NOT NULL DEFAULT '',
    version INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    CONSTRAINT player_profiles_first_name_check CHECK (length(first_name) <= 120),
    CONSTRAINT player_profiles_last_name_check CHECK (length(last_name) <= 120)
) STRICT;

CREATE TABLE position_filters (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    definition TEXT NOT NULL CHECK (json_valid(definition)),
    version INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT position_filters_definition_check CHECK ((json_type(definition) = 'object') AND (json_type(definition, '$.schema_version') IN ('integer', 'real')) AND ((definition ->> 'schema_version') = 1)),
    CONSTRAINT position_filters_name_check CHECK ((name = trim(name)) AND ((length(name) >= 1) AND (length(name) <= 120))),
    CONSTRAINT position_filters_version_check CHECK (version > 0)
) STRICT;
CREATE UNIQUE INDEX position_filters_name ON position_filters (nd_lower(name));

CREATE TABLE position_game_plans (
    position_uuid BLOB NOT NULL CHECK (length(position_uuid) = 16),
    classifier TEXT NOT NULL,
    game_plan TEXT,
    PRIMARY KEY (position_uuid, classifier),
    CONSTRAINT position_game_plans_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE CASCADE,
    CONSTRAINT position_game_plans_game_plan_check CHECK (game_plan IN ('opening', 'pure_race', 'racing', 'attacking', 'priming', 'anchoring'))
) STRICT;
CREATE INDEX position_game_plans_lookup ON position_game_plans (classifier, game_plan, position_uuid);

CREATE TABLE positions (
    id BLOB NOT NULL CHECK (length(id) = 16),
    match_uuid BLOB NOT NULL CHECK (length(match_uuid) = 16),
    ordinal INTEGER NOT NULL,
    game_no INTEGER NOT NULL,
    ply INTEGER NOT NULL,
    player INTEGER NOT NULL,
    die1 INTEGER NOT NULL,
    die2 INTEGER NOT NULL,
    board BLOB NOT NULL CHECK (length(board) = 26),
    position_id TEXT NOT NULL,
    gnubg_match_id TEXT NOT NULL,
    notation TEXT NOT NULL,
    source_white_score INTEGER GENERATED ALWAYS AS (nd_match_context(gnubg_match_id, 1)) STORED,
    source_black_score INTEGER GENERATED ALWAYS AS (nd_match_context(gnubg_match_id, 2)) STORED,
    source_crawford INTEGER GENERATED ALWAYS AS (nd_match_context(gnubg_match_id, 3) = 1) STORED,
    source_cube_value INTEGER GENERATED ALWAYS AS (nd_match_context(gnubg_match_id, 4)) STORED,
    source_cube_owner INTEGER GENERATED ALWAYS AS (nd_match_context(gnubg_match_id, 5)) STORED,
    PRIMARY KEY (id),
    CONSTRAINT positions_match_uuid_ordinal_key UNIQUE (match_uuid, ordinal),
    CONSTRAINT positions_match_uuid_fkey FOREIGN KEY (match_uuid) REFERENCES matches(id) ON DELETE CASCADE,
    CONSTRAINT positions_player_check CHECK (player IN (0, 1))
) STRICT;
CREATE INDEX positions_browser_context ON positions (source_white_score, source_black_score, source_crawford, source_cube_value, id);
CREATE INDEX positions_browser_cube ON positions (source_cube_value, id);
CREATE INDEX positions_browser_dice ON positions (min(die1, die2), max(die1, die2), id);
CREATE INDEX positions_browser_order ON positions (match_uuid, ordinal, id);
CREATE INDEX positions_match_game_ordinal ON positions (match_uuid, game_no, ordinal);
CREATE INDEX positions_match_id ON positions (match_uuid, id);
CREATE INDEX positions_position_id ON positions (position_id, id);
CREATE INDEX positions_similar_pips_idx ON positions (nd_checker_pips(board, player), nd_checker_pips(board, (1 - player)));

CREATE TABLE review_hit_sets (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    analysis_id TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    indexed_at INTEGER NOT NULL,
    PRIMARY KEY (match_id, analysis_id),
    CONSTRAINT review_hit_sets_match_id_fkey FOREIGN KEY (match_id) REFERENCES matches(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE review_hits (
    match_id BLOB NOT NULL CHECK (length(match_id) = 16),
    analysis_id TEXT NOT NULL,
    game_no INTEGER NOT NULL,
    decision_no INTEGER NOT NULL,
    checker INTEGER NOT NULL CHECK (checker IN (0, 1)),
    id TEXT NOT NULL,
    player INTEGER NOT NULL,
    evaluated INTEGER NOT NULL CHECK (evaluated IN (0, 1)),
    equity_loss REAL NOT NULL,
    PRIMARY KEY (match_id, analysis_id, game_no, decision_no, checker, id),
    CONSTRAINT review_hits_match_id_analysis_id_fkey FOREIGN KEY (match_id, analysis_id) REFERENCES review_hit_sets(match_id, analysis_id) ON DELETE CASCADE,
    CONSTRAINT review_hits_player_check CHECK (player IN (0, 1))
) STRICT;

CREATE TABLE review_sessions (
    id BLOB NOT NULL CHECK (length(id) = 16),
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    card_version INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    attempt_request_id BLOB CHECK (length(attempt_request_id) = 16),
    attempt_input TEXT CHECK (json_valid(attempt_input)),
    attempt_result TEXT CHECK (json_valid(attempt_result)),
    PRIMARY KEY (id),
    CONSTRAINT review_sessions_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE,
    CONSTRAINT review_sessions_complete_attempt CHECK ((attempt_request_id IS NOT NULL) + (attempt_input IS NOT NULL) + (attempt_result IS NOT NULL) IN (0, 3))
) STRICT;
CREATE INDEX review_sessions_card ON review_sessions (card_id);
CREATE UNIQUE INDEX review_sessions_first_attempt ON review_sessions (card_id, card_version) WHERE attempt_request_id IS NOT NULL;

CREATE TABLE saved_positions (
    position_uuid BLOB NOT NULL CHECK (length(position_uuid) = 16),
    saved_at INTEGER NOT NULL,
    PRIMARY KEY (position_uuid),
    CONSTRAINT saved_positions_position_uuid_fkey FOREIGN KEY (position_uuid) REFERENCES positions(id) ON DELETE CASCADE
) STRICT;

CREATE TABLE score_practice_profiles (
    id BLOB NOT NULL CHECK (length(id) = 16),
    card_id BLOB NOT NULL CHECK (length(card_id) = 16),
    card_version INTEGER NOT NULL,
    plies INTEGER NOT NULL,
    engine TEXT NOT NULL CHECK (json_valid(engine)),
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT score_practice_profiles_card_id_fkey FOREIGN KEY (card_id) REFERENCES learning_cards(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX score_practice_profiles_expiry ON score_practice_profiles (expires_at);
CREATE INDEX score_practice_profiles_card ON score_practice_profiles (card_id);

CREATE TABLE similar_practice_summaries (
    id BLOB NOT NULL CHECK (length(id) = 16),
    completed_at INTEGER NOT NULL,
    total_positions INTEGER NOT NULL,
    scored_moves INTEGER NOT NULL,
    missed_moves INTEGER NOT NULL,
    total_equity_loss REAL NOT NULL,
    is_retry INTEGER NOT NULL CHECK (is_retry IN (0, 1)),
    PRIMARY KEY (id),
    CONSTRAINT similar_practice_summaries_check CHECK ((scored_moves >= 1) AND (scored_moves <= total_positions)),
    CONSTRAINT similar_practice_summaries_check1 CHECK ((missed_moves >= 0) AND (missed_moves <= scored_moves)),
    CONSTRAINT similar_practice_summaries_total_equity_loss_check CHECK ((total_equity_loss >= 0) AND (total_equity_loss < 9e999)),
    CONSTRAINT similar_practice_summaries_total_positions_check CHECK ((total_positions >= 1) AND (total_positions <= 50))
) STRICT;
CREATE INDEX similar_practice_summaries_recent ON similar_practice_summaries (completed_at DESC, id DESC);

CREATE TABLE study_report_snapshots (
    id BLOB NOT NULL CHECK (length(id) = 16),
    session_id BLOB NOT NULL CHECK (length(session_id) = 16),
    game_no INTEGER NOT NULL,
    library_match_id BLOB CHECK (length(library_match_id) = 16),
    state TEXT NOT NULL CHECK (json_valid(state)),
    sgf TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (id),
    CONSTRAINT study_report_snapshots_session_id_game_no_key UNIQUE (session_id, game_no),
    CONSTRAINT study_report_snapshots_library_match_id_fkey FOREIGN KEY (library_match_id) REFERENCES matches(id) ON DELETE SET NULL,
    CONSTRAINT study_report_snapshots_session_id_fkey FOREIGN KEY (session_id) REFERENCES play_sessions(id) ON DELETE CASCADE,
    CONSTRAINT study_report_snapshots_game_no_check CHECK (game_no >= 0),
    CONSTRAINT study_report_snapshots_state_check CHECK (json_type((state -> 'review')) = 'object')
) STRICT;
-- Covers a report page's keys: `updated_at` follows the report's state and
-- SGF, which a scan of the table would read through.
CREATE INDEX study_report_snapshots_recent ON study_report_snapshots (updated_at DESC, id DESC, session_id, game_no);
CREATE INDEX study_report_snapshots_library_match ON study_report_snapshots (library_match_id) WHERE library_match_id IS NOT NULL;

CREATE TABLE transfer_practice_seen (
    signature TEXT NOT NULL,
    PRIMARY KEY (signature)
) STRICT;

CREATE TABLE virtual_player_members (
    profile_id BLOB NOT NULL CHECK (length(profile_id) = 16),
    virtual_id BLOB NOT NULL CHECK (length(virtual_id) = 16),
    PRIMARY KEY (profile_id),
    CONSTRAINT virtual_player_members_profile_id_fkey FOREIGN KEY (profile_id) REFERENCES player_profiles(id) ON DELETE CASCADE,
    CONSTRAINT virtual_player_members_virtual_id_fkey FOREIGN KEY (virtual_id) REFERENCES virtual_player_profiles(id) ON DELETE CASCADE
) STRICT;
CREATE INDEX virtual_player_members_virtual ON virtual_player_members (virtual_id, profile_id);

CREATE TABLE virtual_player_profiles (
    id BLOB NOT NULL CHECK (length(id) = 16),
    name TEXT NOT NULL,
    is_me INTEGER NOT NULL DEFAULT 0 CHECK (is_me IN (0, 1)),
    version INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (id),
    CONSTRAINT virtual_player_profiles_name_check CHECK ((trim(name) = name) AND (name <> '') AND (length(name) <= 120))
) STRICT;
CREATE UNIQUE INDEX virtual_player_profiles_me ON virtual_player_profiles (is_me) WHERE is_me;
CREATE UNIQUE INDEX virtual_player_profiles_name ON virtual_player_profiles (nd_lower(name));

-- Views. PostgreSQL's `->>` always yields text; SQLite's yields a JSON number
-- as a number, so comparisons and text output cast it.

-- One imported analysis per decision: the first row with values in source order.
-- PostgreSQL ranks the rows of a decision in a window. Here a row is primary
-- when no row of the same decision ranks before it, so the view flattens into
-- the query that reads it and a correlated position or match filter reaches
-- the indexes; SQLite would rank every imported row before filtering a window.
-- `(match_uuid, source_ordinal)` is unique, so the window's last key, `id`,
-- never decides.
CREATE VIEW primary_imported_analyses AS
SELECT a.id, a.match_uuid, a.position_uuid, a.source_ordinal, a.game_no, a.source_move_no,
    a.kind, a.data
FROM imported_analyses a
WHERE NOT EXISTS (SELECT 1 FROM imported_analyses rival
    WHERE rival.match_uuid = a.match_uuid AND rival.game_no = a.game_no
        AND rival.source_move_no = a.source_move_no AND rival.kind = a.kind
        AND rival.position_uuid IS a.position_uuid AND rival.id <> a.id
        AND (1 - nd_analysis_has_values(rival.data), rival.source_ordinal)
            < (1 - nd_analysis_has_values(a.data), a.source_ordinal));

-- Every analysis a match can be reviewed with, none while a competition on
-- the match is still running. One view per kind of analysis, so a lookup for
-- one match reads only that match's rows: SQLite does not push a correlated
-- `match_id` into a compound view. `analysis_catalog_sources` is their union.

-- Whole-match and game analyses.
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
        CASE j.engine_snapshot ->> 'engine_id' WHEN 'neongammon' THEN 'NeonGammon' WHEN 'tachiai' THEN 'TachiAI' WHEN 'puretd' THEN 'PureTD' ELSE 'GNU Backgammon' END) AS engine,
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
        CASE j.engine_snapshot ->> 'engine_id' WHEN 'neongammon' THEN 'NeonGammon' WHEN 'tachiai' THEN 'TachiAI' WHEN 'puretd' THEN 'PureTD' ELSE 'GNU Backgammon' END) AS engine,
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

-- The analysis imported with the source file.
CREATE VIEW analysis_catalog_imported AS
SELECT m.id AS match_id,
    'imported:' || nd_uuid(m.id) AS analysis_id,
    'imported' AS source,
    'match' AS scope,
    NULL AS job_id,
    m.created_at AS created_at,
    'completed' AS status,
    0 AS complete,
    (SELECT count(*) FROM primary_imported_analyses a
     WHERE a.match_uuid = m.id AND a.kind = 'checker' AND nd_analysis_has_values(a.data)) AS checker_count,
    (SELECT count(*) FROM primary_imported_analyses a
     WHERE a.match_uuid = m.id AND a.kind = 'cube' AND nd_analysis_has_values(a.data)) AS cube_count,
    coalesce((SELECT group_concat(engine, ', ' ORDER BY engine) FROM (
        SELECT DISTINCT nullif(concat_ws(' ', CAST(a.data ->> 'engine' AS TEXT),
                                         CAST(a.data ->> 'engine_version' AS TEXT)), '') AS engine
        FROM primary_imported_analyses a
        WHERE a.match_uuid = m.id AND a.kind IN ('checker', 'cube') AND nd_analysis_has_values(a.data))),
        'Imported') AS engine,
    (SELECT group_concat(depth, ', ' ORDER BY depth) FROM (
        SELECT DISTINCT CAST(a.data ->> 'depth' AS TEXT) AS depth
        FROM primary_imported_analyses a
        WHERE a.match_uuid = m.id AND a.kind IN ('checker', 'cube') AND nd_analysis_has_values(a.data))) AS depth,
    NULL AS game_no,
    NULL AS position_id
FROM matches m
WHERE EXISTS (SELECT 1 FROM imported_analyses a
              WHERE a.match_uuid = m.id AND a.kind IN ('checker', 'cube')
                AND nd_analysis_has_values(a.data))
  AND NOT EXISTS (SELECT 1 FROM play_sessions live
                  WHERE live.library_match_id = m.id
                    AND coalesce(live.state ->> 'play_mode', 'competition') = 'competition'
                    AND live.state ->> 'phase' <> 'match_over'
                    AND NOT (CAST(live.state ->> 'match_length' AS TEXT) = '0'
                             AND live.state ->> 'phase' = 'game_over'));

CREATE VIEW analysis_catalog_sources AS
SELECT * FROM analysis_catalog_match_jobs
UNION ALL
SELECT * FROM analysis_catalog_position_jobs
UNION ALL
SELECT * FROM analysis_catalog_imported;

-- The analysis a match is reviewed with: the stored selection while it still
-- names a catalog entry of the current source revision, otherwise the newest
-- complete match analysis, the imported analysis, or the newest other
-- completed analysis. Among equally new entries the greater analysis id
-- wins; a 20-digit instant before the id makes one text order both. An
-- analysis id names its source and job.
CREATE VIEW effective_analysis_selections AS
SELECT match_id, analysis_id,
    CASE WHEN analysis_id LIKE 'job:%' THEN unhex(replace(substr(analysis_id, 5), '-', '')) END AS job_id,
    CASE WHEN analysis_id LIKE 'imported:%' THEN 'imported' ELSE 'native' END AS source
FROM (
    SELECT m.id AS match_id,
        CASE WHEN selected.analysis_id IS NOT NULL THEN
            CASE WHEN selected.source_revision <> m.source_revision THEN NULL
                 WHEN selected.analysis_id LIKE 'imported:%' THEN (
                     SELECT a.analysis_id FROM analysis_catalog_imported a
                     WHERE a.match_id = m.id AND a.analysis_id = selected.analysis_id)
                 ELSE coalesce((
                     SELECT a.analysis_id FROM analysis_catalog_match_jobs a
                     WHERE a.match_id = m.id AND a.analysis_id = selected.analysis_id), (
                     SELECT a.analysis_id FROM analysis_catalog_position_jobs a
                     WHERE a.match_id = m.id AND a.analysis_id = selected.analysis_id))
            END
        ELSE coalesce((
            SELECT a.analysis_id FROM analysis_catalog_match_jobs a
            WHERE a.match_id = m.id AND a.status = 'completed' AND a.scope = 'match' AND a.complete
            ORDER BY a.created_at DESC, a.analysis_id DESC
            LIMIT 1
        ), (
            SELECT a.analysis_id FROM analysis_catalog_imported a WHERE a.match_id = m.id
        ), nullif(substr(max(coalesce((
            SELECT printf('%020d', a.created_at) || a.analysis_id FROM analysis_catalog_match_jobs a
            WHERE a.match_id = m.id AND a.status = 'completed'
              AND (a.scope <> 'match' OR a.complete OR m.collection_only)
              AND NOT (a.scope = 'match' AND a.complete)
            ORDER BY a.created_at DESC, a.analysis_id DESC
            LIMIT 1
        ), ''), coalesce((
            SELECT printf('%020d', a.created_at) || a.analysis_id FROM analysis_catalog_position_jobs a
            WHERE a.match_id = m.id
            ORDER BY a.created_at DESC, a.analysis_id DESC
            LIMIT 1
        ), '')), 21), '')) END AS analysis_id
    FROM matches m
    LEFT JOIN analysis_selections selected ON selected.match_id = m.id
)
WHERE analysis_id IS NOT NULL;

-- Each catalogued side of a match with the profile it belongs to. A side is
-- rated unless the match was played with assistance or is a competition
-- still running.
CREATE VIEW player_match_sides AS
SELECT a.profile_id, mp.match_id, mp.side,
    NOT m.play_assisted AND (m.play_mode IS NULL OR (
        m.play_mode = 'competition'
        AND NOT EXISTS (
            SELECT 1 FROM play_sessions s
            WHERE s.library_match_id = m.id
              AND s.state ->> 'phase' <> 'match_over'
              AND NOT (CAST(s.state ->> 'match_length' AS TEXT) = '0'
                       AND s.state ->> 'phase' = 'game_over')
        ))) AS rated
FROM match_players mp
JOIN player_aliases a ON a.id = mp.alias_id
JOIN matches m ON m.id = mp.match_id;

-- A virtual profile's sides are exactly its members' sides.
CREATE VIEW virtual_player_sides AS
SELECT v.virtual_id, s.match_id, s.side, s.rated
FROM virtual_player_members v
JOIN player_match_sides s ON s.profile_id = v.profile_id;
