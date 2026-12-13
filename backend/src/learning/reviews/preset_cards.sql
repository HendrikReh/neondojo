-- scope(deck_id,card_id) contains one row per membership, or one per
-- card with a NULL deck for Overview. Limits apply independently per deck.
), cards AS MATERIALIZED (
    SELECT scope.deck_id,c.id,c.version,c.study_due_at AS due,c.study_is_new AS is_new,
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
