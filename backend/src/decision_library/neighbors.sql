SELECT
    (SELECT id FROM match_moves WHERE match_uuid=$1 AND kind='checker' AND (game_no,move_no)<($2,$3) ORDER BY game_no DESC,move_no DESC LIMIT 1) AS previous_checker,
    (SELECT id FROM match_moves WHERE match_uuid=$1 AND kind='checker' AND (game_no,move_no)>($2,$3) ORDER BY game_no,move_no LIMIT 1) AS next_checker,
    (SELECT id FROM match_moves WHERE match_uuid=$1 AND kind='cube' AND (game_no,move_no)<($2,$3) ORDER BY game_no DESC,move_no DESC LIMIT 1) AS previous_cube,
    (SELECT id FROM match_moves WHERE match_uuid=$1 AND kind='cube' AND (game_no,move_no)>($2,$3) ORDER BY game_no,move_no LIMIT 1) AS next_cube
