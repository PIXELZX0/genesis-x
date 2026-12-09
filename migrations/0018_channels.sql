-- Channels: people talk to an agent from Telegram or Slack.
ALTER TABLE sessions DROP CONSTRAINT sessions_kind_check;
ALTER TABLE sessions ADD CONSTRAINT sessions_kind_check
    CHECK (kind IN ('chat', 'task', 'schedule', 'webhook', 'api', 'delegate', 'channel'));

CREATE TABLE agent_channels (
    id            UUID PRIMARY KEY,
    agent_id      UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN ('telegram', 'slack')),
    -- The bot as people see it, e.g. "@acme_ops_bot" or "Acme · @genesis".
    name          TEXT NOT NULL,
    -- JSON: bot_token, and signing_secret for Slack.
    secrets_enc   BYTEA NOT NULL,
    -- Who may talk to the agent: user ids or @usernames. Empty: nobody on Telegram,
    -- anyone in the workspace on Slack.
    allowed       TEXT[] NOT NULL DEFAULT '{}',
    -- Answer in groups and channels (when mentioned), not only in direct messages.
    groups        BOOLEAN NOT NULL DEFAULT true,
    enabled       BOOLEAN NOT NULL DEFAULT true,
    -- What the service told about the bot (ids, username, team).
    info          JSONB NOT NULL DEFAULT '{}',
    -- Telegram: the next update to fetch.
    cursor        BIGINT,
    status        TEXT,
    last_error    TEXT,
    last_event_at TIMESTAMPTZ,
    created_by    UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX agent_channels_agent_idx ON agent_channels (agent_id);

-- One session per Telegram chat, Slack DM or Slack thread.
CREATE TABLE channel_threads (
    channel_id UUID NOT NULL REFERENCES agent_channels(id) ON DELETE CASCADE,
    key        TEXT NOT NULL,
    session_id UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    -- Where replies go (chat id, or channel and thread).
    target     JSONB NOT NULL,
    PRIMARY KEY (channel_id, key)
);
CREATE UNIQUE INDEX channel_threads_session_idx ON channel_threads (session_id);

-- People who wrote but are not allowed, so someone can allow them.
CREATE TABLE channel_refused (
    channel_id UUID NOT NULL REFERENCES agent_channels(id) ON DELETE CASCADE,
    user_key   TEXT NOT NULL,
    display    TEXT NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (channel_id, user_key)
);
