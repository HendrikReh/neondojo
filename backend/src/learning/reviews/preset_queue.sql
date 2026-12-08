-- Bind the deck (NULL for Overview), current UTC microseconds, and remaining
-- native new-card allowance. Count each card once across shared memberships.
WITH scope AS (
    SELECT card_id FROM deck_cards WHERE deck_id=?1
    UNION ALL
    SELECT DISTINCT card_id FROM deck_cards WHERE ?1 IS NULL
), cards AS MATERIALIZED (
    SELECT c.id,c.version,c.study_due_at AS due,c.study_is_new AS is_new,
           h.package,h.source_id,h.source_card_id,f.template_number,
           coalesce(h.source_new_position,CASE WHEN i.type=0 THEN
               CASE WHEN i.odid!=0 AND i.odue>0 THEN i.odue WHEN i.due>=0 THEN i.due END
           END) AS source_position,
           CASE WHEN c.study_is_new THEN 0
                WHEN s.kind IS NOT NULL THEN s.kind
                WHEN c.review_count=0 AND i.type BETWEEN 1 AND 3 THEN i.type
                ELSE 2 END AS kind
    FROM scope JOIN study_card_availability c ON c.id=scope.card_id
    LEFT JOIN anki_card_homes h ON h.card_id=c.id
    LEFT JOIN anki_card_faces f ON f.card_id=h.card_id AND c.study_is_new
    LEFT JOIN anki_local_card_schedules s ON s.card_id=c.id
    LEFT JOIN anki_imported_progress a ON a.card_id=c.id
    LEFT JOIN anki_card_schedules i ON (i.package,i.id)=(a.package,a.source_id)
), homes AS (
    SELECT DISTINCT package,source_id FROM cards WHERE package IS NOT NULL
), policies AS MATERIALIZED (
    SELECT p.home_name,p.home_package,p.home_id,p.new_limit,p.review_limit,
           p.new_override_date,p.new_override_limit,p.review_override_date,p.review_override_limit,
           p.new_minimum,p.ignore_review_limit,p.new_today_date,p.new_today_count,
           p.review_today_date,p.review_today_count,
           coalesce(p.settings->>'$.new_card_gather_priority',p.settings->>'$.newGatherPriority',0) AS new_gather,
           coalesce(p.settings->>'$.new_card_sort_order',p.settings->>'$.newSortOrder',0) AS new_sort,
           date(?2/1000000,'unixepoch','localtime',printf('-%d hours',p.rollover)) AS today
    FROM homes JOIN anki_home_presets p ON (p.home_package,p.home_id)=(homes.package,homes.source_id)
), overview_reviews AS (
    SELECT d.name AS home_name,count(*) AS waiting FROM cards c
    JOIN anki_package_decks d ON (d.package,d.source_id)=(c.package,c.source_id)
    WHERE ?1 IS NULL AND c.due<=?2 AND c.kind=2
    GROUP BY d.name
), budget AS MATERIALIZED (
    SELECT p.home_name,p.home_package,p.home_id,p.new_minimum,p.ignore_review_limit,p.new_gather,p.new_sort,
           max(0,iif(p.new_override_date=p.today,p.new_override_limit,p.new_limit) - iif(p.new_today_date=p.today,p.new_today_count,0) -
             (SELECT count(*) FROM anki_deck_answers a
              WHERE a.home_name=p.home_name AND a.study_date=p.today AND a.kind=0)) AS new_left,
           max(0,iif(p.review_override_date=p.today,p.review_override_limit,p.review_limit) - iif(p.review_today_date=p.today,p.review_today_count,0) -
             iif(p.ignore_review_limit,0,iif(p.new_today_date=p.today,p.new_today_count,0)) -
             (SELECT count(*) FROM anki_deck_answers a WHERE a.home_name=p.home_name AND a.study_date=p.today
              AND (a.kind=2 OR (a.kind=0 AND NOT p.ignore_review_limit)))) AS review_left,
           CASE WHEN ?1 IS NULL THEN coalesce((
               SELECT waiting FROM overview_reviews r WHERE r.home_name=p.home_name),0)
           ELSE (SELECT count(*) FROM anki_package_decks orig JOIN anki_card_homes h
              ON (h.package,h.source_id)=(orig.package,orig.source_id)
            JOIN study_card_availability c ON c.id=h.card_id
            LEFT JOIN anki_local_card_schedules s ON s.card_id=c.id
            LEFT JOIN anki_imported_progress a ON a.card_id=c.id
            LEFT JOIN anki_card_schedules i ON (i.package,i.id)=(a.package,a.source_id)
            WHERE orig.name=p.home_name AND c.study_due_at<=?2 AND NOT c.study_is_new
              AND coalesce(s.kind,CASE WHEN c.review_count=0 AND i.type IN (1,3) THEN i.type END,2)=2
              AND EXISTS(SELECT 1 FROM deck_cards dc WHERE dc.card_id=c.id)) END AS reviews_waiting
    FROM policies p
), ordered AS (
    -- The daily limit applies to the gathered set, before display sorting.
    -- Highest Position reverses the source order. The other gather modes use
    -- ascending position here, with source card IDs for older imports.
    SELECT c.*,b.home_name,b.new_left,b.review_left,b.new_minimum,b.ignore_review_limit,b.reviews_waiting,b.new_sort,
           row_number() OVER (PARTITION BY b.home_name,c.kind ORDER BY
               CASE WHEN b.home_name IS NOT NULL AND c.kind=0 THEN
                   CASE WHEN b.new_gather=2 THEN -c.source_position ELSE c.source_position END
               END NULLS LAST,
               CASE WHEN b.home_name IS NOT NULL AND c.kind=0 THEN c.source_card_id END NULLS LAST,
               c.due,c.id) AS position
    FROM cards c LEFT JOIN budget b ON (b.home_package,b.home_id)=(c.package,c.source_id)
    WHERE c.due<=?2
), eligible AS (
    SELECT o.*,CASE WHEN home_name IS NULL THEN (kind!=0 OR position<=?3)
        WHEN kind=2 THEN position<=review_left
        WHEN kind=0 THEN position<=new_left AND
            (ignore_review_limit OR position<=max(new_minimum,review_left-reviews_waiting))
        ELSE 1 END AS available
    FROM ordered o
)
SELECT (SELECT count(*) FROM cards),count(*),
       count(*) FILTER(WHERE NOT is_new AND available),
       count(*) FILTER(WHERE is_new),count(*) FILTER(WHERE is_new AND available),
       (SELECT min(due) FROM cards WHERE due>?2),
       (SELECT id FROM eligible e WHERE available OR (?1 IS NOT NULL AND EXISTS(
          SELECT 1 FROM review_sessions r WHERE r.card_id=e.id AND r.card_version=e.version
              AND r.attempt_request_id IS NOT NULL))
        ORDER BY is_new,due,
            CASE WHEN is_new AND new_sort=0 THEN template_number END,
            CASE WHEN is_new AND home_name IS NOT NULL THEN position END,
            id LIMIT 1)
FROM eligible
