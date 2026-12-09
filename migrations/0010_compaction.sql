-- Harness settings per agent (runtime::harness::Harness, JSON so fields can be added).
ALTER TABLE agents ADD COLUMN harness JSONB NOT NULL DEFAULT '{}';

-- Context compaction: the model sees the summary instead of every message before
-- `through_message_id`. The messages themselves are kept.
CREATE TABLE session_compactions (
    id                 BIGSERIAL PRIMARY KEY,
    session_id         UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    through_message_id BIGINT NOT NULL,
    summary            TEXT NOT NULL,
    tokens_before      BIGINT NOT NULL,
    tokens_after       BIGINT NOT NULL,
    -- The model could not summarize, so the summary lists the user's messages only.
    fallback           BOOLEAN NOT NULL DEFAULT FALSE,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX session_compactions_session_idx ON session_compactions (session_id, id);
