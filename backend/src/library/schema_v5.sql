-- The original Anki home deck survives extra NeonDojo memberships, moves,
-- local deck renames and deletion of the local home deck.
CREATE TABLE anki_card_homes (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    package TEXT NOT NULL, source_id INTEGER NOT NULL, source_card_id INTEGER,
    FOREIGN KEY(package,source_id) REFERENCES anki_package_decks(package,source_id)
) STRICT;
CREATE INDEX anki_card_home_deck ON anki_card_homes(package,source_id);
CREATE INDEX anki_package_deck_name ON anki_package_decks(name,package,source_id);

-- Existing progress identifies the home deck directly. For content-only
-- imports, a unique matching source membership is sufficient. Reimporting
-- the original file resolves older cards with ambiguous memberships.
INSERT INTO anki_card_homes
SELECT p.card_id, d.package, d.source_id, s.id FROM anki_imported_progress p
JOIN anki_card_schedules s ON (s.package,s.id)=(p.package,p.source_id)
JOIN anki_package_decks d ON (d.package,d.source_id)=(s.package,coalesce(nullif(s.odid,0),s.did));
INSERT INTO anki_card_homes
SELECT n.card_id,n.package,min(d.source_id),NULL FROM anki_card_notes n
JOIN deck_cards dc ON dc.card_id=n.card_id
JOIN anki_source_decks l ON l.deck_id=dc.deck_id
JOIN anki_package_decks d ON (d.package,d.name)=(n.package,l.source_name)
WHERE NOT EXISTS(SELECT 1 FROM anki_card_homes h WHERE h.card_id=n.card_id)
GROUP BY n.card_id,n.package HAVING count(*)=1;

CREATE TABLE anki_scheduler_collections (
    package TEXT PRIMARY KEY NOT NULL REFERENCES anki_source_packages(package),
    fsrs INTEGER NOT NULL CHECK(fsrs IN (0,1)),
    short_term_with_steps INTEGER NOT NULL CHECK(short_term_with_steps IN (0,1)),
    ignore_review_limit INTEGER NOT NULL CHECK(ignore_review_limit IN (0,1)),
    rollover INTEGER NOT NULL CHECK(rollover BETWEEN 0 AND 23)
) STRICT;
ALTER TABLE anki_package_decks ADD COLUMN new_override_date TEXT;
ALTER TABLE anki_package_decks ADD COLUMN new_override_limit INTEGER;
ALTER TABLE anki_package_decks ADD COLUMN review_override_date TEXT;
ALTER TABLE anki_package_decks ADD COLUMN review_override_limit INTEGER;
ALTER TABLE anki_package_decks ADD COLUMN desired_retention REAL;
ALTER TABLE anki_package_decks ADD COLUMN new_limit INTEGER;
ALTER TABLE anki_package_decks ADD COLUMN review_limit INTEGER;
ALTER TABLE anki_package_decks ADD COLUMN new_today_date TEXT;
ALTER TABLE anki_package_decks ADD COLUMN new_today_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE anki_package_decks ADD COLUMN review_today_date TEXT;
ALTER TABLE anki_package_decks ADD COLUMN review_today_count INTEGER NOT NULL DEFAULT 0;

CREATE TABLE anki_local_card_schedules (
    card_id BLOB PRIMARY KEY NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL CHECK(kind BETWEEN 0 AND 3),
    remaining INTEGER NOT NULL CHECK(remaining>=0),
    interval_days INTEGER NOT NULL CHECK(interval_days>=0),
    ease REAL NOT NULL
) STRICT;
CREATE TABLE anki_deck_answers (
    card_id BLOB NOT NULL, request_id BLOB NOT NULL,
    home_name TEXT NOT NULL, study_date TEXT NOT NULL,
    kind INTEGER NOT NULL CHECK(kind BETWEEN 0 AND 3),
    PRIMARY KEY(card_id,request_id),
    FOREIGN KEY(card_id,request_id) REFERENCES card_reviews(card_id,request_id) ON DELETE CASCADE
) STRICT;
CREATE INDEX anki_deck_answers_day ON anki_deck_answers(home_name,study_date,kind);

-- Before v5, a local rating used the native FSRS scheduler. Recover known
-- introductions and reviews for the home deck's current-day budget.
INSERT INTO anki_deck_answers(card_id,request_id,home_name,study_date,kind)
SELECT r.card_id,r.request_id,d.name,
       date(r.reviewed_at/1000000,'unixepoch','localtime',printf('-%d hours',coalesce(t.rollover_hour,4))),
       CASE WHEN r.result->>'$.review_count'=1 AND coalesce(s.type,0)=0 THEN 0 ELSE 2 END
FROM card_reviews r JOIN anki_card_homes h ON h.card_id=r.card_id
JOIN anki_package_decks d ON (d.package,d.source_id)=(h.package,h.source_id)
LEFT JOIN anki_collection_timing t ON t.package=h.package
LEFT JOIN anki_imported_progress a ON a.card_id=r.card_id
LEFT JOIN anki_card_schedules s ON (s.package,s.id)=(a.package,a.source_id)
WHERE d.preset_id IS NOT NULL;

-- Resolve the current assignment by stable source name. A card moved out of
-- a subsequently deleted home deck can still use its package's own preset.
CREATE VIEW anki_home_presets AS
SELECT orig.package AS home_package,orig.source_id AS home_id,orig.name AS home_name,
       d.package,d.source_id,coalesce(p.settings,'{}') AS settings,p.config IS NOT NULL AS modern,
       coalesce(o.fsrs,0) AS fsrs,coalesce(o.short_term_with_steps,0) AS short_term_with_steps,coalesce(o.ignore_review_limit,0) AS ignore_review_limit,
       coalesce(o.rollover,t.rollover_hour,4) AS rollover,
       coalesce(d.new_limit,p.settings->>'$.new_per_day',p.settings->>'$.new.perDay',20) AS new_limit,
       coalesce(d.review_limit,p.settings->>'$.reviews_per_day',p.settings->>'$.rev.perDay',200) AS review_limit,
       coalesce(p.settings->>'$.new_per_day_minimum',p.settings->>'$.newPerDayMinimum',0) AS new_minimum,
       d.new_today_date,d.new_today_count,d.review_today_date,d.review_today_count,
       d.new_override_date,d.new_override_limit,d.review_override_date,d.review_override_limit,d.desired_retention
FROM anki_package_decks orig
LEFT JOIN anki_source_decks l ON l.source_name=orig.name
LEFT JOIN anki_deck_preset_sources a ON a.deck_id=l.deck_id
JOIN anki_package_decks d ON (d.package,d.source_id)=(coalesce(a.package,orig.package),coalesce(a.source_id,orig.source_id))
LEFT JOIN anki_deck_presets p ON p.package=d.package AND p.source_id=coalesce(
    (SELECT k.source_id FROM anki_deck_presets k WHERE (k.package,k.source_id)=(d.package,d.preset_id)),1)
LEFT JOIN anki_scheduler_collections o ON o.package=d.package
LEFT JOIN anki_collection_timing t ON t.package=d.package
WHERE d.preset_id IS NOT NULL;
