CREATE TABLE annotation_tags (
    name TEXT PRIMARY KEY NOT NULL CHECK (name <> '' AND name = nd_annotation_tag(name))
) STRICT, WITHOUT ROWID;

INSERT INTO annotation_tags(name)
SELECT DISTINCT tag.value FROM annotations a, json_each(a.tags) tag
WHERE tag.type = 'text' AND tag.value <> '';

CREATE TRIGGER annotations_register_tags_on_insert AFTER INSERT ON annotations BEGIN
    INSERT INTO annotation_tags(name)
    SELECT tag.value FROM json_each(NEW.tags) tag WHERE tag.type = 'text' AND tag.value <> ''
    ON CONFLICT(name) DO NOTHING;
END;

CREATE TRIGGER annotations_register_tags_on_update AFTER UPDATE OF tags ON annotations
WHEN NEW.tags <> OLD.tags BEGIN
    INSERT INTO annotation_tags(name)
    SELECT tag.value FROM json_each(NEW.tags) tag WHERE tag.type = 'text' AND tag.value <> ''
    ON CONFLICT(name) DO NOTHING;
END;
