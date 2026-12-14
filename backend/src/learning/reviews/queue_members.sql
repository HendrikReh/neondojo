-- Stream IDs into the availability lookup. The overview deduplicates
-- shared cards in deck_cards_card order. A selected deck is already unique.
WITH members AS NOT MATERIALIZED (
    SELECT card_id FROM deck_cards WHERE deck_id=?1
    UNION ALL
    SELECT DISTINCT card_id FROM deck_cards WHERE ?1 IS NULL
)
