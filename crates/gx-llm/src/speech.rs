//! Speech, both ways; text to speech is in [`tts`].
//!
//! Speech to text. Recordings go to ElevenLabs Scribe, Gemini Transcribe (AI Studio and
//! Vertex AI), Vercel's gateway or an OpenAI-style `/audio/transcriptions` (OpenAI, Groq,
//! OpenRouter, Venice, OpenCode Zen, Coral Bricks, Experiential and Whisper servers); live audio goes to ElevenLabs,
//! OpenAI or Gemini. The echo provider does both offline.
//!
//! Live transcription streams 16-bit little-endian mono PCM in and gets partial
//! text (what the speaker is saying now, revised as they go) and final text (a
//! finished segment, after a pause or a commit) back. Each provider's protocol is a
//! module of its own, and [`live::relay`] runs them all.
mod convert;
pub(crate) mod dashscope;
mod elevenlabs;
mod gemini;
mod live;
mod openai;
mod pcm;
mod tts;

pub use tts::{speakable, Voice, MAX_SPEECH_CHARS};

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

/// Cohere's API root.
pub(crate) const COHERE_BASE: &str = "https://api.cohere.com";

/// The models of providers that only do speech, for their menus. Recordings and live
/// audio first, speech last.
pub(crate) const COHERE_MODELS: &[&str] =
    &["cohere-transcribe-2.0", "cohere-transcribe-2.0-nano", "cohere-transcribe-03-2026"];
pub(crate) const DASHSCOPE_MODELS: &[&str] = &["qwen3-asr-flash", "qwen3-tts-flash", "qwen3-tts-instruct-flash"];

/// ElevenLabs' speech-to-text models: Scribe for recordings, the realtime ones for live audio.
pub(crate) const ELEVENLABS_MODELS: &[&str] = &[
    "scribe_v2",
    "scribe_v2_realtime",
    "scribe_v3",
    "scribe_v3_live",
    "eleven_flash_v2_5",
    "eleven_v4",
    "eleven_v4_turbo",
    "eleven_v3",
    "eleven_multilingual_v2",
];

/// Sample rates live audio may be sent at. Providers that take fewer get it resampled.
pub const LIVE_SAMPLE_RATES: &[u32] = &[8000, 16000, 22050, 24000, 44100, 48000];

/// Largest recording one transcription takes (25 MB, OpenAI's limit; Scribe takes more).
pub const MAX_AUDIO_BYTES: usize = 25 << 20;

impl ProviderKind {
    /// Whether the provider transcribes recordings.
    pub fn transcribes(&self) -> bool {
        matches!(
            self,
            Self::Elevenlabs
                | Self::Openai
                | Self::Groq
                | Self::Gemini
                | Self::Vertex
                | Self::Openrouter
                | Self::Vercel
                | Self::Venice
                | Self::OpencodeZen
                | Self::Coralbricks
                | Self::Experiential
                | Self::OpenaiCompat
                | Self::Cohere
                | Self::Dashscope
                | Self::Echo
        )
    }
    /// Whether the provider transcribes live audio as it is spoken.
    pub fn transcribes_live(&self) -> bool {
        matches!(self, Self::Elevenlabs | Self::Openai | Self::Gemini | Self::Echo)
    }
    /// A sensible model for recordings, shown as the default.
    pub fn default_transcription_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Elevenlabs => "scribe_v2",
            Self::Openai | Self::OpencodeZen | Self::Experiential => "gpt-transcribe",
            Self::Openrouter | Self::Vercel => "openai/gpt-transcribe",
            Self::Gemini | Self::Vertex => "gemini-transcribe-1",
            Self::Groq | Self::Coralbricks => "whisper-large-v3-turbo",
            // Its own default, Parakeet, hears European languages only.
            Self::Venice => "openai/whisper-large-v3",
            Self::OpenaiCompat => "whisper-1",
            Self::Cohere => "cohere-transcribe-2.0",
            Self::Dashscope => "qwen3-asr-flash",
            Self::Echo => "echo",
            _ => return None,
        })
    }
    /// A sensible model for live audio, shown as the default.
    pub fn default_live_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Elevenlabs => "scribe_v2_realtime",
            Self::Openai => "gpt-live-transcribe",
            Self::Gemini => "gemini-transcribe-live-1",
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

impl Transcript {
    fn new(text: String, language: Option<&str>) -> Self {
        Self { text: text.trim().to_string(), language: language.map(String::from) }
    }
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

/// Longest a recording may take to transcribe.
const FILE_WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// `ko` of `ko-KR`.
fn base_language(l: &str) -> String {
    l.split(['-', '_']).next().unwrap_or(l).to_ascii_lowercase()
}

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
            ProviderKind::Echo => {
                Ok(Transcript { text: echo_transcript(&audio.bytes), language: language.map(String::from) })
            }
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
                Ok(Transcript::new(v["text"].as_str().unwrap_or_default().into(), v["language_code"].as_str()))
            }
            ProviderKind::Gemini => gemini::transcribe(&http, self, model, &audio, language).await,
            ProviderKind::Vertex => gemini::transcribe_vertex(&http, self, model, &audio, language).await,
            ProviderKind::Vercel => self.transcribe_vercel(&http, model, &audio, language).await,
            ProviderKind::Cohere => self.transcribe_cohere(&http, model, &audio, language).await,
            ProviderKind::Dashscope => dashscope::transcribe(&http, self, model, &audio, language).await,
            kind => {
                let g = gateway(kind).expect("remaining transcribing kinds are gateways");
                let ep = Endpoint::new(format!("{}{}/audio/transcriptions", self.root(&g)?, g.chat)).bearer(self.key());
                let ep = self.gateway_headers(ep, None);
                let mut form = Multipart::new();
                form.text("model", model);
                form.text("response_format", "json");
                match language {
                    // OpenAI's current model takes a list, and refuses the old field.
                    Some(l) if kind == ProviderKind::Openai && openai::hints_languages(model) => {
                        form.text("languages[]", &base_language(l))
                    }
                    Some(l) => form.text("language", l),
                    None => {}
                }
                form.file("file", &audio.file_name(), &audio.media_type, &audio.bytes);
                let v = form.send(&http, &ep).await?;
                let heard = v["language"].as_str().or_else(|| v["languages"][0]["code"].as_str());
                Ok(Transcript::new(v["text"].as_str().unwrap_or_default().into(), heard))
            }
        }
    }

    /// Vercel's gateway has an endpoint of its own for transcriptions, and passes the
    /// language to each lab under that lab's name for it.
    async fn transcribe_vercel(
        &self,
        http: &reqwest::Client,
        model: &str,
        audio: &Audio,
        language: Option<&str>,
    ) -> Result<Transcript, LlmError> {
        let g = gateway(self.kind).expect("Vercel is a gateway");
        let ep = Endpoint::new(format!("{}/v4/ai/transcription-model", self.root(&g)?))
            .bearer(self.key())
            .header("ai-gateway-protocol-version", "0.0.1")
            .header("ai-transcription-model-specification-version", "4")
            .header("ai-model-id", model);
        let mut body = json!({
            "audio": base64::engine::general_purpose::STANDARD.encode(&audio.bytes),
            "mediaType": audio.media_type.split(';').next().unwrap_or_default().trim(),
        });
        if let Some(options) = language.and_then(|l| vercel_language(model, l)) {
            body["providerOptions"] = options;
        }
        let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
        Ok(Transcript::new(v["text"].as_str().unwrap_or_default().into(), v["language"].as_str()))
    }

    /// Cohere reads fewer formats than browsers and phones record, and wants to be told
    /// the language: `auto` has the 2.0 models find it.
    async fn transcribe_cohere(
        &self,
        http: &reqwest::Client,
        model: &str,
        audio: &Audio,
        language: Option<&str>,
    ) -> Result<Transcript, LlmError> {
        let key = self.key().ok_or_else(|| LlmError::Config("Cohere API key missing".into()))?;
        let root = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(COHERE_BASE);
        let ep = Endpoint::new(format!("{}/v2/audio/transcriptions", root.trim_end_matches('/'))).bearer(Some(key));
        let audio = convert::for_cohere(audio)?;
        if audio.bytes.len() > MAX_AUDIO_BYTES {
            return Err(LlmError::Config("the recording is too long for Cohere (25 MB once converted)".into()));
        }
        let mut form = Multipart::new();
        form.text("model", model);
        form.text("language", &language.map_or_else(|| "auto".into(), base_language));
        form.file("file", &audio.file_name(), &audio.media_type, &audio.bytes);
        let v = form.send(http, &ep).await?;
        Ok(Transcript::new(v["text"].as_str().unwrap_or_default().into(), language))
    }

    /// Open a live transcription.
    pub async fn transcribe_live(&self, opts: LiveOptions) -> Result<LiveTranscriber, LlmError> {
        if !self.kind.transcribes_live() {
            return Err(LlmError::Config(format!("{} does not transcribe live audio", self.kind.as_str())));
        }
        if !LIVE_SAMPLE_RATES.contains(&opts.sample_rate) {
            return Err(LlmError::Config(format!("sample rate must be one of {LIVE_SAMPLE_RATES:?}")));
        }
        let language = opts.language.as_deref().map(str::trim).filter(|l| !l.is_empty());
        let (in_tx, in_rx) = mpsc::channel(64);
        let (ev_tx, ev_rx) = mpsc::channel(64);
        match self.kind {
            ProviderKind::Echo => {
                tokio::spawn(echo_live(opts.sample_rate, in_rx, ev_tx));
            }
            ProviderKind::Openai => {
                let g = gateway(self.kind).expect("OpenAI is a gateway");
                let ep = Endpoint::new(format!("{}{}/realtime?intent=transcription", self.root(&g)?, g.chat));
                let mut ws = live::open("OpenAI", &ep.bearer(self.key())).await?;
                live::set_up("OpenAI", &mut ws, openai::setup(&opts.model, language), openai::ready).await?;
                tokio::spawn(live::relay(ws, openai::Session::new(opts.sample_rate), in_rx, ev_tx));
            }
            ProviderKind::Gemini => {
                let mut ws = live::open("Gemini", &gemini::socket(self)?).await?;
                live::set_up("Gemini", &mut ws, gemini::setup(&opts.model, language), gemini::ready).await?;
                tokio::spawn(live::relay(ws, gemini::Session::new(opts.sample_rate), in_rx, ev_tx));
            }
            _ => {
                let mut ep = self.elevenlabs("/v1/speech-to-text/realtime")?;
                ep.url.push_str(&format!(
                    "?model_id={}&audio_format=pcm_{}&commit_strategy=vad",
                    urlencode(&opts.model),
                    opts.sample_rate
                ));
                if let Some(l) = language {
                    ep.url.push_str(&format!("&language_code={}", urlencode(l)));
                }
                let ws = live::open("ElevenLabs", &ep).await?;
                tokio::spawn(live::relay(ws, elevenlabs::Scribe::new(opts.sample_rate), in_rx, ev_tx));
            }
        }
        Ok(LiveTranscriber { input: in_tx, events: ev_rx })
    }

    fn elevenlabs(&self, path: &str) -> Result<Endpoint, LlmError> {
        let key = self.key().ok_or_else(|| LlmError::Config("ElevenLabs API key missing".into()))?;
        let root = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(ELEVENLABS_BASE);
        Ok(Endpoint::new(format!("{}{path}", root.trim_end_matches('/'))).header("xi-api-key", key))
    }
}

/// ElevenLabs' model menu. It has no list of speech-to-text models, so this checks the
/// key by asking for a single-use realtime token (free), then returns the known models.
pub(crate) async fn elevenlabs_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, LlmError> {
    let ep = p.elevenlabs("/v1/single-use-token/realtime_scribe")?;
    json_body(send_with_retry(ep.post(http)).await?).await?;
    Ok(ELEVENLABS_MODELS.iter().map(|m| ModelInfo::bare(*m)).collect())
}

/// Cohere's and DashScope's menus: check the key, then return the known speech models.
pub(crate) async fn known_models(http: &reqwest::Client, p: &Provider) -> Result<Vec<ModelInfo>, LlmError> {
    let ids = if p.kind == ProviderKind::Cohere {
        let key = p.key().ok_or_else(|| LlmError::Config("Cohere API key missing".into()))?;
        let root = p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(COHERE_BASE);
        let ep = Endpoint::new(format!("{}/v1/models?page_size=1", root.trim_end_matches('/'))).bearer(Some(key));
        send_with_retry(ep.get(http)).await?;
        COHERE_MODELS
    } else {
        dashscope::check_key(http, p).await?;
        DASHSCOPE_MODELS
    };
    Ok(ids.iter().map(|m| ModelInfo::bare(*m)).collect())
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

/// The `providerOptions` that tell a lab behind Vercel's gateway the language; `None`
/// for the ones that detect it.
fn vercel_language(model: &str, l: &str) -> Option<Value> {
    let (lab, name) = model.split_once('/')?;
    let base = base_language(l);
    Some(match lab {
        "openai" if openai::hints_languages(name) => json!({ "openai": { "languages": [base] } }),
        "openai" => json!({ "openai": { "language": base } }),
        "deepgram" => json!({ "deepgram": { "language": l } }),
        "elevenlabs" => json!({ "elevenlabs": { "languageCode": base } }),
        "assemblyai" => json!({ "assemblyai": { "languageCode": base } }),
        "google" => json!({ "google": { "languageCodes": [gemini::locale(l)?] } }),
        _ => return None,
    })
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
        let n: u64 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        Self { boundary: format!("gx-{n:x}"), body: Vec::new() }
    }

    fn text(&mut self, name: &str, value: &str) {
        self.body.extend_from_slice(
            format!("--{}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n", self.boundary)
                .as_bytes(),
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
            .timeout(FILE_WAIT)
            .body(self.body);
        json_body(send_with_retry(b).await?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo() -> Provider {
        Provider { kind: ProviderKind::Echo, base_url: None, api_key: None, region: None, custom: None }
    }

    #[test]
    fn kinds() {
        assert!(ProviderKind::Elevenlabs.transcribes_live() && !ProviderKind::Elevenlabs.embeds());
        assert!(!ProviderKind::Elevenlabs.chats());
        assert!(ProviderKind::OpencodeZen.transcribes() && !ProviderKind::OpencodeZen.transcribes_live());
        for k in ProviderKind::all().filter_map(ProviderKind::parse) {
            assert_eq!(k.transcribes(), k.default_transcription_model().is_some(), "{}", k.as_str());
            assert_eq!(k.transcribes_live(), k.default_live_model().is_some(), "{}", k.as_str());
        }
        assert!(!ProviderKind::Anthropic.transcribes());
        assert_eq!(ProviderKind::Elevenlabs.default_live_model(), Some("scribe_v2_realtime"));
        assert_eq!(Audio { bytes: vec![], media_type: "audio/webm;codecs=opus".into() }.file_name(), "audio.webm");
        assert_eq!(Audio { bytes: vec![], media_type: "audio/mp4".into() }.file_name(), "audio.m4a");
    }

    #[tokio::test]
    async fn echo_transcribes() {
        let t = echo()
            .transcribe("echo", Audio { bytes: b"hello there".to_vec(), media_type: "audio/webm".into() }, Some("en"))
            .await
            .unwrap();
        assert_eq!(t, Transcript { text: "hello there".into(), language: Some("en".into()) });
        let t = echo()
            .transcribe("echo", Audio { bytes: vec![0, 1, 2, 0], media_type: "audio/wav".into() }, None)
            .await
            .unwrap();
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

    #[tokio::test]
    async fn elevenlabs_file_request() {
        let (url, req) = crate::embed::tests::serve_once(
            r#"{"language_code":"kor","language_probability":0.98,"text":" 안녕하세요 ","words":[]}"#,
        )
        .await;
        let p = Provider {
            kind: ProviderKind::Elevenlabs,
            base_url: Some(url),
            api_key: Some("xi-test".into()),
            region: None,
            custom: None,
        };
        let t = p
            .transcribe("scribe_v2", Audio { bytes: b"RIFF....".to_vec(), media_type: "audio/wav".into() }, Some("ko"))
            .await
            .unwrap();
        assert_eq!(t, Transcript { text: "안녕하세요".into(), language: Some("kor".into()) });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/speech-to-text "), "{req}");
        assert!(req.to_ascii_lowercase().contains("xi-api-key: xi-test"));
        assert!(req.contains("name=\"model_id\"\r\n\r\nscribe_v2\r\n"));
        assert!(req.contains("name=\"language_code\"\r\n\r\nko\r\n"));
        assert!(req.contains("filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFF....\r\n"));
    }

    fn provider(kind: ProviderKind, url: String) -> Provider {
        Provider { kind, base_url: Some(url), api_key: Some("k-test".into()), region: None, custom: None }
    }

    fn webm() -> Audio {
        Audio { bytes: b"sound".to_vec(), media_type: "audio/webm;codecs=opus".into() }
    }

    /// The JSON body of a request [`crate::embed::tests::serve_once`] got.
    fn sent_json(req: &str) -> Value {
        serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[tokio::test]
    async fn openai_style_file_requests() {
        for (kind, model, path, field) in [
            (ProviderKind::Openai, "gpt-transcribe", "/v1", "languages[]"),
            (ProviderKind::Openai, "whisper-1", "/v1", "language"),
            (ProviderKind::Groq, "whisper-large-v3-turbo", "/v1", "language"),
            (ProviderKind::Openrouter, "openai/gpt-transcribe", "/v1", "language"),
            (ProviderKind::Venice, "openai/whisper-large-v3", "/v1", "language"),
            (ProviderKind::OpencodeZen, "gpt-transcribe", "/openai/v1", "language"),
            (ProviderKind::Coralbricks, "whisper-large-v3-turbo", "/v1", "language"),
            (ProviderKind::Experiential, "gpt-transcribe", "/v1", "language"),
            (ProviderKind::OpenaiCompat, "whisper-1", "", "language"),
        ] {
            let (url, req) = crate::embed::tests::serve_once(r#"{"text":" hi ","languages":[{"code":"en"}]}"#).await;
            let t = provider(kind, url).transcribe(model, webm(), Some("ko")).await.unwrap();
            assert_eq!(t, Transcript { text: "hi".into(), language: Some("en".into()) });
            let req = req.await.unwrap();
            assert!(req.starts_with(&format!("POST {path}/audio/transcriptions ")), "{req}");
            assert!(req.to_ascii_lowercase().contains("authorization: bearer k-test"));
            assert!(req.contains(&format!("name=\"model\"\r\n\r\n{model}\r\n")), "{req}");
            assert!(req.contains(&format!("name=\"{field}\"\r\n\r\nko\r\n")), "{req}");
            assert_eq!(req.matches("name=\"language").count(), 1, "{req}");
            assert!(req.contains("filename=\"audio.webm\""));
        }
    }

    #[tokio::test]
    async fn vercel_file_request() {
        let (url, req) = crate::embed::tests::serve_once(r#"{"text":"안녕","language":"ko","segments":[]}"#).await;
        let t =
            provider(ProviderKind::Vercel, url).transcribe("openai/gpt-transcribe", webm(), Some("ko")).await.unwrap();
        assert_eq!(t, Transcript { text: "안녕".into(), language: Some("ko".into()) });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v4/ai/transcription-model "), "{req}");
        for h in [
            "authorization: bearer k-test",
            "ai-model-id: openai/gpt-transcribe",
            "ai-transcription-model-specification-version: 4",
        ] {
            assert!(req.to_ascii_lowercase().contains(h), "{h}: {req}");
        }
        assert_eq!(
            sent_json(&req),
            json!({ "audio": "c291bmQ=", "mediaType": "audio/webm", "providerOptions": { "openai": { "languages": ["ko"] } } })
        );
        assert_eq!(
            vercel_language("google/gemini-transcribe-1", "ko"),
            Some(json!({ "google": { "languageCodes": ["ko-KR"] } }))
        );
        assert_eq!(vercel_language("fish-audio/transcribe-1", "ko"), None);
    }

    #[tokio::test]
    async fn gemini_file_request() {
        let (url, req) = crate::embed::tests::serve_once(
            r#"{"status":"completed","steps":[{"type":"model_output","content":[{"type":"text","text":"안녕 "},{"type":"text","text":"하세요"}]}]}"#,
        )
        .await;
        let p = provider(ProviderKind::Gemini, format!("{url}/v1beta"));
        let t = p
            .transcribe(
                "gemini-transcribe-1",
                Audio { bytes: b"sound".to_vec(), media_type: "audio/mp4".into() },
                Some("ko"),
            )
            .await
            .unwrap();
        assert_eq!(t.text, "안녕 하세요");
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1beta/interactions "), "{req}");
        assert!(req.to_ascii_lowercase().contains("x-goog-api-key: k-test"));
        assert_eq!(
            sent_json(&req),
            json!({
                "model": "gemini-transcribe-1",
                "store": false,
                "input": [{ "type": "audio", "data": "c291bmQ=", "mime_type": "audio/m4a" }],
                "generation_config": { "transcription_config": { "language_codes": ["ko-KR"] } },
            })
        );
    }

    #[tokio::test]
    async fn vertex_file_request() {
        let (url, req) = crate::embed::tests::serve_once(
            r#"{"candidates":[{"content":{"parts":[{"audioTranscription":{"text":"hello","languageCode":"en-US"}}]}}]}"#,
        )
        .await;
        let t = provider(ProviderKind::Vertex, url).transcribe("gemini-transcribe-1", webm(), None).await.unwrap();
        assert_eq!(t, Transcript { text: "hello".into(), language: Some("en-US".into()) });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/publishers/google/models/gemini-transcribe-1:generateContent "), "{req}");
        assert_eq!(
            sent_json(&req),
            json!({ "contents": [{ "role": "user", "parts": [{ "inlineData": { "mimeType": "audio/webm", "data": "c291bmQ=" } }] }] })
        );
    }

    /// A stand-in for a provider's realtime socket. `answer` gets each JSON message and
    /// says what to send back; the request line and the auth header come back at the end.
    async fn live_server<F>(hello: Option<Value>, mut answer: F) -> (String, tokio::task::JoinHandle<String>)
    where
        F: FnMut(Value) -> Vec<WsMessage> + Send + 'static,
    {
        use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (s, _) = l.accept().await.unwrap();
            let mut seen = String::new();
            let ws = tokio_tungstenite::accept_hdr_async(s, |r: &Request, resp: Response| {
                let key = ["xi-api-key", "authorization", "x-goog-api-key"].iter().find_map(|h| r.headers().get(*h));
                seen = format!("{} {}", r.uri(), key.and_then(|v| v.to_str().ok()).unwrap_or(""));
                Ok(resp)
            })
            .await
            .unwrap();
            let (mut tx, mut rx) = ws.split();
            if let Some(h) = hello {
                tx.send(WsMessage::text(h.to_string())).await.unwrap();
            }
            while let Some(Ok(WsMessage::Text(t))) = rx.next().await {
                for m in answer(serde_json::from_str(t.as_str()).unwrap()) {
                    tx.send(m).await.unwrap();
                }
            }
            seen
        });
        (url, server)
    }

    fn text(v: Value) -> WsMessage {
        WsMessage::text(v.to_string())
    }

    fn decoded(v: &Value) -> usize {
        base64::engine::general_purpose::STANDARD.decode(v.as_str().unwrap()).unwrap().len()
    }

    async fn all(mut events: mpsc::Receiver<LiveEvent>) -> Vec<LiveEvent> {
        let mut got = Vec::new();
        while let Some(e) = events.recv().await {
            got.push(e);
        }
        got
    }

    fn live_options(model: &str) -> LiveOptions {
        LiveOptions { model: model.into(), sample_rate: 16000, language: Some("ko".into()) }
    }

    /// A 200 Hz tone at 16 kHz, loud enough to be speech.
    fn loud(ms: u32) -> Vec<u8> {
        pcm::tests::tone(16000, 200.0, ms, 6000.0).iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[tokio::test]
    async fn elevenlabs_live_relay() {
        let mut heard = 0;
        let (url, server) = live_server(Some(json!({"message_type":"session_started","session_id":"s"})), move |v| {
            assert_eq!(v["sample_rate"], 16000);
            heard += decoded(&v["audio_base_64"]);
            vec![text(if v["commit"] == true {
                json!({"message_type":"committed_transcript","text":format!("{heard} bytes")})
            } else {
                json!({"message_type":"partial_transcript","text":"…"})
            })]
        })
        .await;
        let p = Provider {
            kind: ProviderKind::Elevenlabs,
            base_url: Some(url),
            api_key: Some("xi-live".into()),
            region: None,
            custom: None,
        };
        let live = p.transcribe_live(live_options("scribe_v2_realtime")).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 3200])).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 100])).await.unwrap();
        drop(live.input);
        let got = all(live.events).await;
        assert_eq!(got, vec![LiveEvent::Partial { text: "…".into() }, LiveEvent::Final { text: "3300 bytes".into() }]);
        assert_eq!(
            server.await.unwrap(),
            "/v1/speech-to-text/realtime?model_id=scribe_v2_realtime&audio_format=pcm_16000&commit_strategy=vad&language_code=ko xi-live"
        );
    }

    #[tokio::test]
    async fn openai_live_relay() {
        let (mut heard, mut turn) = (0, 0);
        let (url, server) = live_server(Some(json!({"type":"session.created"})), move |v| {
            let id = format!("item_{turn}");
            match v["type"].as_str().unwrap() {
                "session.update" => {
                    let input = &v["session"]["audio"]["input"];
                    assert_eq!(input["transcription"], json!({ "model": "gpt-live-transcribe", "languages": ["ko"] }));
                    assert!(input["turn_detection"].is_null());
                    vec![text(json!({"type":"session.updated"}))]
                }
                "input_audio_buffer.append" => {
                    heard += decoded(&v["audio"]);
                    vec![text(json!({"type":"conversation.item.input_audio_transcription.delta","item_id":id,"delta":"말"}))]
                }
                "input_audio_buffer.commit" => {
                    turn += 1;
                    let said = format!("{} ms", std::mem::take(&mut heard) / 48);
                    vec![
                        text(json!({"type":"input_audio_buffer.committed","item_id":id})),
                        text(json!({"type":"conversation.item.input_audio_transcription.completed","item_id":id,"transcript":said})),
                    ]
                }
                t => panic!("unexpected {t}"),
            }
        })
        .await;
        let p = provider(ProviderKind::Openai, url);
        let live = p.transcribe_live(live_options("gpt-live-transcribe")).await.unwrap();
        live.input.send(LiveInput::Audio(loud(500))).await.unwrap();
        live.input.send(LiveInput::Audio(vec![0; 32000])).await.unwrap();
        live.input.send(LiveInput::Audio(loud(300))).await.unwrap();
        drop(live.input);
        let started = std::time::Instant::now();
        let finals: Vec<String> = all(live.events)
            .await
            .into_iter()
            .filter_map(|e| match e {
                LiveEvent::Final { text } => Some(text),
                LiveEvent::Partial { text } => {
                    assert!(text.chars().all(|c| c == '말'), "{text}");
                    None
                }
                LiveEvent::Error { error } => panic!("{error}"),
            })
            .collect();
        // The pause ended the first segment, and stopping ended the second.
        assert_eq!(finals, ["1499 ms", "300 ms"]);
        assert!(started.elapsed().as_secs() < 5);
        assert_eq!(server.await.unwrap(), "/v1/realtime?intent=transcription Bearer k-test");
    }

    #[tokio::test]
    async fn gemini_live_relay() {
        let mut heard = 0;
        let (url, server) = live_server(None, move |v| {
            // Google answers in binary messages.
            let bin = |v: Value| WsMessage::binary(v.to_string().into_bytes());
            if let Some(setup) = v.get("setup") {
                assert_eq!(setup["inputAudioTranscription"]["languageCodes"], json!(["ko-KR"]));
                return vec![bin(json!({"setupComplete":{}}))];
            }
            let input = &v["realtimeInput"];
            if input["audioStreamEnd"] == true {
                return vec![
                    bin(json!({"serverContent":{"inputTranscription":{"text":format!("{heard} bytes")}}})),
                    bin(json!({"serverContent":{"turnComplete":true}})),
                ];
            }
            assert_eq!(input["audio"]["mimeType"], "audio/pcm;rate=16000");
            heard += decoded(&input["audio"]["data"]);
            vec![bin(json!({"serverContent":{"interimInputTranscription":{"text":"음"}}}))]
        })
        .await;
        let p = provider(ProviderKind::Gemini, format!("{url}/v1beta"));
        let live = p.transcribe_live(live_options("gemini-transcribe-live-1")).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 3200])).await.unwrap();
        live.input.send(LiveInput::Audio(vec![1; 100])).await.unwrap();
        drop(live.input);
        let got = all(live.events).await;
        assert_eq!(got.last(), Some(&LiveEvent::Final { text: "3300 bytes".into() }));
        assert_eq!(got[0], LiveEvent::Partial { text: "음".into() });
        assert_eq!(
            server.await.unwrap(),
            "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent k-test"
        );
    }

    /// A model the provider refuses shows when the session opens, and one that ends
    /// early keeps the words heard so far.
    #[tokio::test]
    async fn live_failures() {
        let (url, _) = live_server(Some(json!({"type":"session.created"})), |_| {
            vec![text(json!({"type":"error","error":{"message":"The model `nope` does not exist"}}))]
        })
        .await;
        let e = provider(ProviderKind::Openai, url).transcribe_live(live_options("nope")).await.err().unwrap();
        assert!(e.to_string().contains("OpenAI: The model `nope` does not exist"), "{e}");

        let (url, _) = live_server(None, |v| {
            if v.get("setup").is_some() {
                return vec![text(json!({"setupComplete":{}}))];
            }
            let why = tokio_tungstenite::tungstenite::protocol::CloseFrame {
                code: 1011u16.into(),
                reason: "time is up".into(),
            };
            vec![
                text(json!({"serverContent":{"interimInputTranscription":{"text":"so far"}}})),
                WsMessage::Close(Some(why)),
            ]
        })
        .await;
        let live = provider(ProviderKind::Gemini, url)
            .transcribe_live(live_options("gemini-transcribe-live-1"))
            .await
            .unwrap();
        live.input.send(LiveInput::Audio(vec![1; 3200])).await.unwrap();
        assert_eq!(
            all(live.events).await,
            vec![
                LiveEvent::Partial { text: "so far".into() },
                LiveEvent::Final { text: "so far".into() },
                LiveEvent::Error { error: "Gemini closed the session: time is up".into() },
            ]
        );
    }
}
