//! Skills: instructions an agent loads when a task calls for them (progressive
//! disclosure). The system prompt lists each visible skill's name and description;
//! the `skill` tool returns the body. Agents may also write skills, as drafts a
//! person publishes or directly, as their harness allows.
use super::{harness::SkillWrites, script, tools::AgentRow};
use crate::{audit, state::AppState};
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};
use uuid::Uuid;

pub const MAX_BODY: usize = 50_000;
pub const MAX_DESCRIPTION: usize = 1_024;
/// Skills listed in one prompt; more would crowd the context.
const MAX_LISTED: i64 = 200;

pub fn validate_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-')
        && !name.ends_with('-');
    if ok {
        Ok(())
    } else {
        Err("a skill name is 1–64 lowercase letters, digits and hyphens, like deploy-preview".into())
    }
}

pub fn validate(name: &str, description: &str, body: &str) -> Result<(), String> {
    validate_name(name)?;
    if description.trim().is_empty() || description.chars().count() > MAX_DESCRIPTION {
        return Err(format!("a description is 1–{MAX_DESCRIPTION} characters and says when to use the skill"));
    }
    if body.trim().is_empty() {
        return Err("the skill has no instructions".into());
    }
    if body.len() > MAX_BODY {
        return Err(format!("instructions are limited to {} KB", MAX_BODY / 1000));
    }
    if script::toolkit(body)?.is_some() && name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err("a skill with a toolkit is imported by name, so its name starts with a letter".into());
    }
    Ok(())
}

/// Split a SKILL.md into name, description and body. The front matter is the YAML
/// subset skills use: `key: value` lines, values continued on indented lines, and
/// `>` / `|` block scalars.
pub fn parse_skill_md(text: &str) -> Result<(String, String, String), String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let rest = text
        .strip_prefix("---\n")
        .ok_or("a SKILL.md starts with front matter between --- lines (name and description)")?;
    let end = rest.find("\n---").ok_or("the front matter has no closing ---")?;
    let (front, after) = rest.split_at(end);
    let body = after["\n---".len()..].trim_start_matches(['-']).trim().to_string();
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in front.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        match (indented, line.split_once(':')) {
            (false, Some((k, v))) => fields.push((k.trim().to_string(), v.trim().to_string())),
            _ => {
                if let Some((_, v)) = fields.last_mut() {
                    if v == ">" || v == "|" || v == ">-" || v == "|-" {
                        v.clear();
                    } else if !v.is_empty() {
                        v.push(' ');
                    }
                    v.push_str(line.trim());
                }
            }
        }
    }
    let get = |k: &str| {
        fields
            .iter()
            .find(|(f, _)| f == k)
            .map(|(_, v)| v.trim_matches(|c| c == '"' || c == '\'').to_string())
            .unwrap_or_default()
    };
    let (name, description) = (get("name"), get("description"));
    validate(&name, &description, &body)?;
    Ok((name, description, body))
}

/// A SKILL.md for export.
pub fn to_skill_md(name: &str, description: &str, body: &str) -> String {
    let desc = if description.contains(['\n', ':', '#', '"']) {
        format!("\"{}\"", description.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', " "))
    } else {
        description.to_string()
    };
    format!("---\nname: {name}\ndescription: {desc}\n---\n\n{body}\n")
}

/// The toolkits of these skills, as the module names and code a script imports.
pub async fn toolkits(st: &AppState, agent: &AgentRow, names: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for name in names {
        let body: Option<String> = sqlx::query_scalar(
            "SELECT body FROM skills WHERE org_id = $1 AND name = $2 AND status = 'active'
             AND ($3::uuid[] IS NULL OR id = ANY($3))",
        )
        .bind(agent.org_id)
        .bind(name)
        .bind(agent.harness().skills)
        .fetch_optional(&st.db)
        .await
        .map_err(|e| format!("skill store failed: {e}"))?;
        let body = body.ok_or_else(|| format!("no published skill named {name:?} that you use"))?;
        let code = script::toolkit(&body)?.ok_or_else(|| format!("skill {name} has no toolkit to import"))?;
        out.push((script::module(name), code));
    }
    Ok(out)
}

/// Count a load of these skills.
pub async fn used(st: &AppState, org: Uuid, names: &[String]) {
    let _ = sqlx::query(
        "UPDATE skills SET use_count = use_count + 1, last_used_at = now() WHERE org_id = $1 AND name = ANY($2)",
    )
    .bind(org)
    .bind(names)
    .execute(&st.db)
    .await;
}

/// Name and description of the published skills this agent sees.
pub async fn visible(st: &AppState, agent: &AgentRow) -> Vec<(String, String)> {
    let chosen = agent.harness().skills;
    sqlx::query_as(
        "SELECT name, description || CASE WHEN $4 AND position($5 in body) > 0 THEN ' (has a toolkit)' ELSE '' END
         FROM skills WHERE org_id = $1 AND status = 'active'
         AND ($2::uuid[] IS NULL OR id = ANY($2)) ORDER BY name LIMIT $3",
    )
    .bind(agent.org_id)
    .bind(chosen)
    .bind(MAX_LISTED)
    .bind(agent.scripts())
    .bind(script::FENCE)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default()
}

pub fn writes(agent: &AgentRow) -> SkillWrites {
    agent.harness().skill_writes.unwrap_or_default()
}

/// The `skill` tool. With `plugins`, it also loads the skills of installed plugins, named
/// `plugin:skill`; with `scripts`, the agent may save toolkits.
pub fn spec(writes: SkillWrites, plugins: bool, scripts: bool) -> ToolSpec {
    let (actions, desc) = if writes == SkillWrites::Off {
        (json!(["view"]), "Load a skill: the full instructions for a kind of task, listed in the system prompt.")
    } else {
        (json!(["view", "create", "update"]), "Load a skill (view): the full instructions for a kind of task, listed in the system prompt. Or save what you learned as a skill: create a new one, or update one (pass the complete new body). Write reusable steps, commands, pitfalls and checks for the next run, not a log of this session.")
    };
    let mut schema = json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": actions, "description": "Default view." },
            "name": { "type": "string", "description": "Skill name: lowercase letters, digits and hyphens." },
            "description": { "type": "string", "description": "create/update: one or two sentences saying what the skill does and when to use it." },
            "body": { "type": "string", "description": "create/update: the instructions in Markdown." }
        },
        "required": ["name"],
        "additionalProperties": false
    });
    let mut desc = desc.to_string();
    if scripts && writes != SkillWrites::Off {
        desc.push_str(&format!(
            " A skill may hold a toolkit, tools of your own for scripts: put Python functions with docstrings in one block of the body that opens with {} and closes with ```, and say in the text which tools they call. The functions use `tools` as in a script. Save one when a script's functions will be useful again. Test them in a script before you save them.",
            script::FENCE
        ));
    }
    if plugins {
        desc.push_str(" Skills of installed plugins are named `plugin:skill`; their files are unpacked on the computer when loaded.");
        schema["properties"]["name"]["description"] =
            json!("Skill name as listed in the system prompt: a library skill, or `plugin:skill` for a plugin's.");
        schema["properties"]["arguments"] = json!({ "type": "string", "description": "Plugin skills: optional text the skill works on; replaces $ARGUMENTS in its instructions." });
    }
    ToolSpec { name: "skill".into(), description: desc, input_schema: schema }
}

pub fn prompt(list: &[(String, String)], writes: SkillWrites) -> String {
    let mut s = String::new();
    if !list.is_empty() {
        s.push_str("\n\n# Skills\nBefore you start a task, scan these. When one fits, even in part, load it with the `skill` tool (action view) and follow it, also when you know how to do the task without it: it says how it is done here. Go on without one only when none fits:\n");
        for (name, desc) in list {
            s.push_str(&format!("- {name}: {}\n", desc.replace('\n', " ")));
        }
    }
    match writes {
        SkillWrites::Off => {}
        w => {
            s.push_str(if list.is_empty() { "\n\n# Skills\n" } else { "\n" });
            s.push_str("When you work out a workflow that took several attempts, or the user corrects how you do something, save what worked with `skill` create. When a skill you used was wrong, missing a step or out of date, fix it with `skill` update while you still know what changed. Name a skill after the kind of task, not this one occasion, and correct the line that was wrong instead of adding a note below it. What you learn about doing a kind of task goes in its skill rather than in memory. Skip one-off tasks, steps you have not seen work, and problems of the moment (a missing program, a service that was down).");
            if w == SkillWrites::Draft {
                s.push_str(" A person reviews what you write before other runs use it.");
            }
        }
    }
    s
}

fn out(text: impl Into<String>) -> VmOutput {
    VmOutput { text: text.into(), images: vec![], is_error: false, data: None }
}

pub async fn run(st: &AppState, agent: &AgentRow, args: &Value) -> Result<VmOutput, String> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let name = s("name");
    let db_err = |e: sqlx::Error| format!("skill store failed: {e}");
    match s("action").as_str() {
        "view" | "" => {
            let chosen = agent.harness().skills;
            let row: Option<(String, String)> = sqlx::query_as(
                "UPDATE skills SET use_count = use_count + 1, last_used_at = now()
                 WHERE org_id = $1 AND name = $2 AND status = 'active' AND ($3::uuid[] IS NULL OR id = ANY($3))
                 RETURNING description, body",
            )
            .bind(agent.org_id)
            .bind(&name)
            .bind(chosen)
            .fetch_optional(&st.db)
            .await
            .map_err(db_err)?;
            match row {
                Some((desc, body)) => {
                    let mut text = format!("# Skill: {name}\n{desc}\n\n{body}");
                    if agent.scripts() && matches!(script::toolkit(&body), Ok(Some(_))) {
                        text.push_str(&format!(
                            "\n\n[To use its toolkit, call script with skills [\"{name}\"] and import it: from toolkits import {}]",
                            script::module(&name)
                        ));
                    }
                    Ok(out(text))
                }
                None => {
                    let names: Vec<String> = visible(st, agent).await.into_iter().map(|(n, _)| n).collect();
                    Err(format!(
                        "no skill named {name:?}. Skills you can load: {}",
                        if names.is_empty() { "none".into() } else { names.join(", ") }
                    ))
                }
            }
        }
        a @ ("create" | "update") => {
            let mode = writes(agent);
            if mode == SkillWrites::Off {
                return Err("this agent may not write skills".into());
            }
            let (desc, body) = (s("description"), args.get("body").and_then(Value::as_str).unwrap_or("").to_string());
            if a == "create" {
                validate(&name, &desc, &body)?;
                let status = if mode == SkillWrites::Draft { "draft" } else { "active" };
                let id = Uuid::new_v4();
                let r = sqlx::query(
                    "INSERT INTO skills (id, org_id, name, description, body, status, source, created_by_agent)
                     VALUES ($1, $2, $3, $4, $5, $6, 'agent', $7) ON CONFLICT (org_id, name) DO NOTHING",
                )
                .bind(id)
                .bind(agent.org_id)
                .bind(&name)
                .bind(&desc)
                .bind(&body)
                .bind(status)
                .bind(agent.id)
                .execute(&st.db)
                .await
                .map_err(db_err)?;
                if r.rows_affected() == 0 {
                    return Err(format!("a skill named {name:?} exists; update it instead, or choose another name"));
                }
                if status == "active" {
                    // An agent limited to chosen skills keeps seeing what it wrote.
                    let _ = sqlx::query(
                        "UPDATE agents SET harness = jsonb_set(harness, '{skills}', (harness->'skills') || to_jsonb($2::text))
                         WHERE id = $1 AND jsonb_typeof(harness->'skills') = 'array'",
                    )
                    .bind(agent.id)
                    .bind(id.to_string())
                    .execute(&st.db)
                    .await;
                }
                audit::record(
                    &st.db,
                    Some(agent.org_id),
                    audit::By::Agent { id: agent.id, name: &agent.name },
                    &format!("skill.{a}"),
                    &name,
                )
                .await;
                return Ok(out(if status == "draft" {
                    format!("Saved {name} as a draft; it is used once someone publishes it.")
                } else {
                    format!("Saved skill {name}.")
                }));
            }
            let cur: Option<(Uuid, String, String, String, Option<Uuid>)> = sqlx::query_as(
                "SELECT id, status, description, body, created_by_agent FROM skills WHERE org_id = $1 AND name = $2",
            )
            .bind(agent.org_id)
            .bind(&name)
            .fetch_optional(&st.db)
            .await
            .map_err(db_err)?;
            let chosen = agent.harness().skills;
            let Some((id, status, old_desc, old_body, author)) =
                cur.filter(|(id, status, ..)| status == "draft" || chosen.as_ref().is_none_or(|c| c.contains(id)))
            else {
                return Err(format!("no skill named {name:?} that you use; create it instead"));
            };
            let desc = if desc.is_empty() { old_desc } else { desc };
            let body = if body.trim().is_empty() { old_body } else { body };
            validate(&name, &desc, &body)?;
            let q = if status == "draft" {
                if author != Some(agent.id) {
                    return Err(format!("{name} is another agent's draft"));
                }
                sqlx::query("UPDATE skills SET description = $2, body = $3, updated_at = now() WHERE id = $1")
            } else if mode == SkillWrites::Draft {
                sqlx::query(
                    "UPDATE skills SET pending_description = $2, pending_body = $3, pending_agent = $4, pending_at = now() WHERE id = $1",
                )
            } else {
                sqlx::query(
                    "UPDATE skills SET description = $2, body = $3, pending_description = NULL, pending_body = NULL,
                     pending_agent = NULL, pending_at = NULL, updated_at = now() WHERE id = $1",
                )
            };
            let q = q.bind(id).bind(&desc).bind(&body);
            let q = if status != "draft" && mode == SkillWrites::Draft { q.bind(agent.id) } else { q };
            q.execute(&st.db).await.map_err(db_err)?;
            let msg = if status == "draft" {
                "Updated the draft."
            } else if mode == SkillWrites::Draft {
                "Proposed the change; it takes effect once someone publishes it."
            } else {
                "Updated the skill."
            };
            audit::record(
                &st.db,
                Some(agent.org_id),
                audit::By::Agent { id: agent.id, name: &agent.name },
                "skill.update",
                &name,
            )
            .await;
            Ok(out(msg))
        }
        other => Err(format!("unknown skill action {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_skill_md() {
        let md = "---\nname: pdf-forms\ndescription: >\n  Fill PDF forms.\n  Use for any form.\nlicense: MIT\n---\n\n# Fill forms\n\nStep one.\n";
        let (n, d, b) = parse_skill_md(md).unwrap();
        assert_eq!(n, "pdf-forms");
        assert_eq!(d, "Fill PDF forms. Use for any form.");
        assert_eq!(b, "# Fill forms\n\nStep one.");
        let quoted = "---\r\nname: \"x-1\"\r\ndescription: 'Do x: carefully'\r\n---\r\nbody";
        let (n, d, b) = parse_skill_md(quoted).unwrap();
        assert_eq!((n.as_str(), d.as_str(), b.as_str()), ("x-1", "Do x: carefully", "body"));
        assert!(parse_skill_md("# no front matter").is_err());
        assert!(parse_skill_md("---\nname: Bad Name\ndescription: d\n---\nb").is_err());
        assert!(parse_skill_md("---\nname: ok\n---\nb").is_err());
    }

    #[test]
    fn round_trips() {
        let md = to_skill_md("a-b", "Use when: things", "Body\ntext");
        assert_eq!(parse_skill_md(&md).unwrap(), ("a-b".into(), "Use when: things".into(), "Body\ntext".into()));
    }

    #[test]
    fn toolkits_are_checked_when_saved() {
        let body = "Text\n```python toolkit\ndef f(): pass\n```";
        assert!(validate("a-b", "d", body).is_ok());
        assert!(validate("3d", "d", body).is_err(), "not a module name");
        assert!(validate("a", "d", "```python toolkit\ndef f(): pass").is_err());
    }

    #[test]
    fn names() {
        assert!(validate_name("deploy-preview").is_ok());
        for bad in ["", "-a", "a-", "A", "a b", "a_b"] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }
}
