-- Indexes for lookups that read whole tables without them: lists the apps ask for every
-- few seconds, and deletes.

-- An agent's runs that are going (agent list, Overview, widgets). Few rows at any time.
CREATE INDEX sessions_going_idx ON sessions (agent_id) WHERE status IN ('running', 'queued');

-- A person's conversation with an agent, latest session first (chat list, thread).
CREATE INDEX sessions_person_idx ON sessions (agent_id, created_by, created_at DESC) WHERE kind IN ('chat', 'api');

-- What ran last on a computer.
CREATE INDEX tool_calls_vm_idx ON tool_calls (vm_id, started_at DESC) WHERE vm_id IS NOT NULL;

-- Deleting a session looks for its queued runs and for sessions forked from it, and
-- deleting an agent does so for each of its sessions.
CREATE INDEX tasks_session_idx ON tasks (session_id);
CREATE INDEX sessions_forked_idx ON sessions (forked_from_session_id) WHERE forked_from_session_id IS NOT NULL;
