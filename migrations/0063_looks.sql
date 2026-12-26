-- How the web panel looks: themes, what each person sees on their dashboard, and what
-- plugins add to or change in the panel.

-- Themes an organization made. `files` has the CSS and HTML for the whole panel and for
-- single pages (`looks::Look`).
CREATE TABLE themes (
    id UUID PRIMARY KEY,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    files JSONB NOT NULL DEFAULT '{}',
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX themes_org_name ON themes (org_id, lower(name));

-- What people see who picked no theme themselves: `builtin:<name>`, `own:<id>` or
-- `plugin:<plugin>/<name>`. None is the built-in dark one.
ALTER TABLE organizations ADD COLUMN theme TEXT;

-- One person's own choices in one organization.
CREATE TABLE panel_prefs (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    org_id UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    theme TEXT,
    -- {"main": [block], "side": [block], "composer": bool}; none is the standard one.
    dashboard JSONB,
    PRIMARY KEY (user_id, org_id)
);

-- Themes, pages and page changes of a plugin (`panel` in its manifest, `looks::Panel`).
-- Only the organization's copy of a plugin brings them.
ALTER TABLE agent_plugins ADD COLUMN panel JSONB;
