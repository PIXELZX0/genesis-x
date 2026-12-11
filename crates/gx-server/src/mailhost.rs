//! Mail hosts: mail servers whose admin API Genesis X creates mailboxes through (Mailcow,
//! Mailu). An organization connects any number of them. Each mailbox gets a random
//! password and becomes one of the organization's mail servers, sending through SMTP on
//! the host.
use crate::{mail::Security, state::AppState};
use rand::{seq::SliceRandom, Rng};
use reqwest::{Method, StatusCode, Url};
use serde::Serialize;
use serde_json::{json, Value};
use std::{sync::LazyLock, time::Duration};
use uuid::Uuid;

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("http client")
});

/// The mail servers Genesis X knows the admin API of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `X-API-Key`, `/api/v1/get|add|delete/...`.
    Mailcow,
    /// `Authorization: Bearer <API_TOKEN>`, `/api/v1/domain`, `/api/v1/user`.
    Mailu,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mailcow" => Some(Self::Mailcow),
            "mailu" => Some(Self::Mailu),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mailcow => "mailcow",
            Self::Mailu => "mailu",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Mailcow => "Mailcow",
            Self::Mailu => "Mailu",
        }
    }
}

/// SMTP security for a submission port: 465 is TLS from the first byte, anything else
/// STARTTLS (587).
pub fn security_for(port: u16) -> Security {
    if port == 465 {
        Security::Tls
    } else {
        Security::StartTls
    }
}

pub struct Host {
    pub kind: Kind,
    /// Where the API is, without a trailing slash: `https://mail.example.com`.
    pub url: String,
    key: String,
    pub smtp_host: String,
    pub smtp_port: u16,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Domain {
    pub domain: String,
    pub active: bool,
}

/// The base URL of a mail server as people type it: a scheme is added when missing, and
/// a path such as `/api/v1`, `/admin` or `/SOGo` is dropped.
pub fn base_url(input: &str) -> Result<Url, String> {
    let s = input.trim();
    let s = if s.contains("://") { s.to_string() } else { format!("https://{s}") };
    let mut u = Url::parse(&s).map_err(|_| format!("{input:?} is not a URL"))?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err("the URL must be http:// or https:// with a host".into());
    }
    u.set_path("");
    u.set_query(None);
    u.set_fragment(None);
    Ok(u)
}

impl Host {
    pub fn new(kind: Kind, url: &Url, key: String, smtp_host: String, smtp_port: u16) -> Self {
        Self { kind, url: url.as_str().trim_end_matches('/').to_string(), key, smtp_host, smtp_port }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// A mail host and the organization it belongs to.
    pub async fn load(st: &AppState, id: Uuid) -> anyhow::Result<Option<(Uuid, Self)>> {
        let row: Option<(Uuid, String, String, Vec<u8>, String, i32)> =
            sqlx::query_as("SELECT org_id, kind, url, api_key_enc, smtp_host, smtp_port FROM mail_hosts WHERE id = $1")
                .bind(id)
                .fetch_optional(&st.db)
                .await?;
        let Some((org, kind, url, key, smtp_host, smtp_port)) = row else { return Ok(None) };
        let kind = Kind::parse(&kind).ok_or_else(|| anyhow::anyhow!("unknown mail host kind {kind}"))?;
        Ok(Some((org, Self { kind, url, key: st.crypto.open_string(&key)?, smtp_host, smtp_port: smtp_port as u16 })))
    }

    /// One API call. Answers the status and the JSON body; refusals of the key and
    /// answers that are not the API's become errors here.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<(StatusCode, Value), String> {
        let name = self.kind.label();
        let mut url = Url::parse(&format!("{}/api/v1/", self.url)).map_err(|e| e.to_string())?;
        url.path_segments_mut().map_err(|_| "bad URL")?.pop_if_empty().extend(path.split('/'));
        let mut req = HTTP.request(method, url).header("Accept", "application/json");
        req = match self.kind {
            Kind::Mailcow => req.header("X-API-Key", &self.key),
            Kind::Mailu => req.bearer_auth(&self.key),
        };
        if let Some(b) = body {
            req = req.json(&b);
        }
        let res = req.send().await.map_err(|e| {
            let e = if e.is_timeout() {
                "it did not answer in 30 seconds".to_string()
            } else {
                e.without_url().to_string()
            };
            format!("could not reach {name} at {}: {e}", self.url)
        })?;
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        let v: Option<Value> = serde_json::from_str(&text).ok();
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            let why =
                v.as_ref().map(|v| self.messages(v)).filter(|m| !m.is_empty()).unwrap_or_else(|| status.to_string());
            let hint = match self.kind {
                Kind::Mailcow => "Check that it is a read-write key and that this server's IP is allowed.",
                Kind::Mailu => "Check API_TOKEN in mailu.env, and that the API is turned on (API=true).",
            };
            return Err(format!("{name} refused the API key ({why}). {hint}"));
        }
        if status.is_redirection() {
            return Err(format!("{} redirects ({status}); give the address {name} answers at", self.url));
        }
        match v {
            Some(v) if status.is_success() || status.is_client_error() => Ok((status, v)),
            _ => Err(format!("{} did not answer like the {name} API (HTTP {status})", self.url)),
        }
    }

    fn messages(&self, v: &Value) -> String {
        match self.kind {
            Kind::Mailcow => messages(v),
            Kind::Mailu => v.get("message").and_then(Value::as_str).unwrap_or_default().to_string(),
        }
    }

    /// A write call's answer: Mailcow says how it went in the body, Mailu in the status.
    fn written(&self, (status, v): (StatusCode, Value)) -> Result<(), String> {
        let name = self.kind.label();
        match self.kind {
            Kind::Mailcow if status.is_success() => write_result(&v).map(|_| ()),
            Kind::Mailu if status.is_success() => Ok(()),
            _ => {
                let m = self.messages(&v);
                Err(format!("{name}: {}", if m.is_empty() { format!("HTTP {status}") } else { m }))
            }
        }
    }

    /// The server's mail domains.
    pub async fn domains(&self) -> Result<Vec<Domain>, String> {
        let (status, v) = match self.kind {
            Kind::Mailcow => self.call(Method::GET, "get/domain/all", None).await?,
            Kind::Mailu => self.call(Method::GET, "domain", None).await?,
        };
        if !status.is_success() {
            return Err(format!("{}: {}", self.kind.label(), self.messages(&v)));
        }
        match self.kind {
            Kind::Mailcow => parse_domains(&v),
            Kind::Mailu => mailu_domains(&v),
        }
    }

    /// Create a mailbox that can log in and send. A quota of 0 is no limit on Mailcow and
    /// the domain's default on Mailu.
    pub async fn add_mailbox(
        &self,
        local: &str,
        domain: &str,
        name: &str,
        quota_mb: u32,
        password: &str,
    ) -> Result<(), String> {
        let r = match self.kind {
            Kind::Mailcow => {
                let body = json!({
                    "local_part": local, "domain": domain, "name": name, "quota": quota_mb.to_string(),
                    "password": password, "password2": password, "active": "1", "force_pw_update": "0",
                });
                self.call(Method::POST, "add/mailbox", Some(body)).await?
            }
            Kind::Mailu => {
                let mut body = json!({
                    "email": format!("{local}@{domain}"), "raw_password": password, "displayed_name": name,
                    "enabled": true, "comment": "Created by Genesis X",
                });
                if quota_mb > 0 {
                    body["quota_bytes"] = json!(u64::from(quota_mb) << 20);
                }
                self.call(Method::POST, "user", Some(body)).await?
            }
        };
        self.written(r)
    }

    /// Delete a mailbox and all its mail. One that is already gone counts as deleted.
    pub async fn delete_mailbox(&self, address: &str) -> Result<(), String> {
        let r = match self.kind {
            Kind::Mailcow => self.call(Method::POST, "delete/mailbox", Some(json!([address]))).await?,
            Kind::Mailu => match self.call(Method::DELETE, &format!("user/{address}"), None).await? {
                (StatusCode::NOT_FOUND, _) => return Ok(()),
                r => r,
            },
        };
        self.written(r)
    }
}

/// Mailu lists domains as `[{name, ...}]`; they have no on/off switch.
fn mailu_domains(v: &Value) -> Result<Vec<Domain>, String> {
    let list = v.as_array().ok_or("Mailu's domain list was not in the expected form")?;
    let mut out: Vec<Domain> = list
        .iter()
        .filter_map(|d| Some(Domain { domain: d.get("name")?.as_str()?.to_string(), active: true }))
        .collect();
    out.sort_by(|a, b| a.domain.cmp(&b.domain));
    Ok(out)
}

fn parse_domains(v: &Value) -> Result<Vec<Domain>, String> {
    // `{}` when there are none; one object when there is exactly one in some versions.
    let list = match v {
        Value::Array(a) => a.clone(),
        Value::Object(o) if o.is_empty() => vec![],
        Value::Object(o) if o.contains_key("domain_name") => vec![v.clone()],
        _ => return Err("Mailcow's domain list was not in the expected form".into()),
    };
    let mut out: Vec<Domain> = list
        .iter()
        .filter_map(|d| {
            let domain = d.get("domain_name")?.as_str()?.to_string();
            let active = match d.get("active") {
                Some(Value::Number(n)) => n.as_i64() == Some(1),
                Some(Value::String(s)) => s == "1",
                Some(Value::Bool(b)) => *b,
                _ => true,
            };
            Some(Domain { domain, active })
        })
        .collect();
    out.sort_by(|a, b| a.domain.cmp(&b.domain));
    Ok(out)
}

/// The text of Mailcow's messages: `msg` is a key such as `object_exists`, or a list of
/// the key and its values.
fn messages(v: &Value) -> String {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    items
        .iter()
        .filter_map(|i| {
            let msg = i.get("msg")?;
            Some(match msg {
                Value::String(s) => explain(s, &[]),
                Value::Array(a) => {
                    let parts: Vec<String> =
                        a.iter().map(|p| p.as_str().map(str::to_string).unwrap_or_else(|| p.to_string())).collect();
                    explain(parts.first().map(String::as_str).unwrap_or(""), &parts[1.min(parts.len())..])
                }
                other => other.to_string(),
            })
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn explain(key: &str, args: &[String]) -> String {
    let arg = args.first().map(String::as_str).unwrap_or("");
    match key {
        "object_exists" => format!("{arg} already exists in Mailcow"),
        "domain_not_found" => format!("the domain {arg} is not set up in Mailcow"),
        "domain_invalid" => "the domain is not valid".into(),
        "mailbox_invalid" => "the address is not valid".into(),
        "password_complexity" => "the password does not meet Mailcow's password policy".into(),
        "max_mailbox_exceeded" => "the domain has no room for more mailboxes".into(),
        "mailbox_quota_exceeded" | "mailbox_quota_left_exceeded" => "the quota is more than the domain allows".into(),
        "access_denied" => "the API key may not do this".into(),
        _ if args.is_empty() => key.to_string(),
        _ => format!("{key} ({})", args.join(", ")),
    }
}

/// Write calls answer `[{type, log, msg}]`; any entry that is not a success is a failure.
fn write_result(v: &Value) -> Result<Value, String> {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    let failed = items.iter().any(|i| i.get("type").and_then(Value::as_str) != Some("success"));
    if failed || items.is_empty() {
        let m = messages(v);
        return Err(if m.is_empty() { format!("Mailcow did not accept it: {v}") } else { format!("Mailcow: {m}") });
    }
    Ok(v.clone())
}

/// A random password that meets Mailcow's strictest policy: upper and lower case,
/// digits and a special character.
pub fn password() -> String {
    const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
    const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
    const DIGIT: &[u8] = b"23456789";
    const SPECIAL: &[u8] = b"-_.+!=";
    let mut r = rand::thread_rng();
    let all: Vec<u8> = [LOWER, UPPER, DIGIT].concat();
    let mut p: Vec<u8> = (0..28).map(|_| all[r.gen_range(0..all.len())]).collect();
    for set in [LOWER, UPPER, DIGIT, SPECIAL, SPECIAL] {
        p.push(set[r.gen_range(0..set.len())]);
    }
    p.shuffle(&mut r);
    String::from_utf8(p).expect("ascii")
}

/// The part of an address before the `@`, as Mailcow takes it.
pub fn local_part(s: &str) -> Result<String, String> {
    let s = s.trim().to_lowercase();
    let ok = !s.is_empty()
        && s.len() <= 64
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
        && !s.starts_with('.')
        && !s.ends_with('.')
        && !s.contains("..");
    if ok {
        Ok(s)
    } else {
        Err("use letters, digits, dots, dashes, underscores or + before the @ (at most 64)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_are_cleaned_up() {
        assert_eq!(base_url("mail.acme.dev").unwrap().as_str(), "https://mail.acme.dev/");
        assert_eq!(base_url(" https://mail.acme.dev/api/v1/ ").unwrap().as_str(), "https://mail.acme.dev/");
        assert_eq!(base_url("http://10.0.0.5:8080/SOGo?x=1").unwrap().as_str(), "http://10.0.0.5:8080/");
        assert!(base_url("ftp://mail.acme.dev").is_err());
        let h = Host::new(Kind::Mailu, &base_url("mail.acme.dev/admin").unwrap(), "k".into(), "h".into(), 465);
        assert_eq!(h.url, "https://mail.acme.dev");
        assert_eq!(security_for(465), Security::Tls);
        assert_eq!(security_for(587), Security::StartTls);
        assert_eq!(Kind::parse("mailu"), Some(Kind::Mailu));
        assert_eq!(Kind::parse("stalwart"), None);
    }

    #[test]
    fn domain_lists_in_every_form() {
        let v = json!([{ "domain_name": "b.dev", "active": 1 }, { "domain_name": "a.dev", "active": "0" }]);
        assert_eq!(
            parse_domains(&v).unwrap(),
            vec![Domain { domain: "a.dev".into(), active: false }, Domain { domain: "b.dev".into(), active: true }]
        );
        assert!(parse_domains(&json!({})).unwrap().is_empty());
        assert_eq!(parse_domains(&json!({ "domain_name": "c.dev", "active": 1 })).unwrap().len(), 1);
        assert!(parse_domains(&json!("nope")).is_err());
        let v = json!([{ "name": "z.dev", "max_users": -1 }, { "name": "y.dev" }]);
        assert_eq!(
            mailu_domains(&v).unwrap().iter().map(|d| d.domain.as_str()).collect::<Vec<_>>(),
            ["y.dev", "z.dev"]
        );
        assert!(mailu_domains(&json!({})).is_err());
    }

    #[test]
    fn write_results_and_their_messages() {
        assert!(write_result(&json!([{ "type": "success", "msg": ["mailbox_added", "a@b.dev"] }])).is_ok());
        let e =
            write_result(&json!([{ "type": "danger", "log": [], "msg": ["object_exists", "a@b.dev"] }])).unwrap_err();
        assert_eq!(e, "Mailcow: a@b.dev already exists in Mailcow");
        let e = write_result(&json!({ "type": "error", "msg": "password_complexity" })).unwrap_err();
        assert_eq!(e, "Mailcow: the password does not meet Mailcow's password policy");
        assert!(write_result(&json!([])).is_err());
        assert_eq!(messages(&json!({ "type": "error", "msg": "authentication failed" })), "authentication failed");
    }

    #[test]
    fn passwords_and_local_parts() {
        let p = password();
        assert_eq!(p.len(), 33);
        assert!(p.chars().any(|c| c.is_ascii_lowercase()) && p.chars().any(|c| c.is_ascii_uppercase()));
        assert!(p.chars().any(|c| c.is_ascii_digit()) && p.chars().any(|c| "-_.+!=".contains(c)));
        assert_ne!(password(), p);
        assert_eq!(local_part(" Billing.Bot ").unwrap(), "billing.bot");
        assert!(
            local_part("a b").is_err()
                && local_part("").is_err()
                && local_part("a..b").is_err()
                && local_part("x@y").is_err()
        );
    }
}
