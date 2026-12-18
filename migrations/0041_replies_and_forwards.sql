-- Replies and forwarded messages in chats between people.
--
-- A reply points at the message it answers, in the same chat; deleting that message
-- keeps the reply. A forwarded message carries a copy of what it forwards and who
-- wrote it (`{"from": …, "text": …, "at": …}`), since the original may be in a chat
-- or a conversation the people here cannot open. Its body is the forwarder's own note,
-- or empty.
ALTER TABLE room_messages
    ADD COLUMN reply_to  BIGINT REFERENCES room_messages(id) ON DELETE SET NULL,
    ADD COLUMN forwarded JSONB;
