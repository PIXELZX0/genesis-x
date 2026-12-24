-- Model rules: named groups of models agents run on instead of one model, with how to
-- pick among them (see runtime/models.rs).
CREATE TABLE model_rules (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    -- order: the first, then the next ones when it fails. balance: sessions are spread
    -- over the models by weight.
    strategy   TEXT NOT NULL CHECK (strategy IN ('order', 'balance')),
    -- What a run does when the provider of its model is at one of its limits (use_limits).
    on_limit   TEXT NOT NULL CHECK (on_limit IN ('next', 'wait')),
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, name)
);

CREATE TABLE model_rule_models (
    rule_id       UUID NOT NULL REFERENCES model_rules(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    credential_id UUID NOT NULL REFERENCES provider_credentials(id) ON DELETE CASCADE,
    model         TEXT NOT NULL,
    weight        INTEGER NOT NULL DEFAULT 1 CHECK (weight > 0),
    PRIMARY KEY (rule_id, position)
);
CREATE INDEX model_rule_models_credential_idx ON model_rule_models (credential_id);

-- An agent on a rule keeps the rule's first model in credential_id and model: it runs on
-- that one once the rule is deleted.
ALTER TABLE agents ADD COLUMN model_rule_id UUID REFERENCES model_rules(id) ON DELETE SET NULL;
CREATE INDEX agents_model_rule_idx ON agents (model_rule_id) WHERE model_rule_id IS NOT NULL;

-- How much each provider may be used: {requests_per_minute, tokens_per_minute,
-- requests_per_day, max_concurrent, max_wait_secs}, all optional (runtime/throttle.rs).
ALTER TABLE provider_credentials ADD COLUMN use_limits JSONB NOT NULL DEFAULT '{}';
