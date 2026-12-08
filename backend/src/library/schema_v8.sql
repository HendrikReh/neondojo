-- A source package can be imported again after a user moves or removes a card.
CREATE TABLE removed_deck_memberships (
    deck_id BLOB NOT NULL REFERENCES decks(id) ON DELETE CASCADE,
    card_id BLOB NOT NULL REFERENCES learning_cards(id) ON DELETE CASCADE,
    PRIMARY KEY (deck_id, card_id)
) STRICT;
CREATE INDEX removed_memberships_by_card ON removed_deck_memberships(card_id);

-- Preserve moves from older libraries with an identified, unfiltered source deck.
INSERT INTO removed_deck_memberships
SELECT l.deck_id,h.card_id FROM anki_card_homes h
JOIN anki_package_decks d ON (d.package,d.source_id)=(h.package,h.source_id)
JOIN anki_source_decks l ON l.source_name=d.name
WHERE EXISTS (SELECT 1 FROM deck_cards dc WHERE dc.card_id=h.card_id)
  AND NOT EXISTS (SELECT 1 FROM deck_cards dc WHERE (dc.deck_id,dc.card_id)=(l.deck_id,h.card_id))
  AND NOT EXISTS (SELECT 1 FROM anki_card_schedules s WHERE (s.package,s.id)=(h.package,h.source_card_id) AND s.odid!=0);

CREATE TRIGGER clear_removed_deck_membership AFTER INSERT ON deck_cards BEGIN
    DELETE FROM removed_deck_memberships WHERE deck_id=NEW.deck_id AND card_id=NEW.card_id;
END;
