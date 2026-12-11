//! Email over SMTP: the server's own mail (password resets, invitations) through the
//! system mail server, and agents' mail through their organization's mail servers.
use crate::{error::bad, error::ApiResult, state::AppState};
use lettre::{
    message::{header::ContentType, Mailbox, MultiPart, SinglePart},
    transport::smtp::authentication::Credentials,
    Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};
use serde::Deserialize;
use std::time::Duration;
use uuid::Uuid;

/// How long one SMTP conversation may take.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Most recipients (to + cc + bcc) one message may have.
pub const MAX_RECIPIENTS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// Plain connection upgraded with STARTTLS, which is required (usually port 587).
    StartTls,
    /// TLS from the first byte (SMTPS, usually port 465).
    Tls,
    /// No encryption (port 25 or a local relay).
    None,
}

impl Security {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "starttls" => Some(Self::StartTls),
            "tls" => Some(Self::Tls),
            "none" => Some(Self::None),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StartTls => "starttls",
            Self::Tls => "tls",
            Self::None => "none",
        }
    }
    pub fn default_port(self) -> u16 {
        match self {
            Self::StartTls => 587,
            Self::Tls => 465,
            Self::None => 25,
        }
    }
    /// The usual IMAP port for this kind of connection.
    pub fn imap_port(self) -> u16 {
        match self {
            Self::Tls => 993,
            Self::StartTls | Self::None => 143,
        }
    }
}

/// A mail server and the sender it sends as.
#[derive(Debug, Clone)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from_address: String,
    pub from_name: Option<String>,
}

/// One message to send.
#[derive(Debug, Default)]
pub struct Outgoing {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
}

/// An error with its causes, which lettre keeps out of its own message.
fn chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(c) = src {
        let m = c.to_string();
        if !s.contains(&m) {
            s.push_str(": ");
            s.push_str(&m);
        }
        src = c.source();
    }
    s
}

pub fn address(s: &str) -> Result<Address, String> {
    s.trim().parse::<Address>().map_err(|_| format!("{:?} is not an email address", s.trim()))
}

/// `name <a@b.com>` or `a@b.com`.
fn mailbox(s: &str) -> Result<Mailbox, String> {
    s.trim().parse::<Mailbox>().map_err(|_| format!("{:?} is not an email address", s.trim()))
}

impl Smtp {
    fn transport(&self) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
        let b = match self.security {
            Security::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&self.host),
            Security::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&self.host),
            Security::None => Ok(AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&self.host)),
        }
        .map_err(|e| chain(&e))?;
        let mut b = b.port(self.port).timeout(Some(TIMEOUT));
        if let Some(user) = self.username.as_deref().filter(|u| !u.is_empty()) {
            b = b.credentials(Credentials::new(user.to_string(), self.password.clone().unwrap_or_default()));
        }
        Ok(b.build())
    }

    fn sender(&self) -> Result<Mailbox, String> {
        Ok(Mailbox::new(self.from_name.clone().filter(|n| !n.is_empty()), address(&self.from_address)?))
    }

    pub async fn send(&self, m: &Outgoing) -> Result<(), String> {
        if m.to.is_empty() && m.cc.is_empty() && m.bcc.is_empty() {
            return Err("give at least one recipient".into());
        }
        let mut b = Message::builder().from(self.sender()?).subject(m.subject.trim());
        for a in &m.to {
            b = b.to(mailbox(a)?);
        }
        for a in &m.cc {
            b = b.cc(mailbox(a)?);
        }
        for a in &m.bcc {
            b = b.bcc(mailbox(a)?);
        }
        if let Some(r) = m.reply_to.as_deref().filter(|r| !r.trim().is_empty()) {
            b = b.reply_to(mailbox(r)?);
        }
        let msg = match &m.html {
            Some(html) => b.multipart(MultiPart::alternative_plain_html(m.text.clone(), html.clone())),
            None => b.singlepart(SinglePart::builder().header(ContentType::TEXT_PLAIN).body(m.text.clone())),
        }
        .map_err(|e| chain(&e))?;
        let t = self.transport()?;
        match tokio::time::timeout(TIMEOUT * 2, t.send(msg)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(chain(&e)),
            Err(_) => Err(format!("no answer from {}:{} in {}s", self.host, self.port, TIMEOUT.as_secs() * 2)),
        }
    }
}

/// Mail server settings as the panel sends them. A missing password keeps the stored one.
#[derive(Debug, Deserialize)]
pub struct SmtpInput {
    pub host: Option<String>,
    pub port: Option<u16>,
    pub security: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub from_address: Option<String>,
    pub from_name: Option<String>,
}

/// Settings checked and trimmed, ready to store. `password`: `None` keeps the stored
/// one, `Some(None)` clears it.
pub struct Checked {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: Option<String>,
    pub password: Option<Option<String>>,
    pub from_address: String,
    pub from_name: Option<String>,
}

fn opt(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

impl SmtpInput {
    pub fn check(&self) -> ApiResult<Checked> {
        let host = opt(self.host.as_deref()).ok_or_else(|| bad("enter the mail server's host name"))?;
        if host.contains(['/', ' ', ':']) && !host.starts_with('[') {
            return Err(bad("enter only the host name, such as smtp.example.com, and the port separately"));
        }
        let security = Security::parse(self.security.as_deref().unwrap_or("starttls"))
            .ok_or_else(|| bad("security must be starttls, tls or none"))?;
        let port = self.port.filter(|p| *p > 0).unwrap_or(security.default_port());
        let from_address =
            opt(self.from_address.as_deref()).ok_or_else(|| bad("enter the address mail is sent from"))?;
        address(&from_address).map_err(bad)?;
        let username = opt(self.username.as_deref());
        let password = self.password.as_deref().map(|p| Some(p.to_string()).filter(|p| !p.is_empty()));
        Ok(Checked {
            host,
            port,
            security,
            username,
            password,
            from_address,
            from_name: opt(self.from_name.as_deref()),
        })
    }
}

type Row = (String, i32, String, Option<String>, Option<Vec<u8>>, String, Option<String>);

fn from_row(st: &AppState, (host, port, security, username, pw, from_address, from_name): Row) -> anyhow::Result<Smtp> {
    Ok(Smtp {
        host,
        port: port as u16,
        security: Security::parse(&security).unwrap_or(Security::StartTls),
        username,
        password: pw.map(|p| st.crypto.open_string(&p)).transpose()?,
        from_address,
        from_name,
    })
}

/// The system mail server, when one is set up.
pub async fn system(st: &AppState) -> anyhow::Result<Option<Smtp>> {
    let row: Option<Row> =
        sqlx::query_as("SELECT host, port, security, username, password_enc, from_address, from_name FROM system_smtp")
            .fetch_optional(&st.db)
            .await?;
    row.map(|r| from_row(st, r)).transpose()
}

pub async fn system_configured(st: &AppState) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM system_smtp)").fetch_one(&st.db).await.unwrap_or(false)
}

/// Where a mailbox is read over IMAP, with the login its mail server sends with.
#[derive(Debug, Clone)]
pub struct Imap {
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub password: String,
}

/// An organization's mail server, with the recipients it allows and, when agents may
/// read its mailbox, where that is.
pub struct Server {
    pub name: String,
    pub smtp: Smtp,
    pub allowed: Vec<String>,
    pub imap: Option<Imap>,
}

#[derive(sqlx::FromRow)]
struct ServerRow {
    name: String,
    allowed_recipients: Vec<String>,
    host: String,
    port: i32,
    security: String,
    username: Option<String>,
    password_enc: Option<Vec<u8>>,
    from_address: String,
    from_name: Option<String>,
    imap_host: Option<String>,
    imap_port: Option<i32>,
    imap_security: Option<String>,
}

pub async fn server(st: &AppState, id: Uuid) -> anyhow::Result<Option<Server>> {
    let row: Option<ServerRow> = sqlx::query_as(
        "SELECT name, allowed_recipients, host, port, security, username, password_enc, from_address, from_name,
                imap_host, imap_port, imap_security
             FROM mail_servers WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some(r) = row else { return Ok(None) };
    let smtp = from_row(st, (r.host, r.port, r.security, r.username, r.password_enc, r.from_address, r.from_name))?;
    let imap = match (r.imap_host, &smtp.username, &smtp.password) {
        (Some(host), Some(user), Some(pw)) => {
            let security = r.imap_security.as_deref().and_then(Security::parse).unwrap_or(Security::Tls);
            Some(Imap {
                host,
                port: r.imap_port.map(|p| p as u16).unwrap_or(security.imap_port()),
                security,
                username: user.clone(),
                password: pw.clone(),
            })
        }
        _ => None,
    };
    Ok(Some(Server { name: r.name, allowed: r.allowed_recipients, smtp, imap }))
}

/// Normalized allow-list entries: lower case, `a@b.com` or a domain `b.com`.
pub fn normalize_allowed(list: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for e in list {
        let e = e.trim().trim_start_matches("*.").trim_start_matches('@').to_lowercase();
        if e.is_empty() {
            continue;
        }
        if e.contains('@') {
            address(&e)?;
        } else if !e.contains('.') || e.contains([' ', '/', ':']) {
            return Err(format!("{e:?} is neither an email address nor a domain"));
        }
        if !out.contains(&e) {
            out.push(e);
        }
    }
    Ok(out)
}

/// Whether `addr` may receive mail under an allow-list (empty allows everything). A
/// domain also allows its subdomains.
pub fn allowed(list: &[String], addr: &str) -> bool {
    if list.is_empty() {
        return true;
    }
    let Ok(a) = address(addr.trim().rsplit_once('<').map_or(addr, |(_, r)| r.trim_end_matches('>'))) else {
        return false;
    };
    let full = a.to_string().to_lowercase();
    let domain = a.domain().to_lowercase();
    list.iter().any(|e| if e.contains('@') { *e == full } else { domain == *e || domain.ends_with(&format!(".{e}")) })
}

/// The language of mail the server writes to a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ko,
}

/// From the Accept-Language of the person's own request.
pub fn lang(headers: &axum::http::HeaderMap) -> Lang {
    let v = headers.get(axum::http::header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()).unwrap_or("");
    if v.trim_start().to_lowercase().starts_with("ko") {
        Lang::Ko
    } else {
        Lang::En
    }
}

pub fn reset_mail(lang: Lang, name: &str, link: &str) -> (String, String) {
    match lang {
        Lang::Ko => (
            "Genesis X 비밀번호 재설정".into(),
            format!(
                "{name}님,\n\n아래 링크에서 Genesis X 비밀번호를 새로 정하세요. 링크는 1시간 동안 한 번만 쓸 수 있습니다.\n\n{link}\n\n비밀번호 재설정을 요청하지 않았다면 이 메일은 무시하세요. 비밀번호는 바뀌지 않습니다.\n"
            ),
        ),
        Lang::En => (
            "Reset your Genesis X password".into(),
            format!(
                "Hi {name},\n\nSet a new Genesis X password at the link below. It works once, for one hour.\n\n{link}\n\nIf you did not ask to reset your password, ignore this email; your password stays the same.\n"
            ),
        ),
    }
}

pub fn invite_mail(lang: Lang, inviter: &str, org: &str, link: &str) -> (String, String) {
    match lang {
        Lang::Ko => (
            format!("{inviter}님이 Genesis X의 {org}에 초대했습니다"),
            format!(
                "{inviter}님이 Genesis X 조직 {org}에 초대했습니다.\n\n아래 링크에서 계정을 만들면 바로 참여합니다. 링크는 7일 동안 쓸 수 있습니다.\n\n{link}\n"
            ),
        ),
        Lang::En => (
            format!("{inviter} invited you to {org} on Genesis X"),
            format!(
                "{inviter} invited you to the {org} organization on Genesis X.\n\nCreate your account at the link below to join. The link works for 7 days.\n\n{link}\n"
            ),
        ),
    }
}

pub fn test_mail(lang: Lang, server: &str) -> (String, String) {
    match lang {
        Lang::Ko => (
            "Genesis X 테스트 메일".into(),
            format!(
                "{server}을(를) 통해 Genesis X가 보낸 테스트 메일입니다. 이 메일을 받았다면 SMTP 설정이 맞습니다.\n"
            ),
        ),
        Lang::En => (
            "Genesis X test email".into(),
            format!("This is a test email Genesis X sent through {server}. If you got it, the SMTP settings work.\n"),
        ),
    }
}

/// A link into the panel at its public URL.
pub fn link(st: &AppState, path_and_query: &str) -> String {
    format!("{}{}", st.cfg.public_url.trim_end_matches('/'), path_and_query)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_list() {
        let l =
            normalize_allowed(&["Example.com".into(), "@corp.io".into(), "Boss@Other.org".into(), " ".into()]).unwrap();
        assert_eq!(l, vec!["example.com", "corp.io", "boss@other.org"]);
        assert!(allowed(&l, "a@example.com"));
        assert!(allowed(&l, "a@mail.example.com"));
        assert!(allowed(&l, "Kim <a@corp.io>"));
        assert!(allowed(&l, "boss@other.org"));
        assert!(!allowed(&l, "other@other.org"));
        assert!(!allowed(&l, "a@notexample.com"));
        assert!(!allowed(&l, "not an address"));
        assert!(allowed(&[], "anyone@anywhere.net"));
        assert!(normalize_allowed(&["localhost".into()]).is_err());
    }

    #[test]
    fn input_defaults() {
        let i = SmtpInput {
            host: Some(" smtp.example.com ".into()),
            port: None,
            security: Some("tls".into()),
            username: Some("".into()),
            password: Some("".into()),
            from_address: Some("bot@example.com".into()),
            from_name: None,
        };
        let c = i.check().unwrap();
        assert_eq!((c.host.as_str(), c.port, c.security), ("smtp.example.com", 465, Security::Tls));
        assert_eq!(c.username, None);
        assert_eq!(c.password, Some(None));
        let bad = SmtpInput { host: Some("smtp://x".into()), ..i };
        assert!(bad.check().is_err());
    }

    #[tokio::test]
    async fn builds_messages() {
        let s = Smtp {
            host: "127.0.0.1".into(),
            port: 1,
            security: Security::None,
            username: None,
            password: None,
            from_address: "bot@example.com".into(),
            from_name: Some("Bot".into()),
        };
        // Bad recipients fail before connecting.
        let m = Outgoing { to: vec!["nope".into()], subject: "s".into(), text: "t".into(), ..Default::default() };
        assert!(s.send(&m).await.unwrap_err().contains("not an email address"));
        assert!(s.send(&Outgoing::default()).await.is_err());
    }
}
