//! Node management (superadmin) and the node connection endpoint.
use crate::{
    audit::{self, By},
    auth::Actor,
    crypto::{sha256_hex, token},
    error::{bad, ApiResult, AppError},
    state::AppState,
};
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::Response,
    Json,
};
use base64::Engine;
use futures::{SinkExt, StreamExt};
use gx_proto::node::{NodeToServer, ServerToNode, VmState};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::mpsc;
use uuid::Uuid;

fn require_su(actor: &Actor) -> ApiResult<()> {
    if actor.is_superadmin && actor.key.is_none() {
        Ok(())
    } else {
        Err(AppError::Forbidden("only system administrators manage nodes".into()))
    }
}

pub async fn list(State(st): State<AppState>, actor: Actor) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    type Row = (
        Uuid,
        String,
        Value,
        Option<String>,
        Value,
        Option<String>,
        String,
        Option<chrono::DateTime<chrono::Utc>>,
        Vec<String>,
        f64,
        i64,
        i64,
        Option<Value>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT n.id, n.name, n.labels, n.provider, n.capacity, n.version, n.status, n.last_seen_at, n.features,
                COALESCE(SUM(v.cpus) FILTER (WHERE v.status = 'running'), 0)::float8,
                COALESCE(SUM(v.memory_mb) FILTER (WHERE v.status = 'running'), 0)::int8,
                COUNT(v.id),
                (SELECT json_build_object('id', h.id, 'name', h.name, 'status', h.status)
                 FROM vms h WHERE h.node_id = n.id AND h.kind = 'host')
         FROM nodes n LEFT JOIN vms v ON v.node_id = n.id GROUP BY n.id ORDER BY n.name",
    )
    .fetch_all(&st.db)
    .await?;
    Ok(Json(json!(rows
        .into_iter()
        .map(|(id, name, labels, provider, cap, version, status, seen, features, cpu, mem, vms, host)| json!({
            "id": id, "name": name, "labels": labels, "provider": provider, "capacity": cap, "version": version,
            "status": if st.hub.is_online(id) { "online".to_string() } else { status }, "last_seen_at": seen,
            "used": { "cpus": cpu, "memory_mb": mem }, "vm_count": vms,
            "features": features, "host_computer": host,
        }))
        .collect::<Vec<_>>())))
}

#[derive(Deserialize)]
pub struct Body {
    name: String,
}

/// The installer; `sh -s node` installs a node with Docker Compose.
const INSTALL_SCRIPT: &str = "https://raw.githubusercontent.com/PIXELZX0/genesis-x/main/install.sh";

pub async fn create(State(st): State<AppState>, actor: Actor, Json(b): Json<Body>) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let name = b.name.trim();
    if !crate::vmops::valid_name(name) {
        return Err(bad("node names use letters, digits, '-', '_' or '.'"));
    }
    let tok = token("gxn_");
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO nodes (id, name, token_hash) VALUES ($1,$2,$3)")
        .bind(id)
        .bind(name)
        .bind(sha256_hex(&tok))
        .execute(&st.db)
        .await?;
    audit::record(&st.db, None, By::User(&actor), "node.create", name).await;
    let server = st.cfg.public_url.trim_end_matches('/');
    let docker = format!(
        "docker network create gx-net 2>/dev/null; docker run -d --name gx-node --restart unless-stopped --network gx-net \\\n  -v /var/run/docker.sock:/var/run/docker.sock -v gx-node:/var/lib/genesis-x/node \\\n  -e GX_SERVER={server} -e GX_NODE_TOKEN={tok} -e GX_NODE_NAME={name} \\\n  {} gx-node",
        st.cfg.node_image
    );
    let version = st.cfg.release.as_deref().map(|v| format!(" GX_VERSION={v}")).unwrap_or_default();
    let install = format!(
        "curl -fsSL {INSTALL_SCRIPT} |\n  GX_SERVER={server} GX_NODE_TOKEN={tok} \\\n  GX_NODE_NAME={name}{version} sh -s node"
    );
    Ok(Json(json!({
        "id": id, "token": tok,
        "install_command": install,
        "command": format!("gx-node --server {server} --token {tok} --name {name} --provider docker"),
        "docker_command": docker,
        "note": "The join token is shown only once.",
    })))
}

/// Registers the node the installer set up on the control plane's host (`GX_LOCAL_NODE_TOKEN`),
/// unless its token is known already. Its name is `name`, or `name-2`, … when taken.
pub async fn register_local(db: &sqlx::PgPool, tok: &str, name: &str) -> anyhow::Result<()> {
    if tok.len() < 16 {
        anyhow::bail!("GX_LOCAL_NODE_TOKEN is too short");
    }
    let hash = sha256_hex(tok);
    let known: Option<(Uuid,)> =
        sqlx::query_as("SELECT id FROM nodes WHERE token_hash = $1").bind(&hash).fetch_optional(db).await?;
    if known.is_some() {
        return Ok(());
    }
    let base = if crate::vmops::valid_name(name) { name } else { "local-docker" };
    for i in 1..=100 {
        let candidate = if i == 1 { base.to_string() } else { format!("{base}-{i}") };
        let added = sqlx::query("INSERT INTO nodes (id, name, token_hash) VALUES ($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(Uuid::new_v4())
            .bind(&candidate)
            .bind(&hash)
            .execute(db)
            .await?
            .rows_affected();
        if added == 1 {
            audit::record(db, None, By::System("installer"), "node.create", &candidate).await;
            tracing::info!(node = %candidate, "registered the node on this host");
            return Ok(());
        }
    }
    anyhow::bail!("could not register the node on this host: the names {base} to {base}-100 are taken")
}

/// `PATCH /api/nodes/{id}`: rename a node. The node is known by its token, so it keeps
/// working under the new name; the name it was started with (`GX_NODE_NAME`) is not read.
pub async fn rename(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<Body>,
) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let name = b.name.trim();
    if !crate::vmops::valid_name(name) {
        return Err(bad("node names use letters, digits, '-', '_' or '.'"));
    }
    let taken: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM nodes WHERE name = $1 AND id <> $2")
        .bind(name)
        .bind(id)
        .fetch_optional(&st.db)
        .await?;
    if taken.is_some() {
        return Err(AppError::Conflict(format!("another node is named {name}")));
    }
    let (old,): (String,) = sqlx::query_as(
        "UPDATE nodes n SET name = $2 FROM (SELECT name FROM nodes WHERE id = $1) o WHERE n.id = $1 RETURNING o.name",
    )
    .bind(id)
    .bind(name)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("node".into()))?;
    if old != name {
        audit::record(&st.db, None, By::User(&actor), "node.rename", &format!("{old} → {name}")).await;
    }
    Ok(Json(json!({ "ok": true, "name": name })))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    require_su(&actor)?;
    let (vms,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM vms WHERE node_id = $1").bind(id).fetch_one(&st.db).await?;
    if vms > 0 {
        return Err(AppError::Conflict(format!("{vms} computer(s) still live on this node; delete them first")));
    }
    let (name,): (String,) = sqlx::query_as("DELETE FROM nodes WHERE id = $1 RETURNING name")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("node".into()))?;
    audit::record(&st.db, None, By::User(&actor), "node.delete", &name).await;
    Ok(Json(json!({ "ok": true })))
}

/// `GET /api/node/connect`: nodes dial in here and authenticate with their join token.
pub async fn connect(State(st): State<AppState>, ws: WebSocketUpgrade) -> Response {
    ws.max_message_size(64 << 20).on_upgrade(move |socket| async move {
        if let Err(e) = node_session(st, socket).await {
            tracing::warn!("node session ended: {e:#}");
        }
    })
}

async fn send(ws: &mut WebSocket, m: &ServerToNode) -> anyhow::Result<()> {
    ws.send(Message::Text(serde_json::to_string(m)?.into())).await?;
    Ok(())
}

async fn node_session(st: AppState, mut ws: WebSocket) -> anyhow::Result<()> {
    let hello = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            match ws.recv().await {
                Some(Ok(Message::Text(t))) => {
                    return serde_json::from_str::<NodeToServer>(t.as_str()).map_err(anyhow::Error::from)
                }
                Some(Ok(_)) => continue,
                _ => anyhow::bail!("closed before hello"),
            }
        }
    })
    .await??;
    let NodeToServer::Hello { token, name, version, provider, capacity, labels, update, features } = hello else {
        anyhow::bail!("expected hello");
    };
    let node: Option<(Uuid, String)> = sqlx::query_as("SELECT id, name FROM nodes WHERE token_hash = $1")
        .bind(sha256_hex(&token))
        .fetch_optional(&st.db)
        .await?;
    let Some((node_id, node_name)) = node else {
        send(&mut ws, &ServerToNode::Rejected { reason: "unknown join token".into() }).await?;
        anyhow::bail!("node {name} presented an unknown token");
    };
    sqlx::query("UPDATE nodes SET status = 'online', last_seen_at = now(), version = $2, provider = $3, capacity = $4, labels = $5, update_info = $6, features = $7 WHERE id = $1")
        .bind(node_id)
        .bind(&version)
        .bind(&provider)
        .bind(serde_json::to_value(capacity)?)
        .bind(serde_json::to_value(&labels)?)
        .bind(update.map(serde_json::to_value).transpose()?)
        .bind(&features)
        .execute(&st.db)
        .await?;
    send(&mut ws, &ServerToNode::Welcome { node_id }).await?;
    tracing::info!(node = %node_name, %provider, "node connected");

    let (tx, mut rx) = mpsc::unbounded_channel::<ServerToNode>();
    let conn = st.hub.register(node_id, tx);
    let (mut sink, mut stream) = ws.split();
    let writer = tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            let Ok(text) = serde_json::to_string(&m) else { continue };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    let result: anyhow::Result<()> = async {
        loop {
            let msg = match tokio::time::timeout(Duration::from_secs(60), stream.next()).await {
                Ok(Some(Ok(m))) => m,
                Ok(Some(Err(e))) => return Err(e.into()),
                Ok(None) => return Ok(()),
                Err(_) => anyhow::bail!("node went silent"),
            };
            let Message::Text(t) = msg else { continue };
            match serde_json::from_str::<NodeToServer>(t.as_str()) {
                Ok(NodeToServer::Reply { req_id, result }) => st.hub.resolve(req_id, result),
                Ok(NodeToServer::StreamData { stream_id, data }) => {
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
                        st.hub.stream_data(stream_id, bytes);
                    }
                }
                Ok(NodeToServer::StreamClosed { stream_id, reason }) => st.hub.stream_closed(stream_id, reason),
                Ok(NodeToServer::Heartbeat { vms, update }) => {
                    sqlx::query("UPDATE nodes SET last_seen_at = now(), status = 'online', update_info = $2 WHERE id = $1")
                        .bind(node_id)
                        .bind(update.map(serde_json::to_value).transpose()?)
                        .execute(&st.db)
                        .await?;
                    for r in vms {
                        let (status, err) = match r.state {
                            VmState::Running => ("running", None),
                            VmState::Stopped => ("stopped", None),
                            VmState::Error => ("error", Some("the computer failed on its node")),
                            VmState::Missing => ("error", Some("the computer no longer exists on its node")),
                            VmState::Creating => continue,
                        };
                        // Rows still being provisioned are owned by the provisioning task.
                        sqlx::query("UPDATE vms SET status = $3, error = COALESCE($4, error) WHERE id = $1 AND node_id = $2 AND status <> 'creating' AND status <> $3")
                            .bind(r.vm_id)
                            .bind(node_id)
                            .bind(status)
                            .bind(err)
                            .execute(&st.db)
                            .await?;
                    }
                }
                Ok(NodeToServer::Hello { .. }) => {}
                Err(e) => tracing::warn!(node = %node_name, "bad message from node: {e}"),
            }
        }
    }
    .await;
    st.hub.unregister(node_id, conn);
    writer.abort();
    if !st.hub.is_online(node_id) {
        let _ = sqlx::query("UPDATE nodes SET status = 'offline' WHERE id = $1").bind(node_id).execute(&st.db).await;
    }
    tracing::info!(node = %node_name, "node disconnected");
    result
}
