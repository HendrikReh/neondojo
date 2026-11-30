-- Jobs queued before provider selection always targeted OpenAI.
ALTER TABLE match_assessments ADD COLUMN provider_base_url text NOT NULL DEFAULT 'https://api.openai.com/v1';
