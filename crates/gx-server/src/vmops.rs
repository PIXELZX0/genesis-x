//! Computer lifecycle shared by the API and by agents (create_computer tool): quota checks,
//! placement on nodes, and provisioning through the node hub.
//!
//! The code and the database still say VM; people and models see "computer". A computer
//! is a container on a node (`kind = 'container'`) or a whole node (`kind = 'host'`). A
//! node with a whole-node computer runs nothing else.
use crate::{
    error::{bad, ApiResult, AppError},
    hub::HubError,
    state::AppState,
};
use gx_proto::{
    node::{NodeOp, VmSpec, FEATURE_HOST_COMPUTER},
    vm::{VmOutput, VmRequest},
};
use serde::Serialize;
use std::time::Duration;
use uuid::Uuid;

pub const COLS: &str = "v.id, v.org_id, v.team_id, v.node_id, n.name AS node_name, v.name, v.kind, v.image, v.cpus, v.memory_mb, v.status, v.error, v.created_by_user, v.created_by_agent, u.name AS created_by_name, a.name AS created_by_agent_name, v.created_at";
pub const FROM: &str = "vms v LEFT JOIN nodes n ON n.id = v.node_id LEFT JOIN users u ON u.id = v.created_by_user LEFT JOIN agents a ON a.id = v.created_by_agent";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Vm {
    pub id: Uuid,
    pub org_id: Uuid,
    pub team_id: Option<Uuid>,
    pub node_id: Option<Uuid>,
    pub node_name: Option<String>,
    pub name: String,
    /// `container` or `host` (the whole node).
    pub kind: String,
    pub image: Option<String>,
    pub cpus: f32,
    pub memory_mb: i32,
    pub status: String,
    pub error: Option<String>,
    pub created_by_user: Option<Uuid>,
    pub created_by_agent: Option<Uuid>,
    pub created_by_name: Option<String>,
    pub created_by_agent_name: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl Vm {
    pub fn creator(&self) -> Option<Uuid> {
        self.created_by_user
    }
    pub fn is_host(&self) -> bool {
        self.kind == KIND_HOST
    }
}

pub const KIND_CONTAINER: &str = "container";
pub const KIND_HOST: &str = "host";

pub async fn get(st: &AppState, id: Uuid) -> ApiResult<Vm> {
    sqlx::query_as::<_, Vm>(&format!("SELECT {COLS} FROM {FROM} WHERE v.id = $1"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("computer".into()))
}

pub struct NewVm {
    pub org_id: Uuid,
    pub team_id: Option<Uuid>,
    pub name: String,
    /// The whole node `node_id` is the computer; image, cpus and memory are ignored.
    pub host: bool,
    pub image: Option<String>,
    pub cpus: f32,
    pub memory_mb: i32,
    pub node_id: Option<Uuid>,
    pub created_by_user: Option<Uuid>,
    pub created_by_agent: Option<Uuid>,
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// Choose the online node with the most free CPU that still has room. Nodes that are a
/// whole-node computer take no containers.
async fn place(st: &AppState, want_cpus: f32, want_mem: i32) -> ApiResult<Uuid> {
    let online = st.hub.online();
    if online.is_empty() {
        return Err(AppError::Unavailable("no node is online; add a node under Admin > Nodes".into()));
    }
    let rows: Vec<(Uuid, serde_json::Value, f64, i64, i64)> = sqlx::query_as(
        "SELECT n.id, n.capacity,
                COALESCE(SUM(v.cpus) FILTER (WHERE v.status <> 'stopped'), 0)::float8,
                COALESCE(SUM(v.memory_mb) FILTER (WHERE v.status <> 'stopped'), 0)::int8,
                COUNT(v.id)
         FROM nodes n LEFT JOIN vms v ON v.node_id = n.id
         WHERE n.id = ANY($1) GROUP BY n.id HAVING NOT COALESCE(bool_or(v.kind = 'host'), false)",
    )
    .bind(&online)
    .fetch_all(&st.db)
    .await?;
    let mut best: Option<(f64, Uuid)> = None;
    for (id, cap, used_cpu, used_mem, count) in rows {
        let cap_cpu = cap["cpus"].as_f64().unwrap_or(1.0).max(0.1);
        let cap_mem = cap["memory_mb"].as_i64().unwrap_or(0);
        let max_vms = cap["vms"].as_i64().unwrap_or(0);
        if max_vms > 0 && count >= max_vms {
            continue;
        }
        // Allow CPU overcommit (agents idle most of the time) but not memory beyond 150%.
        if cap_mem > 0 && (used_mem + want_mem as i64) as f64 > cap_mem as f64 * 1.5 {
            continue;
        }
        let load = (used_cpu + want_cpus as f64) / cap_cpu;
        if best.is_none_or(|(b, _)| load < b) {
            best = Some((load, id));
        }
    }
    best.map(|(_, id)| id).ok_or_else(|| AppError::Unavailable("no online node has room for this computer".into()))
}

/// The node a whole-node computer will be: online, able to run one, and running nothing.
/// Returns its CPUs and memory, which become the computer's.
async fn host_node(st: &AppState, node: Option<Uuid>) -> ApiResult<(Uuid, f32, i32)> {
    let id = node.ok_or_else(|| bad("choose the node to use as a computer"))?;
    let row: Option<(String, serde_json::Value, Vec<String>, i64)> = sqlx::query_as(
        "SELECT n.name, n.capacity, n.features, (SELECT COUNT(*) FROM vms v WHERE v.node_id = n.id) FROM nodes n WHERE n.id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let (name, cap, features, count) = row.ok_or_else(|| bad("unknown node"))?;
    if !st.hub.is_online(id) {
        return Err(AppError::Unavailable(format!("node {name} is offline")));
    }
    if !features.iter().any(|f| f == FEATURE_HOST_COMPUTER) {
        return Err(bad(format!("node {name} cannot be used as a computer; update it to the newest release first")));
    }
    if count > 0 {
        return Err(AppError::Conflict(format!(
            "node {name} already runs {count} computer(s); a node used as one computer runs nothing else"
        )));
    }
    let cpus = cap["cpus"].as_f64().unwrap_or(1.0) as f32;
    let mem = cap["memory_mb"].as_i64().unwrap_or(0).clamp(0, i32::MAX as i64) as i32;
    Ok((id, cpus, mem))
}

/// Insert the computer row (status `creating`) after quota and placement checks.
pub async fn create(st: &AppState, mut n: NewVm) -> ApiResult<Vm> {
    if !valid_name(&n.name) {
        return Err(bad("computer names use letters, digits, '-', '_' or '.' (max 48)"));
    }
    if !n.host && (!(0.1..=64.0).contains(&n.cpus) || !(128..=262_144).contains(&n.memory_mb)) {
        return Err(bad("cpus must be 0.1–64 and memory 128 MB–256 GB"));
    }
    if let Some(team) = n.team_id {
        let q: Option<(Option<i32>, i64)> = sqlx::query_as(
            "SELECT t.max_vms, (SELECT COUNT(*) FROM vms WHERE team_id = t.id) FROM teams t WHERE t.id = $1 AND t.org_id = $2",
        )
        .bind(team)
        .bind(n.org_id)
        .fetch_optional(&st.db)
        .await?;
        let (max, count) = q.ok_or_else(|| bad("unknown team"))?;
        if let Some(max) = max {
            if count >= max as i64 {
                return Err(AppError::Conflict(format!("team computer quota reached ({count}/{max})")));
            }
        }
    }
    let node = if n.host {
        let (id, cpus, mem) = host_node(st, n.node_id).await?;
        (n.image, n.cpus, n.memory_mb) = (None, cpus, mem);
        id
    } else {
        // Recorded, so the computer keeps naming the image it was made from after the
        // default moves to a newer release.
        n.image = n.image.or_else(|| Some(st.cfg.default_image.clone()));
        match n.node_id {
            Some(id) if st.hub.is_online(id) => {
                let (hosts,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM vms WHERE node_id = $1 AND kind = 'host'")
                    .bind(id)
                    .fetch_one(&st.db)
                    .await?;
                if hosts > 0 {
                    return Err(AppError::Conflict("that node is used as one computer and runs nothing else".into()));
                }
                id
            }
            Some(_) => return Err(AppError::Unavailable("that node is offline".into())),
            None => place(st, n.cpus, n.memory_mb).await?,
        }
    };
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO vms (id, org_id, team_id, node_id, name, kind, image, cpus, memory_mb, status, created_by_user, created_by_agent)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,'creating',$10,$11)",
    )
    .bind(id)
    .bind(n.org_id)
    .bind(n.team_id)
    .bind(node)
    .bind(&n.name)
    .bind(if n.host { KIND_HOST } else { KIND_CONTAINER })
    .bind(&n.image)
    .bind(n.cpus)
    .bind(n.memory_mb)
    .bind(n.created_by_user)
    .bind(n.created_by_agent)
    .execute(&st.db)
    .await
    .map_err(|e| match e {
        sqlx::Error::Database(d) if d.constraint() == Some("vms_one_host_per_node") => {
            AppError::Conflict("that node is already used as a computer".into())
        }
        e => e.into(),
    })?;
    get(st, id).await
}

/// Ask the node to build the computer. Updates the row to `running` or `error`.
pub async fn provision(st: &AppState, vm: &Vm) -> Result<(), String> {
    let node = vm.node_id.ok_or("the computer has no node")?;
    let spec = VmSpec {
        image: vm.image.clone().or_else(|| Some(st.cfg.default_image.clone())),
        cpus: vm.cpus,
        memory_mb: vm.memory_mb as u64,
        env: Default::default(),
        host: vm.is_host(),
    };
    let token = crate::crypto::token("gxv_");
    let res =
        st.hub.request(node, NodeOp::CreateVm { vm_id: vm.id, spec, vm_token: token }, Duration::from_secs(900)).await;
    let (status, err) = match &res {
        Ok(_) => ("running", None),
        Err(e) => ("error", Some(e.to_string())),
    };
    let _ = sqlx::query("UPDATE vms SET status = $2, error = $3 WHERE id = $1")
        .bind(vm.id)
        .bind(status)
        .bind(&err)
        .execute(&st.db)
        .await;
    res.map(|_| ()).map_err(|e| e.to_string())
}

fn hub_err(e: HubError) -> AppError {
    match e {
        HubError::Offline => AppError::Unavailable("the computer's node is offline".into()),
        HubError::Timeout => AppError::Unavailable("the computer's node did not answer in time".into()),
        HubError::Remote(m) => AppError::BadRequest(m),
    }
}

pub async fn power(st: &AppState, vm: &Vm, on: bool) -> ApiResult<()> {
    let node = vm.node_id.ok_or_else(|| bad("the computer has no node"))?;
    let op = if on { NodeOp::StartVm { vm_id: vm.id } } else { NodeOp::StopVm { vm_id: vm.id } };
    st.hub.request(node, op, Duration::from_secs(120)).await.map_err(hub_err)?;
    sqlx::query("UPDATE vms SET status = $2, error = NULL WHERE id = $1")
        .bind(vm.id)
        .bind(if on { "running" } else { "stopped" })
        .execute(&st.db)
        .await?;
    Ok(())
}

/// Remove a snapshot from the computer's node. A node that is gone took it along.
pub async fn delete_snapshot(st: &AppState, vm: &Vm, snapshot: Uuid) -> ApiResult<()> {
    let Some(node) = vm.node_id else { return Ok(()) };
    match st.hub.request(node, NodeOp::DeleteSnapshot { snapshot_id: snapshot }, Duration::from_secs(300)).await {
        Ok(_) | Err(HubError::Offline) => Ok(()),
        Err(e) => Err(hub_err(e)),
    }
}

pub async fn destroy(st: &AppState, vm: &Vm) -> ApiResult<()> {
    // Its snapshots go with it.
    let snapshots: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM vm_snapshots WHERE vm_id = $1").bind(vm.id).fetch_all(&st.db).await?;
    for s in snapshots {
        if let Err(e) = delete_snapshot(st, vm, s).await {
            tracing::warn!(vm = %vm.id, snapshot = %s, "could not delete a snapshot: {e}");
        }
    }
    if let Some(node) = vm.node_id {
        match st.hub.request(node, NodeOp::DestroyVm { vm_id: vm.id }, Duration::from_secs(120)).await {
            Ok(_) => {}
            // A computer whose node is gone can still be removed from the database.
            Err(HubError::Offline) => tracing::warn!(vm = %vm.id, "deleting a computer while its node is offline"),
            Err(e) => return Err(hub_err(e)),
        }
    }
    sqlx::query("DELETE FROM vms WHERE id = $1").bind(vm.id).execute(&st.db).await?;
    Ok(())
}

/// Run one operation on a computer through its node.
pub async fn call(st: &AppState, vm: &Vm, req: VmRequest, timeout: Duration) -> Result<VmOutput, String> {
    let node = vm.node_id.ok_or("the computer is not placed on a node")?;
    // A freshly created computer may still be provisioning (e.g. pulling its image): wait for it.
    let mut status = vm.status.clone();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(600);
    while status == "creating" && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_secs(1)).await;
        status = get(st, vm.id).await.map(|v| v.status).unwrap_or_else(|_| "deleted".into());
    }
    match status.as_str() {
        "stopped" => return Err(format!("computer {} is stopped; start it from the Computers page", vm.name)),
        "creating" => return Err(format!("computer {} is still being created", vm.name)),
        "deleted" => return Err(format!("computer {} was deleted", vm.name)),
        "error" => {
            let why = get(st, vm.id).await.ok().and_then(|v| v.error).unwrap_or_default();
            return Err(format!("computer {} failed: {why}", vm.name));
        }
        _ => {}
    }
    st.hub.vm_call(node, vm.id, req, timeout).await.map_err(|e| e.to_string())
}
