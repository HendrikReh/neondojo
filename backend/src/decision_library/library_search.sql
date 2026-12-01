CREATE VIRTUAL TABLE match_search USING fts5(match_id UNINDEXED, search_text, tokenize='trigram');
INSERT INTO match_search(match_id, search_text)
SELECT id, white || ' ' || black || ' ' || filename FROM matches;
PRAGMA user_version=4;
