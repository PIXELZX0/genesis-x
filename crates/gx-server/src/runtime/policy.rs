//! Tool policy: which tool calls run, which wait for a person, and which are refused.
//!
//! An agent's rules are checked in order and the first that matches decides. A rule
//! names a tool (or `*`) and an optional glob over what the call is about: the command
//! for `bash`, the path for file tools, each recipient for `send_email`, the command
//! line for `mcp`, and so on (see [`subjects`]). When a call has several subjects (an
//! email to three people), each is checked and the strictest decision wins.
//!
//! On a whole-node computer a few commands that would destroy the host are refused
//! whatever the rules say.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    Allow,
    Ask,
    Deny,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::Allow => "allow",
            Action::Ask => "ask",
            Action::Deny => "deny",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// A tool name, or `*` for every tool.
    pub tool: String,
    /// A glob (`*` any run of characters, `?` one) over the call's subject; empty matches anything.
    #[serde(default)]
    pub pattern: String,
    pub action: Action,
}

impl Rule {
    pub fn describe(&self) -> String {
        let p = if self.pattern.is_empty() { "*" } else { &self.pattern };
        format!("{} · {p} → {}", self.tool, self.action.as_str())
    }
}

/// What to do with a tool call.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Allow,
    /// Wait for a person; the string describes the rule that asked.
    Ask(String),
    /// Refuse; the string says why.
    Deny(String),
}

pub const MAX_RULES: usize = 100;

pub fn validate(rules: &[Rule]) -> Result<(), String> {
    if rules.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} policy rules"));
    }
    for r in rules {
        let t = r.tool.trim();
        if t.is_empty() || t.len() > 64 || !t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*') {
            return Err(format!("invalid tool name in policy rule: {:?}", r.tool));
        }
        if r.pattern.len() > 500 {
            return Err("policy patterns are at most 500 characters".into());
        }
    }
    Ok(())
}

/// Glob match: `*` matches any run of characters (including none), `?` one character.
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star, mut mark) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// What a call is about, for matching rule patterns.
pub fn subjects(tool: &str, input: &Value) -> Vec<String> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match tool {
        "bash" => vec![s("command")],
        "script" => vec![s("code")],
        "read_file" | "write_file" | "edit_file" | "send_file" => vec![s("path")],
        "glob" | "grep" => vec![s("path")],
        // Both ends: the path copied, and where it goes (`to_computer:to_path`).
        "transfer_file" => vec![s("path"), format!("{}:{}", s("to_computer"), s("to_path"))],
        "browser" => vec![match s("action").as_str() {
            "navigate" => s("url"),
            "new_tab" if !s("url").is_empty() => s("url"),
            a => a.to_string(),
        }],
        "computer" | "memory" | "long_term_memory" | "session_history" => vec![s("action")],
        // The phone's data: the action, e.g. `delete_event`, `current`, `log`.
        "calendar" | "reminders" | "location" | "contacts" | "apple_music" | "health" => vec![s("action")],
        "mcp" => vec![s("command")],
        "send_email" => {
            let mut v: Vec<String> = ["to", "cc", "bcc"]
                .iter()
                .filter_map(|k| input.get(*k).and_then(Value::as_array))
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            if v.is_empty() {
                v.push(String::new());
            }
            v
        }
        // e.g. `list`, `read INBOX 42`
        "read_email" => vec![format!(
            "{} {}",
            s("action"),
            if input.get("uid").is_some() {
                format!("{} {}", input.get("folder").and_then(Value::as_str).unwrap_or("INBOX"), input["uid"])
            } else {
                String::new()
            }
        )
        .trim()
        .to_string()],
        "create_computer" => vec![s("name")],
        "skill" => vec![format!("{} {}", s("action"), s("name"))],
        // e.g. `add github https://…`, `create daily-report`
        "mcp_servers" => vec![format!("{} {} {}{}", s("action"), s("name"), s("url"), s("command")).trim().to_string()],
        "schedules" => vec![format!("{} {}{}", s("action"), s("name"), s("id")).trim().to_string()],
        "destroy_computer" => vec![s("computer")],
        // e.g. `delete backups/2024/db.tar.gz`, `list reports/`: the action, then
        // the bucket's name and the key or prefix.
        "s3" => {
            let at = [s("key"), s("prefix")].concat();
            let at = if s("bucket").is_empty() { at } else { format!("{}/{at}", s("bucket")) };
            vec![format!("{} {at}", s("action")).trim().to_string()]
        }
        // e.g. `ops-bot` or `3f2a91c0`: the agent or session written to; empty for
        // whoever the agent talks with in the session.
        "message" => vec![s("to")],
        // e.g. `fill github`, `passkey`, `generate example.com`
        // The action, then the item (fill, passkey) or the site (generate).
        "credentials" => vec![[s("action"), s("item"), s("site")]
            .iter()
            .filter(|p| !p.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")],
        // e.g. `api_key OpenAI`, `login GitHub`
        "request_secret" => vec![format!("{} {}", s("kind"), s("name")).trim().to_string()],
        // The computer whose screen is handed over.
        "request_takeover" => vec![s("computer")],
        _ => vec![input.to_string()],
    }
}

/// What a call is about, in one short line.
pub fn about(tool: &str, input: &Value) -> String {
    let s = subjects(tool, input).join(", ");
    let line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 200 {
        line.chars().take(199).collect::<String>() + "…"
    } else {
        line
    }
}

/// The decision for one subject: the first rule for this tool whose pattern matches.
fn decide_one<'a>(rules: &'a [Rule], tool: &str, subject: &str) -> Option<&'a Rule> {
    rules.iter().find(|r| (r.tool == "*" || r.tool == tool) && (r.pattern.is_empty() || glob(&r.pattern, subject)))
}

/// Check a call against the rules; `fallback` decides calls no rule matches.
pub fn check(rules: &[Rule], fallback: Action, tool: &str, input: &Value) -> Verdict {
    let mut worst: Option<(Action, String)> = None;
    for subject in subjects(tool, input) {
        let (action, why) = match decide_one(rules, tool, &subject) {
            Some(r) => (r.action, r.describe()),
            None => (fallback, format!("everything else → {}", fallback.as_str())),
        };
        if worst.as_ref().is_none_or(|(a, _)| action > *a) {
            worst = Some((action, why));
        }
    }
    match worst {
        Some((Action::Deny, why)) => Verdict::Deny(format!("refused by the agent's tool policy ({why})")),
        Some((Action::Ask, why)) => Verdict::Ask(why),
        _ => Verdict::Allow,
    }
}

/// The rule that may ask a person about some call of `tool`, whatever its input; None when
/// every call is allowed or denied.
pub fn may_ask(rules: &[Rule], fallback: Action, tool: &str) -> Option<String> {
    for r in rules.iter().filter(|r| r.tool == "*" || r.tool == tool) {
        if r.action == Action::Ask {
            return Some(r.describe());
        }
        // It decides every call, so the rules after it do not matter.
        if r.pattern.chars().all(|c| c == '*') {
            return None;
        }
    }
    (fallback == Action::Ask).then(|| "everything else → ask".into())
}

/// Commands refused on a whole-node computer whatever the rules say: they would wipe
/// or hang the host. Matching is on the command with whitespace collapsed.
pub fn hardline(command: &str) -> Option<&'static str> {
    let c: String = command.split_whitespace().collect::<Vec<_>>().join(" ");
    let c = c.as_str();
    let wipes_root = ["rm -rf /", "rm -fr /", "rm -rf /*", "rm -fr /*", "rm -rf --no-preserve-root /"]
        .iter()
        .any(|p| c == *p || c.contains(&format!("{p} ")) || c.contains(&format!("{p};")) || c.ends_with(p));
    if wipes_root {
        return Some("deleting the root file system");
    }
    if c.contains(":(){ :|:& };:") || c.contains(":(){ :|: & };:") {
        return Some("a fork bomb");
    }
    if c.split([';', '&', '|']).any(|part| part.trim_start().starts_with("mkfs")) {
        return Some("formatting a disk");
    }
    if c.contains("of=/dev/sd") || c.contains("of=/dev/nvme") || c.contains("of=/dev/vd") || c.contains("> /dev/sd") {
        return Some("overwriting a disk device");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(tool: &str, pattern: &str, action: Action) -> Rule {
        Rule { tool: tool.into(), pattern: pattern.into(), action }
    }

    #[test]
    fn a_new_tab_is_about_its_address_like_a_page_load() {
        let subject = |v: Value| subjects("browser", &v);
        assert_eq!(subject(json!({ "action": "navigate", "url": "https://a.example" })), ["https://a.example"]);
        assert_eq!(subject(json!({ "action": "new_tab", "url": "https://a.example" })), ["https://a.example"]);
        assert_eq!(subject(json!({ "action": "new_tab" })), ["new_tab"]);
        assert_eq!(subject(json!({ "action": "wait", "url": "https://a.example" })), ["wait"]);
    }

    #[test]
    fn credentials_subjects() {
        let r = vec![Rule { tool: "credentials".into(), pattern: "fill bank*".into(), action: Action::Ask }];
        let call = serde_json::json!({ "action": "fill", "item": "bank-of-x", "selector": "#pw" });
        assert!(matches!(check(&r, Action::Allow, "credentials", &call), Verdict::Ask(_)));
        let other = serde_json::json!({ "action": "fill", "item": "github" });
        assert_eq!(check(&r, Action::Allow, "credentials", &other), Verdict::Allow);
        let gen = serde_json::json!({ "action": "generate", "site": "https://shop.example", "username": "bob" });
        assert_eq!(subjects("credentials", &gen), vec!["generate https://shop.example"]);
        assert_eq!(subjects("credentials", &serde_json::json!({ "action": "passkey" })), vec!["passkey"]);
        let secret = serde_json::json!({ "kind": "api_key", "name": "OpenAI", "reason": "x" });
        assert_eq!(subjects("request_secret", &secret), vec!["api_key OpenAI"]);
        assert_eq!(
            subjects("request_takeover", &serde_json::json!({ "computer": "web-01", "reason": "x" })),
            vec!["web-01"]
        );
    }

    #[test]
    fn globs() {
        assert!(glob("git push*", "git push origin main"));
        assert!(glob("*", ""));
        assert!(glob("*@acme.io", "a@acme.io"));
        assert!(!glob("*@acme.io", "a@acme.io.evil.com"));
        assert!(glob("rm -rf *", "rm -rf /tmp/x"));
        assert!(glob("a?c", "abc"));
        assert!(!glob("a?c", "ac"));
        assert!(glob("*a*b*", "xxaxxbxx"));
        assert!(glob("한*", "한국어"));
    }

    #[test]
    fn first_matching_rule_wins() {
        let rules =
            vec![r("bash", "git push*", Action::Ask), r("bash", "rm *", Action::Deny), r("*", "", Action::Allow)];
        assert_eq!(check(&rules, Action::Allow, "bash", &json!({"command": "ls"})), Verdict::Allow);
        assert!(matches!(check(&rules, Action::Allow, "bash", &json!({"command": "git push"})), Verdict::Ask(_)));
        assert!(matches!(check(&rules, Action::Allow, "bash", &json!({"command": "rm x"})), Verdict::Deny(_)));
        // No rule for the tool: the fallback decides.
        assert!(matches!(check(&[], Action::Ask, "write_file", &json!({"path": "a"})), Verdict::Ask(_)));
    }

    #[test]
    fn may_ask_looks_past_patterns_up_to_a_catch_all() {
        let ask = r("bash", "git push*", Action::Ask);
        assert!(may_ask(&[r("bash", "rm *", Action::Deny), ask.clone()], Action::Allow, "bash").is_some());
        assert!(may_ask(std::slice::from_ref(&ask), Action::Allow, "grep").is_none());
        assert!(may_ask(&[r("*", "", Action::Allow), ask], Action::Ask, "bash").is_none(), "shadowed");
        assert!(may_ask(&[r("grep", "src/*", Action::Allow)], Action::Ask, "grep").is_some());
    }

    #[test]
    fn strictest_recipient_wins() {
        let rules = vec![r("send_email", "*@acme.io", Action::Allow), r("send_email", "", Action::Ask)];
        let inside = json!({"to": ["a@acme.io"], "cc": ["b@acme.io"]});
        let mixed = json!({"to": ["a@acme.io"], "bcc": ["x@else.com"]});
        assert_eq!(check(&rules, Action::Allow, "send_email", &inside), Verdict::Allow);
        assert!(matches!(check(&rules, Action::Allow, "send_email", &mixed), Verdict::Ask(_)));
    }

    #[test]
    fn hardline_commands() {
        assert!(hardline("rm -rf /").is_some());
        assert!(hardline("sudo rm  -rf  /* ").is_some());
        assert!(hardline("mkfs.ext4 /dev/sda1").is_some());
        assert!(hardline("echo hi; mkfs -t ext4 /dev/sdb").is_some());
        assert!(hardline("dd if=/dev/zero of=/dev/sda bs=1M").is_some());
        assert!(hardline("rm -rf /tmp/build").is_none());
        assert!(hardline("ls /").is_none());
    }

    #[test]
    fn validates_rules() {
        assert!(validate(&[r("bash", "", Action::Ask)]).is_ok());
        assert!(validate(&[r("ba sh", "", Action::Ask)]).is_err());
        assert!(validate(&[r("", "", Action::Ask)]).is_err());
    }
}
