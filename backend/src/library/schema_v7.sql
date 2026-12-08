-- Count introductions since the start of the current study day.
CREATE INDEX card_reviews_by_day ON card_reviews(reviewed_at,card_id,request_id);
