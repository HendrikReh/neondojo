-- IDs in deck_config and col.dconf belong to the exporting collection.
CREATE TABLE anki_deck_presets (
    package TEXT NOT NULL REFERENCES anki_source_packages(package),
    source_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    modified_secs INTEGER,
    usn INTEGER,
    settings TEXT NOT NULL CHECK (json_type(settings) = 'object'),
    config BLOB,
    PRIMARY KEY (package,source_id)
) STRICT;

-- Keep the source ID even when a third-party package omits its preset.
-- A filtered deck has no regular preset.
CREATE TABLE anki_package_decks (
    package TEXT NOT NULL REFERENCES anki_source_packages(package),
    source_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    preset_id INTEGER,
    PRIMARY KEY (package,source_id),
    UNIQUE (package,name)
) STRICT;

-- Reimporting a named deck updates its active assignment. Its original
-- assignments remain available in each package snapshot.
CREATE TABLE anki_deck_preset_sources (
    deck_id BLOB PRIMARY KEY NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    package TEXT NOT NULL,
    source_id INTEGER NOT NULL,
    FOREIGN KEY (package,source_id) REFERENCES anki_package_decks(package,source_id)
) STRICT;
CREATE INDEX anki_deck_preset_source ON anki_deck_preset_sources(package,source_id);
