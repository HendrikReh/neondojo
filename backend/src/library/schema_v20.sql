-- The old unique constraint covered the entire report and language. Rebuild
-- the table so every prompt can have its own independent job and result.
-- Old jobs have no reliable prompt identity, even when instructions survive.
ALTER TABLE match_assessments RENAME TO match_assessments_v19;

CREATE TABLE match_assessments (
    id BLOB PRIMARY KEY CHECK (length(id) = 16),
    report_id BLOB NOT NULL CHECK (length(report_id) = 16),
    report_version INTEGER NOT NULL,
    language TEXT NOT NULL CHECK (language IN ('de', 'en', 'es', 'fr', 'it', 'pl')),
    prompt_version INTEGER NOT NULL,
    prompt_id BLOB NOT NULL DEFAULT x'00000000000000000000000000000000' CHECK (length(prompt_id) = 16),
    prompt_name TEXT,
    model TEXT NOT NULL,
    provider_base_url TEXT NOT NULL DEFAULT 'https://api.openai.com/v1',
    reasoning_effort TEXT CHECK (reasoning_effort IN ('low', 'medium', 'high', 'xhigh', 'max')),
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'failed')),
    error_code TEXT,
    lease_token BLOB CHECK (length(lease_token) = 16),
    lease_until INTEGER,
    created_at INTEGER NOT NULL,
    prompt_text TEXT,
    result TEXT CHECK (json_valid(result)),
    UNIQUE (report_id, report_version, language, prompt_version, prompt_id),
    CHECK ((prompt_id = zeroblob(16)) = (prompt_name IS NULL)),
    CHECK ((status = 'completed') = (result IS NOT NULL)),
    CHECK ((status = 'failed') = (error_code IS NOT NULL)),
    CHECK ((status = 'running') = ((lease_token IS NOT NULL) AND (lease_until IS NOT NULL)))
) STRICT;

INSERT INTO match_assessments (
    id, report_id, report_version, language, prompt_version, model, provider_base_url,
    reasoning_effort, status, error_code, lease_token, lease_until, created_at, prompt_text, result
)
SELECT id, report_id, report_version, language, prompt_version, model, provider_base_url,
       reasoning_effort, status, error_code, lease_token, lease_until, created_at, prompt_text, result
FROM match_assessments_v19;
DROP TABLE match_assessments_v19;
CREATE INDEX match_assessments_queue ON match_assessments (created_at, id)
    WHERE status IN ('queued', 'running');
