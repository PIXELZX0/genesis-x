-- A subagent may go on after the call that started it was answered (another one of the
-- same turn finished first). `report_due`: the session that started it still has to get
-- its result. `report`: that result ({"text", "is_error"}), once the subagent ended.
ALTER TABLE sessions ADD COLUMN report_due boolean NOT NULL DEFAULT false;
ALTER TABLE sessions ADD COLUMN report jsonb;
CREATE INDEX sessions_report_due ON sessions (parent_session_id) WHERE report_due;
