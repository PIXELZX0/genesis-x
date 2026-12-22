//! What an agent asks a person to do, as opposed to approve:
//!
//! * `request_secret`: the agent needs a login or API key it was not given. The person
//!   saves one to the vault (or picks one they manage) and it is given to the agent,
//!   which then uses it through `credentials` and bash's `secrets` like any other item,
//!   without seeing it. Nothing typed in the request reaches the model or the chat.
//! * `request_takeover`: a step only a person can do on the computer, such as signing in,
//!   a CAPTCHA, a code sent to their phone or an approval on their device. The person
//!   gets the computer's live screen in the chat, does it, and hands it back.
//!
//! Both wait like approvals (see [`super::approvals`]): the run stops, the session waits
//! without a worker, and the answer resumes it. So do the questions of `ask_user`
//! (see [`super::question`]).
use super::approvals::{Decision, Kind};
use crate::{state::AppState, vault, vmops};
use gx_llm::ToolSpec;
use gx_proto::vm::{DesktopAction, VmOutput, VmRequest};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

pub const SECRET: &str = "request_secret";
pub const TAKEOVER: &str = "request_takeover";

const MAX_REASON: usize = 1000;

pub fn secret_spec() -> ToolSpec {
    ToolSpec {
        name: SECRET.into(),
        description: "Ask the person you work for for a login or an API key you were not given. They save it to the vault, it is given to you, and you use it with the credentials tool (logins) or bash's secrets (API keys); you never see the value. Your run pauses until they answer. Check credentials list first, and ask only for what the task needs.".into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": ["login", "api_key"] },
                "name": { "type": "string", "description": "A short name for the vault item, e.g. \"GitHub\" or \"OpenAI API key\"." },
                "reason": { "type": "string", "description": "What you need it for, in a sentence the person reads before giving it." },
                "sites": { "type": "array", "items": { "type": "string" }, "description": "login: the sites it is used on, e.g. [\"github.com\"]. It is typed only on these." },
                "username": { "type": "string", "description": "login: the username or email to suggest, if you know it." },
                "env_name": { "type": "string", "description": "api_key: the environment variable your commands expect, e.g. OPENAI_API_KEY." }
            },
            "required": ["kind", "name", "reason"],
            "additionalProperties": false
        }),
    }
}

pub fn takeover_spec() -> (&'static str, &'static str, Value) {
    (
        TAKEOVER,
        "Hand the computer's screen to the person you work for, for a step only a person can do: signing in when you have no login, a CAPTCHA, a code sent to their phone or email, an approval on their device. Use it instead of trying to get around such a step. Open the page first; they see the live desktop, do the step and hand it back. Your run pauses until they are done. The computer needs a desktop.",
        json!({
            "type": "object",
            "properties": {
                "reason": { "type": "string", "description": "What the person should do, e.g. \"Sign in to Google; it asks for a code from your phone\"." }
            },
            "required": ["reason"],
            "additionalProperties": false
        }),
    )
}

fn reason(input: &Value) -> Result<&str, String> {
    let r = input["reason"].as_str().map(str::trim).unwrap_or("");
    if r.is_empty() {
        return Err("reason is required: say what you need, for the person to read".into());
    }
    if r.chars().count() > MAX_REASON {
        return Err(format!("reason is too long; keep it under {MAX_REASON} characters"));
    }
    Ok(r)
}

/// Why a `request_secret` cannot be put to a person, if it cannot.
pub fn check_secret(input: &Value) -> Result<(), String> {
    reason(input)?;
    let kind = input["kind"].as_str().unwrap_or("");
    if !vault::KINDS.contains(&kind) {
        return Err("kind must be login or api_key".into());
    }
    let name = input["name"].as_str().map(str::trim).unwrap_or("");
    if name.is_empty() || name.chars().count() > 100 {
        return Err("name must be 1 to 100 characters".into());
    }
    let sites: Vec<String> = serde_json::from_value(input["sites"].clone()).unwrap_or_default();
    vault::normalize_sites(&sites)?;
    if let Some(env) = input["env_name"].as_str().map(str::trim).filter(|e| !e.is_empty()) {
        if !vault::valid_env_name(env) {
            return Err(format!("{env:?} is not an environment variable name (A-Z, 0-9 and _)"));
        }
    }
    Ok(())
}

/// Why nobody can take over this computer's screen, if nobody can.
pub async fn check_takeover(st: &AppState, vm: &vmops::Vm, input: &Value) -> Result<(), String> {
    reason(input)?;
    let info = vmops::call(st, vm, VmRequest::Info, Duration::from_secs(20)).await?;
    if info.data.as_ref().and_then(|d| d["desktop"].as_bool()) != Some(true) {
        return Err(format!(
            "{} has no desktop, so nobody can take over its screen. Use a computer with a desktop (create_computer with desktop true, if you may), or ask the person in your reply.",
            vm.name
        ));
    }
    Ok(())
}

/// The tool result for a call nobody can answer in this kind of session.
pub fn unattended(kind: Kind, session_kind: &str, rule: &str) -> String {
    let what = match kind {
        Kind::Secret => "Asking for a secret needs a person to answer".to_string(),
        Kind::Takeover(_) => "Handing over the screen needs a person to take it".to_string(),
        Kind::Question => "A question needs a person to answer".to_string(),
        Kind::Tool => format!("This call needs a person's approval ({rule})"),
    };
    match session_kind {
        "delegate" => format!("{what}, and a subagent cannot wait for one. Leave it out, and say in your result that it still needs doing."),
        "agent" => format!("{what}, and an agent's message cannot wait for one. Leave it out, and say in your answer that it still needs doing."),
        "eval" => format!("{what}, and this is an evaluation run, which refuses such calls."),
        _ => format!("{what}, and this agent refuses such calls in runs nobody watches."),
    }
}

/// The result of an answered request, for the agent.
pub async fn answer(
    st: &AppState,
    session: Uuid,
    call: &str,
    input: &Value,
    vm: Option<vmops::Vm>,
) -> Result<VmOutput, String> {
    let d = super::approvals::for_call(st, session, call)
        .await
        .map_err(|e| e.to_string())?
        .filter(|d| d.status == "approved")
        .ok_or("nobody answered this request")?;
    match d.kind.as_str() {
        "secret" => Ok(VmOutput::text(secret_text(&d))),
        "question" => Ok(VmOutput::text(super::question::answer_text(input, &d))),
        "takeover" => {
            let mut out = VmOutput::text(takeover_text(&d, vm.as_ref().map(|v| v.name.as_str())));
            // Where things stand now, so the agent need not ask for it.
            if let Some(vm) = vm {
                let shot = VmRequest::Desktop { action: DesktopAction::Screenshot };
                if let Ok(s) = vmops::call(st, &vm, shot, Duration::from_secs(30)).await {
                    out.images = s.images;
                }
            }
            Ok(out)
        }
        k => Err(format!("unexpected request kind {k}")),
    }
}

fn by(d: &Decision) -> &str {
    d.by.as_deref().unwrap_or("A person")
}

fn note(d: &Decision) -> String {
    d.note.as_deref().map(|n| format!(" Their note: {n}")).unwrap_or_default()
}

fn secret_text(d: &Decision) -> String {
    let r = d.result.clone().unwrap_or_default();
    let name = r["name"].as_str().unwrap_or("the item");
    let how = if r["kind"] == "api_key" {
        format!(
            "Pass {name:?} in bash's secrets and the command gets it as ${}.",
            r["env"].as_str().unwrap_or("its environment variable")
        )
    } else {
        let sites: Vec<&str> =
            r["sites"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let on = if sites.is_empty() { String::new() } else { format!(" It works on {}.", sites.join(", ")) };
        let user = r["username"].as_str().map(|u| format!(" Its username is {u}.")).unwrap_or_default();
        format!("Use it with credentials fill (item {name:?}).{on}{user}")
    };
    let what = if r["kind"] == "api_key" { "API key" } else { "login" };
    let did = if r["existing"] == true {
        format!("{} gave you the vault {what} {name:?}.", by(d))
    } else {
        format!("{} saved the {what} {name:?} to the vault and gave it to you.", by(d))
    };
    format!("{did} {how} You never see its value.{}", note(d))
}

fn takeover_text(d: &Decision, vm: Option<&str>) -> String {
    let on = vm.map(|v| format!(" on {v}")).unwrap_or_default();
    format!(
        "{} finished with the screen{on} and handed it back. Check where things stand (the screenshot below shows the desktop now) before you go on.{}",
        by(d),
        note(d)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decision(kind: &str, result: Value, note: Option<&str>) -> Decision {
        Decision {
            status: "approved".into(),
            note: note.map(Into::into),
            by: Some("Mina".into()),
            kind: kind.into(),
            result: Some(result),
        }
    }

    #[test]
    fn secret_requests_are_checked() {
        let ok = json!({ "kind": "login", "name": "GitHub", "reason": "push the fix", "sites": ["https://github.com/login"] });
        assert!(check_secret(&ok).is_ok());
        assert!(check_secret(&json!({ "kind": "login", "name": "GitHub" })).unwrap_err().contains("reason"));
        assert!(check_secret(&json!({ "kind": "token", "name": "x", "reason": "y" })).unwrap_err().contains("kind"));
        assert!(check_secret(&json!({ "kind": "api_key", "name": "", "reason": "y" })).unwrap_err().contains("name"));
        let env = json!({ "kind": "api_key", "name": "OpenAI", "reason": "y", "env_name": "openai-key" });
        assert!(check_secret(&env).unwrap_err().contains("environment variable"));
        let site = json!({ "kind": "login", "name": "x", "reason": "y", "sites": ["not a site"] });
        assert!(check_secret(&site).is_err());
    }

    #[test]
    fn answers_name_the_item_but_never_a_secret() {
        let key = decision(
            "secret",
            json!({ "name": "OpenAI", "kind": "api_key", "env": "OPENAI_API_KEY", "existing": false }),
            None,
        );
        let text = secret_text(&key);
        assert!(text.starts_with("Mina saved the API key \"OpenAI\""), "{text}");
        assert!(text.contains("$OPENAI_API_KEY"));
        let login = decision(
            "secret",
            json!({ "name": "GitHub", "kind": "login", "sites": ["github.com"], "username": "bot", "existing": true }),
            Some("use the bot account"),
        );
        let text = secret_text(&login);
        assert!(text.starts_with("Mina gave you the vault login \"GitHub\""), "{text}");
        assert!(text.contains("works on github.com") && text.contains("username is bot"));
        assert!(text.ends_with("Their note: use the bot account"));
        let t = takeover_text(&decision("takeover", Value::Null, Some("signed in")), Some("browser-02"));
        assert!(t.starts_with("Mina finished with the screen on browser-02") && t.contains("signed in"));
    }

    #[test]
    fn unattended_sessions_cannot_wait() {
        assert!(unattended(Kind::Secret, "delegate", "").contains("subagent"));
        assert!(unattended(Kind::Takeover(Uuid::nil()), "schedule", "").contains("nobody watches"));
        assert!(unattended(Kind::Tool, "eval", "bash · * → ask").contains("(bash · * → ask)"));
    }
}
