-- The source position orders new cards even in content-only imports.
ALTER TABLE anki_card_homes ADD COLUMN source_new_position INTEGER;
