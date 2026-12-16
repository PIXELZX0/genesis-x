-- Plans: the goal and steps an agent sets for a session with `update_plan`, shown to
-- people as a checklist while it works. A step a subagent works on names the
-- `delegate_task` call (`call`).
ALTER TABLE sessions ADD COLUMN plan JSONB;

-- Skill review: after a hard session goes quiet (many tool calls or failures), the
-- agent's model turns what worked into a skill, or fixes the skill it used (harness
-- `skill_review`). The skill keeps the session it was learned from.
ALTER TABLE sessions ADD COLUMN skill_reviewed_through BIGINT;
ALTER TABLE skills ADD COLUMN learned_from_session UUID REFERENCES sessions(id) ON DELETE SET NULL;
