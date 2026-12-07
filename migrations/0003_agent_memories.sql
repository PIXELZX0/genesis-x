-- Long-term memory: named notes an agent writes with its memory tool and keeps
-- across sessions, with embeddings (pgvector) for semantic search and recall.
CREATE EXTENSION IF NOT EXISTS vector;

CREATE TABLE agent_memories (
    agent_id        UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    name            TEXT NOT NULL,
    description     TEXT NOT NULL,
    content         TEXT NOT NULL,
    session_id      UUID REFERENCES sessions(id) ON DELETE SET NULL,
    -- Dimensions depend on the model, so the column has none; `embedding_key`
    -- ("<provider kind>:<model>") says which model made it, and only vectors from the
    -- organization's current model are compared.
    embedding       vector,
    embedding_key   TEXT,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (agent_id, name)
);
CREATE INDEX agent_memories_recent_idx ON agent_memories (agent_id, updated_at DESC);

-- One embedding model per organization.
ALTER TABLE organizations
    ADD COLUMN embedding_credential_id UUID REFERENCES provider_credentials(id) ON DELETE SET NULL,
    ADD COLUMN embedding_model TEXT;
