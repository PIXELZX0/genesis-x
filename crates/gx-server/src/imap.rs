//! Reading a mailbox over IMAP, for agents' `read_email` tool. Each call opens a
//! connection, logs in with the mail server's login, does one thing and logs out.
use crate::mail::{Imap, Security};
use async_imap::{types::Fetch, Client, Session};
use futures::TryStreamExt;
use mail_parser::{Address, AddressList, MessageParser};
use std::{
    fmt,
    pin::Pin,
    sync::{Arc, LazyLock},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_rustls::{client::TlsStream, rustls, TlsConnector};

/// How long one IMAP conversation may take.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The largest message `read` fetches.
pub const MAX_MESSAGE: u32 = 30 << 20;

// ring, like the HTTP and SMTP clients: no C toolchain needed for aws-lc.
#[allow(deprecated)]
static TLS: LazyLock<TlsConnector> = LazyLock::new(|| {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    TlsConnector::from(Arc::new(cfg))
});

/// A connection, encrypted or not.
enum Conn {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl fmt::Debug for Conn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Conn::Plain(_) => "Conn::Plain",
            Conn::Tls(_) => "Conn::Tls",
        })
    }
}

impl AsyncRead for Conn {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Conn::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Conn {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Conn::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_flush(cx),
            Conn::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Conn::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Conn::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

type Imaps = Session<Conn>;

async fn tls(host: &str, tcp: TcpStream) -> Result<Conn, String> {
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| format!("{host:?} is not a host name"))?;
    let s = TLS.connect(name, tcp).await.map_err(|e| format!("TLS with {host}: {e}"))?;
    Ok(Conn::Tls(Box::new(s)))
}

async fn greeting(client: &mut Client<Conn>) -> Result<(), String> {
    match client.read_response().await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err("the server closed the connection before greeting".into()),
        Err(e) => Err(format!("reading the greeting: {e}")),
    }
}

async fn open(c: &Imap) -> Result<Imaps, String> {
    let tcp = TcpStream::connect((c.host.as_str(), c.port))
        .await
        .map_err(|e| format!("cannot reach {}:{}: {e}", c.host, c.port))?;
    let client = match c.security {
        Security::Tls => {
            let mut client = Client::new(tls(&c.host, tcp).await?);
            greeting(&mut client).await?;
            client
        }
        Security::StartTls => {
            let mut plain = Client::new(Conn::Plain(tcp));
            greeting(&mut plain).await?;
            plain.run_command_and_check_ok("STARTTLS", None).await.map_err(|e| format!("STARTTLS: {}", reason(e)))?;
            let Conn::Plain(tcp) = plain.into_inner() else { unreachable!("plain before STARTTLS") };
            Client::new(tls(&c.host, tcp).await?)
        }
        Security::None => {
            let mut client = Client::new(Conn::Plain(tcp));
            greeting(&mut client).await?;
            client
        }
    };
    client
        .login(&c.username, &c.password)
        .await
        .map_err(|(e, _)| format!("the mail server refused the login: {}", reason(e)))
}

/// Runs `f` on a logged-in session, within the time limit, and logs out.
async fn with<T, F>(c: &Imap, f: F) -> Result<T, String>
where
    F: for<'s> FnOnce(&'s mut Imaps) -> futures::future::BoxFuture<'s, Result<T, String>>,
{
    tokio::time::timeout(TIMEOUT, async {
        let mut s = open(c).await?;
        let out = f(&mut s).await;
        let _ = s.logout().await;
        out
    })
    .await
    .map_err(|_| format!("the mail server {} took too long", c.host))?
}

/// An IMAP quoted string. Line breaks cannot be quoted, so they are refused.
pub fn quote(s: &str) -> Result<String, String> {
    if s.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("text to search for cannot have line breaks".into());
    }
    Ok(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// A folder name as given; the client quotes it.
fn name(folder: &str) -> Result<String, String> {
    if folder.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("folder names have no line breaks".into());
    }
    Ok(folder.to_string())
}

/// What the server said, without the client's wrapping: `NO`/`BAD` responses carry
/// the server's own words.
fn reason(e: async_imap::error::Error) -> String {
    use async_imap::error::Error;
    match e {
        Error::No(s) | Error::Bad(s) => match s.split_once("information: Some(\"") {
            Some((_, rest)) => rest.rsplit_once("\")").map_or(rest, |(i, _)| i).replace("\\\"", "\""),
            None => s,
        },
        e => e.to_string(),
    }
}

/// What `list` looks for. Empty fields match everything.
#[derive(Debug, Default, Clone)]
pub struct Query {
    pub folder: String,
    pub unread: bool,
    pub from: Option<String>,
    pub subject: Option<String>,
    pub text: Option<String>,
    pub since: Option<chrono::NaiveDate>,
    pub limit: usize,
}

impl Query {
    /// The `UID SEARCH` criteria.
    pub fn criteria(&self) -> Result<String, String> {
        let mut c = Vec::new();
        if self.unread {
            c.push("UNSEEN".to_string());
        }
        for (key, v) in [("FROM", &self.from), ("SUBJECT", &self.subject), ("TEXT", &self.text)] {
            if let Some(v) = v.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
                c.push(format!("{key} {}", quote(v)?));
            }
        }
        if let Some(d) = self.since {
            c.push(format!("SINCE {}", d.format("%-d-%b-%Y")));
        }
        let all = if c.is_empty() { "ALL".to_string() } else { c.join(" ") };
        let ascii = [&self.from, &self.subject, &self.text].iter().all(|v| v.as_deref().unwrap_or("").is_ascii());
        Ok(if ascii { all } else { format!("CHARSET UTF-8 {all}") })
    }
}

/// One message in a listing.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Summary {
    pub uid: u32,
    pub date: Option<String>,
    pub from: String,
    pub subject: String,
    pub seen: bool,
    pub size: u32,
}

/// Addresses as `Name <a@b.com>`, joined with commas.
pub fn addresses(list: Option<AddressList<'_>>) -> String {
    let Some(list) = list else { return String::new() };
    let mut out = Vec::new();
    for a in list.iter() {
        let boxes: Vec<_> = match a {
            Address::Mailbox(m) => vec![m],
            Address::Group(g) => g.mailboxes().collect(),
        };
        for m in boxes {
            match (m.name().filter(|n| !n.is_empty()), m.address()) {
                (Some(n), Some(a)) => out.push(format!("{n} <{a}>")),
                (None, Some(a)) => out.push(a.to_string()),
                (Some(n), None) => out.push(n.to_string()),
                (None, None) => {}
            }
        }
    }
    out.join(", ")
}

fn seen(f: &Fetch) -> bool {
    f.flags().any(|f| matches!(f, async_imap::types::Flag::Seen))
}

/// The mailbox's folders.
pub async fn folders(c: &Imap) -> Result<Vec<String>, String> {
    with(c, |s| {
        Box::pin(async move {
            let names: Vec<_> = s
                .list(Some(""), Some("*"))
                .await
                .map_err(|e| format!("LIST: {}", reason(e)))?
                .try_collect()
                .await
                .map_err(|e| format!("LIST: {}", reason(e)))?;
            Ok(names.iter().map(|n| n.name().to_string()).collect())
        })
    })
    .await
}

/// The newest messages that match, newest first, and how many matched in all.
pub async fn list(c: &Imap, q: &Query) -> Result<(Vec<Summary>, usize), String> {
    let criteria = q.criteria()?;
    let folder = name(&q.folder)?;
    let limit = q.limit;
    with(c, move |s| {
        Box::pin(async move {
            s.examine(&folder).await.map_err(|e| format!("cannot open folder {folder:?}: {}", reason(e)))?;
            let mut uids: Vec<u32> =
                s.uid_search(&criteria).await.map_err(|e| format!("search: {}", reason(e)))?.into_iter().collect();
            uids.sort_unstable_by(|a, b| b.cmp(a));
            let total = uids.len();
            uids.truncate(limit);
            if uids.is_empty() {
                return Ok((vec![], total));
            }
            let set = uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            let fetched: Vec<Fetch> = s
                .uid_fetch(&set, "(UID FLAGS RFC822.SIZE INTERNALDATE BODY.PEEK[HEADER])")
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?
                .try_collect()
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?;
            let parser = MessageParser::new();
            let mut out: Vec<Summary> = fetched
                .iter()
                .filter_map(|f| {
                    let uid = f.uid?;
                    let head = f.header().and_then(|h| parser.parse_headers(h));
                    let date = head
                        .as_ref()
                        .and_then(|h| h.date())
                        .map(|d| d.to_rfc3339())
                        .or_else(|| f.internal_date().map(|d| d.to_rfc3339()));
                    Some(Summary {
                        uid,
                        date,
                        from: head.as_ref().map(|h| addresses(h.from())).unwrap_or_default(),
                        subject: head.as_ref().and_then(|h| h.subject().map(String::from)).unwrap_or_default(),
                        seen: seen(f),
                        size: f.size.unwrap_or(0),
                    })
                })
                .collect();
            out.sort_unstable_by(|a, b| b.uid.cmp(&a.uid));
            Ok((out, total))
        })
    })
    .await
}

/// A whole message as stored, and whether it had been read before.
pub async fn fetch(c: &Imap, folder: &str, uid: u32, mark_seen: bool) -> Result<(Vec<u8>, bool), String> {
    let folder = name(folder)?;
    with(c, move |s| {
        Box::pin(async move {
            s.select(&folder).await.map_err(|e| format!("cannot open folder {folder:?}: {}", reason(e)))?;
            let head: Vec<Fetch> = s
                .uid_fetch(uid.to_string(), "(UID FLAGS RFC822.SIZE)")
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?
                .try_collect()
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?;
            let f = head
                .iter()
                .find(|f| f.uid == Some(uid))
                .ok_or_else(|| format!("no message with uid {uid} in {folder:?}"))?;
            let was_seen = seen(f);
            if f.size.unwrap_or(0) > MAX_MESSAGE {
                return Err(format!(
                    "message {uid} is {} MB; at most {} MB can be read",
                    f.size.unwrap_or(0) >> 20,
                    MAX_MESSAGE >> 20
                ));
            }
            let body: Vec<Fetch> = s
                .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?
                .try_collect()
                .await
                .map_err(|e| format!("fetch: {}", reason(e)))?;
            let raw = body
                .iter()
                .find(|f| f.uid == Some(uid))
                .and_then(|f| f.body())
                .ok_or_else(|| format!("the server sent no body for message {uid}"))?
                .to_vec();
            if mark_seen && !was_seen {
                store(s, uid, "+FLAGS.SILENT (\\Seen)").await?;
            }
            Ok((raw, was_seen))
        })
    })
    .await
}

async fn store(s: &mut Imaps, uid: u32, what: &str) -> Result<(), String> {
    let _: Vec<Fetch> = s
        .uid_store(uid.to_string(), what)
        .await
        .map_err(|e| format!("store: {}", reason(e)))?
        .try_collect()
        .await
        .map_err(|e| format!("store: {}", reason(e)))?;
    Ok(())
}

/// Marks a message read or unread.
pub async fn mark(c: &Imap, folder: &str, uid: u32, read: bool) -> Result<(), String> {
    let folder = name(folder)?;
    with(c, move |s| {
        Box::pin(async move {
            s.select(&folder).await.map_err(|e| format!("cannot open folder {folder:?}: {}", reason(e)))?;
            store(s, uid, if read { "+FLAGS.SILENT (\\Seen)" } else { "-FLAGS.SILENT (\\Seen)" }).await
        })
    })
    .await
}

/// Checks that the server can be reached and the login works, for the panel's test.
pub async fn check(c: &Imap) -> Result<usize, String> {
    Ok(folders(c).await?.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_search_criteria() {
        let q = Query { folder: "INBOX".into(), limit: 10, ..Default::default() };
        assert_eq!(q.criteria().unwrap(), "ALL");
        let q = Query {
            unread: true,
            from: Some("ann@x.dev".into()),
            subject: Some("say \"hi\"".into()),
            since: chrono::NaiveDate::from_ymd_opt(2026, 3, 5),
            ..q
        };
        assert_eq!(q.criteria().unwrap(), r#"UNSEEN FROM "ann@x.dev" SUBJECT "say \"hi\"" SINCE 5-Mar-2026"#);
        let q = Query { text: Some("견적서".into()), ..Default::default() };
        assert_eq!(q.criteria().unwrap(), "CHARSET UTF-8 TEXT \"견적서\"");
        assert!(quote("a\r\nb").is_err());
        assert!(name("a\nb").is_err());
    }

    #[test]
    fn plain_reasons() {
        let e = async_imap::error::Error::No(
            r#"outcome: Outcome { code: None, information: Some("Mailbox doesn't exist: \"X\"") }"#.into(),
        );
        assert_eq!(reason(e), r#"Mailbox doesn't exist: "X""#);
        assert_eq!(reason(async_imap::error::Error::No("plain".into())), "plain");
    }

    #[test]
    fn formats_addresses() {
        let raw =
            b"From: Ann <ann@x.dev>\r\nTo: bob@y.dev, \"C, D\" <cd@z.dev>\r\nSubject: =?UTF-8?B?7JWI64WV?=\r\n\r\nhi";
        let m = MessageParser::new().parse(&raw[..]).unwrap();
        assert_eq!(addresses(m.from()), "Ann <ann@x.dev>");
        assert_eq!(addresses(m.to()), "bob@y.dev, C, D <cd@z.dev>");
        assert_eq!(m.subject(), Some("안녕"));
    }
}
