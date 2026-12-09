-- Tokens each agent used per UTC day, for daily budgets and usage display.
CREATE TABLE agent_usage_daily (
    agent_id      UUID NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
    day           DATE NOT NULL,
    input_tokens  BIGINT NOT NULL DEFAULT 0,
    output_tokens BIGINT NOT NULL DEFAULT 0,
    PRIMARY KEY (agent_id, day)
);
