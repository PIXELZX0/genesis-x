//! Plugins installed on an agent, during a run: their skills (loaded with the `skill`
//! tool and listed in the system prompt with the skill library's) and their files, unpacked on a VM when a skill or a
//! plugin's stdio MCP server needs them.
use crate::{
    plugins::{HookDef, Skill},
    state::AppState,
    vmops,
};
use base64::Engine;
use gx_proto::vm::{VmOutput, VmRequest};
use serde_json::{Map, Value};
use std::{collections::HashMap, time::Duration};
use tokio::sync::Mutex;
use uuid::Uuid;

pub struct Installed {
    pub id: Uuid,
    pub name: String,
    pub digest: String,
    pub skills: Vec<Skill>,
    pub mcp: Map<String, Value>,
    /// Command hooks on tool calls (`super::plugin_hooks`).
    pub hooks: Vec<HookDef>,
    /// Values for the `${VAR}` placeholders of the MCP configurations.
    pub env: HashMap<String, String>,
}

#[derive(Default)]
pub struct PluginSet {
    pub list: Vec<Installed>,
    /// Plugin folders already unpacked, by (VM, plugin).
    roots: Mutex<HashMap<(Uuid, Uuid), String>>,
}

/// Longest skill description shown in the system prompt.
const PROMPT_DESCRIPTION: usize = 300;

/// One lock per (VM, plugin), so two runs or channels never unpack the same plugin on
/// the same VM at once.
fn unpack_lock(vm: Uuid, plugin: Uuid) -> std::sync::Arc<Mutex<()>> {
    static LOCKS: std::sync::LazyLock<std::sync::Mutex<HashMap<(Uuid, Uuid), std::sync::Arc<Mutex<()>>>>> =
        std::sync::LazyLock::new(Default::default);
    let mut m = LOCKS.lock().expect("lock");
    m.retain(|_, l| std::sync::Arc::strong_count(l) > 1);
    m.entry((vm, plugin)).or_default().clone()
}

impl PluginSet {
    /// A set of the given plugins, e.g. the one a channel's bridge comes from.
    pub fn of(list: Vec<Installed>) -> Self {
        PluginSet { list, ..Default::default() }
    }
    /// Whether any of the plugins has MCP servers.
    pub fn has_mcp(&self) -> bool {
        self.list.iter().any(|p| !p.mcp.is_empty())
    }

    /// The agent's enabled plugins, its organization's included. Bundles stay in the database until a VM needs them.
    pub async fn load(st: &AppState, agent: Uuid) -> Self {
        let rows: Vec<(Uuid, String, String, Value, Value, Value, Option<Vec<u8>>)> = sqlx::query_as(&format!(
            "SELECT id, name, digest, skills, mcp_servers, hooks, env_enc FROM {} p WHERE enabled ORDER BY name",
            crate::plugins::AGENT_PLUGINS
        ))
        .bind(agent)
        .fetch_all(&st.db)
        .await
        .unwrap_or_default();
        let list = rows
            .into_iter()
            .map(|(id, name, digest, skills, mcp, hooks, env)| Installed {
                id,
                name,
                digest,
                skills: serde_json::from_value(skills).unwrap_or_default(),
                mcp: mcp.as_object().cloned().unwrap_or_default(),
                hooks: serde_json::from_value(hooks).unwrap_or_default(),
                env: env
                    .and_then(|e| st.crypto.open(&e).ok())
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default(),
            })
            .collect();
        PluginSet { list, ..Default::default() }
    }

    pub fn has_skills(&self) -> bool {
        self.list.iter().any(|p| !p.skills.is_empty())
    }

    fn skills(&self) -> impl Iterator<Item = (&Installed, &Skill)> {
        self.list.iter().flat_map(|p| p.skills.iter().map(move |s| (p, s)))
    }

    /// Find a skill by `plugin:skill`, or by its bare name when only one plugin has it.
    fn find(&self, name: &str) -> Result<(&Installed, &Skill), String> {
        let name = name.trim().trim_start_matches('/');
        let hits: Vec<_> = match name.split_once(':') {
            Some((p, s)) => self.skills().filter(|(pl, sk)| pl.name == p && sk.name == s).collect(),
            None => self.skills().filter(|(_, sk)| sk.name == name).collect(),
        };
        match hits.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!(
                "no skill named {name:?}. Skills: {}",
                self.skills().map(|(p, s)| format!("{}:{}", p.name, s.name)).collect::<Vec<_>>().join(", ")
            )),
            many => Err(format!(
                "several plugins have a skill named {name:?}; use one of {}",
                many.iter().map(|(p, s)| format!("{}:{}", p.name, s.name)).collect::<Vec<_>>().join(", ")
            )),
        }
    }

    /// Whether `name` (`plugin:skill`, or a bare name one plugin has) is a plugin skill.
    pub fn knows(&self, name: &str) -> bool {
        self.has_skills() && self.find(name).is_ok()
    }

    /// The plugin skills for the system prompt's skill list, as (`plugin:skill`, description).
    pub fn listing(&self) -> Vec<(String, String)> {
        self.skills()
            .map(|(p, sk)| {
                let d: String = sk.description.split_whitespace().collect::<Vec<_>>().join(" ");
                let d = if d.chars().count() > PROMPT_DESCRIPTION {
                    format!("{}…", d.chars().take(PROMPT_DESCRIPTION - 1).collect::<String>())
                } else {
                    d
                };
                (format!("{}:{}", p.name, sk.name), d)
            })
            .collect()
    }

    /// The plugin's folder on `vm`, unpacking its bundle there when the VM does not have
    /// this version yet.
    pub async fn root(&self, st: &AppState, vm: &vmops::Vm, idx: usize) -> Result<String, String> {
        let p = self.list.get(idx).ok_or("unknown plugin")?;
        let key = (vm.id, p.id);
        let mut roots = self.roots.lock().await;
        if let Some(r) = roots.get(&key) {
            return Ok(r.clone());
        }
        let lock = unpack_lock(vm.id, p.id);
        let _unpacking = lock.lock().await;
        let dir = format!(".genesis-x/plugins/{}", p.name);
        let exec =
            |command: String| VmRequest::Exec { command, cwd: None, timeout_ms: Some(120_000), env: HashMap::new() };
        let check = format!(
            r#"d="$PWD/{dir}"; if [ "$(cat "$d/.gx-digest" 2>/dev/null)" = "{}" ]; then echo "ok $d"; else echo "need $d"; fi"#,
            p.digest
        );
        let out = vmops::call(st, vm, exec(check), Duration::from_secs(150)).await?;
        let line = out.text.trim();
        let path = if let Some(path) = line.strip_prefix("ok ") {
            path.to_string()
        } else if let Some(path) = line.strip_prefix("need ") {
            let (bundle,): (Vec<u8>,) = sqlx::query_as("SELECT bundle FROM agent_plugins WHERE id = $1")
                .bind(p.id)
                .fetch_one(&st.db)
                .await
                .map_err(|e| format!("plugin {} was removed: {e}", p.name))?;
            let tmp = format!(".genesis-x/plugins/.{}.tgz.b64", p.name);
            let write = VmRequest::WriteFile {
                path: tmp.clone(),
                content: base64::engine::general_purpose::STANDARD.encode(&bundle),
            };
            let w = vmops::call(st, vm, write, Duration::from_secs(150)).await?;
            if w.is_error {
                return Err(format!("cannot copy plugin {} to {}: {}", p.name, vm.name, w.text));
            }
            let unpack = format!(
                r#"set -e; d="$PWD/{dir}"; f="$PWD/{tmp}"; rm -rf "$d"; mkdir -p "$d"; base64 -d "$f" | tar xzf - -C "$d" --no-same-owner; rm -f "$f"; printf %s "{}" > "$d/.gx-digest""#,
                p.digest
            );
            let u = vmops::call(st, vm, exec(unpack), Duration::from_secs(150)).await?;
            if u.is_error {
                return Err(format!("cannot unpack plugin {} on {}: {}", p.name, vm.name, u.text));
            }
            path.to_string()
        } else {
            return Err(format!("cannot prepare plugin {} on {}: {line}", p.name, vm.name));
        };
        roots.insert(key, path.clone());
        Ok(path)
    }

    /// Run the `skill` tool on `vm`.
    pub async fn run(&self, st: &AppState, vm: &vmops::Vm, input: &Value) -> Result<VmOutput, String> {
        let (p, sk) = self.find(input["name"].as_str().unwrap_or(""))?;
        let idx = self.list.iter().position(|x| x.id == p.id).unwrap_or(0);
        let root = self.root(st, vm, idx).await?;
        let skill_dir = if sk.path.ends_with(".md") { root.clone() } else { format!("{root}/{}", sk.path) };
        let mut body = sk.body.replace("${CLAUDE_PLUGIN_ROOT}", &root).replace("${GX_PLUGIN_ROOT}", &root);
        body = body.replace("${CLAUDE_SKILL_DIR}", &skill_dir);
        if let Some(args) = input["arguments"].as_str() {
            body = body.replace("$ARGUMENTS", args);
        }
        Ok(VmOutput::text(format!(
            "Skill {}:{} (plugin {}). Its files are in {skill_dir} on computer {}; run its scripts from there.\n\n{body}",
            p.name, sk.name, p.name, vm.name
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> PluginSet {
        let skill = |n: &str| Skill {
            name: n.into(),
            description: format!("{n} things"),
            path: format!("skills/{n}"),
            body: String::new(),
        };
        let plugin = |n: &str, skills: Vec<Skill>| Installed {
            id: Uuid::new_v4(),
            name: n.into(),
            digest: "d".into(),
            skills,
            mcp: Map::new(),
            hooks: Vec::new(),
            env: HashMap::new(),
        };
        PluginSet {
            list: vec![plugin("a", vec![skill("pdf"), skill("docs")]), plugin("b", vec![skill("pdf")])],
            ..Default::default()
        }
    }

    #[test]
    fn finds_skills() {
        let s = set();
        assert_eq!(s.find("docs").unwrap().0.name, "a");
        assert_eq!(s.find("b:pdf").unwrap().0.name, "b");
        assert!(s.find("pdf").err().unwrap().contains("a:pdf, b:pdf"));
        assert!(s.find("nope").is_err());
        assert!(s.listing().contains(&("a:docs".to_string(), "docs things".to_string())));
        assert!(s.knows("b:pdf") && !s.knows("pdf") && !s.knows("nope"));
    }
}
