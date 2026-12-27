//! Chat between people in an organization: direct chats between two members, group
//! chats between several, and one chat per team that everyone on the team is in.
//! Messages reach open panels live over `GET /api/orgs/{org}/rooms/events`.
//!
//! Group and team chats can have agents in them too. An agent answers when it is
//! mentioned (`@name`), or every message when it is alone with one person; agents
//! mention each other to talk (see `runtime::rooms`).
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, forbidden, ApiResult, AppError},
    rbac::{org_access, Access},
    state::AppState,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    response::Response,
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use uuid::Uuid;

const MAX_BODY: usize = 10_000;
const PAGE: i64 = 100;

pub(crate) struct Room {
    pub id: Uuid,
    pub org_id: Uuid,
    pub kind: String,
    pub team_id: Option<Uuid>,
}

/// The room by id, whoever asks.
pub(crate) async fn fetch(db: &sqlx::PgPool, id: Uuid) -> ApiResult<Room> {
    let r: (Uuid, Uuid, String, Option<Uuid>) =
        sqlx::query_as("SELECT id, org_id, kind, team_id FROM rooms WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFound("chat".into()))?;
    Ok(Room { id: r.0, org_id: r.1, kind: r.2, team_id: r.3 })
}

/// The room, if the caller is in it: on its team for a team chat, a member otherwise.
pub(crate) async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<Room> {
    let room = fetch(&st.db, id).await?;
    let acc = org_access(&st.db, actor, room.org_id).await?;
    let inside = match room.team_id {
        Some(t) => acc.teams.contains_key(&t),
        None => {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT 1 FROM room_members WHERE room_id = $1 AND user_id = $2)",
            )
            .bind(room.id)
            .bind(actor.user_id)
            .fetch_one(&st.db)
            .await?
        }
    };
    if !inside {
        return Err(AppError::NotFound("chat".into()));
    }
    Ok(room)
}

/// Who is in each room: (user id, name, role on the team or "").
async fn members_of(db: &sqlx::PgPool, rooms: &[Uuid]) -> ApiResult<HashMap<Uuid, Vec<(Uuid, String, String)>>> {
    let rows: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "SELECT r.id, u.id, u.name, tm.role FROM rooms r
           JOIN team_members tm ON tm.team_id = r.team_id JOIN users u ON u.id = tm.user_id
          WHERE r.id = ANY($1)
         UNION ALL
         SELECT r.id, u.id, u.name, '' FROM rooms r
           JOIN room_members rm ON rm.room_id = r.id JOIN users u ON u.id = rm.user_id
          WHERE r.id = ANY($1) AND r.kind <> 'team'
         ORDER BY 3",
    )
    .bind(rooms)
    .fetch_all(db)
    .await?;
    let mut m: HashMap<Uuid, Vec<(Uuid, String, String)>> = HashMap::new();
    for (room, uid, name, role) in rows {
        m.entry(room).or_default().push((uid, name, role));
    }
    Ok(m)
}

pub(crate) async fn recipients(db: &sqlx::PgPool, room: &Room) -> ApiResult<Vec<Uuid>> {
    Ok(members_of(db, &[room.id]).await?.remove(&room.id).unwrap_or_default().into_iter().map(|m| m.0).collect())
}

/// An agent in a room: its id, name, and how its session for the room is doing.
#[derive(Debug, Clone)]
pub(crate) struct RoomAgent {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub status: String,
    pub session_id: Option<Uuid>,
}

/// The agents in each room.
pub(crate) async fn agents_of(db: &sqlx::PgPool, rooms: &[Uuid]) -> ApiResult<HashMap<Uuid, Vec<RoomAgent>>> {
    let rows: Vec<(Uuid, Uuid, String, String, Option<String>, Option<Uuid>)> = sqlx::query_as(
        "SELECT ra.room_id, a.id, a.name, a.description, s.status, ra.session_id FROM room_agents ra
           JOIN agents a ON a.id = ra.agent_id LEFT JOIN sessions s ON s.id = ra.session_id
          WHERE ra.room_id = ANY($1) ORDER BY a.name",
    )
    .bind(rooms)
    .fetch_all(db)
    .await?;
    let mut m: HashMap<Uuid, Vec<RoomAgent>> = HashMap::new();
    for (room, id, name, description, status, session_id) in rows {
        let status = status.unwrap_or_else(|| "idle".into());
        m.entry(room).or_default().push(RoomAgent { id, name, description, status, session_id });
    }
    Ok(m)
}

fn members_json(m: &[(Uuid, String, String)]) -> Value {
    json!(m.iter().map(|(id, name, role)| json!({ "user_id": id, "name": name, "role": role })).collect::<Vec<_>>())
}

fn agents_json(a: &[RoomAgent]) -> Value {
    json!(a
        .iter()
        .map(|a| json!({ "agent_id": a.id, "name": a.name, "description": a.description, "status": a.status, "session_id": a.session_id }))
        .collect::<Vec<_>>())
}

/// What a room is called for `me`: the team's or group's name, else the others in it.
fn title(kind: &str, name: &str, members: &[(Uuid, String, String)], agents: &[RoomAgent], me: Uuid) -> String {
    if !name.is_empty() {
        return name.to_string();
    }
    let mut others: Vec<&str> = members.iter().filter(|m| m.0 != me).map(|m| m.1.as_str()).collect();
    others.extend(agents.iter().map(|a| a.name.as_str()));
    match (kind, others.is_empty()) {
        (_, true) => members.first().map(|m| m.1.clone()).unwrap_or_default(),
        _ => others.join(", "),
    }
}

/// A room's title as its agents see it: its name, or who is in it.
pub(crate) async fn title_for_agents(db: &sqlx::PgPool, room: Uuid) -> ApiResult<String> {
    let name: String = sqlx::query_scalar(
        "SELECT COALESCE(t.name, r.name) FROM rooms r LEFT JOIN teams t ON t.id = r.team_id WHERE r.id = $1",
    )
    .bind(room)
    .fetch_one(db)
    .await?;
    Ok(name)
}

/// The people in a room, by name.
pub(crate) async fn people_names(db: &sqlx::PgPool, room: Uuid) -> ApiResult<Vec<String>> {
    Ok(members_of(db, &[room]).await?.remove(&room).unwrap_or_default().into_iter().map(|m| m.1).collect())
}

/// `GET /api/orgs/{org}/rooms`: the caller's chats with people, newest first.
pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    // Every team the caller is on has its chat, made the first time someone looks.
    let teams: Vec<Uuid> = acc.teams.keys().copied().collect();
    if !teams.is_empty() {
        sqlx::query(
            "INSERT INTO rooms (id, org_id, kind, team_id)
             SELECT gen_random_uuid(), $1, 'team', t FROM unnest($2::uuid[]) t
             ON CONFLICT (team_id) DO NOTHING",
        )
        .bind(org)
        .bind(&teams)
        .execute(&st.db)
        .await?;
    }
    type Row = (
        Uuid,
        String,
        String,
        Option<Uuid>,
        DateTime<Utc>,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        Option<DateTime<Utc>>,
        i64,
        Option<Uuid>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, r.kind, COALESCE(t.name, r.name), r.team_id, r.created_at,
                lm.body, lm.user_id, lu.name, lm.created_at,
                (SELECT COUNT(*) FROM room_messages x
                  WHERE x.room_id = r.id AND x.id > COALESCE(rm.last_read_id, 0) AND x.user_id IS DISTINCT FROM $2),
                lm.agent_id, COALESCE(la.name, lm.agent_name), lm.kind
           FROM rooms r
           LEFT JOIN teams t ON t.id = r.team_id
           LEFT JOIN room_members rm ON rm.room_id = r.id AND rm.user_id = $2
           LEFT JOIN LATERAL (SELECT CASE WHEN body = '' AND forwarded IS NOT NULL THEN forwarded->>'text' ELSE body END AS body,
                                    user_id, agent_id, agent_name, kind, created_at FROM room_messages
                               WHERE room_id = r.id ORDER BY id DESC LIMIT 1) lm ON true
           LEFT JOIN agents la ON la.id = lm.agent_id
           LEFT JOIN users lu ON lu.id = lm.user_id
          WHERE r.org_id = $1 AND (r.team_id = ANY($3) OR (r.kind <> 'team' AND rm.user_id IS NOT NULL))
          ORDER BY COALESCE(lm.created_at, r.created_at) DESC",
    )
    .bind(org)
    .bind(actor.user_id)
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let members = members_of(&st.db, &ids).await?;
    let agents = agents_of(&st.db, &ids).await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, kind, name, team_id, created_at, body, by, by_name, at, unread, agent_id, agent, mkind)| {
            let m = members.get(&id).map(Vec::as_slice).unwrap_or_default();
            let a = agents.get(&id).map(Vec::as_slice).unwrap_or_default();
            json!({
                "id": id, "kind": kind, "name": name, "title": title(&kind, &name, m, a, actor.user_id),
                "team_id": team_id, "created_at": created_at, "members": members_json(m), "agents": agents_json(a),
                "unread": unread,
                "last": body.map(|b| json!({
                    "body": b, "user_id": by, "user": by_name, "agent_id": agent_id, "agent": agent,
                    "kind": mkind, "created_at": at,
                })),
            })
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct CreateBody {
    #[serde(default)]
    user_ids: Vec<Uuid>,
    /// Agents to bring in; a chat with agents is always a group chat.
    #[serde(default)]
    agent_ids: Vec<Uuid>,
    #[serde(default)]
    name: String,
}

/// `POST /api/orgs/{org}/rooms`: one other person opens the direct chat with them
/// (made the first time); two or more, or any agents, start a group chat.
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let mut users: Vec<Uuid> = b.user_ids.into_iter().filter(|u| *u != actor.user_id).collect();
    users.sort();
    users.dedup();
    let mut agents = b.agent_ids;
    agents.sort();
    agents.dedup();
    if users.is_empty() && agents.is_empty() {
        return Err(bad("pick at least one other person or an agent"));
    }
    let agents = usable_agents(&st, &acc, None, &agents).await?;
    let known: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM org_members WHERE org_id = $1 AND user_id = ANY($2)")
        .bind(org)
        .bind(&users)
        .fetch_one(&st.db)
        .await?;
    if known != users.len() as i64 {
        return Err(bad("everyone in a chat must be a member of the organization"));
    }
    let name = b.name.trim();
    if name.chars().count() > 80 {
        return Err(bad("the name is too long"));
    }
    let mut tx = st.db.begin().await?;
    let id = if users.len() == 1 && agents.is_empty() {
        let (a, b) = (actor.user_id.min(users[0]), actor.user_id.max(users[0]));
        let key = format!("{a}:{b}");
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO rooms (id, org_id, kind, pair_key, created_by) VALUES ($1, $2, 'direct', $3, $4)
             ON CONFLICT (org_id, pair_key) DO UPDATE SET pair_key = EXCLUDED.pair_key RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(org)
        .bind(&key)
        .bind(actor.user_id)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO room_members (room_id, user_id) VALUES ($1, $2), ($1, $3) ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(a)
            .bind(b)
            .execute(&mut *tx)
            .await?;
        id
    } else {
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO rooms (id, org_id, kind, name, created_by) VALUES ($1, $2, 'group', $3, $4)")
            .bind(id)
            .bind(org)
            .bind(name)
            .bind(actor.user_id)
            .execute(&mut *tx)
            .await?;
        users.push(actor.user_id);
        sqlx::query("INSERT INTO room_members (room_id, user_id) SELECT $1, u FROM unnest($2::uuid[]) u")
            .bind(id)
            .bind(&users)
            .execute(&mut *tx)
            .await?;
        let ids: Vec<Uuid> = agents.iter().map(|a| a.0).collect();
        sqlx::query("INSERT INTO room_agents (room_id, agent_id, added_by) SELECT $1, a, $3 FROM unnest($2::uuid[]) a")
            .bind(id)
            .bind(&ids)
            .bind(actor.user_id)
            .execute(&mut *tx)
            .await?;
        id
    };
    tx.commit().await?;
    for (_, name) in &agents {
        audit::record(&st.db, Some(org), By::User(&actor), "room.agent.add", name).await;
    }
    Ok(Json(json!({ "id": id })))
}

/// The agents (id, name) a person may bring into a chat: in the organization and
/// usable by them, and, for a team's chat, the team's own or org-wide.
async fn usable_agents(
    st: &AppState,
    acc: &Access,
    team: Option<Uuid>,
    ids: &[Uuid],
) -> ApiResult<Vec<(Uuid, String)>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    if ids.len() > MAX_AGENTS {
        return Err(bad(format!("a chat has at most {MAX_AGENTS} agents")));
    }
    let rows: Vec<(Uuid, String, Option<Uuid>)> =
        sqlx::query_as("SELECT id, name, team_id FROM agents WHERE org_id = $1 AND id = ANY($2)")
            .bind(acc.org_id)
            .bind(ids)
            .fetch_all(&st.db)
            .await?;
    if rows.len() != ids.len() {
        return Err(bad("unknown agent"));
    }
    for (_, name, t) in &rows {
        if !acc.can_view(*t) {
            return Err(bad("unknown agent"));
        }
        if t.is_some() && team.is_some() && *t != team {
            return Err(bad(format!(
                "{name} belongs to another team; a team's chat takes the team's agents and org-wide ones"
            )));
        }
    }
    Ok(rows.into_iter().map(|(id, name, _)| (id, name)).collect())
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Messages before this id (older ones); the newest when left out.
    before: Option<i64>,
}

/// Who wrote a message.
#[derive(Debug, Clone)]
pub(crate) enum Author {
    Person(Uuid),
    Agent(Uuid, String),
    /// Genesis X itself; the body is JSON the panel words (`{ "code": …, … }`).
    Notice,
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: i64,
    user_id: Option<Uuid>,
    user: Option<String>,
    body: String,
    created_at: DateTime<Utc>,
    agent_id: Option<Uuid>,
    agent: Option<String>,
    kind: String,
    forwarded: Option<Value>,
    reply_id: Option<i64>,
    reply_who: Option<String>,
    reply_body: Option<String>,
}

/// A room message, with who wrote the message it replies to and how that one starts.
const MESSAGE_SQL: &str =
    "SELECT m.id, m.user_id, u.name AS user, m.body, m.created_at, m.agent_id, COALESCE(a.name, m.agent_name) AS agent, m.kind,
            m.forwarded, r.id AS reply_id, COALESCE(ru.name, ra.name, r.agent_name) AS reply_who,
            left(CASE WHEN r.body = '' THEN r.forwarded->>'text' ELSE r.body END, 300) AS reply_body
     FROM room_messages m LEFT JOIN users u ON u.id = m.user_id LEFT JOIN agents a ON a.id = m.agent_id
     LEFT JOIN room_messages r ON r.id = m.reply_to LEFT JOIN users ru ON ru.id = r.user_id LEFT JOIN agents ra ON ra.id = r.agent_id";

fn message_json(m: MessageRow) -> Value {
    json!({
        "id": m.id, "user_id": m.user_id, "user": m.user, "agent_id": m.agent_id, "agent": m.agent, "kind": m.kind,
        "body": m.body, "created_at": m.created_at, "forwarded": m.forwarded,
        "reply_to": m.reply_id.map(|id| json!({ "id": id, "who": m.reply_who, "body": m.reply_body })),
    })
}

/// What a person's message adds to plain text: the message it answers, or a copy of
/// one forwarded from elsewhere.
#[derive(Default)]
pub(crate) struct Extras {
    pub reply_to: Option<i64>,
    pub forwarded: Option<Value>,
}

/// Posts a message to a room and sends it to everyone in it. A person's or agent's
/// message then reaches the agents it calls on.
pub(crate) async fn post(st: &AppState, room: &Room, author: Author, body: &str) -> ApiResult<Value> {
    post_with(st, room, author, body, Extras::default()).await
}

pub(crate) async fn post_with(
    st: &AppState,
    room: &Room,
    author: Author,
    body: &str,
    extras: Extras,
) -> ApiResult<Value> {
    let (user, agent, kind) = match &author {
        Author::Person(u) => (Some(*u), None, "text"),
        Author::Agent(a, n) => (None, Some((*a, n.clone())), "text"),
        Author::Notice => (None, None, "notice"),
    };
    let reply_to = match extras.reply_to {
        Some(r) => Some(
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM room_messages WHERE id = $1 AND room_id = $2 AND kind = 'text'",
            )
            .bind(r)
            .bind(room.id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| bad("the message replied to is not in this chat"))?,
        ),
        None => None,
    };
    let mid: i64 = sqlx::query_scalar(
        "INSERT INTO room_messages (room_id, user_id, agent_id, agent_name, kind, body, reply_to, forwarded)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(room.id)
    .bind(user)
    .bind(agent.as_ref().map(|a| a.0))
    .bind(agent.as_ref().map(|a| a.1.clone()))
    .bind(kind)
    .bind(crate::runtime::pg_text(body).as_ref())
    .bind(reply_to)
    .bind(&extras.forwarded)
    .fetch_one(&st.db)
    .await?;
    sqlx::query("UPDATE rooms SET updated_at = now() WHERE id = $1").bind(room.id).execute(&st.db).await?;
    if let Some(u) = user {
        mark_read(&st.db, room.id, u, mid).await?;
    }
    let row: MessageRow = sqlx::query_as(&format!("{MESSAGE_SQL} WHERE m.id = $1")).bind(mid).fetch_one(&st.db).await?;
    let msg = message_json(row);
    let users = recipients(&st.db, room).await?;
    st.rooms.send(users, json!({ "type": "message", "org_id": room.org_id, "room_id": room.id, "message": msg }));
    if kind == "text" {
        crate::runtime::rooms::on_message(st, room.id, mid);
    }
    Ok(msg)
}

/// Tells everyone in the room that something about it changed (members, agents, an
/// agent started or stopped working).
pub(crate) async fn notify(st: &AppState, room: &Room, mut event: Value) -> ApiResult<()> {
    event["org_id"] = json!(room.org_id);
    event["room_id"] = json!(room.id);
    let users = recipients(&st.db, room).await?;
    st.rooms.send(users, event);
    Ok(())
}

/// `GET /api/rooms/{id}`: the room, who is in it, and a page of messages (oldest first).
pub async fn get(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    let name: String = sqlx::query_scalar(
        "SELECT COALESCE(t.name, r.name) FROM rooms r LEFT JOIN teams t ON t.id = r.team_id WHERE r.id = $1",
    )
    .bind(id)
    .fetch_one(&st.db)
    .await?;
    let mut rows: Vec<MessageRow> = sqlx::query_as(&format!(
        "{MESSAGE_SQL} WHERE m.room_id = $1 AND ($2::bigint IS NULL OR m.id < $2) ORDER BY m.id DESC LIMIT $3"
    ))
    .bind(id)
    .bind(q.before)
    .bind(PAGE + 1)
    .fetch_all(&st.db)
    .await?;
    let has_more = rows.len() as i64 > PAGE;
    rows.truncate(PAGE as usize);
    rows.reverse();
    let members = members_of(&st.db, &[id]).await?.remove(&id).unwrap_or_default();
    let agents = agents_of(&st.db, &[id]).await?.remove(&id).unwrap_or_default();
    let last_read: i64 =
        sqlx::query_scalar("SELECT last_read_id FROM room_members WHERE room_id = $1 AND user_id = $2")
            .bind(id)
            .bind(actor.user_id)
            .fetch_optional(&st.db)
            .await?
            .unwrap_or(0);
    Ok(Json(json!({
        "id": room.id, "kind": room.kind, "name": name, "title": title(&room.kind, &name, &members, &agents, actor.user_id),
        "team_id": room.team_id, "members": members_json(&members), "agents": agents_json(&agents),
        "last_read_id": last_read,
        "messages": rows.into_iter().map(message_json).collect::<Vec<_>>(),
        "has_more": has_more,
    })))
}

#[derive(Deserialize)]
pub struct SendBody {
    body: String,
    /// The message in this chat it answers.
    #[serde(default)]
    reply_to: Option<i64>,
}

/// Marks everything up to `upto` read for `user`.
async fn mark_read(db: &sqlx::PgPool, room: Uuid, user: Uuid, upto: i64) -> ApiResult<()> {
    sqlx::query(
        "INSERT INTO room_members (room_id, user_id, last_read_id) VALUES ($1, $2, $3)
         ON CONFLICT (room_id, user_id) DO UPDATE SET last_read_id = GREATEST(room_members.last_read_id, EXCLUDED.last_read_id)",
    )
    .bind(room)
    .bind(user)
    .bind(upto)
    .execute(db)
    .await?;
    Ok(())
}

/// `POST /api/rooms/{id}/messages`
pub async fn send(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SendBody>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    let body = b.body.trim();
    if body.is_empty() {
        return Err(bad("the message is empty"));
    }
    if body.chars().count() > MAX_BODY {
        return Err(bad(format!("messages are at most {MAX_BODY} characters")));
    }
    let extras = Extras { reply_to: b.reply_to, forwarded: None };
    let msg = post_with(&st, &room, Author::Person(actor.user_id), body, extras).await?;
    Ok(Json(msg))
}

#[derive(Deserialize)]
pub struct ReadBody {
    upto: i64,
}

/// `POST /api/rooms/{id}/read`: the caller has seen the messages up to `upto`.
pub async fn read(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<ReadBody>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    mark_read(&st.db, id, actor.user_id, b.upto).await?;
    // The caller's other panels update their unread counts.
    st.rooms.send(vec![actor.user_id], json!({ "type": "read", "org_id": room.org_id, "room_id": id }));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct UpdateBody {
    name: String,
}

/// `PATCH /api/rooms/{id}`: renames a group chat.
pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    if room.kind != "group" {
        return Err(bad("only group chats have a name of their own"));
    }
    let name = b.name.trim();
    if name.chars().count() > 80 {
        return Err(bad("the name is too long"));
    }
    sqlx::query("UPDATE rooms SET name = $2 WHERE id = $1").bind(id).bind(name).execute(&st.db).await?;
    let users = recipients(&st.db, &room).await?;
    st.rooms.send(users, json!({ "type": "room", "org_id": room.org_id, "room_id": id }));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AddBody {
    user_ids: Vec<Uuid>,
}

/// `POST /api/rooms/{id}/members`: adds people to a group chat.
pub async fn add_members(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    if room.kind != "group" {
        return Err(bad("people can be added to group chats only; start a group chat instead"));
    }
    let added = sqlx::query(
        "INSERT INTO room_members (room_id, user_id)
         SELECT $1, m.user_id FROM org_members m WHERE m.org_id = $2 AND m.user_id = ANY($3)
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(room.org_id)
    .bind(&b.user_ids)
    .execute(&st.db)
    .await?
    .rows_affected();
    let users = recipients(&st.db, &room).await?;
    st.rooms.send(users, json!({ "type": "room", "org_id": room.org_id, "room_id": id }));
    Ok(Json(json!({ "added": added })))
}

/// `DELETE /api/rooms/{id}/members/me`: leaves a group chat; the last one out deletes it.
pub async fn leave(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    if room.kind != "group" {
        return Err(forbidden());
    }
    sqlx::query("DELETE FROM room_members WHERE room_id = $1 AND user_id = $2")
        .bind(id)
        .bind(actor.user_id)
        .execute(&st.db)
        .await?;
    sqlx::query("DELETE FROM rooms WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM room_members WHERE room_id = $1)")
        .bind(id)
        .execute(&st.db)
        .await?;
    let mut users = recipients(&st.db, &room).await?;
    users.push(actor.user_id);
    st.rooms.send(users, json!({ "type": "room", "org_id": room.org_id, "room_id": id }));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct AddAgentsBody {
    agent_ids: Vec<Uuid>,
}

/// Agents in one chat at most.
const MAX_AGENTS: usize = 10;

/// `POST /api/rooms/{id}/agents`: brings agents into a group or team chat.
pub async fn add_agents(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<AddAgentsBody>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    if room.kind == "direct" {
        return Err(bad("agents join group and team chats; start a group chat with them instead"));
    }
    let acc = org_access(&st.db, &actor, room.org_id).await?;
    let have: Vec<Uuid> =
        sqlx::query_scalar("SELECT agent_id FROM room_agents WHERE room_id = $1").bind(id).fetch_all(&st.db).await?;
    let mut new: Vec<Uuid> = b.agent_ids.into_iter().filter(|a| !have.contains(a)).collect();
    new.sort();
    new.dedup();
    if have.len() + new.len() > MAX_AGENTS {
        return Err(bad(format!("a chat has at most {MAX_AGENTS} agents")));
    }
    let agents = usable_agents(&st, &acc, room.team_id, &new).await?;
    for (aid, name) in &agents {
        sqlx::query("INSERT INTO room_agents (room_id, agent_id, added_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
            .bind(id)
            .bind(aid)
            .bind(actor.user_id)
            .execute(&st.db)
            .await?;
        audit::record(&st.db, Some(room.org_id), By::User(&actor), "room.agent.add", name).await;
        let note = json!({ "code": "agent_added", "by": actor.name, "agent": name }).to_string();
        post(&st, &room, Author::Notice, &note).await?;
    }
    notify(&st, &room, json!({ "type": "room" })).await?;
    Ok(Json(json!({ "added": agents.len() })))
}

/// `DELETE /api/rooms/{id}/agents/{agent}`: takes an agent out of a chat; what it is
/// doing there stops.
pub async fn remove_agent(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, agent)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let room = load(&st, &actor, id).await?;
    let row: Option<(Option<Uuid>, String)> = sqlx::query_as(
        "SELECT ra.session_id, a.name FROM room_agents ra JOIN agents a ON a.id = ra.agent_id
          WHERE ra.room_id = $1 AND ra.agent_id = $2",
    )
    .bind(id)
    .bind(agent)
    .fetch_optional(&st.db)
    .await?;
    let (session, name) = row.ok_or_else(|| AppError::NotFound("agent in this chat".into()))?;
    sqlx::query("DELETE FROM room_agents WHERE room_id = $1 AND agent_id = $2")
        .bind(id)
        .bind(agent)
        .execute(&st.db)
        .await?;
    if let Some(s) = session {
        crate::runtime::stop(&st, s, Some(actor.user_id)).await?;
    }
    audit::record(&st.db, Some(room.org_id), By::User(&actor), "room.agent.remove", &name).await;
    let note = json!({ "code": "agent_removed", "by": actor.name, "agent": name }).to_string();
    post(&st, &room, Author::Notice, &note).await?;
    notify(&st, &room, json!({ "type": "room" })).await?;
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/orgs/{org}/rooms/events`: the caller's chat events in this organization.
pub async fn events(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    org_access(&st.db, &actor, org).await?;
    let me = actor.user_id;
    Ok(ws.protocols([crate::auth::WS_PROTOCOL]).on_upgrade(move |socket| pump(st, socket, org, me)))
}

async fn pump(st: AppState, mut ws: WebSocket, org: Uuid, me: Uuid) {
    let mut rx = st.rooms.subscribe();
    loop {
        tokio::select! {
            ev = rx.recv() => match ev {
                Ok(ev) => {
                    if ev.users.contains(&me) && ev.event["org_id"] == json!(org)
                        && ws.send(Message::Text(ev.event.to_string().into())).await.is_err()
                    {
                        return;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    if ws.send(Message::Text(json!({ "type": "resync" }).to_string().into())).await.is_err() { return }
                }
                Err(_) => return,
            },
            msg = ws.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            },
        }
    }
}
