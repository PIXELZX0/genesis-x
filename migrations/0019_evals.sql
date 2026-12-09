-- Evals: suites of prompts with checks, run against an agent in sessions of kind 'eval'.
ALTER TABLE sessions DROP CONSTRAINT sessions_kind_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_kind_check
    CHECK (kind IN ('chat', 'task', 'schedule', 'webhook', 'api', 'delegate', 'channel', 'eval'));

CREATE TABLE eval_suites (
    id          UUID PRIMARY KEY,
    agent_id    UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    -- [{name, prompt, checks: [{type, value}]}]
    cases       JSONB NOT NULL,
    created_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (agent_id, name)
);

CREATE TABLE eval_runs (
    id          UUID PRIMARY KEY,
    suite_id    UUID NOT NULL REFERENCES eval_suites(id) ON DELETE CASCADE,
    status      TEXT NOT NULL DEFAULT 'running' CHECK (status IN ('running', 'done', 'cancelled')),
    -- The agent's model when the run started.
    model       TEXT NOT NULL,
    passed      INTEGER NOT NULL DEFAULT 0,
    total       INTEGER NOT NULL,
    started_by  UUID REFERENCES users(id) ON DELETE SET NULL,
    started_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ
);
CREATE INDEX eval_runs_suite_idx ON eval_runs (suite_id, started_at DESC);

CREATE TABLE eval_results (
    run_id      UUID NOT NULL REFERENCES eval_runs(id) ON DELETE CASCADE,
    idx         INTEGER NOT NULL,
    name        TEXT NOT NULL,
    session_id  UUID REFERENCES sessions(id) ON DELETE SET NULL,
    status      TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'running', 'pass', 'fail', 'error', 'cancelled')),
    -- [{type, value, pass, detail}]
    checks      JSONB NOT NULL DEFAULT '[]',
    error       TEXT,
    tokens      BIGINT,
    duration_ms INTEGER,
    PRIMARY KEY (run_id, idx)
);
