ALTER TABLE player_profiles ADD COLUMN country_code TEXT
    CHECK (country_code GLOB '[A-Z][A-Z][A-Z]');
ALTER TABLE player_profiles ADD COLUMN birth_year INTEGER
    CHECK (birth_year BETWEEN 1000 AND 9999);
ALTER TABLE player_profiles ADD COLUMN profile_pr REAL
    CHECK (profile_pr >= 0);
ALTER TABLE player_profiles ADD COLUMN comment TEXT NOT NULL DEFAULT ''
    CHECK (length(comment) <= 20000);
ALTER TABLE player_profiles ADD COLUMN tags TEXT NOT NULL DEFAULT '[]'
    CHECK (json_type(tags) = 'array' AND json_array_length(tags) <= 30);
