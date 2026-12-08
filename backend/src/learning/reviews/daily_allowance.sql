SELECT (SELECT new_cards_per_day FROM learning_preferences),
       (SELECT count(DISTINCT r.card_id)
        FROM card_reviews r
        WHERE r.reviewed_at >= ?1
          AND NOT EXISTS (
              SELECT 1 FROM anki_deck_answers a
              WHERE (a.card_id,a.request_id) = (r.card_id,r.request_id))
          AND (NOT EXISTS (SELECT 1 FROM anki_imported_progress p WHERE p.card_id=r.card_id)
               OR coalesce(r.result ->> '$.review_count', 1) = 1)
          AND NOT EXISTS (
              SELECT 1 FROM card_reviews earlier
              WHERE earlier.card_id = r.card_id AND earlier.reviewed_at < ?1)
          AND NOT EXISTS (
              SELECT 1 FROM anki_received_reviews a
              WHERE a.card_id = r.card_id AND a.review_id <= r.reviewed_at / 1000))
