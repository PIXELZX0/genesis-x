-- Questions an agent asks the person it talks with (`ask_user`), each with options to
-- pick from. They wait in approvals like the other requests; `result` holds the answers.
ALTER TABLE approvals
    DROP CONSTRAINT approvals_kind_check,
    ADD CONSTRAINT approvals_kind_check CHECK (kind IN ('tool', 'secret', 'takeover', 'question'));
