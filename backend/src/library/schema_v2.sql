-- A package hash namespaces Anki's source IDs. Several packages can reuse an
-- ID for different definitions. Rendered-only cards acquire a source on re-import.
CREATE TABLE IF NOT EXISTS anki_source_packages (
    package TEXT NOT NULL PRIMARY KEY
) STRICT;

CREATE TABLE IF NOT EXISTS anki_note_types (
    package TEXT NOT NULL,
    source_id INTEGER NOT NULL,
    definition TEXT NOT NULL CHECK (json_type(definition) = 'object'),
    PRIMARY KEY (package, source_id),
    FOREIGN KEY (package) REFERENCES anki_source_packages(package)
) STRICT;

-- Modern packages store additional settings in protobuf, including unknown
-- fields. Keep their original bytes for each part alongside the JSON projection.
CREATE TABLE IF NOT EXISTS anki_note_type_configs (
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

CREATE TABLE IF NOT EXISTS anki_notes (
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
CREATE INDEX IF NOT EXISTS anki_notes_model ON anki_notes(package, model_id);

CREATE TABLE IF NOT EXISTS anki_card_notes (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    package TEXT NOT NULL,
    guid TEXT NOT NULL,
    FOREIGN KEY (package, guid) REFERENCES anki_notes(package, guid)
) STRICT;
CREATE INDEX IF NOT EXISTS anki_card_notes_note ON anki_card_notes(package, guid);
