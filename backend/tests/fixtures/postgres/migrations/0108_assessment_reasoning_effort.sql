-- The OpenAI reasoning effort is part of each queued job's immutable settings.
-- Compatible Chat Completions providers receive none, so their jobs keep NULL.
ALTER TABLE match_assessments ADD COLUMN reasoning_effort text
    CHECK (reasoning_effort IN ('low','medium','high','xhigh','max'));
-- Earlier OpenAI requests always used low effort.
UPDATE match_assessments SET reasoning_effort='low'
WHERE provider_base_url='https://api.openai.com/v1';
