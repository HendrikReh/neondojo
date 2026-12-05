-- Play-turn benchmarks may measure 4-ply: TachiAI plays at 1-4 ply. Which
-- depths an engine offers stays with the configuration. The constraint is
-- otherwise the baseline's.
ALTER TABLE benchmark_runs
    DROP CONSTRAINT benchmark_workload,
    ADD CONSTRAINT benchmark_workload CHECK ((((play_reference IS NULL) AND (reference IS NOT NULL) AND (protocol IS NOT NULL) AND (reference_sgf IS NOT NULL) AND (completed_turns = 0) AND (average_turn_ms IS NULL)) OR ((play_reference IS NOT NULL) AND (reference IS NULL) AND (protocol IS NULL) AND (reference_sgf IS NULL) AND ((plies >= 1) AND (plies <= 4)) AND (completed_games = 0) AND (analyzed_moves = 0) AND (average_move_ms IS NULL) AND (((play_reference ->> 'total_turns'::text))::integer IS NOT NULL) AND ((completed_turns >= 0) AND (completed_turns <= ((play_reference ->> 'total_turns'::text))::integer)))));
