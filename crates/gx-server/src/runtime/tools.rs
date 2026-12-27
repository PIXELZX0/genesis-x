//! The tools an agent sees, and their execution on the agent's computers (VMs in the code).
use super::{
    mcp::McpSet,
    plugin_hooks,
    plugins::PluginSet,
    policy::{self, Verdict},
    re, RunError,
};
use crate::{audit, state::AppState, vmops};
use gx_llm::{ContentBlock, ToolResultPart, ToolSpec, INVALID_JSON_KEY};
use gx_proto::vm::{DesktopAction, VmOutput, VmRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::RwLock;
use uuid::Uuid;

/// Tool groups an agent can enable.
pub const TOOL_GROUPS: &[&str] =
    &["shell", "files", "browser", "desktop", "mcp", "memory", "email", "vault", "storage", "device", "user_browser", "artifacts"];

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct AgentRow {
    pub id: Uuid,
    pub org_id: Uuid,
    pub team_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub credential_id: Option<Uuid>,
    pub model: String,
    pub effort: Option<String>,
    pub tools: Vec<String>,
    pub permissions: Value,
    pub created_by: Option<Uuid>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// The organization mail server the `email` tool group sends through.
    pub mail_server_id: Option<Uuid>,
    /// Harness settings (see [`super::harness::Harness`]).
    pub harness: Value,
    /// The character it appears as, one of `api::agents::CHARACTERS`.
    pub character: String,
    /// `#rrggbb`; `None` is the character's own colour.
    pub character_color: Option<String>,
    /// The model rule it runs on; `credential_id` and `model` are then the rule's first.
    pub model_rule_id: Option<Uuid>,
}

pub const AGENT_COLS: &str = "id, org_id, team_id, name, description, system_prompt, credential_id, model, effort, tools, permissions, created_by, created_at, updated_at, mail_server_id, harness, character, character_color, model_rule_id";

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Perms {
    /// No longer read: every agent picks the computer each call runs on (`computer`),
    /// and calls without it run on the default computer. Kept so older clients that
    /// show the setting still find it.
    #[serde(default)]
    pub vm_select: bool,
    /// Create new computers (within the team quota); they are attached automatically.
    #[serde(default)]
    pub vm_create: bool,
    /// Destroy computers this agent created.
    #[serde(default)]
    pub vm_destroy: bool,
    /// Add MCP servers to itself, and change or remove the ones it added.
    #[serde(default)]
    pub mcp_add: bool,
    /// Make schedules that run itself, and change or delete the ones it made.
    #[serde(default)]
    pub schedules: bool,
    /// Save new logins in the vault (with a generated password, or a passkey it creates
    /// when it signs up), which it may then use.
    #[serde(default)]
    pub vault_save: bool,
}

impl AgentRow {
    pub fn perms(&self) -> Perms {
        serde_json::from_value(self.permissions.clone()).unwrap_or_default()
    }
    pub fn harness(&self) -> super::harness::Harness {
        super::harness::Harness::from_json(&self.harness)
    }
    pub fn has(&self, group: &str) -> bool {
        self.tools.iter().any(|t| t == group)
    }
    /// Whether it gets the `script` tool. A script does what a command can, so it takes
    /// the shell.
    pub fn scripts(&self) -> bool {
        self.has("shell") && self.harness().scripts()
    }
}

#[derive(sqlx::FromRow)]
pub struct Attached {
    #[sqlx(flatten)]
    pub vm: vmops::Vm,
    pub is_default: bool,
}

pub async fn attached_vms(st: &AppState, agent: Uuid) -> anyhow::Result<Vec<Attached>> {
    let mut out: Vec<Attached> = sqlx::query_as(&format!(
        "SELECT {}, av.is_default FROM {} JOIN agent_vms av ON av.vm_id = v.id WHERE av.agent_id = $1",
        vmops::COLS,
        vmops::FROM
    ))
    .bind(agent)
    .fetch_all(&st.db)
    .await?;
    out.sort_by(|a, b| b.is_default.cmp(&a.is_default).then(a.vm.name.cmp(&b.vm.name)));
    Ok(out)
}

pub struct AgentCtx {
    st: AppState,
    pub agent: AgentRow,
    session: Uuid,
    perms: Perms,
    vms: RwLock<Vec<Attached>>,
    /// Reloaded when the agent adds or removes a server (`mcp_servers`).
    mcp: RwLock<McpSet>,
    plugins: Arc<PluginSet>,
    mail: Option<crate::mail::Server>,
    /// Name and description of the skills this agent sees, read once per run.
    skills: Vec<(String, String)>,
    /// Agents it may delegate to (itself first); empty when it may not delegate.
    delegates: Vec<(Uuid, String, Vec<String>)>,
    /// Someone reads the session as a chat with the agent (not a subagent's, a chat
    /// room's or another agent's), so files it sends reach them.
    chat: bool,
    /// It has `speak`: the organization has a voice, and someone reads the chat.
    speaks: bool,
    /// Agents it may write to (`message`).
    peers: Vec<(Uuid, String, String)>,
    /// The session's kind (chat, channel, schedule, …).
    kind: String,
    /// It has the `message` tool: every run but a subagent's.
    messages: bool,
    /// The vault items it may use, with their secrets, which every tool result is
    /// masked against.
    vault: RwLock<super::vault::Vault>,
    /// The S3 buckets it may use (`s3`).
    buckets: Vec<super::storage::Grant>,
    /// With the `device` group, whose iPhone its device tools reach: the person who
    /// started the session, when they did (see `device::owner`).
    device_owner: Option<(Uuid, String)>,
    /// With the `user_browser` group, whose browser that tool reaches, likewise.
    browser_owner: Option<(Uuid, String)>,
    /// Who the widgets it makes are for: the person who started the session, when they
    /// did (as for `device_owner`, without the tool group).
    widget_owner: Option<(Uuid, String)>,
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

/// The text parts of a tool result, joined.
fn text_of(parts: &[ToolResultPart]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            ToolResultPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn out_to_parts(o: &VmOutput) -> Vec<ToolResultPart> {
    let mut parts = vec![ToolResultPart::Text { text: o.text.clone() }];
    for i in &o.images {
        parts.push(ToolResultPart::Image { media_type: i.media_type.clone(), data: i.data.clone() });
    }
    parts
}

impl AgentCtx {
    /// The agent as one run sees it. A subagent (`limits`) gets only the tool groups
    /// it was given, its own turn and token budget, and cannot create or destroy
    /// computers, write skills or delegate again.
    pub async fn load(
        st: &AppState,
        agent_id: Uuid,
        session: Uuid,
        kind: &str,
        limits: Option<&super::delegate::Limits>,
    ) -> Result<Self, RunError> {
        let mut agent: AgentRow = sqlx::query_as(&format!("SELECT {AGENT_COLS} FROM agents WHERE id = $1"))
            .bind(agent_id)
            .fetch_optional(&st.db)
            .await
            .map_err(re)?
            .ok_or_else(|| RunError("agent was deleted".into()))?;
        let mut perms = agent.perms();
        if let Some(l) = limits {
            agent.tools.retain(|t| l.tools.contains(t));
            perms.vm_create = false;
            perms.vm_destroy = false;
            perms.mcp_add = false;
            perms.schedules = false;
            perms.vault_save = false;
            let mut h = agent.harness();
            h.max_turns = Some(l.max_turns);
            h.session_tokens = match (h.session_tokens, l.session_tokens) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            h.skill_writes = None;
            h.delegation = None;
            h.messaging = None;
            agent.harness = serde_json::to_value(&h).map_err(re)?;
        }
        let mut vms = attached_vms(st, agent_id).await.map_err(re)?;
        if vms.is_empty() {
            return Err(RunError("this agent has no computer; attach at least one computer in its settings".into()));
        }
        if !vms.iter().any(|v| v.is_default) {
            vms[0].is_default = true;
        }
        let plugins = Arc::new(PluginSet::load(st, agent_id).await);
        // A plugin's MCP servers bring the mcp tool with them: one installed for the whole
        // organization reaches agents that never turned the group on.
        let mcp = if agent.has("mcp") || perms.mcp_add || plugins.has_mcp() {
            McpSet::load(st, &agent, plugins.clone()).await
        } else {
            McpSet::default()
        };
        let mail = match agent.mail_server_id.filter(|_| agent.has("email")) {
            Some(id) => crate::mail::server(st, id).await.map_err(re)?,
            None => None,
        };
        let skills = super::skills::visible(st, &agent).await;
        let delegates = super::delegate::targets(st, &agent).await;
        let vault = if agent.has("vault") { super::vault::Vault::load(st, agent_id).await } else { Default::default() };
        let buckets = if agent.has("storage") { super::storage::grants(st, agent_id).await } else { Vec::new() };
        let peers = super::message::targets(st, &agent).await;
        let chat = limits.is_none() && !matches!(kind, "room" | "agent");
        let speaks = chat && crate::api::speech::has_voice(st, agent.org_id).await;
        let owner = super::device::owner(st, session).await?;
        let device_owner = owner.clone().filter(|_| agent.has("device"));
        let browser_owner = owner.clone().filter(|_| agent.has("user_browser"));
        Ok(Self {
            buckets,
            device_owner,
            browser_owner,
            widget_owner: owner,
            peers,
            chat,
            speaks,
            messages: limits.is_none() && kind != "eval",
            kind: kind.to_string(),
            st: st.clone(),
            perms,
            agent,
            session,
            vms: RwLock::new(vms),
            mcp: RwLock::new(mcp),
            mail,
            plugins,
            skills,
            delegates,
            vault: RwLock::new(vault),
        })
    }

    pub async fn specs(&self) -> Vec<ToolSpec> {
        let vm_prop = json!({ "type": "string", "description": "Name of the attached computer to run on. Omit to use the default computer." });
        let with_vm = |mut s: Value| {
            s["properties"][COMPUTER_ARG] = vm_prop.clone();
            s
        };
        let spec = |name: &str, desc: &str, s: Value| ToolSpec {
            name: name.into(),
            description: desc.into(),
            input_schema: with_vm(s),
        };
        let mut v = Vec::new();
        if self.agent.has("shell") {
            let mut props = json!({
                "command": { "type": "string" },
                "timeout_ms": { "type": "integer", "description": "Default 120000, max 600000. A command still running then is killed." }
            });
            if self.vault.read().await.has_command_secrets() {
                props["secrets"] = json!({
                    "type": "array", "items": { "type": "string" },
                    "description": "Names of vault API keys and logins to give the command as environment variables (see credentials list). Their values never show in the output."
                });
            }
            let mut desc = String::from(
                "Run a bash command on the computer and return stdout, stderr and the exit code when it is not 0. \
                 Each call is a fresh shell in the home directory: only files carry over, so use absolute paths or `cd dir && ...` and set variables in the call that needs them. \
                 Nothing can answer a prompt: pass -y or other non-interactive flags. \
                 Output over 30 KB keeps its start and end.\n\
                 For something that runs longer than the timeout, start it in the background with its output in a file (`nohup cmd > ~/job.log 2>&1 &`), then read the file in a later call.\n\
                 Before you delete or move files, make sure the path is the one you mean, and guard variables in it (`rm -rf \"${DIR:?}/build\"`), because an unset one becomes nothing.",
            );
            if self.agent.has("files") {
                // Last on purpose: models follow a redirect to other tools best at the end.
                desc.push_str("\nTo read, find, search or change files, use read_file, glob, grep, edit_file and write_file instead of cat, find, grep, sed or echo.");
            }
            v.push(spec("bash", &desc, schema(props, &["command"])));
        }
        if self.agent.scripts() {
            let mut s = super::script::spec();
            s.input_schema = with_vm(s.input_schema);
            v.push(s);
        }
        if self.agent.has("files") {
            let path = json!({ "type": "string", "description": "Relative to the home directory unless absolute." });
            v.push(spec(
                "read_file",
                "Read a text file with line numbers, or look at a picture (PNG, JPEG, GIF, WebP). Says how many lines are left when it does not reach the end. Other binary files (PDF, Office, archives) need a command that converts or unpacks them first.",
                schema(
                    json!({
                        "path": path,
                        "offset": { "type": "integer", "description": "First line to return, counted from 1." },
                        "limit": { "type": "integer", "description": "Lines to return; default 2000." }
                    }),
                    &["path"],
                ),
            ));
            v.push(spec(
                "write_file",
                "Create a file, or replace everything in an existing one. Parent directories are created. Read an existing file before you replace it, and use edit_file when only a part changes.",
                schema(json!({ "path": path, "content": { "type": "string" } }), &["path", "content"]),
            ));
            v.push(spec(
                "edit_file",
                "Replace an exact string in a file. Read the file first and copy old_string from it exactly, with its indentation but without the line numbers read_file adds.",
                schema(
                    json!({
                        "path": path,
                        "old_string": { "type": "string", "description": "Must occur exactly once unless replace_all is true; include the lines around it to make it unique." },
                        "new_string": { "type": "string", "description": "What replaces it; empty deletes it." },
                        "replace_all": { "type": "boolean", "description": "Replace every occurrence; default false." }
                    }),
                    &["path", "old_string", "new_string"],
                ),
            ));
            v.push(spec(
                "glob",
                "Find files by path pattern, newest first, at most 500. Hidden files are included; in a git repository, what .gitignore excludes is not.",
                schema(
                    json!({
                        "pattern": { "type": "string", "description": "`**/*.rs` looks at every level below path, `*.rs` only in path itself." },
                        "path": { "type": "string", "description": "Directory to search; default the home directory." }
                    }),
                    &["pattern"],
                ),
            ));
            v.push(spec(
                "grep",
                "Search file contents with a regular expression; returns path:line:text, at most 500 lines. Skips binary files, hidden files and folders and, in a git repository, what .gitignore excludes; to search a hidden folder, give it as path.",
                schema(
                    json!({
                        "pattern": { "type": "string", "description": "Rust regex syntax: no look-around or backreferences." },
                        "path": { "type": "string", "description": "File or directory to search; default the home directory." },
                        "glob": { "type": "string", "description": "Only files whose name or path matches, e.g. *.py." },
                        "case_insensitive": { "type": "boolean" }
                    }),
                    &["pattern"],
                ),
            ));
        }
        if self.transfers().await {
            v.push(spec(
                crate::transfer::TOOL,
                "Copy a file or a folder from one of your computers (`computer`, default: the default computer) to another (`to_computer`). The copy goes through the control plane, so the computers need not reach each other; the original stays. `to_path` works like cp: an existing folder receives the file or folder inside it, otherwise the copy gets that path, and a file already there is replaced. Without `to_path` it lands in the home folder under its own name. Paths are relative to the home directory unless absolute.",
                schema(json!({
                    "path": { "type": "string", "description": "The file or folder to copy." },
                    "to_computer": { "type": "string", "description": "Name of the attached computer to copy to." },
                    "to_path": { "type": "string", "description": "Where it goes on to_computer." }
                }), &["path", "to_computer"]),
            ));
        }
        if self.sends_files() {
            v.push(spec(
                "send_file",
                "Send a file from the computer to the person you are working for. It appears in the chat (or the Slack or Telegram conversation), where they can download it. Use it for files they should have (a report, a spreadsheet, an image, an archive) instead of pasting the contents. Files up to the server's limit (500 MB unless an administrator changed it) are taken; pack a folder into one archive first. Paths are relative to the home directory unless absolute.",
                schema(json!({
                    "path": { "type": "string" },
                    "name": { "type": "string", "description": "File name the person sees. Default: the file's own name." }
                }), &["path"]),
            ));
        }
        if self.speaks {
            v.push(ToolSpec {
                name: "speak".into(),
                description: format!("Say something to the person you are working for in a voice message: the text is spoken and sent as audio they can play in the chat (or the Slack or Telegram conversation). Use it when they ask to hear something, or when listening suits them better than reading. Write it as it should be said, in plain sentences without markdown, tables or addresses. At most {} characters.", gx_llm::MAX_SPEECH_CHARS),
                input_schema: schema(json!({ "text": { "type": "string" } }), &["text"]),
            });
        }
        if self.agent.has("browser") {
            v.push(spec("browser", "Control a Firefox browser on the computer; the page stays open between calls. Actions: navigate(url), click(selector), type(selector, text), press(key: Enter|Tab|Escape|Backspace|Arrow*), screenshot, get_text(selector?), eval(script), back. Selectors are CSS selectors. navigate, click and back return the page's title, address and frames, not its content: read it with get_text (the first 20 KB of the page or of selector). Take a screenshot to check layout, or when a selector does not work. For an element inside an iframe (a sign-in form embedded in the page, for one), pass frame: the iframe's CSS selector, as navigate and click list the page's frames; for an iframe inside an iframe, the selectors from the page down joined by >>.",
                schema(json!({
                    "action": { "type": "string", "enum": ["navigate","click","type","press","screenshot","get_text","eval","back"] },
                    "url": {"type":"string"}, "selector": {"type":"string"}, "text": {"type":"string"}, "key": {"type":"string"}, "script": {"type":"string"},
                    "frame": {"type":"string","description":"click, type, press, get_text, eval: the iframe to work in (outer >> inner for nested ones). Omit for the page itself."}
                }), &["action"])));
        }
        if self.agent.has("desktop") {
            v.push(spec("computer", "Use the computer's graphical desktop (1280x800). Actions: screenshot, click/double_click/right_click(x,y), mouse_move(x,y), drag(x,y,to_x,to_y), type(text), key(keys, xdotool syntax like ctrl+l or Return), scroll(x,y,direction up|down|left|right, amount). Take a screenshot before the first action; every other action returns one, so check it before the next.",
                schema(json!({
                    "action": { "type": "string", "enum": ["screenshot","click","double_click","right_click","mouse_move","drag","type","key","scroll"] },
                    "x": {"type":"integer"}, "y": {"type":"integer"}, "to_x": {"type":"integer"}, "to_y": {"type":"integer"},
                    "text": {"type":"string"}, "keys": {"type":"string"}, "direction": {"type":"string","enum":["up","down","left","right"]}, "amount": {"type":"integer"}
                }), &["action"])));
        }
        if self.agent.has("browser") || self.agent.has("desktop") {
            let (name, desc, s) = super::human::takeover_spec();
            v.push(spec(name, desc, s));
        }
        v.push(super::plan::spec());
        if self.agent.harness().compress_results() {
            v.push(super::squeeze::spec());
        }
        if self.makes_artifacts() {
            v.push(super::artifacts::spec());
        }
        v.push(ToolSpec {
            name: "list_computers".into(),
            description: "List the computers attached to you, their status and which is the default.".into(),
            input_schema: schema(json!({}), &[]),
        });
        if self.perms.vm_create {
            v.push(ToolSpec {
                name: "create_computer".into(),
                description: "Create a new computer (an isolated container) and attach it to yourself. Use when work needs a clean or separate machine. Sizes: small (1 vCPU, 2 GB), medium (2 vCPU, 4 GB), large (4 vCPU, 8 GB). desktop=true adds a graphical desktop and Firefox. os=kali gives Kali Linux with its security tools (nmap, Metasploit, sqlmap, ...) instead of Debian 12; use it only for authorized security testing.".into(),
                input_schema: schema(json!({ "name": {"type":"string","description":"letters, digits, '-'"}, "size": {"type":"string","enum":["small","medium","large"]}, "desktop": {"type":"boolean"}, "os": {"type":"string","enum":["debian","kali"],"description":"default debian"} }), &["name"]),
            });
        }
        if self.perms.vm_destroy {
            v.push(ToolSpec {
                name: "destroy_computer".into(),
                description: "Permanently delete a computer that you created. You always keep at least one computer."
                    .into(),
                input_schema: schema(
                    json!({ COMPUTER_ARG: {"type":"string","description":"Computer name"} }),
                    &[COMPUTER_ARG],
                ),
            });
        }
        if self.agent.has("vault") {
            v.push(super::vault::spec(self.perms.vault_save));
            v.push(super::human::secret_spec());
        }
        if !self.buckets.is_empty() {
            v.push(super::storage::spec(&self.buckets));
        }
        if self.device_owner.is_some() {
            v.extend(super::device::specs());
        }
        if self.browser_owner.is_some() {
            v.push(super::user_browser::spec());
        }
        if self.widget_owner.is_some() {
            v.push(super::widgets::spec());
        }
        if self.agent.has("memory") {
            v.push(super::memory::long_term_spec());
            v.push(super::memory::spec());
            v.push(super::history::spec());
        }
        if let Some(m) = &self.mail {
            v.push(super::email::spec(m));
            if m.imap.is_some() {
                v.push(super::inbox::spec(m));
            }
        }
        if !self.delegates.is_empty() {
            let turns = self.agent.harness().delegation.and_then(|d| d.max_turns);
            v.push(super::delegate::spec(&self.delegates, turns.unwrap_or(super::harness::DEFAULT_DELEGATE_TURNS)));
        }
        if self.messages {
            v.push(super::message::spec(&self.kind, &self.peers));
        }
        // One `skill` tool for the skill library and the skills of installed plugins.
        let writes = super::skills::writes(&self.agent);
        if !self.skills.is_empty() || writes != super::harness::SkillWrites::Off || self.plugins.has_skills() {
            let mut s = super::skills::spec(writes, self.plugins.has_skills(), self.agent.scripts());
            if self.plugins.has_skills() {
                s.input_schema = with_vm(s.input_schema);
            }
            v.push(s);
        }
        if self.perms.mcp_add {
            v.push(super::mcp::manage_spec());
        }
        if self.perms.schedules {
            v.push(super::schedules::spec());
        }
        if !self.mcp.read().await.is_empty() {
            v.push(ToolSpec {
                name: "mcp".into(),
                description: format!(
                    "Use the MCP servers attached to you through a small command line. Their tools are not loaded up front: find the tool you need, read its schema with info, then call it.\n\n{}\n\nExamples: `list github`, `search issue`, `info github create_issue`, `call github create_issue {{\"title\": \"Bug\"}}`.",
                    super::mcp::USAGE
                ),
                input_schema: schema(
                    json!({
                        "command": { "type": "string", "description": "An mcp command line, e.g. `list` or `call <server> <tool> {...}`." },
                        "args": { "type": "object", "description": "Arguments for `call`, instead of inline JSON." }
                    }),
                    &["command"],
                ),
            });
        }
        v
    }

    /// The system prompt in the order the model reads it, each part labelled with
    /// what it is for the context breakdown (`context.rs`): `system`, `instructions`,
    /// `skills` or `memory`. Joined, the parts are the system prompt.
    pub async fn system_parts(&self) -> Vec<(&'static str, String)> {
        let mut parts = Vec::new();
        let vms = self.vms.read().await;
        let info = super::prompt::SessionInfo::load(&self.st, self.session).await;
        let mut s = super::prompt::identity(&self.agent.name, &self.agent.description, &info.org);
        let mut caps = super::prompt::Caps::of(&self.agent, !self.delegates.is_empty());
        caps.send_file = self.sends_files();
        caps.vault = self.agent.has("vault");
        caps.messages = self.messages;
        s.push_str(&super::prompt::guidance(caps));
        parts.push(("system", std::mem::take(&mut s)));
        parts.push(("instructions", super::prompt::instructions(&self.agent.name, &self.agent.system_prompt)));
        let except = match (self.device_owner.is_some(), self.browser_owner.is_some()) {
            (true, true) => ", except the iPhone tools and user_browser described below",
            (true, false) => ", except the iPhone tools described below",
            (false, true) => ", except user_browser described below",
            (false, false) => "",
        };
        s.push_str(&format!(
            "\n\n# Environment\nYour tools run on Linux computers, not on the user's own device{except}. Attached computers:\n"
        ));
        for a in vms.iter() {
            s.push_str(&format!(
                "- {}{} · {} vCPU · {} MB · {}\n",
                a.vm.name,
                if a.is_default { " (default)" } else { "" },
                a.vm.cpus,
                a.vm.memory_mb,
                if a.vm.is_host() {
                    format!(
                        "the whole host {}: a real server, not a container, so what you change stays changed for everything on it",
                        a.vm.node_name.as_deref().unwrap_or("node")
                    )
                } else {
                    format!("isolated container, {}", a.vm.image.as_deref().unwrap_or("default image"))
                }
            ));
        }
        s.push_str(&format!(
            "Pass `{COMPUTER_ARG}` with a computer name to run a tool on a specific computer; without it the default computer is used.\n"
        ));
        if self.perms.vm_create {
            s.push_str(
                "You may create additional computers with create_computer when the task benefits from a separate machine.\n",
            );
        }
        if !self.buckets.is_empty() {
            s.push_str(&super::storage::prompt(&self.buckets));
        }
        if let Some((_, who)) = &self.device_owner {
            s.push_str(&super::device::prompt(who));
        }
        if let Some((_, who)) = &self.browser_owner {
            s.push_str(&super::user_browser::prompt(who));
        }
        if let Some(m) = &self.mail {
            s.push_str(&super::email::prompt(m));
            if m.imap.is_some() {
                s.push_str(&super::inbox::prompt(m));
            }
        }
        {
            let mcp = self.mcp.read().await;
            if !mcp.is_empty() {
                s.push_str(&format!("MCP servers, used through the `mcp` tool: {}.\n", mcp.server_names().join(", ")));
            }
        }
        if self.perms.mcp_add {
            s.push_str(
                "You may attach MCP servers to yourself with mcp_servers when a task needs a service one provides.\n",
            );
        }
        if self.widget_owner.is_some() {
            s.push_str(super::widgets::prompt());
        }
        if self.perms.schedules {
            s.push_str("You may make cron schedules that run you, with the schedules tool, when someone asks for recurring work.\n");
        }
        if self.agent.has("vault") {
            s.push_str(&self.vault.read().await.prompt());
            if self.perms.vault_save {
                s.push_str("You may save new logins in the vault (credentials generate, or a passkey when a site offers one) when you sign up for a site.\n");
            }
        }
        s.push_str(&format!(
            "Files persist on each computer between tool calls. Today is {}.",
            chrono::Utc::now().format("%Y-%m-%d")
        ));
        parts.push(("system", std::mem::take(&mut s)));
        let mut listed = self.skills.clone();
        listed.extend(self.plugins.listing());
        parts.push(("skills", super::skills::prompt(&listed, super::skills::writes(&self.agent))));
        parts.push(("system", super::prompt::session(&info)));
        if self.agent.has("memory") {
            parts.push(("memory", super::memory::session_prompt(&self.st, &self.agent, self.session).await));
        }
        parts.retain(|(_, s)| !s.is_empty());
        parts
    }

    async fn pick_vm(&self, input: &Value) -> Result<vmops::Vm, String> {
        let vms = self.vms.read().await;
        if let Some(want) = computer_arg(input) {
            return vms
                .iter()
                .find(|a| a.vm.name == want || a.vm.id.to_string() == want)
                .map(|a| a.vm.clone())
                .ok_or_else(|| {
                    format!(
                        "computer {want:?} is not attached to you. Attached: {}",
                        vms.iter().map(|a| a.vm.name.as_str()).collect::<Vec<_>>().join(", ")
                    )
                });
        }
        vms.iter()
            .find(|a| a.is_default)
            .or(vms.first())
            .map(|a| a.vm.clone())
            .ok_or_else(|| "no computer attached".into())
    }

    fn takes_over(&self) -> bool {
        self.agent.has("browser") || self.agent.has("desktop")
    }

    /// The request this call makes of a person, if it is one (`request_secret`,
    /// `request_takeover`), or why it cannot be made.
    pub async fn human_request(&self, name: &str, input: &Value) -> Option<Result<super::approvals::Kind, String>> {
        use super::{approvals::Kind, human};
        match name {
            human::SECRET if self.agent.has("vault") => Some(human::check_secret(input).map(|_| Kind::Secret)),
            human::TAKEOVER if self.takes_over() => Some(match self.pick_vm(input).await {
                Ok(vm) => human::check_takeover(&self.st, &vm, input).await.map(|_| Kind::Takeover(vm.id)),
                Err(e) => Err(e),
            }),
            _ => None,
        }
    }

    /// Whether a `skill` call loads a plugin's skill: a `plugin:skill` name, or a bare
    /// name that only a plugin has.
    fn plugins_skill(&self, input: &Value) -> bool {
        let name = input.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let view = input.get("action").and_then(Value::as_str).is_none_or(|a| a == "view");
        view && (name.contains(':') || !self.skills.iter().any(|(n, _)| n == name)) && self.plugins.knows(name)
    }

    /// What the policy says about running a script. It can do what a bash command can, so
    /// its code is checked as one too. Which calls it makes shows only as it runs: when a
    /// tool it lists may need a person, the person decides on the whole script first. A
    /// script that cannot run is refused here, before anyone is asked about it.
    async fn script_verdict(&self, input: &Value) -> Verdict {
        let source = async {
            let s = super::script::parse(input)?;
            let can: Vec<String> =
                self.specs().await.into_iter().map(|t| t.name).filter(|t| super::script::callable(t)).collect();
            if let Some(t) = s.tools.iter().find(|t| !can.contains(t)) {
                return Err(format!("a script cannot call {t:?}. It can call: {}", can.join(", ")));
            }
            let mut source = s.code;
            for (_, code) in super::skills::toolkits(&self.st, &self.agent, &s.skills).await? {
                source.push_str(&format!("\n{code}"));
            }
            Ok((source, s.tools))
        };
        let (source, tools) = match source.await {
            Ok(s) => s,
            Err(why) => return Verdict::Deny(why),
        };
        if self.pick_vm(input).await.is_ok_and(|vm| vm.is_host()) {
            if let Some(why) = policy::hardline(&source) {
                return Verdict::Deny(format!("refused on a whole-node computer: this script means {why}"));
            }
        }
        let h = self.agent.harness();
        let fallback = h.policy_default.unwrap_or_default();
        let mut asks = Vec::new();
        for (tool, call) in [(super::script::TOOL, json!({ "code": &source })), ("bash", json!({ "command": &source }))]
        {
            match policy::check(&h.policy, fallback, tool, &call) {
                Verdict::Allow => {}
                Verdict::Ask(rule) => asks.push(rule),
                deny => return deny,
            }
        }
        for t in &tools {
            if let Some(rule) = policy::may_ask(&h.policy, fallback, t) {
                asks.push(format!("may call {t}: {rule}"));
            }
        }
        asks.dedup();
        if asks.is_empty() {
            Verdict::Allow
        } else {
            Verdict::Ask(asks.join("; "))
        }
    }

    /// What the tool policy says about a call. On a whole-node computer a few commands
    /// that would destroy the host are refused whatever the rules say.
    pub async fn verdict(&self, name: &str, input: &Value) -> Verdict {
        let tool = computer_tool(name).unwrap_or(name);
        if tool == super::script::TOOL && self.agent.scripts() && input.get(INVALID_JSON_KEY).is_none() {
            return self.script_verdict(input).await;
        }
        // Planning and artifacts touch nothing outside the session, so no rule holds them up.
        if tool == super::plan::TOOL || tool == super::artifacts::TOOL && self.makes_artifacts() {
            return Verdict::Allow;
        }
        // Nor does reading the rest of a result the agent was already given.
        if tool == super::squeeze::TOOL {
            return Verdict::Allow;
        }
        // Writing to whoever the agent talks with is a reply sent early, and the list of
        // its sessions shows nothing new: no rule holds them up either.
        if tool == super::message::TOOL
            && (input.get("action").and_then(Value::as_str) == Some("list")
                || input.get("to").and_then(Value::as_str).is_none_or(|t| t.trim().is_empty()))
        {
            return Verdict::Allow;
        }
        if tool == "bash" {
            if let (Ok(vm), Some(cmd)) = (self.pick_vm(input).await, input.get("command").and_then(Value::as_str)) {
                if let Some(why) = vm.is_host().then(|| policy::hardline(cmd)).flatten() {
                    return Verdict::Deny(format!("refused on a whole-node computer: this command means {why}"));
                }
            }
        }
        let h = self.agent.harness();
        policy::check(&h.policy, h.policy_default.unwrap_or_default(), tool, input)
    }

    /// Execute one tool call and return its `tool_result` block. Never fails: errors
    /// become `is_error` results the model can react to. With `refuse`, the call does
    /// not run and the reason is its result.
    pub async fn execute(&self, id: String, name: String, input: Value, refuse: Option<String>) -> ContentBlock {
        self.execute_in(None, id, name, input, refuse).await
    }

    /// `execute`, for a call the script of call `parent` made when there is one.
    async fn execute_in(
        &self,
        parent: Option<&str>,
        id: String,
        name: String,
        input: Value,
        refuse: Option<String>,
    ) -> ContentBlock {
        let started = Instant::now();
        let st = &self.st;
        // Plugins' before-tool hooks may refuse the call or change its input; a changed
        // call goes through the policy again.
        let (mut input, mut refuse, mut hook_notes) = (input, refuse, Vec::new());
        let hook_vm = if self.plugins.has_hooks(plugin_hooks::PRE) || self.plugins.has_hooks(plugin_hooks::POST) {
            self.pick_vm(&input).await.ok()
        } else {
            None
        };
        let pre = hook_vm
            .as_ref()
            .filter(|_| self.plugins.has_hooks(plugin_hooks::PRE) && input.get(INVALID_JSON_KEY).is_none());
        if let (None, Some(vm)) = (&refuse, pre) {
            let call = self.hook_call(&id, &name, &input);
            match plugin_hooks::pre_tool(st, &self.plugins, vm, &call).await {
                plugin_hooks::Pre::Deny(why) => refuse = Some(why),
                plugin_hooks::Pre::Run { input: changed, notes } => {
                    hook_notes = notes;
                    if let Some(new) = changed.filter(|n| *n != input) {
                        match self.verdict(&name, &new).await {
                            Verdict::Allow => input = new,
                            Verdict::Deny(why) => refuse = Some(format!("a plugin hook changed this call, and then: {why}")),
                            Verdict::Ask(rule) => {
                                refuse = Some(format!(
                                    "a plugin hook changed this call into one that needs a person's approval ({rule}), so it was not run"
                                ))
                            }
                        }
                    }
                }
            }
        }
        let plugin_skill = name == "skill" && self.plugins_skill(&input);
        let vm_for_log = if [
            "mcp",
            "memory",
            "long_term_memory",
            "session_history",
            "send_email",
            "read_email",
            "skill",
            "delegate_task",
            super::message::TOOL,
            super::plan::TOOL,
            super::squeeze::TOOL,
            super::artifacts::TOOL,
            super::human::SECRET,
            super::widgets::TOOL,
            super::user_browser::TOOL,
        ]
        .contains(&name.as_str())
            && !plugin_skill
            || computer_tool(&name).is_some()
            || (name == "s3" && !super::storage::uses_computer(&input))
            || super::device::service(&name).is_some()
        {
            None
        } else {
            self.pick_vm(&input).await.ok()
        };
        st.runtime.emit(
            self.session,
            match parent {
                // Its own event: clients show these under the script, not as steps of the chat.
                Some(p) => json!({ "type": "script_call", "parent": p, "id": id, "name": name, "about": policy::about(&name, &input) }),
                None => json!({ "type": "tool_call", "id": id, "name": name, "input": input, "vm": vm_for_log.as_ref().map(|v| v.name.clone()) }),
            },
        );
        let _ = sqlx::query("INSERT INTO tool_calls (id, session_id, vm_id, name, input, parent_id) VALUES ($1,$2,$3,$4,$5,$6) ON CONFLICT DO NOTHING")
            .bind(&id)
            .bind(self.session)
            .bind(vm_for_log.as_ref().map(|v| v.id))
            .bind(&name)
            .bind(super::pg_json(&input).unwrap_or_default())
            .bind(parent)
            .execute(&st.db)
            .await;

        // Blocking hooks may still refuse a call the policy allowed.
        let refuse = match refuse {
            Some(why) => Some(why),
            None => super::hooks::before_tool(st, &self.agent, self.session, (&id, &name, &input)).await,
        };
        let ran = refuse.is_none() && input.get(INVALID_JSON_KEY).is_none();
        let (parts, is_error) = if let Some(why) = refuse {
            (vec![ToolResultPart::Text { text: why }], true)
        } else if input.get(INVALID_JSON_KEY).is_some() {
            (vec![ToolResultPart::Text { text: "The tool input was not valid JSON (it may have been cut off). Call the tool again with complete arguments.".into() }], true)
        } else if name == "speak" && self.speaks {
            match self.speak(&input).await {
                Ok(parts) => (parts, false),
                Err(e) => (vec![ToolResultPart::Text { text: e }], true),
            }
        } else if name == "send_file" && self.sends_files() {
            match self.send_file(&input).await {
                Ok(parts) => (parts, false),
                Err(e) => (vec![ToolResultPart::Text { text: e }], true),
            }
        } else {
            match self.dispatch(&id, &name, &input).await {
                Ok(o) => (out_to_parts(&o), o.is_error),
                Err(e) => (vec![ToolResultPart::Text { text: e }], true),
            }
        };
        // Secrets the agent may use never reach the model, the chat, the log or a hook.
        let mut parts: Vec<ToolResultPart> = {
            let vault = self.vault.read().await;
            parts
                .into_iter()
                .map(|p| match p {
                    ToolResultPart::Text { text } => ToolResultPart::Text { text: vault.redact(&text) },
                    p => p,
                })
                .collect()
        };
        // Plugins' after-tool hooks may replace the text the model sees, or add to it.
        if let (true, Some(vm)) = (ran, hook_vm.as_ref().filter(|_| self.plugins.has_hooks(plugin_hooks::POST))) {
            let text = text_of(&parts);
            let call = self.hook_call(&id, &name, &input);
            let post = plugin_hooks::post_tool(st, &self.plugins, vm, &call, &text, is_error).await;
            if let Some(new) = post.output {
                let new = self.vault.read().await.redact(&new);
                parts.retain(|p| !matches!(p, ToolResultPart::Text { .. }));
                parts.insert(0, ToolResultPart::Text { text: new });
            }
            hook_notes.extend(post.notes);
        }
        if !hook_notes.is_empty() {
            let notes = self.vault.read().await.redact(&hook_notes.join("\n"));
            parts.push(ToolResultPart::Text { text: notes });
        }
        let ms = started.elapsed().as_millis() as i32;
        let text = text_of(&parts);
        let images: Vec<Value> = parts
            .iter()
            .filter_map(|p| match p {
                ToolResultPart::Image { media_type, data } => Some(json!({ "media_type": media_type, "data": data })),
                _ => None,
            })
            .collect();
        let files: Vec<Value> = parts
            .iter()
            .filter_map(|p| match p {
                ToolResultPart::File { .. } => serde_json::to_value(p).ok(),
                _ => None,
            })
            .collect();
        let _ = sqlx::query(
            "UPDATE tool_calls SET output = $3, is_error = $4, duration_ms = $5 WHERE session_id = $1 AND id = $2",
        )
        .bind(self.session)
        .bind(&id)
        .bind(super::pg_text(&text).chars().take(20_000).collect::<String>())
        .bind(is_error)
        .bind(ms)
        .execute(&st.db)
        .await;
        super::hooks::after_tool(st, &self.agent, self.session, (&id, &name, &input), &text, is_error, ms);
        st.runtime.emit(
            self.session,
            match parent {
                Some(p) => json!({ "type": "script_result", "parent": p, "id": id, "is_error": is_error, "duration_ms": ms }),
                None => json!({ "type": "tool_result", "id": id, "text": text, "images": images, "files": files, "is_error": is_error, "duration_ms": ms }),
            },
        );
        ContentBlock::ToolResult { tool_use_id: id, content: parts, is_error }
    }

    /// `script`: run the model's Python on the computer, with its tool calls served here.
    async fn run_script(&self, id: &str, input: &Value) -> Result<VmOutput, String> {
        let s = super::script::parse(input)?;
        let kits = super::skills::toolkits(&self.st, &self.agent, &s.skills).await?;
        let vm = self.pick_vm(input).await?;
        // Approved exactly as it is: then its calls that need a person have one's approval.
        let approved: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM approvals WHERE session_id = $1 AND tool_call_id = $2 AND tool = $3
                            AND input = $4 AND status = 'approved')",
        )
        .bind(self.session)
        .bind(id)
        .bind(super::script::TOOL)
        .bind(super::pg_json(input).map_err(|e| e.to_string())?)
        .fetch_one(&self.st.db)
        .await
        .map_err(|e| e.to_string())?;
        // Its calls run on the script's computer unless they name another.
        let placed: Vec<String> = self
            .specs()
            .await
            .into_iter()
            .filter(|t| {
                t.input_schema["properties"].get(COMPUTER_ARG).is_some()
                    && !t.input_schema["required"].as_array().is_some_and(|r| r.iter().any(|k| k == COMPUTER_ARG))
            })
            .map(|t| t.name)
            .collect();
        if !s.skills.is_empty() {
            super::skills::used(&self.st, self.agent.org_id, &s.skills).await;
        }
        let (tools, vm_name) = (&s.tools, &vm.name);
        super::script::run(&self.st, &vm, &s, &kits, |n, tool, mut args| {
            if !tools.contains(&tool) {
                let why =
                    format!("{tool} is not in this script's `tools`; list every tool it calls, its toolkits' too");
                return Box::pin(std::future::ready(super::script::Reply::error(why)));
            }
            if placed.contains(&tool) && computer_arg(&args).is_none() {
                args[COMPUTER_ARG] = json!(vm_name);
            }
            self.script_call(id, n, tool, args, approved)
        })
        .await
    }

    /// The `n`th tool call of the script of call `parent`. Not an `async fn`: a named type
    /// lets a call contain the calls of its script.
    fn script_call<'a>(
        &'a self,
        parent: &'a str,
        n: usize,
        tool: String,
        input: Value,
        approved: bool,
    ) -> futures::future::BoxFuture<'a, super::script::Reply> {
        Box::pin(async move {
            let refuse = match self.verdict(&tool, &input).await {
                Verdict::Allow => None,
                Verdict::Ask(_) if approved => None,
                Verdict::Ask(rule) => Some(format!(
                    "this call needs a person's approval ({rule}); call {tool} directly, not from a script"
                )),
                Verdict::Deny(why) => Some(why),
            };
            let block = self.execute_in(Some(parent), format!("{parent}.{n}"), tool, input, refuse).await;
            let ContentBlock::ToolResult { content, is_error, .. } = block else {
                return super::script::Reply::error("the call returned nothing");
            };
            let images = content
                .iter()
                .filter_map(|p| match p {
                    ToolResultPart::Image { media_type, data } => {
                        Some(json!({ "media_type": media_type, "data": data }))
                    }
                    _ => None,
                })
                .collect();
            super::script::Reply { text: text_of(&content), is_error, images }
        })
    }

    fn hook_call<'a>(&'a self, id: &'a str, name: &'a str, input: &'a Value) -> plugin_hooks::Call<'a> {
        plugin_hooks::Call { session: self.session, agent: (self.agent.id, &self.agent.name), id, tool: name, input }
    }

    async fn dispatch(&self, id: &str, name: &str, input: &Value) -> Result<VmOutput, String> {
        let mut args = input.clone();
        let computer = computer_arg(input).map(str::to_string);
        if let Some(o) = args.as_object_mut() {
            o.remove(COMPUTER_ARG);
            o.remove(OLD_COMPUTER_ARG);
        }
        let vm_req = |op: &str, args: &Value| -> Result<VmRequest, String> {
            let mut v = args.clone();
            v["op"] = json!(op);
            serde_json::from_value(v).map_err(|e| format!("invalid arguments: {e}"))
        };
        let (req, timeout) = match name {
            "bash" if self.agent.has("shell") => {
                let t = args["timeout_ms"].as_u64().unwrap_or(120_000).min(600_000);
                let names: Vec<String> = args
                    .as_object_mut()
                    .and_then(|o| o.remove("secrets"))
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let mut req = vm_req("exec", &args)?;
                if !names.is_empty() {
                    if !self.agent.has("vault") {
                        return Err("secrets come from the vault, which you cannot use".into());
                    }
                    let env = self.vault.read().await.env(&names)?;
                    if let VmRequest::Exec { env: e, .. } = &mut req {
                        for (k, v, _) in &env {
                            e.insert(k.clone(), v.clone());
                        }
                    }
                    let used: Vec<&str> = env.iter().map(|(_, _, n)| n.as_str()).collect();
                    audit::record(
                        &self.st.db,
                        Some(self.agent.org_id),
                        audit::By::Agent { id: self.agent.id, name: &self.agent.name },
                        "vault.use",
                        &format!("{} · bash", used.join(", ")),
                    )
                    .await;
                }
                (req, Duration::from_millis(t + 30_000))
            }
            super::script::TOOL if self.agent.scripts() => return self.run_script(id, input).await,
            "read_file" | "write_file" | "edit_file" | "glob" | "grep" if self.agent.has("files") => {
                (vm_req(name, &args)?, Duration::from_secs(120))
            }
            "browser" if self.agent.has("browser") => {
                let req = vm_req("browser", &args)?;
                if matches!(&req, VmRequest::Browser { action } if !action.for_model()) {
                    return Err(format!("unknown browser action {:?}", args["action"]));
                }
                let vm = self.pick_vm(input).await?;
                if args["frame"].as_str().is_some_and(|f| !f.trim().is_empty()) {
                    let feature = gx_proto::node::FEATURE_FRAMES_DESKTOP_FILL;
                    super::vault::require_feature(&self.st, &vm, feature, "support for frames").await?;
                }
                let mut out = vmops::call(&self.st, &vm, req, Duration::from_secs(150)).await?;
                if let Some(note) =
                    out.data.as_ref().and_then(|d| super::vault::passkey_note(d, self.agent.has("vault")))
                {
                    out.text.push_str(&format!("\n{note}"));
                }
                return Ok(out);
            }
            "computer" if self.agent.has("desktop") => {
                (VmRequest::Desktop { action: desktop_action(&args)? }, Duration::from_secs(60))
            }
            _ if computer_tool(name) == Some("list_computers") => return Ok(self.list_vms().await),
            _ if computer_tool(name) == Some("create_computer") && self.perms.vm_create => {
                return self.create_vm(&args).await
            }
            _ if computer_tool(name) == Some("destroy_computer") && self.perms.vm_destroy => {
                return self.destroy_vm(computer.as_deref()).await
            }
            "memory" if self.agent.has("memory") => {
                return super::memory::run(&self.st, &self.agent, self.session, &args).await;
            }
            "long_term_memory" if self.agent.has("memory") => {
                return super::memory::long_term_run(&self.st, &self.agent, &args).await;
            }
            "session_history" if self.agent.has("memory") => {
                return super::history::run(&self.st, &self.agent, self.session, &args).await;
            }
            "skill" if self.plugins_skill(input) => {
                let vm = self.pick_vm(input).await?;
                return self.plugins.run(&self.st, &vm, &args).await;
            }
            "send_email" if self.mail.is_some() => {
                let m = self.mail.as_ref().expect("checked");
                return super::email::run(&self.st, &self.agent, m, &args).await;
            }
            "read_email" if self.mail.as_ref().is_some_and(|m| m.imap.is_some()) => {
                let m = self.mail.as_ref().expect("checked");
                let vm = match args["save_attachments"].as_bool() {
                    Some(true) => Some(self.pick_vm(input).await?),
                    _ => None,
                };
                return super::inbox::run(&self.st, &self.agent, m, vm, &args).await;
            }
            "skill" => return super::skills::run(&self.st, &self.agent, &args).await,
            super::plan::TOOL => return super::plan::run(&self.st, self.session, &args).await,
            super::squeeze::TOOL => return super::squeeze::run(&self.st, self.session, &args).await,
            super::artifacts::TOOL if self.makes_artifacts() => {
                let who = (self.agent.org_id, self.agent.id, self.agent.name.as_str());
                return super::artifacts::run(&self.st, who, self.session, id, &args).await;
            }
            "delegate_task" if !self.delegates.is_empty() => {
                return super::delegate::run(&self.st, &self.agent, self.session, id, &args).await
            }
            super::message::TOOL if self.messages => {
                let here = super::message::Here {
                    st: &self.st,
                    agent: &self.agent,
                    session: self.session,
                    kind: &self.kind,
                    peers: &self.peers,
                };
                return super::message::run(here, id, &args).await;
            }
            "mcp" if self.agent.has("mcp") || self.perms.mcp_add || self.plugins.has_mcp() => {
                // stdio servers always run on the default computer.
                let vm = self.pick_vm(&json!({})).await?;
                return self.mcp.read().await.run(&self.st, &vm, &args).await;
            }
            "mcp_servers" if self.perms.mcp_add => {
                let (out, changed) = {
                    let current = self.mcp.read().await;
                    super::mcp::manage(&self.st, &self.agent, &current, &args).await?
                };
                if changed {
                    let fresh = McpSet::load(&self.st, &self.agent, self.plugins.clone()).await;
                    *self.mcp.write().await = fresh;
                }
                return Ok(out);
            }
            "schedules" if self.perms.schedules => {
                return super::schedules::run(&self.st, &self.agent, self.session, &args).await;
            }
            super::widgets::TOOL if self.widget_owner.is_some() => {
                let (user, who) = self.widget_owner.as_ref().expect("checked");
                let vm = match super::widgets::refresh_computer(&args) {
                    Some(name) => Some(self.pick_vm(&json!({ COMPUTER_ARG: name })).await?),
                    None => None,
                };
                let ctx = super::widgets::Ctx {
                    st: &self.st,
                    agent: &self.agent,
                    session: self.session,
                    owner: (*user, who),
                    vm,
                };
                return super::widgets::run(ctx, &args).await;
            }
            crate::transfer::TOOL if self.agent.has("files") => return self.transfer(input).await,
            "s3" if !self.buckets.is_empty() => {
                let vm = if super::storage::uses_computer(&args) { Some(self.pick_vm(input).await?) } else { None };
                return super::storage::run(&self.st, &self.agent, self.session, &self.buckets, vm, &args).await;
            }
            _ if super::device::service(name).is_some() && self.agent.has("device") => {
                return super::device::run(&self.st, &self.agent, self.device_owner.as_ref(), name, &args).await;
            }
            super::user_browser::TOOL if self.agent.has("user_browser") => {
                return super::user_browser::run(&self.st, &self.agent, self.session, self.browser_owner.as_ref(), &args)
                    .await;
            }
            super::human::SECRET if self.agent.has("vault") => {
                return super::human::answer(&self.st, self.session, id, None).await;
            }
            super::human::TAKEOVER if self.takes_over() => {
                let vm = self.pick_vm(input).await.ok();
                return super::human::answer(&self.st, self.session, id, vm).await;
            }
            "credentials" if self.agent.has("vault") => {
                let vm = if super::vault::needs_computer(&args) { Some(self.pick_vm(input).await?) } else { None };
                let ctx = super::vault::Ctx {
                    st: &self.st,
                    agent: &self.agent,
                    vault: &self.vault,
                    vm,
                    save: self.perms.vault_save,
                };
                return super::vault::run(ctx, &args).await;
            }
            _ => return Err(format!("unknown or disabled tool: {name}")),
        };
        let vm = self.pick_vm(input).await?;
        vmops::call(&self.st, &vm, req, timeout).await
    }

    /// Whether the agent gets `transfer_file`: it uses files and has more than one
    /// computer, or may create another.
    async fn transfers(&self) -> bool {
        self.agent.has("files") && (self.vms.read().await.len() > 1 || self.perms.vm_create)
    }

    /// `transfer_file`: copies a file or folder between two of the agent's computers.
    async fn transfer(&self, input: &Value) -> Result<VmOutput, String> {
        let from = self.pick_vm(input).await?;
        let to_name = input.get("to_computer").and_then(Value::as_str).map(str::trim).unwrap_or("");
        if to_name.is_empty() {
            return Err("to_computer is required: the computer to copy to".into());
        }
        let to = self.pick_vm(&json!({ COMPUTER_ARG: to_name })).await?;
        let path = input.get("path").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let to_path = input.get("to_path").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let job =
            crate::transfer::Job::new(&self.st, &from, path, &to, to_path, crate::transfer::Who::Agent(self.agent.id))
                .await?;
        let done = job.run(&self.st, &from, &to).await?;
        audit::record(
            &self.st.db,
            Some(self.agent.org_id),
            audit::By::Agent { id: self.agent.id, name: &self.agent.name },
            "vm.transfer",
            &format!("{}:{} → {}:{}", from.name, done.from, to.name, done.to),
        )
        .await;
        Ok(VmOutput::text(format!(
            "Copied {}{} from {} to {} at {} ({}).",
            done.from,
            if done.is_dir { " (a folder)" } else { "" },
            from.name,
            to.name,
            done.to,
            gx_llm::human_size(done.size)
        )))
    }

    /// Whether the agent gets `send_file`: it works on a computer, and someone reads
    /// its session as a chat.
    /// Artifacts go beside a conversation someone reads: not a subagent's, a chat
    /// room's or one between agents.
    fn makes_artifacts(&self) -> bool {
        self.agent.has("artifacts") && self.chat
    }

    fn sends_files(&self) -> bool {
        (self.agent.has("files") || self.agent.has("shell")) && self.chat
    }

    /// `speak`: the text in the organization's voice, sent like a file.
    async fn speak(&self, input: &Value) -> Result<Vec<ToolResultPart>, String> {
        let text = input["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("text is required")?;
        let audio = crate::api::speech::speak_for_agent(&self.st, self.agent.org_id, text).await?;
        let ext = match audio.media_type.as_str() {
            "audio/mpeg" => "mp3",
            "audio/ogg" => "ogg",
            _ => "wav",
        };
        let sent = crate::api::attachments::from_bytes(
            &self.st,
            self.agent.org_id,
            self.session,
            &format!("voice.{ext}"),
            &audio.media_type,
            &audio.bytes,
        )
        .await?;
        Ok(vec![
            ToolResultPart::Text { text: "Sent the voice message. They can play it in the chat.".into() },
            ToolResultPart::File {
                id: sent.id.to_string(),
                name: sent.name,
                media_type: sent.media_type,
                size: sent.size,
            },
        ])
    }

    /// `send_file`: reads the file off the computer and keeps it with the session. The
    /// result's text tells the model it was sent; its `file` part shows it in the chat.
    async fn send_file(&self, input: &Value) -> Result<Vec<ToolResultPart>, String> {
        let path = input["path"].as_str().filter(|p| !p.trim().is_empty()).ok_or("path is required")?;
        let vm = self.pick_vm(input).await?;
        let sent = crate::api::attachments::from_computer(
            &self.st,
            &vm,
            self.agent.org_id,
            self.session,
            path,
            input["name"].as_str(),
        )
        .await?;
        Ok(vec![
            ToolResultPart::Text {
                text: format!(
                    "Sent {} ({}, {}) to the user. They can download it from the chat.",
                    sent.name,
                    sent.media_type,
                    gx_llm::human_size(sent.size)
                ),
            },
            ToolResultPart::File {
                id: sent.id.to_string(),
                name: sent.name,
                media_type: sent.media_type,
                size: sent.size,
            },
        ])
    }

    async fn list_vms(&self) -> VmOutput {
        let vms = self.vms.read().await;
        let mut text = String::new();
        for a in vms.iter() {
            let fresh = vmops::get(&self.st, a.vm.id).await.map(|v| v.status).unwrap_or_else(|_| "deleted".into());
            text.push_str(&format!(
                "{}{}: {} · {} vCPU · {} MB{}{}\n",
                a.vm.name,
                if a.is_default { " (default)" } else { "" },
                fresh,
                a.vm.cpus,
                a.vm.memory_mb,
                if a.vm.is_host() { " · whole host" } else { "" },
                if a.vm.created_by_agent == Some(self.agent.id) { " · created by you" } else { "" }
            ));
        }
        VmOutput::text(text)
    }

    async fn create_vm(&self, args: &Value) -> Result<VmOutput, String> {
        let name = args["name"].as_str().ok_or("name is required")?.to_string();
        let (cpus, mem) = match args["size"].as_str().unwrap_or("small") {
            "medium" => (2.0, 4096),
            "large" => (4.0, 8192),
            _ => (1.0, 2048),
        };
        let cfg = &self.st.cfg;
        let image = match (args["os"].as_str() == Some("kali"), args["desktop"].as_bool().unwrap_or(false)) {
            (true, true) => Some(cfg.kali_desktop_image.clone()),
            (true, false) => Some(cfg.kali_image.clone()),
            (false, true) => Some(cfg.desktop_image.clone()),
            (false, false) => None,
        };
        let vm = vmops::create(
            &self.st,
            vmops::NewVm {
                org_id: self.agent.org_id,
                team_id: self.agent.team_id,
                name: name.clone(),
                host: false,
                image,
                cpus,
                memory_mb: mem,
                node_id: None,
                created_by_user: None,
                created_by_agent: Some(self.agent.id),
            },
        )
        .await
        .map_err(|e| format!("cannot create the computer: {e}"))?;
        audit::record(
            &self.st.db,
            Some(self.agent.org_id),
            audit::By::Agent { id: self.agent.id, name: &self.agent.name },
            "vm.create",
            &format!("{} · {} vCPU", vm.name, vm.cpus),
        )
        .await;
        vmops::provision(&self.st, &vm).await.map_err(|e| format!("computer {name} failed to start: {e}"))?;
        sqlx::query("INSERT INTO agent_vms (agent_id, vm_id, is_default) VALUES ($1,$2,false) ON CONFLICT DO NOTHING")
            .bind(self.agent.id)
            .bind(vm.id)
            .execute(&self.st.db)
            .await
            .map_err(|e| e.to_string())?;
        let vm = vmops::get(&self.st, vm.id).await.map_err(|e| e.to_string())?;
        let node = vm.node_name.clone().unwrap_or_default();
        self.vms.write().await.push(Attached { vm, is_default: false });
        Ok(VmOutput::text(format!(
            "Created computer {name} on node {node} and attached it to you. Pass {COMPUTER_ARG}={name:?} to run tools on it."
        )))
    }

    async fn destroy_vm(&self, want: Option<&str>) -> Result<VmOutput, String> {
        let want = want.ok_or(format!("{COMPUTER_ARG} is required"))?;
        let mut vms = self.vms.write().await;
        let idx = vms
            .iter()
            .position(|a| a.vm.name == want || a.vm.id.to_string() == want)
            .ok_or_else(|| format!("computer {want:?} is not attached to you"))?;
        if vms[idx].vm.created_by_agent != Some(self.agent.id) {
            return Err("you can only destroy computers you created".into());
        }
        if vms.len() <= 1 {
            return Err("you must keep at least one computer".into());
        }
        let vm = vms[idx].vm.clone();
        vmops::destroy(&self.st, &vm).await.map_err(|e| e.to_string())?;
        let was_default = vms[idx].is_default;
        vms.remove(idx);
        if was_default {
            vms[0].is_default = true;
            let _ = sqlx::query("UPDATE agent_vms SET is_default = true WHERE agent_id = $1 AND vm_id = $2")
                .bind(self.agent.id)
                .bind(vms[0].vm.id)
                .execute(&self.st.db)
                .await;
        }
        audit::record(
            &self.st.db,
            Some(self.agent.org_id),
            audit::By::Agent { id: self.agent.id, name: &self.agent.name },
            "vm.delete",
            &vm.name,
        )
        .await;
        Ok(VmOutput::text(format!("Destroyed computer {}", vm.name)))
    }
}

/// The argument that picks a computer, and the one sessions before the rename used.
const COMPUTER_ARG: &str = "computer";
const OLD_COMPUTER_ARG: &str = "vm_id";

fn computer_arg(input: &Value) -> Option<&str> {
    [COMPUTER_ARG, OLD_COMPUTER_ARG]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

/// The computer-management tool `name` stands for, accepting the names from before the
/// rename (`list_vms`, …) that older sessions may still call.
fn computer_tool(name: &str) -> Option<&'static str> {
    match name {
        "list_computers" | "list_vms" => Some("list_computers"),
        "create_computer" | "create_vm" => Some("create_computer"),
        "destroy_computer" | "destroy_vm" => Some("destroy_computer"),
        _ => None,
    }
}

fn desktop_action(a: &Value) -> Result<DesktopAction, String> {
    let int = |k: &str| a[k].as_i64().map(|v| v as i32).ok_or_else(|| format!("{k} is required"));
    Ok(match a["action"].as_str().unwrap_or("") {
        "screenshot" => DesktopAction::Screenshot,
        "click" => DesktopAction::Click { x: int("x")?, y: int("y")?, button: None, double: false },
        "double_click" => DesktopAction::Click { x: int("x")?, y: int("y")?, button: None, double: true },
        "right_click" => {
            DesktopAction::Click { x: int("x")?, y: int("y")?, button: Some("right".into()), double: false }
        }
        "mouse_move" => DesktopAction::MouseMove { x: int("x")?, y: int("y")? },
        "drag" => DesktopAction::Drag { from_x: int("x")?, from_y: int("y")?, to_x: int("to_x")?, to_y: int("to_y")? },
        "type" => DesktopAction::Type { text: a["text"].as_str().ok_or("text is required")?.into() },
        "key" => DesktopAction::Key { keys: a["keys"].as_str().ok_or("keys is required")?.into() },
        "scroll" => DesktopAction::Scroll {
            x: int("x")?,
            y: int("y")?,
            direction: a["direction"].as_str().unwrap_or("down").into(),
            amount: a["amount"].as_u64().map(|v| v as u32),
        },
        o => return Err(format!("unknown computer action {o:?}")),
    })
}
