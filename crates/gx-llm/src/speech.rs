//! Speech to text: ElevenLabs Scribe (recordings and realtime), OpenAI-style
//! `/audio/transcriptions` (OpenCode Zen, OpenAI and Whisper servers), and an offline
//! model for the echo provider.
//!
//! Realtime transcription streams 16-bit little-endian mono PCM in and gets partial
//! text (what the speaker is saying now, revised as they go) and final text (a
//! finished segment, after a pause or a commit) back.
use crate::*;
use base64::Engine;
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as WsMessage};

/// ElevenLabs' API root. Data-residency accounts set a base URL such as
/// `https://api.eu.residency.elevenlabs.io`.
pub(crate) const ELEVENLABS_BASE: &str = "https://api.elevenlabs.io";

/// ElevenLabs' speech-to-text models: Scribe for recordings, the realtime ones for live audio.
const ELEVENLABS_MODELS: &[&str] = &["scribe_v2", "scribe_v2_realtime", "scribe_v3", "scribe_v3_live"];

/// Sample rates ElevenLabs' realtime API takes PCM at.
pub const LIVE_SAMPLE_RATES: &[u32] = &[8000, 16000, 22050, 24000, 44100, 48000];

/// Largest recording one transcription takes (25 MB, OpenAI's limit; Scribe takes more).
pub const MAX_AUDIO_BYTES: usize = 25 << 20;

impl ProviderKind {
    /// Whether the provider transcribes recordings.
    pub fn transcribes(&self) -> bool {
        matches!(self, Self::Elevenlabs | Self::OpencodeZen | Self::OpenaiCompat | Self::Echo)
    }
    /// Whether the provider transcribes live audio as it is spoken.
    pub fn transcribes_live(&self) -> bool {
        matches!(self, Self::Elevenlabs | Self::Echo)
    }
    /// A sensible model for recordings, shown as the default.
    pub fn default_transcription_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Elevenlabs => "scribe_v2",
            Self::OpencodeZen => "gpt-transcribe",
            Self::OpenaiCompat => "whisper-1",
            Self::Echo => "echo",
            _ => return None,
        })
    }
    /// A sensible model for live audio, shown as the default.
    pub fn default_live_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Elevenlabs => "scribe_v2_realtime",
            Self::Echo => "echo",
            _ => return None,
        })
    }
}

/// A recording to transcribe.
#[derive(Debug, Clone)]
pub struct Audio {
    pub bytes: Vec<u8>,
    /// Its MIME type, such as `audio/webm` or `audio/mp4`.
    pub media_type: String,
}

impl Audio {
    /// A file name with an extension that matches the type; some servers go by it.
    fn file_name(&self) -> String {
        let t = self.media_type.split(';').next().unwrap_or("").trim();
        let ext = match t {
            "audio/webm" | "video/webm" => "webm",
            "audio/ogg" | "audio/opus" => "ogg",
            "audio/mp4" | "audio/m4a" | "audio/x-m4a" | "audio/aac" => "m4a",
            "audio/mpeg" | "audio/mp3" => "mp3",
            "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
            "audio/flac" => "flac",
            _ => "bin",
        };
        format!("audio.{ext}")
    }
}

/// What a recording said.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Transcript {
    pub text: String,
    /// The language the provider heard, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// How to open a live transcription.
#[derive(Debug, Clone)]
pub struct LiveOptions {
    pub model: String,
    /// Hz of the PCM the caller sends; one of [`LIVE_SAMPLE_RATES`].
    pub sample_rate: u32,
    /// An ISO-639 code, or `None` to detect the language.
    pub language: Option<String>,
}

/// What the caller sends to a live transcription.
#[derive(Debug, Clone)]
pub enum LiveInput {
    /// 16-bit little-endian mono PCM at the session's sample rate.
    Audio(Vec<u8>),
    /// End the current segment now, without waiting for a pause.
    Commit,
}

/// What a live transcription sends back.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LiveEvent {
    /// The segment being spoken, so far. Each partial replaces the last.
    Partial { text: String },
    /// A finished segment. The next partial starts a new one.
    Final { text: String },
    /// The provider failed; the session ends after this.
    Error { error: String },
}

/// An open live transcription. Send audio on `input`; drop it to finish, after which
/// the last segment arrives on `events` and the channel closes.
pub struct LiveTranscriber {
    pub input: mpsc::Sender<LiveInput>,
    pub events: mpsc::Receiver<LiveEvent>,
}

/// How long the last segment may take to arrive after the caller is done.
const FINISH_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

impl Provider {
    /// Transcribe a recording with `model`.
    pub async fn transcribe(&self, model: &str, audio: Audio, language: Option<&str>) -> Result<Transcript, LlmError> {
        if !self.kind.transcribes() {
            return Err(LlmError::Config(format!("{} does not offer speech to text", self.kind.as_str())));
        }
        if audio.bytes.is_empty() {
            return Err(LlmError::Config("the recording is empty".into()));
        }
        if audio.bytes.len() > MAX_AUDIO_BYTES {
            return Err(LlmError::Config(format!("recordings may be at most {} MB", MAX_AUDIO_BYTES >> 20)));
        }
        let language = language.map(str::trim).filter(|l| !l.is_empty());
        let http = Self::http();
        match self.kind {
            ProviderKind::Echo => Ok(Transcript { text: echo_transcript(&audio.bytes), language: language.map(String::from) }),
            ProviderKind::Elevenlabs => {
                let mut form = Multipart::new();
                form.text("model_id", model);
                if let Some(l) = language {
                    form.text("language_code", l);
                }
                form.text("tag_audio_events", "false");
                form.file("file", &audio.file_name(), &audio.media_type, &audio.bytes);
                let ep = self.elevenlabs("/v1/speech-to-text")?;
                let v = form.send(&http, &ep).await?;
                Ok(Transcript {
                    text: v["text"].as_str().unwrap_or_default().trim().to_string(),
                    language: v["language_code"].as_str().map(String::from),
                })
            }
            kind => {
                let g = gateway(kind).expect("remaining transcribing kinds are gateways");
                let ep = Endpoint::new(format!("{}{}/audio/transcriptions", self.root(&g)?, g.chat)).bearer(self.key());
                let ep = self.gateway_headers(ep, None);
                let mut form = Multipart::new();
                form.text("model", model);
                form.text("response_format", "json");
                if let Some(l) = language {
                    form.text("language", l);
                }
                form.file("file", &audio.file_name(), &audio.media_type, &audio.bytes);
                let v = form.send(&http, &ep).await?;
                Ok(Transcript {
                    text: v["text"].as_str().unwrap_or_default().trim().to_string(),
                    language: v["language"].as_str().map(String::from),
                })
            }
        }
    }

    /// The speech-to-text models the provider offers, for the panel's suggestions.
    pub async fn transcription_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(match self.kind {
            ProviderKind::Elevenlabs => ELEVENLABS_MODELS.iter().map(|m| m.to_string()).collect(),
            ProviderKind::OpencodeZen => {
                let g = gateway(self.kind).expect("OpenCode Zen is a gateway");
                let ep = Endpoint::new(format!("{}{}", self.root(&g)?, g.models)).bearer(self.key());
                let v = json_body(send_with_retry(ep.get(&Self::http())).await?).await?;
                embed::typed_ids(&v, "transcription")
            }
            kind => kind.default_transcription_model().map(|m| vec![m.to_string()]).unwrap_or_default(),
        })
    }

    /// Open a live transcription.
    pub async fn transcribe_live(&self, opts: LiveOptions) -> Result<LiveTranscriber, LlmError> {
        if !self.kind.transcribes_live() {
            return Err(LlmError::Config(format!("{} does not transcribe live audio", self.kind.as_str())));
        }
        if !LIVE_SAMPLE_RATES.contains(&opts.sample_rate) {
            return Err(LlmError::Config(format!("sample rate must be one of {LIVE_SAMPLE_RATES:?}")));
        }
        let (in_tx, in_rx) = mpsc::channel(64);
        let (ev_tx, ev_rx) = mpsc::channel(64);
        match self.kind {
            ProviderKind::Echo => {
                tokio::spawn(echo_live(opts.sample_rate, in_rx, ev_tx));
            }
            _ => {
                let ws = self.elevenlabs_socket(&opts).await?;
                tokio::spawn(elevenlabs_live(ws, opts.sample_rate, in_rx, ev_tx));
            }
        }
        Ok(LiveTranscriber { input: in_tx, events: ev_rx })
    }

    fn elevenlabs(&self, path: &str) -> Result<Endpoint, LlmError> {
        let key = self.key().ok_or_else(|| LlmError::Config("ElevenLabs API key missing".into()))?;
        let root = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(ELEVENLABS_BASE);
        Ok(Endpoint::new(format!("{}{path}", root.trim_end_matches('/'))).header("xi-api-key", key))
    }

    async fn elevenlabs_socket(
        &self,
        opts: &LiveOptions,
    ) -> Result<tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>, LlmError>
    {
        let ep = self.elevenlabs("/v1/speech-to-text/realtime")?;
        let mut url = ep.url.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
        url.push_str(&format!(
            "?model_id={}&audio_format=pcm_{}&commit_strategy=vad",
            urlencode(&opts.model),
            opts.sample_rate
        ));
        if let Some(l) = opts.language.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
            url.push_str(&format!("&language_code={}", urlencode(l)));
        }
        let mut req = url.into_client_request().map_err(|e| LlmError::Config(e.to_string()))?;
        for (k, v) in &ep.headers {
            req.headers_mut().insert(*k, v.parse().map_err(|_| LlmError::Config("bad API key".into()))?);
        }
        let connect = tokio_tungstenite::connect_async(req);
        match tokio::time::timeout(std::time::Duration::from_secs(15), connect).await {
            Err(_) => Err(LlmError::Http("ElevenLabs did not answer".into())),
            Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp))) => {
                let status = resp.status().as_u16();
                let body = resp.body().as_deref().map(String::from_utf8_lossy).unwrap_or_default().to_string();
                Err(LlmError::Api { status, message: api_error_message(&body) })
            }
            Ok(Err(e)) => Err(LlmError::Http(e.to_string())),
            Ok(Ok((ws, _))) => Ok(ws),
        }
    }
}

/// ElevenLabs' model menu. It has no list of speech-to-text models, so this checks the
/// key by asking for a single-use realtime token (free), then returns the known models.
pub(crate) async fn elevenlabs_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, LlmError> {
    let ep = p.elevenlabs("/v1/single-use-token/realtime_scribe")?;
    json_body(send_with_retry(ep.post(http)).await?).await?;
    Ok(ELEVENLABS_MODELS.iter().map(|m| ModelInfo::bare(*m)).collect())
}

/// Relay between the caller and ElevenLabs' realtime socket.
async fn elevenlabs_live<S>(ws: S, sample_rate: u32, mut input: mpsc::Receiver<LiveInput>, events: mpsc::Sender<LiveEvent>)
where
    S: futures::Stream<Item = Result<WsMessage, tokio_tungstenite::tungstenite::Error>>
        + futures::Sink<WsMessage, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin,
{
    let (mut tx, mut rx) = ws.split();
    // Audio goes out in pieces of at least 100 ms, so a commit can ride on the last one.
    let min_chunk = (sample_rate as usize / 10) * 2;
    let mut pending: Vec<u8> = Vec::new();
    let chunk = |audio: &[u8], commit: bool| {
        WsMessage::text(
            json!({
                "message_type": "input_audio_chunk",
                "audio_base_64": base64::engine::general_purpose::STANDARD.encode(audio),
                "commit": commit,
                "sample_rate": sample_rate,
            })
            .to_string(),
        )
    };
    let mut finishing: Option<tokio::time::Instant> = None;
    loop {
        let deadline = finishing.unwrap_or_else(|| tokio::time::Instant::now() + std::time::Duration::from_secs(86_400));
        tokio::select! {
            msg = input.recv(), if finishing.is_none() => match msg {
                Some(LiveInput::Audio(a)) => {
                    pending.extend_from_slice(&a);
                    if pending.len() >= min_chunk {
                        let out = std::mem::take(&mut pending);
                        if tx.send(chunk(&out, false)).await.is_err() { break; }
                    }
                }
                Some(LiveInput::Commit) => {
                    let out = std::mem::take(&mut pending);
                    if tx.send(chunk(&out, true)).await.is_err() { break; }
                }
                None => {
                    let out = std::mem::take(&mut pending);
                    let _ = tx.send(chunk(&out, true)).await;
                    finishing = Some(tokio::time::Instant::now() + FINISH_WAIT);
                }
            },
            msg = rx.next() => {
                let text = match msg {
                    Some(Ok(WsMessage::Text(t))) => t.to_string(),
                    Some(Ok(WsMessage::Close(f))) => {
                        if finishing.is_none() {
                            let why = f.map(|f| f.reason.to_string()).filter(|r| !r.is_empty());
                            let _ = events.send(LiveEvent::Error { error: why.unwrap_or_else(|| "ElevenLabs closed the session".into()) }).await;
                        }
                        break;
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => {
                        if finishing.is_none() {
                            let _ = events.send(LiveEvent::Error { error: e.to_string() }).await;
                        }
                        break;
                    }
                    None => break,
                };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                match elevenlabs_event(&v) {
                    Some(LiveEvent::Error { .. }) if finishing.is_some() => break,
                    Some(ev @ LiveEvent::Final { .. }) => {
                        if events.send(ev).await.is_err() { break; }
                        // After the caller is done, the last segment is all that was awaited.
                        if finishing.is_some() { break; }
                    }
                    Some(ev @ LiveEvent::Error { .. }) => {
                        let _ = events.send(ev).await;
                        break;
                    }
                    Some(ev) => {
                        if events.send(ev).await.is_err() { break; }
                    }
                    None => {}
                }
            }
            _ = tokio::time::sleep_until(deadline), if finishing.is_some() => break,
        }
    }
    let _ = tx.send(WsMessage::Close(None)).await;
}

/// One message of ElevenLabs' realtime socket, as a [`LiveEvent`] (`None` for the ones
/// the caller does not need).
fn elevenlabs_event(v: &Value) -> Option<LiveEvent> {
    let text = || v["text"].as_str().unwrap_or_default().trim().to_string();
    match v["message_type"].as_str()? {
        "partial_transcript" => Some(LiveEvent::Partial { text: text() }),
        "committed_transcript" => Some(LiveEvent::Final { text: text() }),
        "session_started" | "committed_transcript_with_timestamps" | "warning" | "keyterms_updated" => None,
        // Committing a moment with nothing new in it is not a failure.
        "commit_throttled" | "insufficient_audio_activity" => None,
        t => v["error"].as_str().map(|e| LiveEvent::Error { error: format!("{t}: {e}") }),
    }
}

/// The echo provider's transcript: the bytes themselves when they are text (so tests
/// can "speak" words), otherwise how much audio arrived.
fn echo_transcript(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) if !s.trim().is_empty() && !s.contains('\0') => s.trim().to_string(),
        _ => format!("(echo heard {} bytes of audio)", bytes.len()),
    }
}

/// The echo provider's live transcription: every chunk extends the partial, and a
/// commit (or the end) makes it final. Text bytes are repeated; audio is measured.
async fn echo_live(sample_rate: u32, mut input: mpsc::Receiver<LiveInput>, events: mpsc::Sender<LiveEvent>) {
    let mut segment: Vec<u8> = Vec::new();
    let say = |seg: &[u8]| match std::str::from_utf8(seg) {
        Ok(s) if !s.contains('\0') => s.trim().to_string(),
        _ => format!("(echo heard {:.1} s of audio)", seg.len() as f64 / (2.0 * sample_rate as f64)),
    };
    while let Some(msg) = input.recv().await {
        match msg {
            LiveInput::Audio(a) => {
                segment.extend_from_slice(&a);
                if events.send(LiveEvent::Partial { text: say(&segment) }).await.is_err() {
                    return;
                }
            }
            LiveInput::Commit if !segment.is_empty() => {
                let text = say(&std::mem::take(&mut segment));
                if events.send(LiveEvent::Final { text }).await.is_err() {
                    return;
                }
            }
            LiveInput::Commit => {}
        }
    }
    if !segment.is_empty() {
        let _ = events.send(LiveEvent::Final { text: say(&segment) }).await;
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A `multipart/form-data` body built in memory, so a failed request can be sent again.
struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Multipart {
    fn new() -> Self {
        let n: u64 = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        Self { boundary: format!("gx-{n:x}"), body: Vec::new() }
    }

    fn text(&mut self, name: &str, value: &str) {
        self.body.extend_from_slice(
            format!("--{}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n", self.boundary).as_bytes(),
        );
    }

    fn file(&mut self, name: &str, file_name: &str, media_type: &str, bytes: &[u8]) {
        let media_type = if media_type.trim().is_empty() { "application/octet-stream" } else { media_type };
        self.body.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file_name}\"\r\nContent-Type: {media_type}\r\n\r\n",
                self.boundary
            )
            .as_bytes(),
        );
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
    }

    async fn send(mut self, http: &reqwest::Client, ep: &Endpoint) -> Result<Value, LlmError> {
        self.body.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        let b = ep
            .post(http)
            .header("content-type", format!("multipart/form-data; boundary={}", self.boundary))
            .timeout(std::time::Duration::from_secs(180))
            .body(self.body);
        json_body(send_with_retry(b).await?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo() -> Provider {
        Provider { kind: ProviderKind::Echo, base_url: None, api_key: None, region: None }
    }

    #[test]
    fn kinds() {
        assert!(ProviderKind::Elevenlabs.transcribes_live() && !ProviderKind::Elevenlabs.embeds());
        assert!(!ProviderKind::Elevenlabs.chats());
        assert!(ProviderKind::OpencodeZen.transcribes() && !ProviderKind::OpencodeZen.transcribes_live());
        assert!(!ProviderKind::Anthropic.transcribes());
        assert_eq!(ProviderKind::Elevenlabs.default_live_model(), Some("scribe_v2_realtime"));
        assert_eq!(Audio { bytes: vec![], media_type: "audio/webm;codecs=opus".into() }.file_name(), "audio.webm");
        assert_eq!(Audio { bytes: vec![], media_type: "audio/mp4".into() }.file_name(), "audio.m4a");
    }

    #[tokio::test]
    async fn echo_transcribes() {
        let t = echo().transcribe("echo", Audio { bytes: b"hello there".to_vec(), media_type: "audio/webm".into() }, Some("en")).await.unwrap();
        assert_eq!(t, Transcript { text: "hello there".into(), language: Some("en".into()) });
        let t = echo().transcribe("echo", Audio { bytes: vec![0, 1, 2, 0], media_type: "audio/wav".into() }, None).await.unwrap();
        assert_eq!(t.text, "(echo heard 4 bytes of audio)");
        let anthropic = Provider { kind: ProviderKind::Anthropic, ..echo() };
        assert!(anthropic.transcribe("x", Audio { bytes: vec![1], media_type: String::new() }, None).await.is_err());
    }

    #[tokio::test]
    async fn echo_live_partials_and_finals() {
        let opts = LiveOptions { model: "echo".into(), sample_rate: 16000, language: None };
        let mut live = echo().transcribe_live(opts.clone()).await.unwrap();
        live.input.send(LiveInput::Audio(b"hello ".to_vec())).await.unwrap();
        live.input.send(LiveInput::Audio(b"world".to_vec())).await.unwrap();
        live.input.send(LiveInput::Commit).await.unwrap();
        live.input.send(LiveInput::Audio(vec![0; 32000])).await.unwrap();
        drop(live.input);
        let mut got = Vec::new();
        while let Some(e) = live.events.recv().await {
            got.push(e);
        }
        assert_eq!(
            got,
            vec![
                LiveEvent::Partial { text: "hello".into() },
                LiveEvent::Partial { text: "hello world".into() },
                LiveEvent::Final { text: "hello world".into() },
                LiveEvent::Partial { text: "(echo heard 1.0 s of audio)".into() },
                LiveEvent::Final { text: "(echo heard 1.0 s of audio)".into() },
            ]
        );
        assert!(echo().transcribe_live(LiveOptions { sample_rate: 11025, ..opts }).await.is_err());
    }

    #[test]
    fn elevenlabs_messages() {
        let ev = |v: Value| elevenlabs_event(&v);
        assert_eq!(ev(json!({"message_type":"partial_transcript","text":"hel"})), Some(LiveEvent::Partial { text: "hel".into() }));
        assert_eq!(ev(json!({"message_type":"committed_transcript","text":" hello "})), Some(LiveEvent::Final { text: "hello".into() }));
        assert_eq!(ev(json!({"message_type":"session_started","session_id":"x"})), None);
        assert_eq!(ev(json!({"message_type":"commit_throttled","error":"slow down"})), None);
        assert_eq!(
            ev(json!({"message_type":"auth_error","error":"invalid key"})),
            Some(LiveEvent::Error { error: "auth_error: invalid key".into() })
        );
    }

    #[tokio::test]
    async fn elevenlabs_file_request() {
        let (url, req) = crate::embed::tests::serve_once(r#"{"language_code":"kor","language_probability":0.98,"text":" 안녕하세요 ","words":[]}"#).await;
        let p = Provider { kind: ProviderKind::Elevenlabs, base_url: Some(url), api_key: Some("xi-test".into()), region: None };
        let t = p.transcribe("scribe_v2", Audio { bytes: b"RIFF....".to_vec(), media_type: "audio/wav".into() }, Some("ko")).await.unwrap();
        assert_eq!(t, Transcript { text: "안녕하세요".into(), language: Some("kor".into()) });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/speech-to-text "), "{req}");
        assert!(req.to_ascii_lowercase().contains("xi-api-key: xi-test"));
        assert!(req.contains("name=\"model_id\"\r\n\r\nscribe_v2\r\n"));
        assert!(req.contains("name=\"language_code\"\r\n\r\nko\r\n"));
        assert!(req.contains("filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF....\r\n"));
    }

    /// A stand-in for ElevenLabs' realtime socket: checks the URL and the auth header,
    /// answers each audio chunk with a partial and each commit with a final.
    #[tokio::test]
    async fn elevenlabs_live_relay() {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut seen = String::new();
            let ws = tokio_tungstenite::accept_hdr_async(s, |r: &Request, resp: Response| {
                seen = format!("{} {}", r.uri(), r.headers().get("xi-api-key").and_then(|v| v.to_str().ok()).unwrap_or(""));
                Ok(resp)
            })
            .await
            .unwrap();
            let (mut tx, mut rx) = ws.split();
            tx.send(WsMessage::text(r#"{"message_type":"session_started","session_id":"s"}"#)).await.unwrap();
            let mut heard = 0usize;
            while let Some(Ok(WsMessage::Text(t))) = rx.next().await {
                let v: Value = serde_json::from_str(t.as_str()).unwrap();
                assert_eq!(v["sample_rate"], 16000);
                heard += base64::engine::general_purpose::STANDARD.decode(v["audio_base_64"].as_str().unwrap()).unwrap().len();
                let msg = if v["commit"] == true {
                    json!({"message_type":"committed_transcript","text":format!("{heard} bytes")})
                } else {
                    json!({"message_type":"partial_transcript","text":"…"})
                };
                tx.send(WsMessage::text(msg.to_string())).await.unwrap();
            }
            seen
        });
        let p = Provider { kind: ProviderKind::Elevenlabs, base_url: Some(url), api_key: Some("xi-live".into()), region: None };
        let opts = LiveOptions { model: "scribe_v2_realtime".into(), sample_rate: 16000, language: Some("ko".into()) };
        let mut live = p.transcribe_live(opts).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 3200])).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 100])).await.unwrap();
        drop(live.input);
        let mut got = Vec::new();
        while let Some(e) = live.events.recv().await {
            got.push(e);
        }
        assert_eq!(got, vec![LiveEvent::Partial { text: "…".into() }, LiveEvent::Final { text: "3300 bytes".into() }]);
        let seen = server.await.unwrap();
        assert_eq!(
            seen,
            "/v1/speech-to-text/realtime?model_id=scribe_v2_realtime&audio_format=pcm_16000&commit_strategy=vad&language_code=ko xi-live"
        );
    }
}
