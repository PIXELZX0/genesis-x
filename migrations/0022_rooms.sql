-- Chat between people: a direct chat between two members, a group chat between
-- several, or a team's chat. A team chat has no member rows of its own: everyone on
-- the team is in it, and room_members only keeps what each of them has read.
CREATE TABLE rooms (
    id         UUID PRIMARY KEY,
    org_id     UUID NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('direct', 'group', 'team')),
    team_id    UUID UNIQUE REFERENCES teams(id) ON DELETE CASCADE,
    -- Direct chats: the two user ids, sorted and joined, so there is one per pair.
    pair_key   TEXT,
    name       TEXT NOT NULL DEFAULT '',
    created_by UUID REFERENCES users(id) ON DELETE SET NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (org_id, pair_key),
    CHECK ((kind = 'team') = (team_id IS NOT NULL))
);

CREATE TABLE room_members (
    room_id      UUID NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    last_read_id BIGINT NOT NULL DEFAULT 0,
    joined_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (room_id, user_id)
);
CREATE INDEX room_members_user ON room_members (user_id);

CREATE TABLE room_messages (
    id         BIGSERIAL PRIMARY KEY,
    room_id    UUID NOT NULL REFERENCES rooms(id) ON DELETE CASCADE,
    user_id    UUID REFERENCES users(id) ON DELETE SET NULL,
    body       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX room_messages_room ON room_messages (room_id, id DESC);
