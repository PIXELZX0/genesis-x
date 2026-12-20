-- Command hooks of installed plugins (Claude Code's hooks format, PreToolUse and PostToolUse).
ALTER TABLE agent_plugins ADD COLUMN hooks jsonb NOT NULL DEFAULT '[]'::jsonb;
