-- Messages sent while a run is going: delivered at the next step, or interrupting it.
CREATE TABLE session_inbox (
    id           BIGSERIAL PRIMARY KEY,
    session_id   UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    content      JSONB NOT NULL,
    interrupt    BOOLEAN NOT NULL DEFAULT false,
    created_by   UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    delivered_at TIMESTAMPTZ
);
CREATE INDEX session_inbox_pending_idx ON session_inbox (session_id) WHERE delivered_at IS NULL;
