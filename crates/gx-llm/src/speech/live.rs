//! What the live transcriptions have in common: opening the provider's socket, and
//! relaying between it and the caller while a [`Protocol`] translates.
use super::*;
use std::time::Duration;
use tokio::time::Instant;

pub(super) type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Longest a provider may take to open a session.
const OPEN_WAIT: Duration = Duration::from_secs(15);
/// Longest the last words may take once the caller is done, however busy the provider.
const FINISH_WAIT: Duration = Duration::from_secs(20);

/// A provider's side of a live transcription. It only translates; [`relay`] does the
/// sending and waiting.
pub(super) trait Protocol {
    /// The provider's name, for errors.
    const NAME: &'static str;
    /// PCM from the caller: what to send for it.
    fn audio(&mut self, pcm: &[u8]) -> Vec<Value>;
    /// End the current segment now.
    fn commit(&mut self) -> Vec<Value>;
    /// No more audio follows.
    fn finish(&mut self) -> Vec<Value>;
    /// A message from the provider, as what the caller gets.
    fn message(&mut self, v: &Value) -> Vec<LiveEvent>;
    /// After [`Protocol::finish`], how much longer to wait for a provider that stays
    /// quiet. Zero once it has sent everything.
    fn patience(&self) -> Duration;
    /// Words the caller has seen as a partial that no final has covered. They are kept
    /// when the session ends without one.
    fn unfinished(&mut self) -> Option<String>;
}

/// Open the socket at `ep`, whose URL may still be `http(s)://`.
pub(super) async fn open(name: &str, ep: &Endpoint) -> Result<Socket, LlmError> {
    let url = ep.url.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    let mut req = url.into_client_request().map_err(|e| LlmError::Config(e.to_string()))?;
    for (k, v) in &ep.headers {
        let name = tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| LlmError::Config(format!("bad header {k}")))?;
        req.headers_mut().insert(name, v.parse().map_err(|_| LlmError::Config("bad API key".into()))?);
    }
    match tokio::time::timeout(OPEN_WAIT, tokio_tungstenite::connect_async(req)).await {
        Err(_) => Err(LlmError::Http(format!("{name} did not answer"))),
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp))) => {
            let status = resp.status().as_u16();
            let body = resp.body().as_deref().map(String::from_utf8_lossy).unwrap_or_default().to_string();
            Err(LlmError::Api { status, message: api_error_message(&body) })
        }
        Ok(Err(e)) => Err(LlmError::Http(e.to_string())),
        Ok(Ok((ws, _))) => Ok(ws),
    }
}

/// Send `setup` and wait until `ready` recognizes the provider's yes. An error it
/// sends instead, such as an unknown model, is returned.
pub(super) async fn set_up(
    name: &str,
    ws: &mut Socket,
    setup: Value,
    ready: fn(&Value) -> bool,
) -> Result<(), LlmError> {
    let wait = async {
        ws.send(WsMessage::text(setup.to_string())).await.map_err(|e| LlmError::Http(e.to_string()))?;
        loop {
            match incoming(ws.next().await) {
                Incoming::Message(v) if ready(&v) => return Ok(()),
                Incoming::Message(v) if !v["error"].is_null() => {
                    return Err(LlmError::Protocol(format!("{name}: {}", api_error_message(&v.to_string()))))
                }
                Incoming::Message(_) | Incoming::Nothing => {}
                Incoming::Closed(why) => return Err(LlmError::Protocol(closed(name, why))),
            }
        }
    };
    tokio::time::timeout(OPEN_WAIT, wait).await.map_err(|_| LlmError::Http(format!("{name} did not answer")))?
}

enum Incoming {
    Message(Value),
    /// A ping, or something that is not JSON.
    Nothing,
    /// Over, with the reason when there is one.
    Closed(Option<String>),
}

fn incoming(msg: Option<Result<WsMessage, tokio_tungstenite::tungstenite::Error>>) -> Incoming {
    let json = |b: &[u8]| serde_json::from_slice(b).map(Incoming::Message).unwrap_or(Incoming::Nothing);
    match msg {
        Some(Ok(WsMessage::Text(t))) => json(t.as_str().as_bytes()),
        // Google sends its JSON in binary messages.
        Some(Ok(WsMessage::Binary(b))) => json(&b),
        Some(Ok(WsMessage::Close(f))) => Incoming::Closed(f.map(|f| f.reason.to_string()).filter(|r| !r.is_empty())),
        Some(Ok(_)) => Incoming::Nothing,
        Some(Err(e)) => Incoming::Closed(Some(e.to_string())),
        None => Incoming::Closed(None),
    }
}

fn closed(name: &str, why: Option<String>) -> String {
    match why {
        Some(why) => format!("{name} closed the session: {why}"),
        None => format!("{name} closed the session"),
    }
}

/// Relay between the caller and the provider until the caller is done and the last
/// words are in, or either goes away.
pub(super) async fn relay<S, P>(ws: S, mut p: P, mut input: mpsc::Receiver<LiveInput>, events: mpsc::Sender<LiveEvent>)
where
    P: Protocol,
    S: futures::Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>>
        + futures::Sink<WsMessage, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin,
{
    let (mut tx, mut rx) = ws.split();
    // Once the caller is done: when to stop at the latest, and when if nothing arrives.
    let mut last_call: Option<Instant> = None;
    let mut quiet_until = Instant::now();
    let mut error = None;
    'session: loop {
        tokio::select! {
            msg = input.recv(), if last_call.is_none() => {
                let out = match msg {
                    Some(LiveInput::Audio(a)) => p.audio(&a),
                    Some(LiveInput::Commit) => p.commit(),
                    None => {
                        last_call = Some(Instant::now() + FINISH_WAIT);
                        p.finish()
                    }
                };
                for v in out {
                    // A broken connection shows on the reading side, with its reason.
                    let _ = tx.send(WsMessage::text(v.to_string())).await;
                }
            }
            msg = rx.next() => match incoming(msg) {
                Incoming::Nothing => continue,
                Incoming::Closed(why) => {
                    // After the caller is done, a session that ends is no failure.
                    error = last_call.is_none().then(|| closed(P::NAME, why));
                    break;
                }
                Incoming::Message(v) => for ev in p.message(&v) {
                    if let LiveEvent::Error { error: e } = ev {
                        error = Some(e);
                        break 'session;
                    }
                    if events.send(ev).await.is_err() {
                        break 'session;
                    }
                },
            },
            _ = tokio::time::sleep_until(quiet_until), if last_call.is_some() => break,
        }
        if let Some(end) = last_call {
            quiet_until = end.min(Instant::now() + p.patience());
        }
    }
    if let Some(text) = p.unfinished().filter(|t| !t.is_empty()) {
        let _ = events.send(LiveEvent::Final { text }).await;
    }
    if let Some(error) = error {
        let _ = events.send(LiveEvent::Error { error }).await;
    }
    let _ = tx.send(WsMessage::Close(None)).await;
}

/// Audio is sent in pieces of at least 100 ms.
pub(super) struct Pieces {
    held: Vec<u8>,
    size: usize,
}

impl Pieces {
    pub(super) fn new(sample_rate: u32) -> Self {
        Self { held: Vec::new(), size: sample_rate as usize / 10 * 2 }
    }
    /// Add audio, and take what is held once it is a piece.
    pub(super) fn add(&mut self, pcm: &[u8]) -> Option<String> {
        self.held.extend_from_slice(pcm);
        if self.held.len() < self.size {
            return None;
        }
        self.rest()
    }
    /// Everything held, base64-encoded; `None` when that is nothing.
    pub(super) fn rest(&mut self) -> Option<String> {
        let held = std::mem::take(&mut self.held);
        (!held.is_empty()).then(|| base64::engine::general_purpose::STANDARD.encode(held))
    }
}
