//! The `credentials` tool: an agent uses the vault items people gave it (see
//! [`crate::vault`]) without reading them. It types passwords and one-time codes into
//! the browser, but only on the item's sites; answers passkey requests with keys only
//! the vault holds; and passes API keys to commands as environment variables. Whatever
//! a tool returns has the secrets the agent may use replaced by `«secret:name»`.
use crate::{
    audit,
    state::AppState,
    vault::{self, Item, Passkey, Totp, ITEM_COLS},
    vmops,
    webauthn::from_b64url,
};
use gx_llm::ToolSpec;
use gx_proto::vm::{BrowserAction, VmOutput, VmRequest};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

use super::tools::AgentRow;

/// One item the agent may use, with its secrets opened for this run.
#[derive(Clone)]
pub struct Granted {
    pub item: Item,
    secret: Option<String>,
    totp: Option<Totp>,
    passkeys: Vec<Passkey>,
}

/// What an agent may use from the vault in one run.
#[derive(Default)]
pub struct Vault {
    items: Vec<Granted>,
}

/// Secrets shorter than this are not masked in output: too likely to be ordinary text.
const MIN_MASKED: usize = 4;

impl Vault {
    pub async fn load(st: &AppState, agent: Uuid) -> Self {
        let rows: Vec<(Uuid, Option<Vec<u8>>, Option<Vec<u8>>)> = sqlx::query_as(
            "SELECT i.id, i.secret_enc, i.totp_enc FROM vault_items i JOIN agent_vault_items g ON g.item_id = i.id
             WHERE g.agent_id = $1",
        )
        .bind(agent)
        .fetch_all(&st.db)
        .await
        .unwrap_or_default();
        let items: Vec<Item> = sqlx::query_as(&format!(
            "SELECT {ITEM_COLS} FROM vault_items i JOIN agent_vault_items g ON g.item_id = i.id
             WHERE g.agent_id = $1 ORDER BY lower(i.name)"
        ))
        .bind(agent)
        .fetch_all(&st.db)
        .await
        .unwrap_or_default();
        let ids: Vec<Uuid> = items.iter().map(|i| i.id).collect();
        let mut passkeys: HashMap<Uuid, Vec<Passkey>> = HashMap::new();
        for p in vault::passkeys_of(&st.db, &ids).await.unwrap_or_default() {
            passkeys.entry(p.item_id).or_default().push(p);
        }
        let mut sealed: HashMap<Uuid, (Option<Vec<u8>>, Option<Vec<u8>>)> =
            rows.into_iter().map(|(id, s, t)| (id, (s, t))).collect();
        let items = items
            .into_iter()
            .map(|item| {
                let (s, t) = sealed.remove(&item.id).unwrap_or_default();
                Granted {
                    secret: s.and_then(|s| st.crypto.open_string(&s).ok()),
                    totp: t.and_then(|t| st.crypto.open(&t).ok()).and_then(|t| serde_json::from_slice(&t).ok()),
                    passkeys: passkeys.remove(&item.id).unwrap_or_default(),
                    item,
                }
            })
            .collect();
        Self { items }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn has_api_keys(&self) -> bool {
        self.items.iter().any(|g| g.item.kind == "api_key" && g.secret.is_some())
    }

    /// Replaces every secret the agent may use with `«secret:name»`.
    pub fn redact(&self, text: &str) -> String {
        let mut secrets: Vec<(&str, &str)> = self
            .items
            .iter()
            .filter_map(|g| g.secret.as_deref().map(|s| (s, g.item.name.as_str())))
            .filter(|(s, _)| s.chars().count() >= MIN_MASKED)
            .collect();
        if secrets.is_empty() {
            return text.to_string();
        }
        // Longer first, so a secret that contains another is masked whole.
        secrets.sort_by_key(|(s, _)| std::cmp::Reverse(s.len()));
        let mut out = text.to_string();
        for (secret, name) in secrets {
            if out.contains(secret) {
                out = out.replace(secret, &format!("«secret:{name}»"));
            }
        }
        out
    }

    fn find(&self, want: &str) -> Result<&Granted, String> {
        let want = want.trim();
        if want.is_empty() {
            return Err("item is required: the name of a vault item (see credentials list)".into());
        }
        let hits: Vec<&Granted> = self
            .items
            .iter()
            .filter(|g| g.item.id.to_string() == want || g.item.name.eq_ignore_ascii_case(want))
            .collect();
        match hits.as_slice() {
            [one] => Ok(one),
            [] => Err(format!("no vault item {want:?} is given to you. {}", self.names())),
            _ => Err(format!("several vault items are named {want:?}; pass the id instead: {}", ids(&hits))),
        }
    }

    fn names(&self) -> String {
        if self.items.is_empty() {
            "No vault items are given to you.".into()
        } else {
            format!("You may use: {}.", self.items.iter().map(|g| g.item.name.as_str()).collect::<Vec<_>>().join(", "))
        }
    }

    /// The environment for a command: each named API key as its variable.
    pub fn env(&self, names: &[String]) -> Result<Vec<(String, String, String)>, String> {
        let mut out = Vec::new();
        for n in names {
            let g = self.find(n)?;
            let secret = g.secret.clone().ok_or_else(|| format!("{} has no key", g.item.name))?;
            if g.item.kind != "api_key" {
                return Err(format!("{} is a login; only API keys go to commands", g.item.name));
            }
            out.push((g.item.env(), secret, g.item.name.clone()));
        }
        Ok(out)
    }

    /// The system prompt's list of what the agent may use.
    pub fn prompt(&self) -> String {
        if self.items.is_empty() {
            return String::new();
        }
        let mut s = String::from("Vault items you may use with the credentials tool:");
        for g in self.items.iter().take(30) {
            s.push_str(&format!("\n- {}", describe(g)));
        }
        if self.items.len() > 30 {
            s.push_str(&format!("\n- and {} more (credentials list)", self.items.len() - 30));
        }
        s.push('\n');
        s
    }
}

fn ids(hits: &[&Granted]) -> String {
    hits.iter().map(|g| format!("{} ({})", g.item.id, g.item.scope())).collect::<Vec<_>>().join(", ")
}

fn describe(g: &Granted) -> String {
    let it = &g.item;
    if it.kind == "api_key" {
        return format!("{}: API key, given to bash as ${} when you pass {:?} in secrets", it.name, it.env(), it.name);
    }
    let mut has = Vec::new();
    if g.secret.is_some() {
        has.push("password".to_string());
    }
    if g.totp.is_some() {
        has.push("one-time code".into());
    }
    for p in &g.passkeys {
        has.push(format!("passkey for {}", p.rp_id));
    }
    let sites = if it.sites.is_empty() { "no site".into() } else { it.sites.join(", ") };
    let user = it.username.as_deref().map(|u| format!(", user {u}")).unwrap_or_default();
    format!(
        "{}: login for {sites}{user}; {}",
        it.name,
        if has.is_empty() { "username only".into() } else { has.join(", ") }
    )
}

pub fn spec(save: bool) -> ToolSpec {
    let mut actions = vec!["list", "fill", "passkey"];
    if save {
        actions.push("generate");
    }
    let generate = if save {
        "\n- generate: when you sign up for a site, save a new login with a strong random password (site, optional name and username), then fill its password into the form."
    } else {
        ""
    };
    ToolSpec {
        name: "credentials".into(),
        description: format!(
            "Use the logins, passkeys and API keys people saved for you in the vault, without seeing them. Secrets never appear in what tools return: where one would, you see «secret:name».\n\
             - list: what you may use.\n\
             - fill: type a login's username, password or current one-time code (field username, password or totp) into a field of the page open in the browser (selector, a CSS selector). It types only when the page is on one of the login's sites.\n\
             - passkey: answer the passkey request the page in the browser waits for (signing in, or creating a passkey when you sign up). Click the site's passkey button first. Omit item to pick the passkey by site; cancel=true declines.{generate}\n\
             To give an API key to a command, pass its name in bash's secrets; the command gets it as an environment variable. Never ask a person to paste a secret into the chat: ask for one you lack with request_secret."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": actions },
                "item": { "type": "string", "description": "The vault item's name (or id)." },
                "field": { "type": "string", "enum": ["username", "password", "totp", "secret"], "description": "fill: what to type. Default password (secret for API keys)." },
                "selector": { "type": "string", "description": "fill: the CSS selector of the field." },
                "cancel": { "type": "boolean", "description": "passkey: decline the request." },
                "site": { "type": "string", "description": "generate: the site's address." },
                "name": { "type": "string", "description": "generate: a name for the new login (default the site)." },
                "username": { "type": "string", "description": "generate: the username or email you sign up with." },
                "length": { "type": "integer", "description": "generate: password length, 12 to 64 (default 20)." },
                "computer": { "type": "string", "description": "Name of the attached computer whose browser to use. Omit to use the default computer." }
            },
            "required": ["action"],
            "additionalProperties": false
        }),
    }
}

/// What the agent's turn needs from its context.
pub struct Ctx<'a> {
    pub st: &'a AppState,
    pub agent: &'a AgentRow,
    pub vault: &'a tokio::sync::RwLock<Vault>,
    /// The computer whose browser to use, for fill and passkey.
    pub vm: Option<vmops::Vm>,
    pub save: bool,
}

pub fn needs_browser(args: &Value) -> bool {
    matches!(args["action"].as_str(), Some("fill" | "passkey"))
}

pub async fn run(c: Ctx<'_>, args: &Value) -> Result<VmOutput, String> {
    match args["action"].as_str().unwrap_or("") {
        "list" => {
            let v = c.vault.read().await;
            if v.is_empty() {
                return Ok(VmOutput::text(
                    "No vault items are given to you. Ask for the login or key you need with request_secret.",
                ));
            }
            let lines: Vec<String> = v.items.iter().map(|g| format!("- {}", describe(g))).collect();
            Ok(VmOutput::text(lines.join("\n")))
        }
        "fill" => fill(&c, args).await,
        "passkey" => passkey(&c, args).await,
        "generate" if c.save => generate(&c, args).await,
        "generate" => Err("you may not save new vault items; ask a person to add the login".into()),
        a => Err(format!("unknown credentials action {a:?}: use list, fill or passkey")),
    }
}

async fn used(c: &Ctx<'_>, item: &Item, what: &str) {
    let _ =
        sqlx::query("UPDATE vault_items SET last_used_at = now() WHERE id = $1").bind(item.id).execute(&c.st.db).await;
    audit::record(
        &c.st.db,
        Some(c.agent.org_id),
        audit::By::Agent { id: c.agent.id, name: &c.agent.name },
        "vault.use",
        &format!("{} · {what}", item.name),
    )
    .await;
}

/// Runs a vault action in the computer's browser. Nodes and computers from before the
/// vault cannot.
async fn browser(c: &Ctx<'_>, action: BrowserAction) -> Result<VmOutput, String> {
    if !c.agent.has("browser") {
        return Err("using credentials in a browser needs the browser tool group".into());
    }
    let vm = c.vm.as_ref().ok_or("no computer")?;
    let features: Vec<String> = match vm.node_id {
        Some(n) => sqlx::query_scalar("SELECT features FROM nodes WHERE id = $1")
            .bind(n)
            .fetch_optional(&c.st.db)
            .await
            .map_err(|e| e.to_string())?
            .unwrap_or_default(),
        None => Vec::new(),
    };
    if !features.iter().any(|f| f == gx_proto::node::FEATURE_BROWSER_VAULT) {
        return Err(format!(
            "the node of computer {} runs a release without vault support; update the node (Nodes page) first",
            vm.name
        ));
    }
    let out = vmops::call(c.st, vm, VmRequest::Browser { action }, Duration::from_secs(150)).await.map_err(|e| {
        if e.contains("HTTP 422") {
            format!("computer {} runs an older image without vault support; recreate it from a current image", vm.name)
        } else {
            e
        }
    })?;
    if out.is_error {
        return Err(out.text);
    }
    Ok(out)
}

async fn fill(c: &Ctx<'_>, args: &Value) -> Result<VmOutput, String> {
    let selector = args["selector"].as_str().filter(|s| !s.trim().is_empty()).ok_or("selector is required")?;
    let g = c.vault.read().await.find(args["item"].as_str().unwrap_or(""))?.clone();
    let it = &g.item;
    let field = args["field"].as_str().unwrap_or(if it.kind == "api_key" { "secret" } else { "password" });
    let text = match (field, it.kind.as_str()) {
        ("username", "login") => it.username.clone().ok_or_else(|| format!("{} has no username", it.name))?,
        ("password" | "secret", _) => g.secret.clone().ok_or_else(|| format!("{} has no password", it.name))?,
        ("totp", "login") => g.totp.as_ref().ok_or_else(|| format!("{} has no one-time code", it.name))?.now().0,
        (f, k) => return Err(format!("a {} has no {f}", if k == "api_key" { "API key" } else { "login" })),
    };
    // A login's password and codes go only to its own sites; a login without sites
    // would type them wherever the browser is.
    if it.kind == "login" && field != "username" && it.sites.is_empty() {
        return Err(format!(
            "{} has no site, so its secrets are not typed anywhere; ask a person to add the site in the vault",
            it.name
        ));
    }
    let action = BrowserAction::Fill { selector: selector.to_string(), text, sites: it.sites.clone() };
    browser(c, action).await?;
    used(c, it, &format!("fill {field}")).await;
    Ok(VmOutput::text(format!("Filled the {} of {} into {selector}.", field_name(field), it.name)))
}

fn field_name(f: &str) -> &str {
    match f {
        "totp" => "one-time code",
        "secret" => "key",
        f => f,
    }
}

async fn passkey(c: &Ctx<'_>, args: &Value) -> Result<VmOutput, String> {
    let out = browser(c, BrowserAction::PasskeyRequest { wait_ms: Some(5000) }).await?;
    let data = out.data.unwrap_or_default();
    let url = data["url"].as_str().unwrap_or("").to_string();
    let req = &data["request"];
    if req.is_null() {
        return Err(if data["script"] == true {
            "the page is not waiting for a passkey; click the site's passkey button (or start signing in) first, then call passkey again".into()
        } else {
            "this page was opened before the browser could answer passkey requests; open it again (navigate) and retry"
                .into()
        });
    }
    let kind = req["kind"].as_str().unwrap_or("");
    let rp_id = req["rpId"].as_str().unwrap_or("").to_ascii_lowercase();
    if args["cancel"].as_bool() == Some(true) {
        respond(c, None).await?;
        return Ok(VmOutput::text(format!("Declined the page's passkey request for {rp_id}.")));
    }
    if let Err(why) = vault::rp_allowed(&url, &rp_id) {
        respond(c, None).await?;
        return Err(format!("refused the passkey request: {why}"));
    }
    let origin = vault::origin_of(&url).ok_or("the page has no origin")?;
    let challenge = req["challenge"].as_str().ok_or("the request has no challenge")?.to_string();
    match kind {
        "get" => sign_in(c, args, req, &rp_id, &origin, &challenge).await,
        "create" => sign_up(c, args, req, &rp_id, &origin, &challenge).await,
        k => Err(format!("unknown passkey request {k:?}")),
    }
}

async fn respond(c: &Ctx<'_>, response: Option<Value>) -> Result<VmOutput, String> {
    let error = response.is_none().then(|| "NotAllowedError".to_string());
    browser(c, BrowserAction::PasskeyRespond { response, error }).await
}

async fn sign_in(
    c: &Ctx<'_>,
    args: &Value,
    req: &Value,
    rp_id: &str,
    origin: &str,
    challenge: &str,
) -> Result<VmOutput, String> {
    let allow: Vec<String> =
        req["allow"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let only = args["item"].as_str().filter(|s| !s.trim().is_empty());
    let (item, pk) = {
        let v = c.vault.read().await;
        let only = only.map(|o| v.find(o).map(|g| g.item.id)).transpose()?;
        let hits: Vec<(Item, Passkey)> = v
            .items
            .iter()
            .filter(|g| only.is_none_or(|id| g.item.id == id))
            .flat_map(|g| g.passkeys.iter().map(move |p| (g, p)))
            .filter(|(_, p)| p.rp_id.eq_ignore_ascii_case(rp_id))
            .filter(|(_, p)| allow.is_empty() || allow.contains(&vault::b64(&p.credential_id)))
            .map(|(g, p)| (g.item.clone(), p.clone()))
            .collect();
        match hits.len() {
            1 => hits.into_iter().next().expect("one"),
            0 => {
                return Err(format!(
                    "none of your vault items has a passkey for {rp_id}{}; sign in another way, or cancel the request",
                    if allow.is_empty() { "" } else { " that this account accepts" }
                ))
            }
            _ => {
                let names: Vec<String> = hits.iter().map(|(i, p)| format!("{} ({})", i.name, p.user_name)).collect();
                return Err(format!("several passkeys fit {rp_id}: {}; pass item to choose", names.join(", ")));
            }
        }
    };
    let cd = vault::client_data("webauthn.get", challenge, origin);
    let (p, auth, sig) = vault::sign(c.st, pk.id, &Sha256::digest(&cd)).await?;
    let response = json!({
        "id": vault::b64(&p.credential_id), "clientDataJSON": vault::b64(&cd),
        "authenticatorData": vault::b64(&auth), "signature": vault::b64(&sig), "userHandle": vault::b64(&p.user_handle),
    });
    let out = respond(c, Some(response)).await?;
    used(c, &item, &format!("passkey sign-in {rp_id}")).await;
    Ok(VmOutput::text(format!(
        "Signed in to {rp_id} with the passkey of {}{}.\n{}",
        item.name,
        if p.user_name.is_empty() { String::new() } else { format!(" ({})", p.user_name) },
        out.text
    )))
}

async fn sign_up(
    c: &Ctx<'_>,
    args: &Value,
    req: &Value,
    rp_id: &str,
    origin: &str,
    challenge: &str,
) -> Result<VmOutput, String> {
    let algs: Vec<i64> = req["algs"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
    if !algs.is_empty() && !algs.contains(&crate::webauthn::ES256) {
        respond(c, None).await?;
        return Err("the site accepts no key type the vault makes (ES256)".into());
    }
    let user = &req["user"];
    let handle = from_b64url(user["id"].as_str().unwrap_or("")).map_err(|_| "the site sent no user id")?;
    if handle.is_empty() || handle.len() > 64 {
        respond(c, None).await?;
        return Err("the site's user id is not 1 to 64 bytes".into());
    }
    let user_name = user["name"].as_str().unwrap_or("").to_string();
    let display = user["displayName"].as_str().unwrap_or("").to_string();
    let exclude: Vec<Vec<u8>> = req["exclude"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|e| from_b64url(e).ok())
        .collect();
    let known: Option<String> = sqlx::query_scalar(
        "SELECT i.name FROM vault_passkeys p JOIN vault_items i ON i.id = p.item_id
         WHERE i.org_id = $1 AND p.credential_id = ANY($2)",
    )
    .bind(c.agent.org_id)
    .bind(&exclude)
    .fetch_optional(&c.st.db)
    .await
    .map_err(|e| e.to_string())?;
    if let Some(name) = known {
        browser(c, BrowserAction::PasskeyRespond { response: None, error: Some("InvalidStateError".into()) }).await?;
        return Err(format!("this account already has a passkey in the vault ({name}); sign in with it instead"));
    }
    let item = match args["item"].as_str().filter(|s| !s.trim().is_empty()) {
        Some(want) => {
            let g = c.vault.read().await.find(want)?.clone();
            if g.item.kind != "login" {
                return Err(format!("{} is an API key; passkeys belong to logins", g.item.name));
            }
            g.item
        }
        None if c.save => new_login(c, rp_id, rp_id, &user_name, None).await?,
        None => {
            return Err(
                "pass item: the vault login to keep the new passkey in (you may not save new vault items)".into()
            )
        }
    };
    let (p, reg) =
        vault::add_passkey(c.st, item.id, rp_id, &handle, &user_name, &display).await.map_err(|e| e.to_string())?;
    let cd = vault::client_data("webauthn.create", challenge, origin);
    let response = json!({
        "id": vault::b64(&p.credential_id), "clientDataJSON": vault::b64(&cd),
        "attestationObject": vault::b64(&reg.attestation_object), "authenticatorData": vault::b64(&reg.auth_data),
        "publicKey": vault::b64(&vault::public_spki(c.st, p.id).await?),
    });
    let out = respond(c, Some(response)).await;
    // The passkey is kept even when the page went away meanwhile: the site may have
    // stored it. A person can delete it in the vault.
    reload(c, item.id).await;
    let out = out?;
    used(c, &item, &format!("passkey created {rp_id}")).await;
    Ok(VmOutput::text(format!(
        "Created a passkey for {rp_id}{} and saved it in the vault login {}.\n{}",
        if user_name.is_empty() { String::new() } else { format!(" ({user_name})") },
        item.name,
        out.text
    )))
}

/// Re-reads one item into this run's vault (after a passkey or password was added).
async fn reload(c: &Ctx<'_>, item: Uuid) {
    let fresh = Vault::load(c.st, c.agent.id).await;
    let mut v = c.vault.write().await;
    if let Some(g) = fresh.items.into_iter().find(|g| g.item.id == item) {
        v.items.retain(|x| x.item.id != item);
        v.items.push(g);
        v.items.sort_by_key(|g| g.item.name.to_lowercase());
    }
}

/// A login the agent saves, in its own team (or the organization), given to it. The
/// person who set the agent up manages it with the team's maintainers.
async fn new_login(
    c: &Ctx<'_>,
    name: &str,
    site: &str,
    username: &str,
    password: Option<&str>,
) -> Result<Item, String> {
    let name = vault::free_name(&c.st.db, c.agent.org_id, None, name).await.map_err(|e| e.to_string())?;
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO vault_items (id, org_id, team_id, kind, name, username, sites, secret_enc, created_by, created_by_agent)
         VALUES ($1,$2,$3,'login',$4,$5,$6,$7,$8,$9)",
    )
    .bind(id)
    .bind(c.agent.org_id)
    .bind(c.agent.team_id)
    .bind(&name)
    .bind(Some(username.trim()).filter(|u| !u.is_empty()))
    .bind(vec![site.to_string()])
    .bind(password.map(|p| c.st.crypto.seal(p.as_bytes())))
    .bind(c.agent.created_by)
    .bind(c.agent.id)
    .execute(&c.st.db)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query("INSERT INTO agent_vault_items (agent_id, item_id) VALUES ($1,$2)")
        .bind(c.agent.id)
        .bind(id)
        .execute(&c.st.db)
        .await
        .map_err(|e| e.to_string())?;
    audit::record(
        &c.st.db,
        Some(c.agent.org_id),
        audit::By::Agent { id: c.agent.id, name: &c.agent.name },
        "vault.create",
        &name,
    )
    .await;
    let item = vault::fetch(&c.st.db, id).await.map_err(|e| e.to_string())?.ok_or("the new login is gone")?;
    reload(c, id).await;
    Ok(item)
}

async fn generate(c: &Ctx<'_>, args: &Value) -> Result<VmOutput, String> {
    let site = args["site"]
        .as_str()
        .and_then(gx_proto::vm::normalize_site)
        .ok_or("site is required: the address of the site you sign up on")?;
    let len = args["length"].as_u64().unwrap_or(20) as usize;
    let password = vault::generate_password(len);
    let base = args["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&site).to_string();
    let item = new_login(c, &base, &site, args["username"].as_str().unwrap_or(""), Some(&password)).await?;
    let name = item.name;
    Ok(VmOutput::text(format!(
        "Saved the vault login {name} for {site} with a new {}-character password. Type it into the sign-up form with credentials fill (item {name:?}, field password), into each password field.",
        password.len()
    )))
}

/// The line a browser result gets when the page now waits on a passkey.
pub fn passkey_note(data: &Value, has_vault: bool) -> Option<String> {
    let req = data.get("passkey_request")?;
    let rp = req["rpId"].as_str().unwrap_or("the site");
    let what = match (req["kind"].as_str(), req["mediation"].as_str()) {
        (Some("create"), _) => "to create a passkey",
        (_, Some("conditional")) => "for a passkey (offered in its sign-in form)",
        _ => "for a passkey to sign in",
    };
    Some(if has_vault {
        format!("The page is asking {what} for {rp}. Answer with credentials (action passkey), or decline with cancel=true.")
    } else {
        format!("The page is asking {what} for {rp}; you cannot answer passkey requests, so sign in another way.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn granted(name: &str, kind: &str, secret: Option<&str>) -> Granted {
        let now = chrono::Utc::now();
        Granted {
            item: Item {
                id: Uuid::new_v4(),
                org_id: Uuid::nil(),
                team_id: None,
                owner_id: None,
                kind: kind.into(),
                name: name.into(),
                username: Some("me@example.com".into()),
                sites: vec!["example.com".into()],
                env_name: None,
                has_secret: secret.is_some(),
                has_totp: false,
                notes: String::new(),
                created_by: None,
                created_by_agent: None,
                created_at: now,
                updated_at: now,
                last_used_at: None,
            },
            secret: secret.map(str::to_string),
            totp: None,
            passkeys: Vec::new(),
        }
    }

    #[test]
    fn secrets_are_masked_in_output() {
        let v = Vault {
            items: vec![
                granted("site", "login", Some("hunter2-long")),
                granted("OpenAI prod", "api_key", Some("sk-abc123hunter2-long")),
                granted("pin", "login", Some("123")),
            ],
        };
        let out = v.redact("key=sk-abc123hunter2-long pw=hunter2-long pin=123");
        assert_eq!(out, "key=«secret:OpenAI prod» pw=«secret:site» pin=123");
        assert!(v.has_api_keys());
        let env = v.env(&["openai prod".into()]).unwrap();
        assert_eq!((env[0].0.as_str(), env[0].1.as_str()), ("OPENAI_PROD", "sk-abc123hunter2-long"));
        assert!(v.env(&["site".into()]).is_err(), "logins do not go to commands");
        assert!(v.env(&["nope".into()]).is_err());
        assert!(v.prompt().contains("$OPENAI_PROD") && !v.prompt().contains("hunter2"));
    }

    #[test]
    fn browser_results_mention_waiting_passkeys() {
        let d = json!({ "passkey_request": { "kind": "get", "rpId": "example.com", "mediation": "conditional" } });
        assert!(passkey_note(&d, true).unwrap().contains("credentials (action passkey)"));
        assert!(passkey_note(&d, false).unwrap().contains("sign in another way"));
        assert!(passkey_note(&json!({}), true).is_none());
    }
}
