SELECT (SELECT count(*) FROM scope),count(*),
       count(*) FILTER(WHERE NOT is_new AND available),
       count(*) FILTER(WHERE is_new),count(*) FILTER(WHERE is_new AND available),
       (SELECT min(study_due_at) FROM scope WHERE study_due_at>?2),
       (SELECT id FROM eligible e WHERE available OR (?1 IS NOT NULL AND EXISTS(
          SELECT 1 FROM review_sessions r WHERE r.card_id=e.id AND r.card_version=e.version
              AND r.attempt_request_id IS NOT NULL))
        ORDER BY is_new,due,
            CASE WHEN is_new AND new_sort=0 THEN template_number END,
            CASE WHEN is_new AND home_name IS NOT NULL THEN position END,
            id LIMIT 1)
FROM eligible
