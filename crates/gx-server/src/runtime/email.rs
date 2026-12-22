//! The `email` tool group: agents send mail through their organization's mail server.
use super::tools::AgentRow;
use crate::{
    audit,
    mail::{self, Outgoing, Server},
    state::AppState,
};
use gx_llm::ToolSpec;
use gx_proto::vm::VmOutput;
use serde_json::{json, Value};

/// Longest body an agent may send.
const MAX_BODY: usize = 200_000;

pub fn spec(server: &Server) -> ToolSpec {
    let limits = if server.allowed.is_empty() {
        String::new()
    } else {
        format!(" Only these recipients are allowed (a domain includes its subdomains): {}.", server.allowed.join(", "))
    };
    ToolSpec {
        name: "send_email".into(),
        description: format!(
            "Send an email from {} through the mail server {:?}. Send one only when the task asks for it, to the people it names. Addresses are `a@b.com` or `Name <a@b.com>`. The body is plain text; add `html` for a formatted version as well. At most {} recipients in all.{limits}",
            sender(server),
            server.name,
            mail::MAX_RECIPIENTS,
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "to": { "type": "array", "items": { "type": "string" } },
                "cc": { "type": "array", "items": { "type": "string" } },
                "bcc": { "type": "array", "items": { "type": "string" } },
                "reply_to": { "type": "string" },
                "subject": { "type": "string" },
                "body": { "type": "string", "description": "Plain-text body." },
                "html": { "type": "string", "description": "Optional HTML body, sent alongside the plain text." }
            },
            "required": ["to", "subject", "body"],
            "additionalProperties": false
        }),
    }
}

fn sender(s: &Server) -> String {
    match s.smtp.from_name.as_deref().filter(|n| !n.is_empty()) {
        Some(n) => format!("{n} <{}>", s.smtp.from_address),
        None => s.smtp.from_address.clone(),
    }
}

pub fn prompt(server: &Server) -> String {
    format!("You can send email from {} with send_email.\n", sender(server))
}

/// A list of addresses: an array, or one string with commas.
fn list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => {
            a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
        }
        Value::String(s) => s.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
        _ => vec![],
    }
}

pub async fn run(st: &AppState, agent: &AgentRow, server: &Server, args: &Value) -> Result<VmOutput, String> {
    let m = Outgoing {
        to: list(&args["to"]),
        cc: list(&args["cc"]),
        bcc: list(&args["bcc"]),
        reply_to: args["reply_to"].as_str().map(String::from),
        subject: args["subject"].as_str().unwrap_or("").to_string(),
        text: args["body"].as_str().ok_or("body is required")?.to_string(),
        html: args["html"].as_str().filter(|h| !h.trim().is_empty()).map(String::from),
    };
    if m.subject.trim().is_empty() {
        return Err("subject is required".into());
    }
    if m.text.len() + m.html.as_ref().map_or(0, String::len) > MAX_BODY {
        return Err(format!("the email is too long (at most {} KB)", MAX_BODY / 1000));
    }
    let all: Vec<&String> = m.to.iter().chain(&m.cc).chain(&m.bcc).collect();
    if all.is_empty() {
        return Err("give at least one recipient in to".into());
    }
    if all.len() > mail::MAX_RECIPIENTS {
        return Err(format!("too many recipients ({}, at most {})", all.len(), mail::MAX_RECIPIENTS));
    }
    let refused: Vec<&str> = all.iter().filter(|a| !mail::allowed(&server.allowed, a)).map(|a| a.as_str()).collect();
    if !refused.is_empty() {
        return Err(format!(
            "not allowed to email {}. This mail server only sends to: {}",
            refused.join(", "),
            server.allowed.join(", ")
        ));
    }
    server.smtp.send(&m).await.map_err(|e| format!("the mail server refused the email: {e}"))?;
    let count = all.len();
    audit::record(
        &st.db,
        Some(agent.org_id),
        audit::By::Agent { id: agent.id, name: &agent.name },
        "email.send",
        &format!("{} → {}", m.subject.trim(), all.iter().map(|a| a.as_str()).collect::<Vec<_>>().join(", ")),
    )
    .await;
    Ok(VmOutput::text(format!(
        "Sent {:?} to {count} recipient{} from {}.",
        m.subject.trim(),
        if count == 1 { "" } else { "s" },
        sender(server)
    )))
}
