-- The models a provider's own list has for agents to chat with, however many. They are
-- the provider's model menu unless an admin typed one (`models`), and are read again
-- every day.
ALTER TABLE provider_credentials ADD COLUMN listed_models TEXT[] NOT NULL DEFAULT '{}';

-- Lists of more than 60 models were not kept: have them read now.
UPDATE provider_credentials SET model_limits_at = NULL WHERE models = '{}';
