//! Widgets: the custom widgets agents made for the signed-in person (`widgets.rs`), and
//! what the app's built-in widgets show (`home`). Each person sees only their own
//! custom widgets, and the components made for them (`widget_components.rs`).
use crate::{
    api::approvals,
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    runtime::{pg_json, tools::AGENT_COLS},
    state::AppState,
    widget_components as components,
    widgets::{self, Row},
};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub async fn list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let rows: Vec<Row> =
        sqlx::query_as(&format!("{} WHERE w.user_id = $1 AND w.org_id = $2 ORDER BY w.created_at", widgets::select()))
            .bind(actor.user_id)
            .bind(org)
            .fetch_all(&st.db)
            .await?;
    Ok(Json(json!(rows.iter().map(Row::json).collect::<Vec<_>>())))
}

async fn own(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<Row> {
    let row: Row = sqlx::query_as(&format!("{} WHERE w.id = $1", widgets::select()))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .filter(|r: &Row| r.user_id == actor.user_id)
        .ok_or_else(|| AppError::NotFound("widget".into()))?;
    // Still a member of its organization (and, for an API key, the key's).
    org_access(&st.db, actor, row.org_id).await?;
    Ok(row)
}

pub async fn get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    Ok(Json(own(&st, &actor, id).await?.json()))
}

#[derive(Deserialize)]
pub struct UpdateBody {
    name: Option<String>,
    description: Option<String>,
    layout: Option<Value>,
    data: Option<Value>,
    /// How often its refresh command runs; null stops it (the command stays, so it can
    /// run again when this is set). People cannot change the command itself: it runs
    /// on the agent's computer.
    #[serde(default, deserialize_with = "crate::api::agents::double")]
    every_minutes: Option<Option<i64>>,
}

pub async fn update(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Json(b): Json<UpdateBody>,
) -> ApiResult<Json<Value>> {
    let row = own(&st, &actor, id).await?;
    let data = b.data.as_ref().unwrap_or(&row.data);
    widgets::check_data(data).map_err(bad)?;
    let mut tx = st.db.begin().await?;
    components::lock(&mut tx, row.user_id, row.org_id).await?;
    // Without a new layout the stored one stays.
    let drawn = match &b.layout {
        Some(l) => {
            let lib = components::library(&mut tx, row.user_id, row.org_id).await?;
            Some(components::compose(l, data, &lib).map_err(bad)?)
        }
        None => {
            widgets::check(&row.layout, data).map_err(bad)?;
            None
        }
    };
    let name =
        b.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(|n| n.chars().take(80).collect::<String>());
    let minutes = match b.every_minutes {
        Some(Some(m)) => {
            if row.refresh_command.is_none() {
                return Err(bad("this widget has no refresh command; ask its agent for one"));
            }
            Some(Some(widgets::check_minutes(m).map_err(bad)?))
        }
        other => other.map(|_| None),
    };
    sqlx::query(
        "UPDATE widgets SET name = COALESCE($2, name), description = COALESCE($3, description),
                layout = COALESCE($4, layout), source = CASE WHEN $4 IS NULL THEN source ELSE $9 END, data = $5,
                data_updated_at = CASE WHEN $6 THEN now() ELSE data_updated_at END,
                refresh_minutes = CASE WHEN $7 THEN $8 ELSE refresh_minutes END,
                next_refresh_at = CASE WHEN $7 THEN (CASE WHEN $8::int IS NULL THEN NULL ELSE now() END) ELSE next_refresh_at END,
                updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(b.description.as_deref().map(str::trim))
    .bind(drawn.as_ref().map(|d| pg_json(&d.layout)).transpose().map_err(anyhow::Error::from)?)
    .bind(pg_json(data).map_err(anyhow::Error::from)?)
    .bind(b.data.is_some())
    .bind(minutes.is_some())
    .bind(minutes.flatten())
    .bind(drawn.as_ref().and_then(|d| d.source.as_ref()).map(pg_json).transpose().map_err(anyhow::Error::from)?)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(own(&st, &actor, id).await?.json()))
}

/// Run its refresh command now.
pub async fn refresh(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    own(&st, &actor, id).await?;
    // The error is stored on the widget and shows with it.
    let _ = widgets::refresh(&st, id).await;
    Ok(Json(own(&st, &actor, id).await?.json()))
}

pub async fn delete(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let row = own(&st, &actor, id).await?;
    sqlx::query("DELETE FROM widgets WHERE id = $1").bind(id).execute(&st.db).await?;
    audit::record(&st.db, Some(row.org_id), By::User(&actor), "widget.delete", &row.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// The components widgets can be made of: the person's own, then the built-in ones. Each
/// has a `preview` drawn from its example, and the person's widgets that use it.
pub async fn component_list(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let mut db = st.db.acquire().await?;
    let rows = components::rows(&mut db, actor.user_id, org).await?;
    let lib = components::library_of(&rows);
    let used = components::used_by(&mut db, actor.user_id, org).await?;
    let mut list: Vec<Value> = rows.iter().map(|r| r.json(&lib)).collect();
    list.extend_from_slice(components::builtin_json());
    for c in &mut list {
        let name = c["name"].as_str().unwrap_or_default();
        let widgets: Vec<Value> = used
            .iter()
            .filter(|(_, _, uses)| uses.contains(name))
            .map(|(id, widget, _)| json!({ "id": id, "name": widget }))
            .collect();
        c["widgets"] = json!(widgets);
    }
    Ok(Json(json!(list)))
}

async fn own_component(st: &AppState, actor: &Actor, id: Uuid) -> ApiResult<components::Row> {
    let row: components::Row = sqlx::query_as(&format!("{} WHERE c.id = $1", components::select()))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .filter(|r: &components::Row| r.user_id == actor.user_id)
        .ok_or_else(|| AppError::NotFound("widget component".into()))?;
    org_access(&st.db, actor, row.org_id).await?;
    Ok(row)
}

pub async fn component_get(State(st): State<AppState>, actor: Actor, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let row = own_component(&st, &actor, id).await?;
    let lib = components::library(&mut *st.db.acquire().await?, row.user_id, row.org_id).await?;
    Ok(Json(row.json(&lib)))
}

/// Widgets that use it stay as they look.
pub async fn component_delete(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
) -> ApiResult<Json<Value>> {
    let row = own_component(&st, &actor, id).await?;
    let mut tx = st.db.begin().await?;
    components::lock(&mut tx, row.user_id, row.org_id).await?;
    components::delete(&mut tx, &row).await.map_err(AppError::Conflict)?;
    tx.commit().await?;
    audit::record(&st.db, Some(row.org_id), By::User(&actor), "widget_component.delete", &row.name).await;
    Ok(Json(json!({ "ok": true })))
}

/// One line for an approval: the tool and what it would do.
fn approval_line(tool: &str, input: &Value) -> String {
    let first = ["command", "url", "path", "to", "action", "name"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .or_else(|| input.as_object().and_then(|o| o.values().find_map(Value::as_str)));
    let line = match first {
        Some(s) => format!("{tool} · {}", s.split_whitespace().collect::<Vec<_>>().join(" ")),
        None => tool.to_string(),
    };
    line.chars().take(120).collect()
}

/// What the built-in widgets show, in one small request: approvals waiting for the
/// person, and the agents they use most recently, with whether each is working.
pub async fn home(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    let acc = org_access(&st.db, &actor, org).await?;
    let org_name: String =
        sqlx::query_scalar("SELECT name FROM organizations WHERE id = $1").bind(org).fetch_one(&st.db).await?;
    let pending = approvals::visible(&st, &actor, org, true, 100).await?;
    let teams: Vec<Uuid> = acc.teams.keys().copied().collect();
    let agents: Vec<crate::runtime::tools::AgentRow> = sqlx::query_as(&format!(
        "SELECT {AGENT_COLS} FROM agents WHERE org_id = $1 AND ($2 OR team_id IS NULL OR team_id = ANY($3)) ORDER BY name"
    ))
    .bind(org)
    .bind(acc.is_admin())
    .bind(&teams)
    .fetch_all(&st.db)
    .await?;
    let ids: Vec<Uuid> = agents.iter().map(|a| a.id).collect();
    let busy: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT agent_id FROM sessions WHERE agent_id = ANY($1) AND status IN ('running', 'queued')",
    )
    .bind(&ids)
    .fetch_all(&st.db)
    .await?;
    // The person's latest chat with each agent.
    type Last = (Uuid, Uuid, String, chrono::DateTime<chrono::Utc>);
    let last: Vec<Last> = sqlx::query_as(
        "SELECT DISTINCT ON (agent_id) agent_id, id, title, updated_at FROM sessions
         WHERE agent_id = ANY($1) AND created_by = $2 AND kind = 'chat' ORDER BY agent_id, updated_at DESC",
    )
    .bind(&ids)
    .bind(actor.user_id)
    .fetch_all(&st.db)
    .await?;
    let mut list: Vec<(Option<chrono::DateTime<chrono::Utc>>, Value)> = agents
        .iter()
        .map(|a| {
            let l = last.iter().find(|l| l.0 == a.id);
            (
                l.map(|l| l.3),
                json!({
                    "id": a.id, "name": a.name, "description": a.description, "character": a.character,
                    "character_color": a.character_color, "working": busy.contains(&a.id),
                    "last_chat": l.map(|l| json!({ "id": l.1, "title": l.2, "updated_at": l.3 })),
                }),
            )
        })
        .collect();
    // Recently used first, then by name (the query's order).
    list.sort_by(|a, b| b.0.cmp(&a.0));
    let items: Vec<Value> = pending
        .iter()
        .take(4)
        .map(|a| {
            let agent = agents.iter().find(|g| a["agent"]["id"].as_str() == Some(&g.id.to_string()));
            json!({
                "id": a["id"], "agent": a["agent"]["name"], "character": agent.map(|g| &g.character),
                "character_color": agent.and_then(|g| g.character_color.as_ref()),
                "summary": approval_line(a["tool"].as_str().unwrap_or_default(), &a["input"]),
                "kind": a["kind"], "session_id": a["session"]["id"], "created_at": a["created_at"],
            })
        })
        .collect();
    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM widgets WHERE user_id = $1 AND org_id = $2")
        .bind(actor.user_id)
        .bind(org)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(json!({
        "org": org_name,
        "approvals": { "count": pending.len(), "items": items },
        "agents": list.into_iter().take(8).map(|(_, v)| v).collect::<Vec<_>>(),
        "widgets": count,
    })))
}

#[cfg(test)]
mod tests {
    use super::approval_line;
    use serde_json::json;

    #[test]
    fn approval_lines() {
        assert_eq!(approval_line("bash", &json!({ "command": "rm  -rf\n/tmp/x" })), "bash · rm -rf /tmp/x");
        assert_eq!(approval_line("calendar", &json!({ "action": "delete_event" })), "calendar · delete_event");
        assert_eq!(approval_line("mcp", &json!({ "args": {} })), "mcp");
    }
}
