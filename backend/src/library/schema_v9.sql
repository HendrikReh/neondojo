-- Only reconciled cards require a projection. Original package rows remain
-- addressable byte for byte, and cards sharing a merged definition store it once.
CREATE TABLE anki_merged_models (
    digest TEXT PRIMARY KEY NOT NULL,
    definition TEXT NOT NULL CHECK(json_valid(definition))
) STRICT;
CREATE TABLE anki_merged_cards (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    model_digest TEXT NOT NULL REFERENCES anki_merged_models(digest),
    fields TEXT NOT NULL,
    tags TEXT NOT NULL,
    modified_secs INTEGER NOT NULL,
    template_number INTEGER NOT NULL CHECK(template_number > 0),
    display_deck TEXT NOT NULL,
    flags INTEGER NOT NULL
) STRICT;
CREATE INDEX anki_merged_cards_model ON anki_merged_cards(model_digest);
CREATE INDEX anki_card_notes_guid ON anki_card_notes(guid);

-- A merged card may reference artwork from either source. Its derived media
-- namespace resolves names without changing either archive or copying blobs.
CREATE TABLE anki_media_layers (
    namespace TEXT NOT NULL,
    priority INTEGER NOT NULL,
    source TEXT NOT NULL,
    PRIMARY KEY(namespace, priority),
    UNIQUE(namespace, source)
) STRICT;
