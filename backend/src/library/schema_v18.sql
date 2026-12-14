-- New is implicit. Moving a match retains its review state. Copies start new.
CREATE TABLE match_review_states (
    match_id BLOB PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('reviewing', 'reviewed', 'revisit'))
) STRICT;
CREATE INDEX match_review_states_by_state ON match_review_states(state, match_id);
