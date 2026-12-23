//! Copies between computers that people start from a computer's Files tab. The copy
//! runs on in the background (see [`crate::transfer`]); the panel follows its row.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::{org_access, Res},
    state::AppState,
    transfer::{Job, Who},
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Deserialize)]
pub struct StartBody {
    /// The file or folder on this computer.
    path: String,
    /// The computer to copy to.
    to_vm: Uuid,
    /// Where it goes there; empty for the home folder.
    #[serde(default)]
    to_path: String,
}

/// `POST /api/vms/{id}/transfers`: `{ path, to_vm, to_path }` starts copying a file or
/// folder to another computer. Needs the right to use both computers (as for their
/// terminals and files).
pub async fn start(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<StartBody>,
) -> ApiResult<Json<Value>> {
    let (from, acc) = super::vms::load(&st, &actor, id).await?;
    acc.require_manage(Res::Computers, from.team_id, from.creator())?;
    let (to, acc) = super::vms::load(&st, &actor, b.to_vm).await?;
    acc.require_manage(Res::Computers, to.team_id, to.creator())?;
    let job = Job::new(&st, &from, &b.path, &to, &b.to_path, Who::User(actor.user_id)).await.map_err(bad)?;
    audit::record(
        &st.db,
        Some(from.org_id),
        By::User(&actor),
        "vm.transfer",
        &format!("{}:{} → {}:{}", from.name, b.path.trim(), to.name, b.to_path.trim()),
    )
    .await;
    let id = job.id;
    let st2 = st.clone();
    tokio::spawn(async move {
        if let Err(e) = job.run(&st2, &from, &to).await {
            tracing::info!(%id, "a copy between computers failed: {e}");
        }
    });
    row(&st, &actor, id).await.map(Json)
}

/// `GET /api/transfers/{id}`: how a copy is going.
pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    row(&st, &actor, id).await.map(Json)
}

type Row = (
    Uuid,
    Option<Uuid>,
    String,
    String,
    String,
    String,
    Option<bool>,
    Option<i64>,
    i64,
    String,
    Option<String>,
    Option<String>,
    chrono::DateTime<chrono::Utc>,
    Option<chrono::DateTime<chrono::Utc>>,
);

async fn row(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<Value> {
    let r: Row = sqlx::query_as(
        "SELECT org_id, from_vm, from_name, to_name, from_path, to_path, is_dir, size, done, status, error,
                result_path, created_at, finished_at
         FROM file_transfers WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("copy".into()))?;
    let acc = org_access(&st.db, actor, r.0).await?;
    match r.1 {
        Some(vm) => {
            super::vms::load(st, actor, vm).await?;
        }
        // The computer is gone, and its team with it.
        None if !acc.all(Res::Computers) => return Err(crate::error::forbidden()),
        None => {}
    }
    Ok(json!({
        "id": id, "from": r.2, "to": r.3, "from_path": r.4, "to_path": r.5, "is_dir": r.6, "size": r.7,
        "done": r.8, "status": r.9, "error": r.10, "result_path": r.11, "created_at": r.12, "finished_at": r.13,
    }))
}
