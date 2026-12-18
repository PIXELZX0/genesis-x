-- Custom widgets: a layout an agent made for one person, the data it shows, and how that
-- data is refreshed (see widgets.rs). They show in the panel, the app and on the Home
-- Screen, Lock Screen and Mac desktop through the app's widget extension.
CREATE TABLE widgets (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    -- Whose widget it is: the person the agent made it for. Nobody else sees it.
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- The agent that made it, and that refreshes it.
    agent_id UUID REFERENCES agents(id) ON DELETE SET NULL,
    -- The chat it was made in.
    session_id UUID REFERENCES sessions(id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    layout JSONB NOT NULL,
    data JSONB NOT NULL DEFAULT '{}',
    -- A command run on one of the agent's computers; its JSON output becomes `data`.
    refresh_command TEXT,
    refresh_vm_id UUID REFERENCES vms(id) ON DELETE SET NULL,
    refresh_minutes INT,
    next_refresh_at TIMESTAMPTZ,
    data_updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX widgets_user ON widgets (user_id, org_id, created_at);
CREATE INDEX widgets_due ON widgets (next_refresh_at) WHERE refresh_command IS NOT NULL;
