//! The `widget` tool: an agent makes a widget for the person it works for, which shows
//! in the panel, the app and on their Home Screen, Lock Screen or Mac desktop.
//!
//! The format is long, so it is not in the tool's description: `guide` gives it, the
//! first time the agent needs it. Like the iPhone tools, the tool is offered only in
//! sessions a person started themselves (`device::owner`), and the widget is theirs.
//! An agent changes or deletes only the widgets it made. The same goes for the components
//! it makes (`widget_components.rs`), though any agent of the person may use them.
use super::tools::AgentRow;
use crate::{
    audit,
    state::AppState,
    vmops,
    widget_components::{self as components, Component, Parts},
    widgets,
};
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

pub const TOOL: &str = "widget";

pub fn spec() -> ToolSpec {
    ToolSpec {
        name: TOOL.into(),
        description: "Make widgets for the person you work for: small cards on their iPhone or iPad Home Screen, Lock Screen or Mac desktop, and in Genesis X, showing data you keep fresh (weather, a countdown, a metric, a to-do list, a server's status). \
            A widget is a JSON layout with {{bindings}} to its data, not code. Call guide first: it gives the layout format and the ready-made components (header, metric, rows, trend, weather...) to build it from. \
            create shows the widget in the chat for the person to see; then they add it to the Home Screen (Genesis X › Custom widget) or keep it in the app. \
            Keep the data current with set_data, or give the widget a refresh command that runs on your computer every few minutes without you. \
            When you need a part again, or the person asks for one, make your own component with create_component; components lists them. \
            You may change and delete only widgets and components you made.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["guide", "list", "get", "create", "update", "set_data", "refresh", "delete", "components", "create_component", "update_component", "delete_component"] },
                "id": { "type": "string", "description": "get, update, set_data, refresh, delete: the widget's id." },
                "name": { "type": "string", "description": "create, update: a short name the person picks it by, e.g. Seoul weather. For components: the name layouts use, e.g. sensor_tile (components without a name lists them all)." },
                "description": { "type": "string", "description": "create, update: one line on what it shows. For components: what it shows and when to use it." },
                "layout": { "type": "object", "description": "create, update: the layout (see guide)." },
                "data": { "type": "object", "description": "create, update, set_data: the values its bindings show." },
                "component": {
                    "type": "object",
                    "description": "create_component, update_component (which keeps the parts not given): what the component takes, draws and looks like (see guide).",
                    "properties": {
                        "props": { "type": "object" },
                        "body": { "type": "object" },
                        "example": { "type": "object" }
                    },
                    "additionalProperties": false
                },
                "merge": { "type": "boolean", "description": "set_data: change only the keys given (default false: replace the data)." },
                "refresh": {
                    "type": ["object", "null"],
                    "description": "create, update: a command run on your computer that prints the new data as JSON; null removes it.",
                    "properties": {
                        "command": { "type": "string" },
                        "every_minutes": { "type": "integer", "description": "1 to 1440." },
                        "computer": { "type": "string", "description": "Name of your computer to run it on; default the default computer." }
                    },
                    "required": ["command", "every_minutes"],
                    "additionalProperties": false
                }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

pub fn prompt() -> &'static str {
    "You may make widgets for the person you work for with the widget tool, when they ask for one or for something to glance at on their Home Screen, Lock Screen or desktop.\n"
}

/// The computer a refresh command in `args` names, for the caller to resolve.
pub fn refresh_computer(args: &Value) -> Option<Option<&str>> {
    args.get("refresh").filter(|r| r.is_object()).map(|r| r["computer"].as_str().filter(|c| !c.trim().is_empty()))
}

pub struct Ctx<'a> {
    pub st: &'a AppState,
    pub agent: &'a AgentRow,
    pub session: Uuid,
    /// The person it works for.
    pub owner: (Uuid, &'a str),
    /// The computer the refresh command runs on, when `args` has one.
    pub vm: Option<vmops::Vm>,
}

fn text(s: impl Into<String>) -> VmOutput {
    VmOutput::text(s)
}

pub async fn run(c: Ctx<'_>, args: &Value) -> Result<VmOutput, String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let db = |e: sqlx::Error| format!("widget failed: {e}");
    let (st, agent) = (c.st, c.agent);
    let by = || audit::By::Agent { id: agent.id, name: &agent.name };
    let action = s("action").unwrap_or("guide");
    let (user, org) = (c.owner.0, agent.org_id);
    if action == "guide" {
        let mut conn = st.db.acquire().await.map_err(db)?;
        return Ok(text(widgets::guide(&components::library(&mut conn, user, org).await.map_err(db)?)));
    }
    if action == "components" || action.ends_with("_component") {
        return component(&c, action, s("name"), s("description"), args).await;
    }
    if action == "list" {
        let rows: Vec<widgets::Row> = sqlx::query_as(&format!(
            "{} WHERE w.user_id = $1 AND w.org_id = $2 ORDER BY w.created_at",
            widgets::select()
        ))
        .bind(c.owner.0)
        .bind(agent.org_id)
        .fetch_all(&st.db)
        .await
        .map_err(db)?;
        if rows.is_empty() {
            return Ok(text(format!("{} has no widgets yet.", c.owner.1)));
        }
        let mut out = format!("{}'s widgets:\n", c.owner.1);
        for r in rows {
            out.push_str(&format!(
                "- {} · id {} · {} · {}{}\n",
                r.name,
                r.id,
                if r.agent_id == Some(agent.id) {
                    "made by you".to_string()
                } else {
                    format!("made by {}", r.agent_name.as_deref().unwrap_or("an agent that was deleted"))
                },
                match (&r.refresh_command, r.refresh_minutes) {
                    (Some(_), Some(m)) => format!("refreshes every {m} min"),
                    _ => "data set by its agent".into(),
                },
                r.last_error
                    .as_deref()
                    .map(|e| format!(" · last refresh failed: {}", e.chars().take(200).collect::<String>()))
                    .unwrap_or_default(),
            ));
        }
        return Ok(text(out));
    }
    if action == "create" {
        let mut tx = st.db.begin().await.map_err(db)?;
        components::lock(&mut tx, user, org).await.map_err(db)?;
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM widgets WHERE user_id = $1 AND org_id = $2")
            .bind(user)
            .bind(org)
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        if count >= widgets::MAX_PER_USER {
            return Err(format!(
                "{} already has {} widgets, the most one person may have; update or delete one first",
                c.owner.1,
                widgets::MAX_PER_USER
            ));
        }
        let name: String = s("name").ok_or("name is required")?.chars().take(80).collect();
        let layout = args.get("layout").ok_or("layout is required: call guide for the format")?;
        let data = args.get("data").cloned().unwrap_or_else(|| json!({}));
        widgets::check_data(&data)?;
        let lib = components::library(&mut tx, user, org).await.map_err(db)?;
        let drawn = components::compose(layout, &data, &lib)?;
        let refresh = refresh_args(&c, args)?;
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO widgets (id, org_id, user_id, agent_id, session_id, name, description, layout, data,
                                  refresh_command, refresh_vm_id, refresh_minutes, next_refresh_at, source)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, CASE WHEN $10::text IS NULL THEN NULL ELSE now() END, $13)",
        )
        .bind(id)
        .bind(agent.org_id)
        .bind(c.owner.0)
        .bind(agent.id)
        .bind(c.session)
        .bind(&name)
        .bind(s("description").unwrap_or_default())
        .bind(super::pg_json(&drawn.layout).map_err(|e| e.to_string())?)
        .bind(super::pg_json(&data).map_err(|e| e.to_string())?)
        .bind(refresh.as_ref().and_then(|r| r.as_ref()).map(|r| &r.0))
        .bind(refresh.as_ref().and_then(|r| r.as_ref()).map(|r| r.1))
        .bind(refresh.as_ref().and_then(|r| r.as_ref()).map(|r| r.2))
        .bind(drawn.source.as_ref().map(super::pg_json).transpose().map_err(|e| e.to_string())?)
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)?;
        audit::record(&st.db, Some(agent.org_id), by(), "widget.create", &format!("{name} · for {}", c.owner.1)).await;
        let mut out = format!(
            "Created widget {name}.\nwidget_id: {id}\nIt shows in this chat. {} can add it to a Home Screen, the Lock Screen or the Mac desktop: add a Genesis X › Custom widget and pick {name} in its settings. It is also on the Widgets page of the panel and the app.",
            c.owner.1
        );
        out.push_str(&notes(&drawn.check, refresh.as_ref().and_then(|r| r.as_ref()).is_some()));
        return Ok(text(out));
    }

    let id: Uuid = s("id").and_then(|i| i.parse().ok()).ok_or("id is required: list shows the widgets' ids")?;
    let row: Option<widgets::Row> =
        sqlx::query_as(&format!("{} WHERE w.id = $1 AND w.user_id = $2 AND w.org_id = $3", widgets::select()))
            .bind(id)
            .bind(c.owner.0)
            .bind(agent.org_id)
            .fetch_optional(&st.db)
            .await
            .map_err(db)?;
    let row = row.ok_or_else(|| format!("{} has no widget with that id", c.owner.1))?;
    if action == "get" {
        let mut v = row.json();
        // The layout as it was written: the one to edit and send back.
        if let Some(source) = v["source"].take().as_object() {
            v["layout"] = json!(source);
        }
        if let Some(o) = v.as_object_mut() {
            o.remove("source");
            o.remove("components");
        }
        v["made_by_you"] = json!(row.agent_id == Some(agent.id));
        return Ok(text(serde_json::to_string_pretty(&v).unwrap_or_default()));
    }
    if row.agent_id != Some(agent.id) {
        return Err(format!(
            "{} was made by {}; you may change only widgets you made",
            row.name,
            row.agent_name.as_deref().unwrap_or("an agent that was deleted")
        ));
    }
    match action {
        "delete" => {
            sqlx::query("DELETE FROM widgets WHERE id = $1").bind(id).execute(&st.db).await.map_err(db)?;
            audit::record(&st.db, Some(agent.org_id), by(), "widget.delete", &row.name).await;
            Ok(text(format!("Deleted widget {}. It disappears from the Home Screen at its next update.", row.name)))
        }
        "refresh" => match widgets::refresh(st, id).await {
            Ok(data) => Ok(text(format!(
                "The refresh command ran and printed this data, now shown:\n{}{}",
                serde_json::to_string(&data).unwrap_or_default(),
                notes(&widgets::check(&row.layout, &data).unwrap_or_default(), true)
            ))),
            Err(e) => Err(format!("{e}\nThe widget keeps its old data.")),
        },
        "set_data" => {
            let new = args.get("data").ok_or("data is required")?;
            let data = if args["merge"].as_bool() == Some(true) {
                let mut d = row.data.clone();
                if let (Some(d), Some(n)) = (d.as_object_mut(), new.as_object()) {
                    for (k, v) in n {
                        d.insert(k.clone(), v.clone());
                    }
                }
                d
            } else {
                new.clone()
            };
            widgets::check_data(&data)?;
            sqlx::query("UPDATE widgets SET data = $2, data_updated_at = now(), updated_at = now() WHERE id = $1")
                .bind(id)
                .bind(super::pg_json(&data).map_err(|e| e.to_string())?)
                .execute(&st.db)
                .await
                .map_err(db)?;
            let check = widgets::check(&row.layout, &data).unwrap_or_default();
            Ok(text(format!("Updated the data of {}.{}", row.name, notes(&check, false))))
        }
        "update" => {
            let data = args.get("data").unwrap_or(&row.data);
            widgets::check_data(data)?;
            let mut tx = st.db.begin().await.map_err(db)?;
            components::lock(&mut tx, user, org).await.map_err(db)?;
            // Without a new layout the stored one stays: only its bindings are checked.
            let (layout, source, check) = match args.get("layout") {
                Some(l) => {
                    let lib = components::library(&mut tx, user, org).await.map_err(db)?;
                    let drawn = components::compose(l, data, &lib)?;
                    (Some(drawn.layout), drawn.source, drawn.check)
                }
                None => (None, None, widgets::check(&row.layout, data)?),
            };
            let refresh = refresh_args(&c, args)?;
            let name: Option<String> = s("name").map(|n| n.chars().take(80).collect());
            // refresh: None keeps it, Some(None) removes it, Some(Some(..)) sets it.
            let set_refresh = refresh.is_some();
            let r = refresh.flatten();
            sqlx::query(
                "UPDATE widgets SET name = COALESCE($2, name), description = COALESCE($3, description),
                        layout = COALESCE($4, layout), source = CASE WHEN $4 IS NULL THEN source ELSE $11 END,
                        data = $5, data_updated_at = CASE WHEN $6 THEN now() ELSE data_updated_at END,
                        refresh_command = CASE WHEN $7 THEN $8 ELSE refresh_command END,
                        refresh_vm_id = CASE WHEN $7 THEN $9 ELSE refresh_vm_id END,
                        refresh_minutes = CASE WHEN $7 THEN $10 ELSE refresh_minutes END,
                        next_refresh_at = CASE WHEN $7 THEN (CASE WHEN $8::text IS NULL THEN NULL ELSE now() END) ELSE next_refresh_at END,
                        last_error = CASE WHEN $7 THEN NULL ELSE last_error END,
                        updated_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(&name)
            .bind(s("description"))
            .bind(layout.as_ref().map(super::pg_json).transpose().map_err(|e| e.to_string())?)
            .bind(super::pg_json(data).map_err(|e| e.to_string())?)
            .bind(args.get("data").is_some())
            .bind(set_refresh)
            .bind(r.as_ref().map(|r| &r.0))
            .bind(r.as_ref().map(|r| r.1))
            .bind(r.as_ref().map(|r| r.2))
            .bind(source.as_ref().map(super::pg_json).transpose().map_err(|e| e.to_string())?)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)?;
            audit::record(&st.db, Some(agent.org_id), by(), "widget.update", name.as_deref().unwrap_or(&row.name))
                .await;
            let has_refresh = if set_refresh { r.is_some() } else { row.refresh_command.is_some() };
            Ok(text(format!(
                "Updated widget {}.\nwidget_id: {id}{}",
                name.as_deref().unwrap_or(&row.name),
                notes(&check, has_refresh && set_refresh)
            )))
        }
        other => {
            Err(format!("unknown action {other:?}: use guide, list, get, create, update, set_data, refresh, delete, components, create_component, update_component or delete_component"))
        }
    }
}

/// The actions on components.
async fn component(
    c: &Ctx<'_>,
    action: &str,
    name: Option<&str>,
    description: Option<&str>,
    args: &Value,
) -> Result<VmOutput, String> {
    let db = |e: sqlx::Error| format!("widget failed: {e}");
    let (st, agent, user, org) = (c.st, c.agent, c.owner.0, c.agent.org_id);
    let by = || audit::By::Agent { id: agent.id, name: &agent.name };
    let mut tx = st.db.begin().await.map_err(db)?;
    if action != "components" {
        components::lock(&mut tx, user, org).await.map_err(db)?;
    }
    let rows = components::rows(&mut tx, user, org).await.map_err(db)?;
    let row = name.and_then(|n| rows.iter().find(|r| r.name == n));
    if action == "components" {
        let Some(name) = name else {
            return Ok(text(format!(
                "Use one in a layout as {{\"type\": \"component\", \"name\": …, \"props\": {{…}}}}. \"*\" marks the props it needs.\n\n{}",
                components::library_of(&rows).summary()
            )));
        };
        let v = match row {
            Some(r) => json!({
                "name": r.name, "description": r.description, "props": r.props, "body": r.body, "example": r.example,
                "made_by": r.agent_name, "made_by_you": r.agent_id == Some(agent.id),
            }),
            None => components::BUILTIN_JSON
                .iter()
                .find(|b| b["name"] == name)
                .cloned()
                .ok_or_else(|| format!("there is no component {name:?}; components without a name lists them"))?,
        };
        return Ok(text(serde_json::to_string_pretty(&v).unwrap_or_default()));
    }
    let name = name.ok_or("name is required: the component's name")?;
    let part = |k: &str| args.get("component").and_then(|c| c.get(k)).filter(|v| !v.is_null());
    if action == "create_component" {
        let null = Value::Null;
        let parts = Parts {
            props: part("props").unwrap_or(&null),
            body: part("body").unwrap_or(&null),
            example: part("example").unwrap_or(&null),
        };
        let new = Component::parse(name, description.unwrap_or_default(), parts.props, parts.body, parts.example)?;
        let maker = components::Maker { org, user, agent: agent.id, session: c.session };
        let saved = components::create(&mut tx, &maker, new, parts).await?;
        tx.commit().await.map_err(db)?;
        audit::record(&st.db, Some(org), by(), "widget_component.create", &format!("{name} · for {}", c.owner.1)).await;
        return Ok(text(format!(
            "Created component {name}.\ncomponent_id: {}\nIt shows in this chat with its example, and on the Widgets page under Components. \
             Any agent working for {} can now put {{\"type\": \"component\", \"name\": \"{name}\", \"props\": {{…}}}} in a widget.{}",
            saved.id,
            c.owner.1,
            unused(&saved)
        )));
    }
    let row = row.ok_or_else(|| {
        if components::BUILTIN_JSON.iter().any(|b| b["name"] == name) {
            format!("{name} is built in and cannot be changed; make one like it with another name")
        } else {
            format!("{} has no component {name:?}; components lists them", c.owner.1)
        }
    })?;
    if row.agent_id != Some(agent.id) {
        return Err(format!(
            "{name} was made by {}; you may use it, but change only components you made. Make one with another name instead",
            row.agent_name.as_deref().unwrap_or("an agent that was deleted")
        ));
    }
    match action {
        "update_component" => {
            let parts = Parts {
                props: part("props").unwrap_or(&row.props),
                body: part("body").unwrap_or(&row.body),
                example: part("example").unwrap_or(&row.example),
            };
            let new = Component::parse(
                name,
                description.unwrap_or(&row.description),
                parts.props,
                parts.body,
                parts.example,
            )?;
            let saved = components::update(&mut tx, row, new, parts).await?;
            tx.commit().await.map_err(db)?;
            audit::record(&st.db, Some(org), by(), "widget_component.update", name).await;
            Ok(text(format!(
                "Updated component {name}.\ncomponent_id: {}\n{}{}",
                saved.id,
                if saved.widgets.is_empty() {
                    "No widget looks different for it.".to_string()
                } else {
                    format!("Widgets that use it now look different: {}.", saved.widgets.join(", "))
                },
                unused(&saved)
            )))
        }
        "delete_component" => {
            let widgets = components::delete(&mut tx, row).await?;
            tx.commit().await.map_err(db)?;
            audit::record(&st.db, Some(org), by(), "widget_component.delete", name).await;
            Ok(text(format!(
                "Deleted component {name}.{}",
                if widgets.is_empty() {
                    String::new()
                } else {
                    format!(" These widgets used it and stay as they look: {}.", widgets.join(", "))
                }
            )))
        }
        other => Err(format!(
            "unknown action {other:?}: use components, create_component, update_component or delete_component"
        )),
    }
}

fn unused(saved: &components::Saved) -> String {
    if saved.unused.is_empty() {
        return String::new();
    }
    format!("\nIts body never reads these props: {}.", saved.unused.join(", "))
}

/// `refresh` in the arguments: absent, null (remove it) or a command for a computer.
fn refresh_args(c: &Ctx<'_>, args: &Value) -> Result<Option<Option<(String, Uuid, i32)>>, String> {
    match args.get("refresh") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(r) => {
            if !c.agent.has("shell") {
                return Err("a refresh command needs your shell tools, which you do not have; keep the data current with set_data instead".into());
            }
            let cmd = r["command"].as_str().unwrap_or_default().trim().to_string();
            widgets::check_command(&cmd)?;
            let minutes =
                widgets::check_minutes(r["every_minutes"].as_i64().ok_or("refresh.every_minutes is required")?)?;
            let vm = c.vm.as_ref().ok_or("no computer to run the refresh command on")?;
            Ok(Some(Some((cmd, vm.id, minutes))))
        }
    }
}

fn notes(check: &widgets::Check, refreshes: bool) -> String {
    let mut out = String::new();
    if !check.missing.is_empty() {
        out.push_str(&format!(
            "\nThese bindings have no value in the data yet, so they show as empty: {}.",
            check.missing.iter().map(|p| format!("{{{{{p}}}}}")).collect::<Vec<_>>().join(", ")
        ));
    }
    if refreshes {
        out.push_str("\nThe refresh command runs now and then on its schedule. Call refresh to run it now and see what it prints.");
    }
    out
}
