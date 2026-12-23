//! The connection to the browser: commands and their answers, and what the browser tells
//! in between (dialogs, page loads, console messages, requests, downloads), which a task
//! reads as it comes. WebDriver BiDi and the Chrome DevTools Protocol both send
//! `{id, method, params}`, answer with the id, and tell events as `{method, params}`.
use futures::{stream::SplitSink, SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex as StdMutex},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{oneshot, watch, Mutex},
};
use tokio_tungstenite::{
    tungstenite::{self, Message},
    MaybeTlsStream, WebSocketStream,
};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Lines kept of the console, and requests kept.
const MAX_LOG: usize = 200;
const MAX_REQUESTS: usize = 500;
/// Ids of the commands the reader task sends itself; nobody waits for their answers.
/// Chromium takes ids of 32 bits only.
const OWN_IDS: u64 = 1 << 30;

/// The browser connection is gone (the browser exited or crashed): the session must be
/// dropped and a new one started.
#[derive(Debug)]
pub struct Disconnected(pub String);

impl std::fmt::Display for Disconnected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "browser connection closed: {}", self.0)
    }
}

impl std::error::Error for Disconnected {}

/// The tab was closed while the browser kept running: use another tab.
#[derive(Debug)]
pub struct TabGone;

impl std::fmt::Display for TabGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the browser tab was closed")
    }
}

impl std::error::Error for TabGone {}

/// The page opened a dialog and stands still until someone answers it.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    /// `confirm` or `prompt`; alerts are closed as they open.
    pub kind: String,
    pub message: String,
    pub default: String,
    /// The browsing context (BiDi) or session (CDP) it is answered in.
    pub at: String,
}

impl std::fmt::Display for Dialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The page is waiting on a {} dialog: {:?}.", self.kind, self.message)?;
        if !self.default.is_empty() {
            write!(f, " It suggests {:?}.", self.default)?;
        }
        write!(
            f,
            " Answer it with action dialog (accept true or false{}) before anything else.",
            if self.kind == "prompt" { ", and text" } else { "" }
        )
    }
}

impl std::error::Error for Dialog {}

/// What the browser told since the session began.
#[derive(Default)]
pub struct Events {
    /// Things that happened to tell the agent with the next result.
    pub notices: Vec<String>,
    pub console: VecDeque<String>,
    pub requests: VecDeque<String>,
    /// Tabs (BiDi contexts, CDP sessions) that wait for another page: from the start of a
    /// navigation until the new document is there, which then tells itself how far it is.
    /// With the address they wait for.
    pub loading: HashMap<String, String>,
    /// A dialog opened since this was last cleared.
    pub prompted: bool,
    /// CDP: requests by id, until their answer comes.
    pending: HashMap<String, (String, String)>,
    /// CDP: downloads by id, with their file names.
    downloads: HashMap<String, String>,
}

fn keep(log: &mut VecDeque<String>, line: String, max: usize) {
    if log.len() >= max {
        log.pop_front();
    }
    log.push_back(line);
}

fn cut(s: &str, max: usize) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    one.chars().take(max).collect::<String>() + "…"
}

/// What an event asks for besides being noted.
#[derive(Debug, PartialEq)]
enum Then {
    Nothing,
    Open(Dialog),
    Closed,
    /// A command to send at once.
    Send(Value),
}

impl Events {
    /// Takes in one event, of either protocol.
    fn take(&mut self, v: &Value) -> Then {
        let p = &v["params"];
        let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
        let session = v["sessionId"].as_str().unwrap_or("").to_string();
        match v["method"].as_str().unwrap_or("") {
            // --- WebDriver BiDi
            "browsingContext.userPromptOpened" => {
                let close = json!({ "method": "browsingContext.handleUserPrompt", "params": { "context": p["context"], "accept": true } });
                return self.dialog(s("type"), s("message"), s("defaultValue"), s("context"), close);
            }
            "browsingContext.userPromptClosed" => return Then::Closed,
            "browsingContext.navigationStarted" => {
                self.loading.insert(s("context"), s("url"));
            }
            "browsingContext.navigationCommitted"
            | "browsingContext.domContentLoaded"
            | "browsingContext.load"
            | "browsingContext.navigationAborted"
            | "browsingContext.navigationFailed"
            | "browsingContext.fragmentNavigated"
            | "browsingContext.contextDestroyed" => {
                self.loading.remove(&s("context"));
            }
            "browsingContext.downloadWillBegin" => {
                self.loading.remove(&s("context"));
                self.notices.push(format!("A download began: {}", cut(&s("suggestedFilename"), 200)));
            }
            "browsingContext.downloadEnd" => {
                self.notices.push(match p["filepath"].as_str() {
                    Some(f) if s("status") == "complete" => format!("Downloaded to {f}"),
                    _ => format!("A download did not finish ({}): {}", s("status"), cut(&s("url"), 200)),
                });
            }
            "log.entryAdded" => {
                let kind = if s("type") == "javascript" { "uncaught".to_string() } else { s("level") };
                let at = &p["stackTrace"]["callFrames"][0];
                let at = match at["url"].as_str().filter(|u| !u.is_empty()) {
                    Some(u) => format!(" ({}:{})", cut(u, 120), at["lineNumber"].as_u64().unwrap_or(0) + 1),
                    None => String::new(),
                };
                keep(&mut self.console, format!("{kind}: {}{at}", cut(&s("text"), 1000)), MAX_LOG);
            }
            "network.responseCompleted" => {
                let r = &p["response"];
                let line = format!(
                    "{} {} {} {}",
                    p["request"]["method"].as_str().unwrap_or("GET"),
                    r["status"].as_u64().unwrap_or(0),
                    cut(p["request"]["url"].as_str().unwrap_or(""), 300),
                    r["mimeType"].as_str().unwrap_or("").split(';').next().unwrap_or("")
                );
                keep(&mut self.requests, line.trim_end().to_string(), MAX_REQUESTS);
            }
            "network.fetchError" => {
                let line = format!(
                    "{} failed {} {}",
                    p["request"]["method"].as_str().unwrap_or("GET"),
                    cut(p["request"]["url"].as_str().unwrap_or(""), 300),
                    s("errorText")
                );
                keep(&mut self.requests, line, MAX_REQUESTS);
            }
            // --- Chrome DevTools Protocol
            "Page.javascriptDialogOpening" => {
                let close = json!({ "method": "Page.handleJavaScriptDialog", "params": { "accept": true }, "sessionId": session });
                return self.dialog(s("type"), s("message"), s("defaultPrompt"), session, close);
            }
            "Page.javascriptDialogClosed" => return Then::Closed,
            "Page.frameStartedNavigating" => {
                self.loading.insert(session, s("url"));
            }
            "Page.frameNavigated"
            | "Page.domContentEventFired"
            | "Page.loadEventFired"
            | "Page.navigatedWithinDocument"
            | "Page.frameStoppedLoading"
            | "Page.frameClearedScheduledNavigation" => {
                self.loading.remove(&session);
            }
            "Runtime.consoleAPICalled" => {
                let text: Vec<String> = p["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| match &a["value"] {
                        Value::Null => a["description"].as_str().or(a["type"].as_str()).unwrap_or("").to_string(),
                        Value::String(s) => s.clone(),
                        v => v.to_string(),
                    })
                    .collect();
                keep(&mut self.console, format!("{}: {}", s("type"), cut(&text.join(" "), 1000)), MAX_LOG);
            }
            "Runtime.exceptionThrown" => {
                let d = &p["exceptionDetails"];
                let text = d["exception"]["description"].as_str().or(d["text"].as_str()).unwrap_or("exception");
                keep(&mut self.console, format!("uncaught: {}", cut(text, 1000)), MAX_LOG);
            }
            "Log.entryAdded" => {
                let e = &p["entry"];
                let line = format!(
                    "{}: {} {}",
                    e["level"].as_str().unwrap_or("info"),
                    cut(e["text"].as_str().unwrap_or(""), 1000),
                    cut(e["url"].as_str().unwrap_or(""), 200)
                );
                keep(&mut self.console, line.trim_end().to_string(), MAX_LOG);
            }
            "Network.requestWillBeSent" => {
                if self.pending.len() > MAX_REQUESTS {
                    self.pending.clear();
                }
                let r = &p["request"];
                let what =
                    (r["method"].as_str().unwrap_or("GET").to_string(), cut(r["url"].as_str().unwrap_or(""), 300));
                self.pending.insert(s("requestId"), what);
            }
            "Network.responseReceived" => {
                if let Some((method, url)) = self.pending.remove(&s("requestId")) {
                    let r = &p["response"];
                    let line = format!(
                        "{method} {} {url} {}",
                        r["status"].as_u64().unwrap_or(0),
                        r["mimeType"].as_str().unwrap_or("")
                    );
                    keep(&mut self.requests, line.trim_end().to_string(), MAX_REQUESTS);
                }
            }
            "Network.loadingFailed" => {
                if let Some((method, url)) = self.pending.remove(&s("requestId")) {
                    keep(&mut self.requests, format!("{method} failed {url} {}", s("errorText")), MAX_REQUESTS);
                }
            }
            "Browser.downloadWillBegin" => {
                let name = cut(&s("suggestedFilename"), 200);
                self.notices.push(format!("A download began: {name}"));
                self.downloads.insert(s("guid"), name);
            }
            "Browser.downloadProgress" if s("state") != "inProgress" => {
                let name = self.downloads.remove(&s("guid")).unwrap_or_default();
                self.notices.push(match p["filePath"].as_str() {
                    Some(f) if s("state") == "completed" => format!("Downloaded to {f}"),
                    _ if s("state") == "completed" => format!("Downloaded {name} to the Downloads folder"),
                    _ => format!("The download of {name} was cancelled"),
                });
            }
            _ => {}
        }
        Then::Nothing
    }

    /// A dialog the page opened. An alert only has one answer, so it is given (`close`) and
    /// the agent told what it said; leaving a page the agent chose to leave likewise.
    fn dialog(&mut self, kind: String, message: String, default: String, at: String, close: Value) -> Then {
        self.prompted = true;
        match kind.as_str() {
            "alert" => {
                self.notices.push(format!("The page showed an alert, now closed: {:?}", cut(&message, 1000)));
                Then::Send(close)
            }
            "beforeunload" => Then::Send(close),
            _ => Then::Open(Dialog { kind, message: cut(&message, 1000), default: cut(&default, 200), at }),
        }
    }
}

type Waiting = Arc<StdMutex<Option<HashMap<u64, oneshot::Sender<Value>>>>>;
type Sink = Arc<Mutex<SplitSink<Socket, Message>>>;

pub struct Wire {
    sink: Sink,
    /// Commands waiting for their answer; None once the connection is gone.
    waiting: Waiting,
    pub events: Arc<StdMutex<Events>>,
    dialog: watch::Receiver<Option<Dialog>>,
    next_id: u64,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

fn ws_err(e: tungstenite::Error) -> anyhow::Error {
    use tungstenite::Error as E;
    match e {
        E::ConnectionClosed | E::AlreadyClosed | E::Io(_) | E::Protocol(_) => Disconnected(e.to_string()).into(),
        e => e.into(),
    }
}

impl Wire {
    pub fn new(socket: Socket) -> Self {
        let (sink, mut stream) = socket.split();
        let sink: Sink = Arc::new(Mutex::new(sink));
        let waiting: Waiting = Arc::new(StdMutex::new(Some(HashMap::new())));
        let events = Arc::new(StdMutex::new(Events::default()));
        let (open, dialog) = watch::channel(None);
        let reader = tokio::spawn({
            let (sink, waiting, events) = (sink.clone(), waiting.clone(), events.clone());
            async move {
                let mut own = OWN_IDS;
                while let Some(Ok(msg)) = stream.next().await {
                    let Message::Text(t) = msg else { continue };
                    let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                    if let Some(id) = v["id"].as_u64() {
                        let tx = waiting.lock().unwrap().as_mut().and_then(|w| w.remove(&id));
                        if let Some(tx) = tx {
                            let _ = tx.send(v);
                        } else if v.get("error").is_some() {
                            tracing::debug!("not answered: {}", cut(&t, 300));
                        }
                        continue;
                    }
                    let then = events.lock().unwrap().take(&v);
                    if then != Then::Nothing {
                        tracing::debug!("{} -> {then:?}", cut(&t, 300));
                    }
                    match then {
                        Then::Nothing => {}
                        Then::Open(d) => drop(open.send_replace(Some(d))),
                        Then::Closed => drop(open.send_replace(None)),
                        Then::Send(mut cmd) => {
                            own += 1;
                            cmd["id"] = json!(own);
                            let _ = sink.lock().await.send(Message::text(cmd.to_string())).await;
                        }
                    }
                }
                // Whoever still waits hears that the connection is gone.
                *waiting.lock().unwrap() = None;
            }
        });
        Self { sink, waiting, events, dialog, next_id: 1, reader }
    }

    /// The dialog the page waits on, if any.
    pub fn dialog(&self) -> Option<Dialog> {
        self.dialog.borrow().clone()
    }

    /// Waits a moment for the dialog to be gone after it was answered.
    pub async fn dialog_closed(&mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(3), self.dialog.wait_for(Option::is_none)).await;
    }

    /// One command and its result. A page standing still for a dialog answers nothing, so
    /// unless the command works through one (`through`), an open dialog ends the wait.
    pub async fn call(&mut self, mut msg: Value, through: bool) -> anyhow::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let method = msg["method"].as_str().unwrap_or("").to_string();
        tracing::trace!(id, "{}", cut(&msg.to_string(), 300));
        msg["id"] = json!(id);
        let (tx, rx) = oneshot::channel();
        let gone = || anyhow::Error::from(Disconnected("the browser went away".into()));
        self.waiting.lock().unwrap().as_mut().ok_or_else(gone)?.insert(id, tx);
        self.sink.lock().await.send(Message::text(msg.to_string())).await.map_err(ws_err)?;
        let mut dialog = self.dialog.clone();
        let opened = async {
            if through {
                return std::future::pending().await;
            }
            let open = dialog.wait_for(Option::is_some).await.ok().and_then(|d| d.clone());
            match open {
                Some(d) => d,
                None => std::future::pending().await,
            }
        };
        let answer = tokio::select! {
            biased;
            r = rx => r.map_err(|_| gone())?,
            d = opened => {
                self.forget(id);
                return Err(d.into());
            }
            _ = tokio::time::sleep(Duration::from_secs(60)) => {
                self.forget(id);
                anyhow::bail!("{method} timed out");
            }
        };
        tracing::trace!(id, "answered");
        let Some(err) = answer.get("error").filter(|e| !e.is_null()) else {
            return Ok(answer["result"].clone());
        };
        // BiDi: {"error": "no such frame", "message": ...}; CDP: {"error": {"message": ...}}.
        let text = answer["message"].as_str().or(err["message"].as_str()).or(err.as_str()).unwrap_or("browser error");
        if err == "no such frame" || text.starts_with("Session with given id not found") {
            return Err(TabGone.into());
        }
        anyhow::bail!("{method}: {text}")
    }

    fn forget(&self, id: u64) {
        if let Some(w) = self.waiting.lock().unwrap().as_mut() {
            w.remove(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_are_told_and_confirms_wait() {
        let mut e = Events::default();
        let open = |kind: &str| json!({ "method": "browsingContext.userPromptOpened", "params": { "type": kind, "message": "Delete it?", "context": "c1" } });
        let Then::Send(cmd) = e.take(&open("alert")) else { panic!() };
        assert_eq!(cmd["params"], json!({ "context": "c1", "accept": true }));
        assert!(e.notices[0].contains("Delete it?"));
        let Then::Open(d) = e.take(&open("confirm")) else { panic!() };
        assert_eq!((d.kind.as_str(), d.at.as_str()), ("confirm", "c1"));
        assert!(d.to_string().contains("action dialog"));
        let cdp = json!({ "method": "Page.javascriptDialogOpening", "sessionId": "s", "params": { "type": "alert", "message": "hi" } });
        let Then::Send(cmd) = e.take(&cdp) else { panic!() };
        assert_eq!(
            (cmd["method"].as_str(), cmd["sessionId"].as_str()),
            (Some("Page.handleJavaScriptDialog"), Some("s"))
        );
    }

    #[test]
    fn requests_and_console_are_kept_short() {
        let mut e = Events::default();
        for i in 0..MAX_LOG + 5 {
            e.take(&json!({ "method": "log.entryAdded", "params": { "type": "console", "level": "error", "text": format!("n{i}") } }));
        }
        assert_eq!(e.console.len(), MAX_LOG);
        assert_eq!(e.console.back().unwrap(), &format!("error: n{}", MAX_LOG + 4));
        e.take(&json!({ "method": "network.responseCompleted", "params": { "request": { "method": "GET", "url": "https://a/x" }, "response": { "status": 404, "mimeType": "text/html; charset=utf-8" } } }));
        assert_eq!(e.requests.back().unwrap(), "GET 404 https://a/x text/html");
        e.take(&json!({ "method": "Network.requestWillBeSent", "params": { "requestId": "1", "request": { "method": "POST", "url": "https://a/y" } } }));
        e.take(&json!({ "method": "Network.loadingFailed", "params": { "requestId": "1", "errorText": "net::ERR_FAILED" } }));
        assert_eq!(e.requests.back().unwrap(), "POST failed https://a/y net::ERR_FAILED");
    }

    #[test]
    fn a_page_load_is_under_way_until_it_ends() {
        let mut e = Events::default();
        let ev = |m: &str| json!({ "method": m, "params": { "context": "c1" } });
        e.take(&ev("browsingContext.navigationStarted"));
        assert!(e.loading.contains_key("c1"));
        e.take(&ev("browsingContext.load"));
        assert!(e.loading.is_empty());
    }
}
