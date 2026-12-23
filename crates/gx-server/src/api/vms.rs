use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    hub::StreamOut,
    rbac::{org_access, Access, Res},
    state::AppState,
    vmops::{self, Vm},
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    response::Response,
    Json,
};
use gx_proto::{node::StreamTarget, vm::VmRequest};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

fn vm_json(vm: &Vm, agents: &[(Uuid, Uuid, String)]) -> Value {
    let mut v = serde_json::to_value(vm).unwrap_or_default();
    v["agents"] =
        json!(agents.iter().filter(|a| a.0 == vm.id).map(|a| json!({ "id": a.1, "name": a.2 })).collect::<Vec<_>>());
    v
}

async fn agents_of(st: &AppState, vms: &[Uuid]) -> ApiResult<Vec<(Uuid, Uuid, String)>> {
    Ok(sqlx::query_as("SELECT av.vm_id, a.id, a.name FROM agent_vms av JOIN agents a ON a.id = av.agent_id WHERE av.vm_id = ANY($1) ORDER BY a.name")
        .bind(vms)
        .fetch_all(&st.db)
        .await?)
}

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let a = org_access(&st.db, &actor, org).await?;
    let teams: Vec<Uuid> = a.teams.keys().copied().collect();
    let vms: Vec<Vm> = sqlx::query_as(&format!(
        "SELECT {} FROM {} WHERE v.org_id = $1 AND ($2 OR v.team_id IS NULL OR v.team_id = ANY($3)) ORDER BY v.created_at DESC",
        vmops::COLS,
        vmops::FROM
    ))
    .bind(org)
    .bind(a.all(Res::Computers))
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let agents = agents_of(&st, &vms.iter().map(|v| v.id).collect::<Vec<_>>()).await?;
    Ok(Json(json!(vms
        .iter()
        .map(|v| {
            let mut j = vm_json(v, &agents);
            j["can_manage"] = json!(a.can_manage(Res::Computers, v.team_id, v.creator()));
            j
        })
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct CreateVm {
    pub name: String,
    pub team_id: Option<Uuid>,
    pub image: Option<String>,
    pub cpus: Option<f32>,
    pub memory_mb: Option<i32>,
    pub node_id: Option<Uuid>,
    /// `container` (default) or `host`: the whole node `node_id` becomes the computer.
    #[serde(default)]
    pub kind: Option<String>,
}

/// Create + provision in the background. Shared with agent creation.
pub async fn create_vm(st: &AppState, actor: &Actor, org: Uuid, b: CreateVm) -> ApiResult<Vm> {
    let a = org_access(&st.db, actor, org).await?;
    a.require_create(Res::Computers, b.team_id)?;
    if b.node_id.is_some() && !actor.is_superadmin && !a.all(Res::Computers) {
        return Err(AppError::Forbidden("only admins can pin a computer to a node".into()));
    }
    let host = match b.kind.as_deref().unwrap_or(vmops::KIND_CONTAINER) {
        vmops::KIND_CONTAINER => false,
        vmops::KIND_HOST => true,
        _ => return Err(bad("kind must be container or host")),
    };
    // A whole-node computer is root on that host, and nodes belong to the system administrator.
    if host && !(actor.is_superadmin && actor.key.is_none()) {
        return Err(AppError::Forbidden("only system administrators can use a whole node as a computer".into()));
    }
    let image = b.image.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let vm = vmops::create(
        st,
        vmops::NewVm {
            org_id: org,
            team_id: b.team_id,
            name: b.name.trim().to_string(),
            host,
            image,
            cpus: b.cpus.unwrap_or(2.0),
            memory_mb: b.memory_mb.unwrap_or(4096),
            node_id: b.node_id,
            created_by_user: Some(actor.user_id),
            created_by_agent: None,
        },
    )
    .await?;
    audit::record(
        &st.db,
        Some(org),
        By::User(actor),
        "vm.create",
        &if vm.is_host() {
            format!("{} · whole node {}", vm.name, vm.node_name.as_deref().unwrap_or("?"))
        } else {
            format!("{} · {} vCPU · {} MB", vm.name, vm.cpus, vm.memory_mb)
        },
    )
    .await;
    let (st2, vm2) = (st.clone(), vm.clone());
    tokio::spawn(async move {
        if let Err(e) = vmops::provision(&st2, &vm2).await {
            tracing::warn!(vm = %vm2.name, "provisioning failed: {e}");
        }
    });
    Ok(vm)
}

pub async fn create(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<CreateVm>,
) -> ApiResult<Json<Value>> {
    let vm = create_vm(&st, &actor, org, b).await?;
    Ok(Json(vm_json(&vm, &[])))
}

pub async fn load(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<(Vm, Access)> {
    let vm = vmops::get(st, id).await?;
    let a = org_access(&st.db, actor, vm.org_id).await?;
    a.require_view(Res::Computers, vm.team_id)?;
    Ok((vm, a))
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    let agents = agents_of(&st, &[vm.id]).await?;
    let mut v = vm_json(&vm, &agents);
    v["can_manage"] = json!(a.can_manage(Res::Computers, vm.team_id, vm.creator()));
    let recent: Vec<(String, String, Option<String>, bool, chrono::DateTime<chrono::Utc>, Option<i32>, Uuid)> =
        sqlx::query_as(
            "SELECT t.name, a.name, t.output, t.is_error, t.started_at, t.duration_ms, t.session_id
         FROM tool_calls t JOIN sessions s ON s.id = t.session_id JOIN agents a ON a.id = s.agent_id
         WHERE t.vm_id = $1 ORDER BY t.started_at DESC LIMIT 20",
        )
        .bind(vm.id)
        .fetch_all(&st.db)
        .await?;
    v["recent_tool_calls"] = json!(recent
        .into_iter()
        .map(|(name, agent, out, err, at, ms, sid)| json!({
            "tool": name, "agent": agent, "is_error": err, "at": at, "duration_ms": ms, "session_id": sid,
            "summary": out.unwrap_or_default().lines().next().unwrap_or("").chars().take(160).collect::<String>(),
        }))
        .collect::<Vec<_>>());
    Ok(Json(v))
}

#[derive(Deserialize)]
pub struct PowerBody {
    action: String,
}

pub async fn power(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<PowerBody>,
) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    match b.action.as_str() {
        "start" => vmops::power(&st, &vm, true).await?,
        "stop" => vmops::power(&st, &vm, false).await?,
        "restart" => {
            vmops::power(&st, &vm, false).await?;
            vmops::power(&st, &vm, true).await?;
        }
        _ => return Err(bad("action must be start, stop or restart")),
    }
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), &format!("vm.{}", b.action), &vm.name).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    // An agent must keep at least one computer.
    let blocked: Vec<(String,)> = sqlx::query_as(
        "SELECT a.name FROM agent_vms av JOIN agents a ON a.id = av.agent_id
         WHERE av.vm_id = $1 AND (SELECT COUNT(*) FROM agent_vms o WHERE o.agent_id = av.agent_id) = 1",
    )
    .bind(vm.id)
    .fetch_all(&st.db)
    .await?;
    if !blocked.is_empty() {
        let names: Vec<String> = blocked.into_iter().map(|r| r.0).collect();
        return Err(AppError::Conflict(format!(
            "this is the only computer of {}; attach another computer to them first",
            names.join(", ")
        )));
    }
    vmops::destroy(&st, &vm).await?;
    // Keep a default computer for agents that lost theirs.
    sqlx::query(
        "UPDATE agent_vms av SET is_default = true WHERE (av.agent_id, av.vm_id) IN (
            SELECT DISTINCT ON (agent_id) agent_id, vm_id FROM agent_vms
            WHERE agent_id NOT IN (SELECT agent_id FROM agent_vms WHERE is_default) ORDER BY agent_id, vm_id)",
    )
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.delete", &vm.name).await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SetAgents {
    agent_ids: Vec<Uuid>,
}

/// Choose the agents that use this computer. Each agent added or removed must be one
/// the person manages, and every agent keeps at least one computer.
pub async fn set_agents(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SetAgents>,
) -> ApiResult<Json<Value>> {
    let (vm, acc) = load(&st, &actor, id).await?;
    let mut want = b.agent_ids;
    want.sort();
    want.dedup();
    let had: Vec<Uuid> =
        sqlx::query_scalar("SELECT agent_id FROM agent_vms WHERE vm_id = $1").bind(vm.id).fetch_all(&st.db).await?;
    let added: Vec<Uuid> = want.iter().filter(|a| !had.contains(a)).copied().collect();
    let removed: Vec<Uuid> = had.iter().filter(|a| !want.contains(a)).copied().collect();
    if added.is_empty() && removed.is_empty() {
        return get(State(st), actor, Path(id)).await;
    }
    let changed: Vec<Uuid> = added.iter().chain(&removed).copied().collect();
    let rows: Vec<(Uuid, String, Option<Uuid>, Option<Uuid>, i64)> = sqlx::query_as(
        "SELECT a.id, a.name, a.team_id, a.created_by, (SELECT COUNT(*) FROM agent_vms o WHERE o.agent_id = a.id)
         FROM agents a WHERE a.id = ANY($1) AND a.org_id = $2",
    )
    .bind(&changed)
    .bind(vm.org_id)
    .fetch_all(&st.db)
    .await?;
    if rows.len() != changed.len() {
        return Err(bad("unknown agent"));
    }
    let mut alone = Vec::new();
    for (aid, name, team, created_by, computers) in &rows {
        acc.require_manage(Res::Agents, *team, *created_by)?;
        if added.contains(aid) && vm.team_id.is_some() && vm.team_id != *team {
            return Err(bad(format!("{name} is not in this computer's team, so it cannot use it")));
        }
        if removed.contains(aid) && *computers <= 1 {
            alone.push(name.clone());
        }
    }
    if !alone.is_empty() {
        return Err(AppError::Conflict(format!(
            "this is the only computer of {}; give them another computer first",
            alone.join(", ")
        )));
    }
    let mut tx = st.db.begin().await?;
    sqlx::query("DELETE FROM agent_vms WHERE vm_id = $1 AND agent_id = ANY($2)")
        .bind(vm.id)
        .bind(&removed)
        .execute(&mut *tx)
        .await?;
    for aid in &added {
        sqlx::query(
            "INSERT INTO agent_vms (agent_id, vm_id, is_default)
             VALUES ($1, $2, NOT EXISTS (SELECT 1 FROM agent_vms WHERE agent_id = $1 AND is_default))",
        )
        .bind(aid)
        .bind(vm.id)
        .execute(&mut *tx)
        .await?;
    }
    // An agent that lost its default computer gets another one.
    sqlx::query(
        "UPDATE agent_vms av SET is_default = true WHERE (av.agent_id, av.vm_id) IN (
            SELECT DISTINCT ON (agent_id) agent_id, vm_id FROM agent_vms
            WHERE agent_id = ANY($1) AND agent_id NOT IN (SELECT agent_id FROM agent_vms WHERE is_default)
            ORDER BY agent_id, vm_id)",
    )
    .bind(&removed)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let names =
        |ids: &[Uuid]| rows.iter().filter(|r| ids.contains(&r.0)).map(|r| r.1.as_str()).collect::<Vec<_>>().join(", ");
    let mut what = Vec::new();
    if !added.is_empty() {
        what.push(format!("+ {}", names(&added)));
    }
    if !removed.is_empty() {
        what.push(format!("- {}", names(&removed)));
    }
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.agents", &format!("{} · {}", vm.name, what.join(" ")))
        .await;
    get(State(st), actor, Path(id)).await
}

#[derive(Deserialize)]
pub struct PathQuery {
    path: Option<String>,
}

pub async fn list_files(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let (vm, _) = load(&st, &actor, id).await?;
    let out = vmops::call(
        &st,
        &vm,
        VmRequest::ListDir { path: q.path.unwrap_or_else(|| ".".into()) },
        Duration::from_secs(30),
    )
    .await
    .map_err(AppError::Unavailable)?;
    if out.is_error {
        return Err(bad(out.text));
    }
    Ok(Json(out.data.unwrap_or(Value::Null)))
}

pub async fn read_file(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<PathQuery>,
) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    // Reading files can expose secrets on the computer; require manage rights.
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    let path = q.path.ok_or_else(|| bad("path is required"))?;
    let out =
        vmops::call(&st, &vm, VmRequest::ReadFile { path, offset: None, limit: Some(5000) }, Duration::from_secs(30))
            .await
            .map_err(AppError::Unavailable)?;
    Ok(Json(json!(out)))
}

#[derive(Deserialize)]
pub struct TermQuery {
    cols: Option<u16>,
    rows: Option<u16>,
}

/// Bridge a browser WebSocket to a byte stream on the computer (terminal or VNC).
pub(crate) async fn bridge(st: AppState, mut ws: WebSocket, vm: Vm, target: StreamTarget) {
    let Some(node) = vm.node_id else { return };
    let (sid, mut rx) = match st.hub.open_stream(node, vm.id, target) {
        Ok(x) => x,
        Err(e) => {
            let _ = ws
                .send(Message::Close(Some(axum::extract::ws::CloseFrame { code: 1011, reason: e.to_string().into() })))
                .await;
            return;
        }
    };
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(StreamOut::Data(d)) => if ws.send(Message::Binary(d.into())).await.is_err() { break },
                other => {
                    let reason = match other { Some(StreamOut::Closed(Some(r))) => r, _ => "closed".into() };
                    let _ = ws.send(Message::Close(Some(axum::extract::ws::CloseFrame { code: 1000, reason: reason.chars().take(100).collect::<String>().into() }))).await;
                    return;
                }
            },
            msg = ws.recv() => match msg {
                Some(Ok(Message::Binary(b))) => st.hub.stream_send(node, sid, &b),
                Some(Ok(Message::Text(t))) => st.hub.stream_text(node, sid, t.to_string()),
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            },
        }
    }
    st.hub.close_stream(node, sid);
}

pub async fn terminal(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<TermQuery>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.terminal", &vm.name).await;
    let target = StreamTarget::Pty { cols: q.cols.unwrap_or(120), rows: q.rows.unwrap_or(32) };
    Ok(ws.on_upgrade(move |socket| bridge(st, socket, vm, target)))
}

pub async fn vnc(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    Ok(ws.protocols(["binary"]).on_upgrade(move |socket| bridge(st, socket, vm, StreamTarget::Vnc)))
}

// ---- Snapshots ----

/// Whether the computer's node can take snapshots of it (not of whole-node computers).
async fn snapshots_supported(st: &AppState, vm: &Vm) -> ApiResult<bool> {
    let Some(node) = vm.node_id else { return Ok(false) };
    let features: Vec<String> = sqlx::query_scalar("SELECT features FROM nodes WHERE id = $1")
        .bind(node)
        .fetch_optional(&st.db)
        .await?
        .unwrap_or_default();
    Ok(!vm.is_host() && features.iter().any(|f| f == gx_proto::node::FEATURE_SNAPSHOTS))
}

pub async fn list_snapshots(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    type Row = (Uuid, String, String, Option<String>, Option<i64>, Option<String>, chrono::DateTime<chrono::Utc>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT s.id, s.name, s.status, s.error, s.size_bytes, u.name, s.created_at FROM vm_snapshots s
         LEFT JOIN users u ON u.id = s.created_by WHERE s.vm_id = $1 ORDER BY s.created_at DESC",
    )
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!({
        "supported": snapshots_supported(&st, &vm).await?,
        "can_manage": a.can_manage(Res::Computers, vm.team_id, vm.creator()),
        "snapshots": rows.into_iter().map(|(sid, name, status, error, size, by, at)| json!({
            "id": sid, "name": name, "status": status, "error": error, "size_bytes": size, "created_by": by, "created_at": at,
        })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct SnapshotBody {
    name: Option<String>,
}

pub async fn take_snapshot(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<SnapshotBody>,
) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    if !snapshots_supported(&st, &vm).await? {
        return Err(bad(if vm.is_host() {
            "a whole-node computer cannot be snapshotted"
        } else {
            "this computer's node cannot take snapshots; update its gx-node"
        }));
    }
    if !["running", "stopped"].contains(&vm.status.as_str()) {
        return Err(bad("the computer must be running or stopped"));
    }
    let name = b
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| chrono::Utc::now().format("snapshot-%Y%m%d-%H%M%S").to_string());
    if name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err(bad("snapshot names use letters, digits, '-', '_' or '.', up to 64"));
    }
    let busy: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM vm_snapshots WHERE vm_id = $1 AND status = 'creating')")
            .bind(id)
            .fetch_one(&st.db)
            .await?;
    if busy {
        return Err(AppError::Conflict("a snapshot of this computer is already being taken".into()));
    }
    let sid = Uuid::new_v4();
    let n = sqlx::query(
        "INSERT INTO vm_snapshots (id, vm_id, name, created_by) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING",
    )
    .bind(sid)
    .bind(id)
    .bind(&name)
    .bind(actor.user_id)
    .execute(&st.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::Conflict(format!("this computer already has a snapshot named {name}")));
    }
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.snapshot", &format!("{} · {name}", vm.name)).await;
    // Saving a disk can take minutes: the list shows it as taking until the node answers.
    let node = vm.node_id.expect("supported means placed");
    tokio::spawn(async move {
        let op = gx_proto::node::NodeOp::SnapshotVm { vm_id: id, snapshot_id: sid };
        let (status, error, size) = match st.hub.request(node, op, Duration::from_secs(1800)).await {
            Ok(v) => ("ready", None, v.get("size_bytes").and_then(Value::as_i64)),
            Err(e) => ("error", Some(e.to_string()), None),
        };
        let _ = sqlx::query("UPDATE vm_snapshots SET status = $2, error = $3, size_bytes = $4 WHERE id = $1")
            .bind(sid)
            .bind(status)
            .bind(error)
            .bind(size)
            .execute(&st.db)
            .await;
    });
    Ok(Json(json!({ "id": sid, "name": name })))
}

async fn load_snapshot(st: &AppState, vm: Uuid, sid: Uuid) -> ApiResult<(String, String)> {
    sqlx::query_as("SELECT name, status FROM vm_snapshots WHERE id = $1 AND vm_id = $2")
        .bind(sid)
        .bind(vm)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("snapshot".into()))
}

/// Replace the computer's disk with the snapshot and start it again.
pub async fn restore_snapshot(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    let (name, status) = load_snapshot(&st, id, sid).await?;
    if status != "ready" {
        return Err(bad("the snapshot is not ready"));
    }
    let node = vm.node_id.ok_or_else(|| bad("the computer has no node"))?;
    let op = gx_proto::node::NodeOp::RestoreVm { vm_id: id, snapshot_id: sid };
    if let Err(e) = st.hub.request(node, op, Duration::from_secs(1800)).await {
        // The node may have removed the old disk before failing.
        let _ = sqlx::query("UPDATE vms SET status = 'error', error = $2 WHERE id = $1")
            .bind(id)
            .bind(format!("restoring {name} failed: {e}"))
            .execute(&st.db)
            .await;
        return Err(bad(format!("restoring {name} failed: {e}")));
    }
    sqlx::query("UPDATE vms SET status = 'running', error = NULL WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.restore", &format!("{} · {name}", vm.name)).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_snapshot(
    State(st): State<AppState>,
    actor: Actor,
    Path((id, sid)): Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Value>> {
    let (vm, a) = load(&st, &actor, id).await?;
    a.require_manage(Res::Computers, vm.team_id, vm.creator())?;
    let (name, status) = load_snapshot(&st, id, sid).await?;
    if status == "creating" {
        return Err(bad("the snapshot is still being taken"));
    }
    vmops::delete_snapshot(&st, &vm, sid).await?;
    sqlx::query("DELETE FROM vm_snapshots WHERE id = $1").bind(sid).execute(&st.db).await?;
    audit::record(&st.db, Some(vm.org_id), By::User(&actor), "vm.snapshot.delete", &format!("{} · {name}", vm.name))
        .await;
    Ok(Json(json!({ "ok": true })))
}
