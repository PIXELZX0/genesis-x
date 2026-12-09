//! Chat between people in an organization: direct chats between two members, group
//! chats between several, and one chat per team that everyone on the team is in.
//! Messages reach open panels live over `GET /api/orgs/{org}/rooms/events`.
use crate::{
    auth::Actor,
    error::{bad, forbidden, ApiResult, AppError},
    rbac::org_access,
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

struct Room {
    id: Uuid,
    org_id: Uuid,
    kind: String,
    team_id: Option<Uuid>,
}

/// The room, if the caller is in it: on its team for a team chat, a member otherwise.
async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<Room> {
    let r: (Uuid, Uuid, String, Option<Uuid>) =
        sqlx::query_as("SELECT id, org_id, kind, team_id FROM rooms WHERE id = $1")
            .bind(id)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("chat".into()))?;
    let room = Room { id: r.0, org_id: r.1, kind: r.2, team_id: r.3 };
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

async fn recipients(db: &sqlx::PgPool, room: &Room) -> ApiResult<Vec<Uuid>> {
    Ok(members_of(db, &[room.id]).await?.remove(&room.id).unwrap_or_default().into_iter().map(|m| m.0).collect())
}

fn members_json(m: &[(Uuid, String, String)]) -> Value {
    json!(m.iter().map(|(id, name, role)| json!({ "user_id": id, "name": name, "role": role })).collect::<Vec<_>>())
}

/// What a room is called for `me`: the team's or group's name, else the other people.
fn title(kind: &str, name: &str, members: &[(Uuid, String, String)], me: Uuid) -> String {
    if !name.is_empty() {
        return name.to_string();
    }
    let others: Vec<&str> = members.iter().filter(|m| m.0 != me).map(|m| m.1.as_str()).collect();
    match (kind, others.is_empty()) {
        (_, true) => members.first().map(|m| m.1.clone()).unwrap_or_default(),
        _ => others.join(", "),
    }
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
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, r.kind, COALESCE(t.name, r.name), r.team_id, r.created_at,
                lm.body, lm.user_id, lu.name, lm.created_at,
                (SELECT COUNT(*) FROM room_messages x
                  WHERE x.room_id = r.id AND x.id > COALESCE(rm.last_read_id, 0) AND x.user_id IS DISTINCT FROM $2)
           FROM rooms r
           LEFT JOIN teams t ON t.id = r.team_id
           LEFT JOIN room_members rm ON rm.room_id = r.id AND rm.user_id = $2
           LEFT JOIN LATERAL (SELECT body, user_id, created_at FROM room_messages
                               WHERE room_id = r.id ORDER BY id DESC LIMIT 1) lm ON true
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
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, kind, name, team_id, created_at, body, by, by_name, at, unread)| {
            let m = members.get(&id).map(Vec::as_slice).unwrap_or_default();
            json!({
                "id": id, "kind": kind, "name": name, "title": title(&kind, &name, m, actor.user_id),
                "team_id": team_id, "created_at": created_at, "members": members_json(m), "unread": unread,
                "last": body.map(|b| json!({ "body": b, "user_id": by, "user": by_name, "created_at": at })),
            })
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct CreateBody {
    user_ids: Vec<Uuid>,
    #[serde(default)]
    name: String,
}

/// `POST /api/orgs/{org}/rooms`: one other person opens the direct chat with them
/// (made the first time); two or more start a group chat.
pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<CreateBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let mut users: Vec<Uuid> = b.user_ids.into_iter().filter(|u| *u != actor.user_id).collect();
    users.sort();
    users.dedup();
    if users.is_empty() {
        return Err(bad("pick at least one other person"));
    }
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
    let id = if users.len() == 1 {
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
        id
    };
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Messages before this id (older ones); the newest when left out.
    before: Option<i64>,
}

fn message_json(id: i64, user_id: Option<Uuid>, user: Option<String>, body: String, at: DateTime<Utc>) -> Value {
    json!({ "id": id, "user_id": user_id, "user": user, "body": body, "created_at": at })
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
    let mut rows: Vec<(i64, Option<Uuid>, Option<String>, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT m.id, m.user_id, u.name, m.body, m.created_at FROM room_messages m LEFT JOIN users u ON u.id = m.user_id
          WHERE m.room_id = $1 AND ($2::bigint IS NULL OR m.id < $2) ORDER BY m.id DESC LIMIT $3",
    )
    .bind(id)
    .bind(q.before)
    .bind(PAGE + 1)
    .fetch_all(&st.db)
    .await?;
    let has_more = rows.len() as i64 > PAGE;
    rows.truncate(PAGE as usize);
    rows.reverse();
    let members = members_of(&st.db, &[id]).await?.remove(&id).unwrap_or_default();
    let last_read: i64 =
        sqlx::query_scalar("SELECT last_read_id FROM room_members WHERE room_id = $1 AND user_id = $2")
            .bind(id)
            .bind(actor.user_id)
            .fetch_optional(&st.db)
            .await?
            .unwrap_or(0);
    Ok(Json(json!({
        "id": room.id, "kind": room.kind, "name": name, "title": title(&room.kind, &name, &members, actor.user_id),
        "team_id": room.team_id, "members": members_json(&members), "last_read_id": last_read,
        "messages": rows.into_iter().map(|(i, u, n, b, at)| message_json(i, u, n, b, at)).collect::<Vec<_>>(),
        "has_more": has_more,
    })))
}

#[derive(Deserialize)]
pub struct SendBody {
    body: String,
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
    let (mid, at): (i64, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO room_messages (room_id, user_id, body) VALUES ($1, $2, $3) RETURNING id, created_at",
    )
    .bind(id)
    .bind(actor.user_id)
    .bind(body)
    .fetch_one(&st.db)
    .await?;
    sqlx::query("UPDATE rooms SET updated_at = now() WHERE id = $1").bind(id).execute(&st.db).await?;
    mark_read(&st.db, id, actor.user_id, mid).await?;
    let msg = message_json(mid, Some(actor.user_id), Some(actor.name.clone()), body.to_string(), at);
    let users = recipients(&st.db, &room).await?;
    st.rooms.send(users, json!({ "type": "message", "org_id": room.org_id, "room_id": id, "message": msg }));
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

/// `GET /api/orgs/{org}/rooms/events`: the caller's chat events in this organization.
pub async fn events(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    org_access(&st.db, &actor, org).await?;
    let me = actor.user_id;
    Ok(ws.on_upgrade(move |socket| pump(st, socket, org, me)))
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
