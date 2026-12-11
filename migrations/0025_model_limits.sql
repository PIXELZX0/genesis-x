-- What each provider's model list says about its models: {"<model id>": {"context_window": n,
-- "max_output": n}}, read when the provider is added or tested, and when a run uses a model
-- the list has not been read for.
ALTER TABLE provider_credentials
    ADD COLUMN model_limits    JSONB NOT NULL DEFAULT '{}',
    ADD COLUMN model_limits_at TIMESTAMPTZ;
