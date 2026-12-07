-- Anki card and log IDs are local to a collection. Keep the original scheduler
-- columns, including signed intervals, filtered-deck state and opaque card data.
CREATE TABLE anki_collection_timing (
    package TEXT PRIMARY KEY NOT NULL REFERENCES anki_source_packages(package),
    created_secs INTEGER NOT NULL,
    creation_offset_west INTEGER,
    rollover_hour INTEGER NOT NULL CHECK (rollover_hour BETWEEN 0 AND 23)
) STRICT;

CREATE TABLE anki_card_schedules (
    package TEXT NOT NULL REFERENCES anki_collection_timing(package),
    id INTEGER NOT NULL, nid INTEGER NOT NULL, did INTEGER NOT NULL,
    ord INTEGER NOT NULL, mod INTEGER NOT NULL, usn INTEGER NOT NULL,
    type INTEGER NOT NULL, queue INTEGER NOT NULL, due INTEGER NOT NULL,
    ivl INTEGER NOT NULL, factor INTEGER NOT NULL, reps INTEGER NOT NULL,
    lapses INTEGER NOT NULL, left INTEGER NOT NULL, odue INTEGER NOT NULL,
    odid INTEGER NOT NULL, flags INTEGER NOT NULL, data TEXT NOT NULL,
    PRIMARY KEY (package,id),
    UNIQUE (package,nid,ord),
    FOREIGN KEY (package,nid) REFERENCES anki_notes(package,source_id)
) STRICT;

-- Collections can retain historical entries for deleted cards.
CREATE TABLE anki_package_revlog (
    package TEXT NOT NULL REFERENCES anki_collection_timing(package),
    id INTEGER NOT NULL, cid INTEGER NOT NULL, usn INTEGER NOT NULL,
    ease INTEGER NOT NULL, ivl INTEGER NOT NULL, lastIvl INTEGER NOT NULL,
    factor INTEGER NOT NULL, time INTEGER NOT NULL, type INTEGER NOT NULL,
    PRIMARY KEY (package,id)
) STRICT;
CREATE INDEX anki_package_revlog_card ON anki_package_revlog(package,cid,id);

CREATE TABLE anki_imported_progress (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    package TEXT NOT NULL, source_id INTEGER NOT NULL,
    -- UTC microseconds. NULL means available, the largest integer means suspended.
    held_until INTEGER,
    FOREIGN KEY (package,source_id) REFERENCES anki_card_schedules(package,id)
) STRICT;
CREATE INDEX anki_imported_progress_source ON anki_imported_progress(package,source_id);

-- A due date remains visible even while an imported card is held from study.
CREATE VIEW study_card_availability AS
SELECT c.*, CASE
    WHEN p.held_until = 9223372036854775807 THEN NULL
    WHEN p.held_until > c.due_at THEN p.held_until
    ELSE c.due_at
END AS study_due_at,
CASE WHEN c.review_count = 0 AND p.card_id IS NOT NULL THEN s.type = 0
     ELSE c.review_count + c.anki_review_count = 0 END AS study_is_new
FROM learning_cards c
LEFT JOIN anki_imported_progress p ON p.card_id=c.id
LEFT JOIN anki_card_schedules s ON (s.package,s.id)=(p.package,p.source_id);
