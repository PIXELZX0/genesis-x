-- A review agent (one with the review MCP server, /api/review-mcp) is started by itself
-- once enough waits for review (runtime/auto_review.rs): when that last happened, and
-- the session it got.
ALTER TABLE agents
    ADD COLUMN review_started_at TIMESTAMPTZ,
    ADD COLUMN review_session_id UUID REFERENCES sessions(id) ON DELETE SET NULL;
