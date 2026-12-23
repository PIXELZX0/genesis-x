-- Widget components: parts agents made for one person, which any agent working for that
-- person puts in their widgets (see widget_components.rs). The built-in ones are in the
-- server, not here.
CREATE TABLE widget_components (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    -- Whose component it is, as for widgets: nobody else sees it.
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    -- The agent that made it, the only one that changes it.
    agent_id UUID REFERENCES agents(id) ON DELETE SET NULL,
    -- The chat it was made in.
    session_id UUID REFERENCES sessions(id) ON DELETE SET NULL,
    -- What layouts call it.
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    -- What it takes: { name: { type, description, required, default, options } }.
    props JSONB NOT NULL,
    -- The node it draws, with {{props.name}} where its props go.
    body JSONB NOT NULL,
    -- Values that show what it looks like: { props, data, family }.
    example JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, org_id, name)
);

-- The layout as its agent wrote it, when it uses components. `layout` then has them
-- replaced by the nodes they draw, which is all the clients know.
ALTER TABLE widgets ADD COLUMN source JSONB;
