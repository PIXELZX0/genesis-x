//! Text to speech: DashScope (Qwen-TTS), ElevenLabs, Gemini (AI Studio and Vertex AI),
//! Vercel's gateway and OpenAI-style `/audio/speech` (OpenRouter, Groq, Venice, OpenCode
//! Zen, Coral Bricks, Experiential and self-hosted servers such as vLLM-Omni). Long text is spoken in pieces no longer than
//! the provider takes, and the pieces are joined into one file.
//!
//! OpenAI's own API is not here: it shut down every model of its speech endpoint on
//! 2027-01-06, and its replacement is a realtime conversation, not a way to read text.
use super::convert::wav;
use super::*;
use serde_json::{json, Value};

/// Most characters spoken in one request: about ten minutes of speech, and a bound on
/// what one click can cost.
pub const MAX_SPEECH_CHARS: usize = 10_000;

/// Longest one piece may take to come back.
const WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// A voice a model can speak in.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
}

const QWEN_VOICES: &[&str] = &[
    "Cherry",
    "Serena",
    "Ethan",
    "Chelsie",
    "Momo",
    "Vivian",
    "Moon",
    "Maia",
    "Kai",
    "Nofish",
    "Bella",
    "Jennifer",
    "Ryan",
    "Katerina",
    "Aiden",
    "Eldric Sage",
    "Mia",
    "Mochi",
    "Bellona",
    "Vincent",
    "Bunny",
    "Neil",
    "Elias",
    "Arthur",
    "Nini",
    "Seren",
    "Pip",
    "Stella",
    "Bodega",
    "Sonrisa",
    "Alek",
    "Dolce",
    "Sohee",
    "Ono Anna",
    "Lenn",
    "Emilien",
    "Andre",
    "Radio Gol",
    "Jada",
    "Dylan",
    "Li",
    "Marcus",
    "Roy",
    "Peter",
    "Sunny",
    "Eric",
    "Rocky",
    "Kiki",
];

/// The voices of the open Qwen3-TTS (CustomVoice), as Coral Bricks and Venice serve it.
const QWEN3_VOICES: &[&str] = &["Vivian", "Serena", "Sohee", "Ono_Anna", "Ryan", "Aiden", "Dylan", "Eric", "Uncle_Fu"];

/// The names Experiential takes for OpenAI's and ElevenLabs' models alike.
const OPENAI_VOICES: &[&str] = &["alloy", "echo", "fable", "onyx", "nova", "shimmer"];

const GEMINI_VOICES: &[&str] = &[
    "Kore",
    "Zephyr",
    "Puck",
    "Charon",
    "Fenrir",
    "Leda",
    "Orus",
    "Aoede",
    "Callirrhoe",
    "Autonoe",
    "Enceladus",
    "Iapetus",
    "Umbriel",
    "Algieba",
    "Despina",
    "Erinome",
    "Algenib",
    "Rasalgethi",
    "Laomedeia",
    "Achernar",
    "Alnilam",
    "Schedar",
    "Gacrux",
    "Pulcherrima",
    "Achird",
    "Zubenelgenubi",
    "Vindemiatrix",
    "Sadachbia",
    "Sadaltager",
    "Sulafat",
];

const ORPHEUS_VOICES: &[&str] = &["hannah", "autumn", "diana", "austin", "daniel", "troy"];
const ORPHEUS_ARABIC_VOICES: &[&str] = &["noura", "lulwa", "aisha", "abdullah", "fahad", "sultan"];

impl ProviderKind {
    /// Whether the provider turns text into speech.
    pub fn speaks(&self) -> bool {
        self.default_speech_model().is_some()
    }

    /// A sensible text-to-speech model, shown as the default.
    pub fn default_speech_model(&self) -> Option<&'static str> {
        Some(match self {
            Self::Dashscope => "qwen3-tts-flash",
            Self::Elevenlabs => "eleven_flash_v2_5",
            Self::Gemini | Self::Vertex => "gemini-3.8-flash-tts",
            Self::Vercel => "google/gemini-3.8-flash-tts",
            Self::Openrouter => "qwen/qwen3-tts-1.7b",
            Self::Groq => "canopylabs/orpheus-v1-english",
            Self::Venice => "tts-qwen3-1-7b",
            Self::OpencodeZen => "gemini-3.8-flash-tts",
            Self::Coralbricks => "qwen3-tts",
            Self::Experiential => "eleven_flash_v2_5",
            Self::OpenaiCompat => "Qwen/Qwen3-TTS-12Hz-1.7B-CustomVoice",
            Self::Echo => "echo",
            _ => return None,
        })
    }

    /// The voices known without asking the provider, the default first.
    fn known_voices(&self, model: &str) -> &'static [&'static str] {
        let m = model.to_ascii_lowercase();
        match self {
            Self::Dashscope => QWEN_VOICES,
            Self::Gemini | Self::Vertex => GEMINI_VOICES,
            Self::Vercel | Self::Openrouter if m.starts_with("google/") => GEMINI_VOICES,
            Self::Groq if m.contains("arabic") => ORPHEUS_ARABIC_VOICES,
            Self::Groq => ORPHEUS_VOICES,
            Self::Venice | Self::Coralbricks if m.contains("qwen3") => QWEN3_VOICES,
            Self::OpencodeZen | Self::Experiential if m.contains("gemini") => GEMINI_VOICES,
            Self::Experiential if ["gpt-", "tts-", "eleven_"].iter().any(|w| m.starts_with(w)) => OPENAI_VOICES,
            Self::Echo => &["echo"],
            _ => &[],
        }
    }

    /// The most characters the provider takes in one request.
    fn speech_piece(&self) -> usize {
        match self {
            // Qwen3-TTS takes 600 (Coral Bricks' ends a clip after 2,048 tokens, less than
            // three minutes), Orpheus 200, Inworld (behind Vercel) 2,000.
            Self::Dashscope | Self::Coralbricks => 600,
            Self::Groq => 200,
            Self::Vercel => 2000,
            _ => 4000,
        }
    }

    /// The audio to ask an OpenAI-style endpoint for: MP3, but WAV of the models that
    /// make no MP3 (Orpheus on Groq, and Google's).
    fn speech_format(&self, model: &str) -> &'static str {
        match self {
            Self::Groq => "wav",
            Self::OpencodeZen | Self::Experiential if model.contains("gemini") => "wav",
            _ => "mp3",
        }
    }
}

impl Provider {
    /// The voices `model` speaks in, as far as the provider tells; the default first.
    /// Empty when it does not say, and then a voice is typed in or left to the server.
    pub async fn voices(&self, model: &str) -> Vec<Voice> {
        match tokio::time::timeout(std::time::Duration::from_secs(15), self.listed_voices(model)).await {
            Ok(Ok(v)) if !v.is_empty() => v,
            other => {
                if let Ok(Err(e)) = other {
                    tracing::debug!(kind = self.kind.as_str(), "could not list voices: {e}");
                }
                self.kind.known_voices(model).iter().map(|v| Voice { id: v.to_string(), name: v.to_string() }).collect()
            }
        }
    }

    async fn listed_voices(&self, model: &str) -> Result<Vec<Voice>, LlmError> {
        let http = Self::http();
        let get = |ep: Endpoint| {
            let http = http.clone();
            async move { json_body(send_with_retry(ep.get(&http)).await?).await }
        };
        let v = match self.kind {
            ProviderKind::Elevenlabs => get(self.elevenlabs("/v2/voices?page_size=100")?).await?["voices"].take(),
            ProviderKind::Openrouter => {
                let g = gateway(self.kind).expect("OpenRouter is a gateway");
                let url = format!("{}{}/audio/speech/models/{model}", self.root(&g)?, g.chat);
                voice_array(&get(Endpoint::new(url).bearer(self.key())).await?)
            }
            // vLLM-Omni, Kokoro-FastAPI and others list their voices here.
            ProviderKind::OpenaiCompat => {
                let g = gateway(self.kind).expect("a gateway");
                let url = format!("{}/audio/voices", self.root(&g)?);
                voice_array(&get(Endpoint::new(url).bearer(self.key())).await?)
            }
            _ => Value::Null,
        };
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                let id = v.as_str().or_else(|| v["voice_id"].as_str()).or_else(|| v["id"].as_str())?;
                let name = v["name"].as_str().unwrap_or(id);
                Some(Voice { id: id.into(), name: name.into() })
            })
            .collect())
    }

    /// The voice to ask for: the one set, else one the model is known to have; `None`
    /// leaves it to the server.
    async fn voice_for(&self, model: &str, voice: Option<&str>) -> Result<Option<String>, LlmError> {
        if let Some(v) = voice.map(str::trim).filter(|v| !v.is_empty()) {
            return Ok(Some(v.into()));
        }
        if let Some(v) = self.kind.known_voices(model).first() {
            return Ok(Some(v.to_string()));
        }
        // ElevenLabs puts the voice in the address, and OpenRouter's models differ.
        if matches!(self.kind, ProviderKind::Elevenlabs | ProviderKind::Openrouter) {
            let first = self.voices(model).await.into_iter().next().map(|v| v.id);
            if first.is_none() && self.kind == ProviderKind::Elevenlabs {
                return Err(LlmError::Config("choose a voice: none could be listed for this key".into()));
            }
            return Ok(first);
        }
        Ok(None)
    }

    /// Say `text` with `model` in `voice` (`None` for the default one).
    pub async fn synthesize(&self, model: &str, voice: Option<&str>, text: &str) -> Result<Audio, LlmError> {
        if !self.kind.speaks() {
            return Err(LlmError::Config(format!("{} does not offer text to speech", self.kind.as_str())));
        }
        let text = text.trim();
        if text.is_empty() {
            return Err(LlmError::Config("there is nothing to say".into()));
        }
        let length = text.chars().count();
        if length > MAX_SPEECH_CHARS {
            return Err(LlmError::Config(format!(
                "speech takes at most {MAX_SPEECH_CHARS} characters, and this has {length}"
            )));
        }
        let voice = self.voice_for(model, voice).await?;
        let mut parts = Vec::new();
        for piece in pieces(text, self.kind.speech_piece()) {
            parts.push(self.say(model, voice.as_deref(), piece).await?);
        }
        join(parts)
    }

    async fn say(&self, model: &str, voice: Option<&str>, text: &str) -> Result<Vec<u8>, LlmError> {
        let http = Self::http();
        match self.kind {
            // A short tone, longer for longer text.
            ProviderKind::Echo => {
                let samples = (text.chars().count() * 400).clamp(4000, 48000);
                let pcm: Vec<u8> =
                    (0..samples).flat_map(|i| (((i as f32 * 0.17).sin() * 3000.0) as i16).to_le_bytes()).collect();
                Ok(wav(16000, &pcm))
            }
            ProviderKind::Dashscope => dashscope::speak(&http, self, model, voice, text).await,
            ProviderKind::Elevenlabs => {
                let voice = voice.ok_or_else(|| LlmError::Config("choose a voice".into()))?;
                let ep =
                    self.elevenlabs(&format!("/v1/text-to-speech/{}?output_format=mp3_44100_128", urlencode(voice)))?;
                let body = json!({ "text": text, "model_id": model });
                bytes(send_with_retry(ep.post(&http).timeout(WAIT).json(&body)).await?).await
            }
            ProviderKind::Gemini => gemini::speak(&http, self, model, voice.unwrap_or("Kore"), text).await,
            ProviderKind::Vertex => gemini::speak_vertex(&http, self, model, voice.unwrap_or("Kore"), text).await,
            ProviderKind::Vercel => self.speak_vercel(&http, model, voice, text).await,
            kind => {
                let g = gateway(kind).expect("remaining speaking kinds are gateways");
                let ep = Endpoint::new(format!("{}{}/audio/speech", self.root(&g)?, g.chat)).bearer(self.key());
                let ep = self.gateway_headers(ep, None);
                let mut body = json!({ "model": model, "input": text, "response_format": kind.speech_format(model) });
                if let Some(v) = voice {
                    body["voice"] = json!(v);
                }
                match send_with_retry(ep.post(&http).timeout(WAIT).json(&body)).await {
                    Ok(r) => bytes(r).await,
                    // Some models behind these gateways give raw 24 kHz PCM only.
                    Err(LlmError::Api { status: 400, message })
                        if matches!(
                            kind,
                            ProviderKind::Openrouter | ProviderKind::OpencodeZen | ProviderKind::Experiential
                        ) && message.contains("format") =>
                    {
                        body["response_format"] = json!("pcm");
                        let pcm = bytes(send_with_retry(ep.post(&http).timeout(WAIT).json(&body)).await?).await?;
                        Ok(wav(24000, &pcm))
                    }
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Vercel's gateway has a speech endpoint of its own, and answers in JSON.
    async fn speak_vercel(
        &self,
        http: &reqwest::Client,
        model: &str,
        voice: Option<&str>,
        text: &str,
    ) -> Result<Vec<u8>, LlmError> {
        let g = gateway(self.kind).expect("Vercel is a gateway");
        let ep = Endpoint::new(format!("{}/v4/ai/speech-model", self.root(&g)?))
            .bearer(self.key())
            .header("ai-gateway-protocol-version", "0.0.1")
            .header("ai-speech-model-specification-version", "4")
            .header("ai-model-id", model);
        let mut body = json!({ "text": text });
        if let Some(v) = voice {
            body["voice"] = json!(v);
        }
        // Google's models answer in WAV and take no mp3.
        if !model.starts_with("google/") {
            body["outputFormat"] = json!("mp3");
        }
        let v = json_body(send_with_retry(ep.post(http).timeout(WAIT).json(&body)).await?).await?;
        decode(&v["audio"])
    }
}

/// The voices in a reply, wherever it keeps them: the first array under a key that
/// names voices.
fn voice_array(v: &Value) -> Value {
    fn find(v: &Value, under: bool) -> Option<&Value> {
        match v {
            Value::Array(a) if under && !a.is_empty() => Some(v),
            Value::Array(a) => a.iter().find_map(|v| find(v, false)),
            Value::Object(o) => o.iter().find_map(|(k, v)| find(v, under || k.to_ascii_lowercase().contains("voice"))),
            _ => None,
        }
    }
    find(v, false).cloned().unwrap_or(Value::Null)
}

pub(super) async fn bytes(resp: reqwest::Response) -> Result<Vec<u8>, LlmError> {
    let b = resp.bytes().await.map_err(|e| LlmError::Http(e.to_string()))?;
    if b.is_empty() {
        return Err(LlmError::Protocol("the provider sent no audio".into()));
    }
    Ok(b.to_vec())
}

/// Base64 audio in a JSON reply.
pub(super) fn decode(v: &Value) -> Result<Vec<u8>, LlmError> {
    v.as_str()
        .filter(|s| !s.is_empty())
        .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
        .ok_or_else(|| LlmError::Protocol("the provider sent no audio".into()))
}

/// `text` in pieces of at most `max` characters, cut after a sentence where one ends in
/// the second half of a piece, else at a space, else anywhere.
fn pieces(text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while let Some((end, _)) = rest.char_indices().nth(max) {
        let window = &rest[..end];
        let half = window.len() / 2;
        let cut = window
            .char_indices()
            .filter(|(i, c)| *i >= half && matches!(c, '.' | '!' | '?' | '\n' | '。' | '！' | '？' | '…'))
            .map(|(i, c)| i + c.len_utf8())
            .last()
            .or_else(|| window.rfind(char::is_whitespace).filter(|i| *i > 0))
            .unwrap_or(end);
        out.push(rest[..cut].trim());
        rest = rest[cut..].trim_start();
    }
    out.push(rest);
    out.retain(|p| !p.is_empty());
    out
}

/// The `fmt ` and `data` chunks of a WAV file. A streamed file may say its data is
/// longer than what follows; then the rest is the data.
fn wav_chunks(b: &[u8]) -> Option<(&[u8], &[u8])> {
    if !b.starts_with(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return None;
    }
    let (mut at, mut format) = (12, None);
    while let Some(head) = b.get(at..at + 8) {
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        let data = &b[at + 8..at.saturating_add(8).saturating_add(size).min(b.len())];
        match &head[..4] {
            b"fmt " => format = Some(data),
            b"data" => return Some((format?, data)),
            _ => {}
        }
        at = at.checked_add(8 + size + (size & 1))?;
    }
    None
}

/// One file of the pieces: WAV files get one header, MP3 frames simply follow on.
fn join(mut parts: Vec<Vec<u8>>) -> Result<Audio, LlmError> {
    let kind = |b: &[u8]| {
        if b.starts_with(b"RIFF") {
            "audio/wav"
        } else if b.starts_with(b"OggS") {
            "audio/ogg"
        } else {
            "audio/mpeg"
        }
    };
    let media_type = kind(parts.first().ok_or_else(|| LlmError::Protocol("no audio".into()))?).to_string();
    if parts.len() == 1 {
        return Ok(Audio { bytes: parts.remove(0), media_type });
    }
    if media_type != "audio/wav" {
        return Ok(Audio { bytes: parts.concat(), media_type });
    }
    let chunks: Option<Vec<_>> = parts.iter().map(|p| wav_chunks(p)).collect();
    let chunks = chunks.ok_or_else(|| LlmError::Protocol("the provider sent a broken WAV file".into()))?;
    let format = chunks[0].0;
    let data: Vec<u8> = chunks.iter().flat_map(|(_, d)| d.iter().copied()).collect();
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((20 + format.len() + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&(format.len() as u32).to_le_bytes());
    out.extend_from_slice(format);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    Ok(Audio { bytes: out, media_type })
}

/// A link's words without its address: `[words](url)` becomes `words`.
fn unlink(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('[') {
        let found = rest[i..].find("](").and_then(|j| {
            let close = rest[i + j + 2..].find(')')?;
            Some((i + j, i + j + 2 + close + 1))
        });
        match found {
            Some((label_end, end)) => {
                // A picture's description is not read out.
                let picture = rest[..i].ends_with('!');
                out.push_str(&rest[..i - picture as usize]);
                if !picture {
                    out.push_str(&rest[i + 1..label_end]);
                }
                rest = &rest[end..];
            }
            None => {
                out.push_str(&rest[..i + 1]);
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Markdown as it would be read aloud: without code blocks, addresses and the marks
/// that shape the page.
pub fn speakable(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut fenced = false;
    for line in markdown.lines() {
        let line = line.trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        // Rules and the line under a table's header.
        let ruled = !line.is_empty() && line.chars().all(|c| matches!(c, '-' | '|' | ':' | ' ' | '*' | '_' | '='));
        if fenced || ruled {
            continue;
        }
        let mut l = line.trim_start_matches(['#', '>']).trim_start();
        for bullet in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] {
            if let Some(rest) = l.strip_prefix(bullet) {
                l = rest;
                break;
            }
        }
        let mut l = unlink(l);
        if l.starts_with('|') {
            l = l.trim_matches('|').split('|').map(str::trim).filter(|c| !c.is_empty()).collect::<Vec<_>>().join(", ");
        }
        let words: Vec<&str> = l
            .split_whitespace()
            .filter(|w| {
                let w = w.trim_start_matches(['<', '(']);
                !w.starts_with("http://") && !w.starts_with("https://")
            })
            .collect();
        let l = words.join(" ").replace("**", "").replace("__", "").replace("~~", "").replace(['*', '`'], "");
        out.push(l);
    }
    let mut text = out.join("\n");
    while text.contains("\n\n\n") {
        text = text.replace("\n\n\n", "\n\n");
    }
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::tests::serve_once;

    fn provider(kind: ProviderKind, url: String) -> Provider {
        Provider { kind, base_url: Some(url), api_key: Some("k-test".into()), region: None, custom: None }
    }

    fn sent_json(req: &str) -> Value {
        serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap()
    }

    #[test]
    fn long_text_is_cut_after_sentences() {
        assert_eq!(pieces("One two. Three four five.", 12), ["One two.", "Three four", "five."]);
        assert_eq!(pieces("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(pieces("안녕하세요. 반갑습니다.", 8), ["안녕하세요.", "반갑습니다."]);
        assert!(pieces("short", 100) == ["short"]);
    }

    #[test]
    fn markdown_is_read_as_words() {
        let md = "## Title\n\n**Done**: see [the report](https://x.test/a?b=1) ![chart](a.png).\n\n\
                  ```sh\nrm -rf x\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- `ls` output https://x.test\n> quoted";
        assert_eq!(speakable(md), "Title\n\nDone: see the report .\n\na, b\n1, 2\n\nls output\nquoted");
        assert_eq!(speakable("a [1] and [b](c"), "a [1] and [b](c");
        assert_eq!(speakable("```\nonly code\n```"), "");
    }

    #[test]
    fn wav_pieces_get_one_header() {
        let joined = join(vec![wav(16000, &[1, 2]), wav(16000, &[3, 4])]).unwrap();
        assert_eq!(joined.media_type, "audio/wav");
        assert_eq!(joined.bytes, wav(16000, &[1, 2, 3, 4]));
        assert_eq!(join(vec![b"ID3a".to_vec(), b"b".to_vec()]).unwrap().bytes, b"ID3ab");
    }

    #[test]
    fn every_speaking_provider_has_a_model() {
        for k in ProviderKind::all().filter_map(ProviderKind::parse) {
            assert_eq!(k.speaks(), k.default_speech_model().is_some(), "{}", k.as_str());
        }
        assert!(!ProviderKind::Openai.speaks() && !ProviderKind::Cohere.speaks());
        assert!(ProviderKind::Dashscope.speaks() && !ProviderKind::Dashscope.chats());
    }

    #[test]
    fn voices_are_found_where_replies_keep_them() {
        let v = json!({ "data": { "id": "m", "supported_voices": ["a", "b"] } });
        assert_eq!(voice_array(&v), json!(["a", "b"]));
        let v = json!({ "voices": [{ "id": "x" }] });
        assert_eq!(voice_array(&v), json!([{ "id": "x" }]));
        assert_eq!(voice_array(&json!({ "data": [1] })), Value::Null);
    }

    #[tokio::test]
    async fn openai_style_speech_requests() {
        for (kind, model, path, format, voice) in [
            (ProviderKind::Groq, "canopylabs/orpheus-v1-english", "/v1", "wav", Some("hannah")),
            (ProviderKind::Venice, "tts-qwen3-1-7b", "/v1", "mp3", Some("Vivian")),
            (ProviderKind::Coralbricks, "qwen3-tts", "/v1", "mp3", Some("Vivian")),
            (ProviderKind::Experiential, "eleven_flash_v2_5", "/v1", "mp3", Some("alloy")),
            (ProviderKind::OpencodeZen, "gemini-3.8-flash-tts", "/openai/v1", "wav", Some("Kore")),
            (ProviderKind::OpencodeZen, "sonic-3", "/openai/v1", "mp3", None),
            (ProviderKind::OpenaiCompat, "kokoro", "", "mp3", None),
        ] {
            let (url, req) = serve_once("ID3sound").await;
            let audio = provider(kind, url).synthesize(model, None, "hi").await.unwrap();
            assert_eq!(audio.bytes, b"ID3sound");
            let req = req.await.unwrap();
            assert!(req.starts_with(&format!("POST {path}/audio/speech ")), "{req}");
            let mut want = json!({ "model": model, "input": "hi", "response_format": format });
            if let Some(v) = voice {
                want["voice"] = json!(v);
            }
            assert_eq!(sent_json(&req), want);
        }
    }

    #[tokio::test]
    async fn elevenlabs_speech_request() {
        let (url, req) = serve_once("ID3sound").await;
        let p = provider(ProviderKind::Elevenlabs, url);
        let audio = p.synthesize("eleven_flash_v2_5", Some("abc"), "안녕").await.unwrap();
        assert_eq!(audio.media_type, "audio/mpeg");
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/text-to-speech/abc?output_format=mp3_44100_128 "), "{req}");
        assert!(req.to_ascii_lowercase().contains("xi-api-key: k-test"));
        assert_eq!(sent_json(&req), json!({ "text": "안녕", "model_id": "eleven_flash_v2_5" }));
    }

    #[tokio::test]
    async fn gemini_and_vertex_speech_requests() {
        let (url, req) = serve_once(
            r#"{"steps":[{"type":"model_output","content":[{"type":"audio","mime_type":"audio/l16;rate=24000","data":"AQI="}]}]}"#,
        )
        .await;
        let p = provider(ProviderKind::Gemini, format!("{url}/v1beta"));
        let audio = p.synthesize("gemini-3.8-flash-tts", None, "hi").await.unwrap();
        assert_eq!(audio.bytes, wav(24000, &[1, 2]));
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1beta/interactions "), "{req}");
        assert_eq!(sent_json(&req)["generation_config"], json!({ "speech_config": [{ "voice": "Kore" }] }));

        let (url, req) = serve_once(
            r#"{"candidates":[{"content":{"parts":[{"inlineData":{"mimeType":"audio/wav","data":"UklGRg=="}}]}}]}"#,
        )
        .await;
        let audio = provider(ProviderKind::Vertex, url).synthesize("gemini-3.8-flash-tts", Some("Puck"), "hi").await;
        assert_eq!(audio.unwrap().bytes, b"RIFF");
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v1/publishers/google/models/gemini-3.8-flash-tts:generateContent "), "{req}");
        assert_eq!(sent_json(&req)["generationConfig"]["speechConfig"], json!({ "voiceConfig": { "voice": "Puck" } }));
    }

    #[tokio::test]
    async fn vercel_speech_request() {
        let (url, req) = serve_once(r#"{"audio":"SUQzeA==","warnings":[]}"#).await;
        let audio = provider(ProviderKind::Vercel, url).synthesize("deepgram/aura-2", Some("thalia"), "hi").await;
        assert_eq!(audio.unwrap().bytes, b"ID3x");
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v4/ai/speech-model "), "{req}");
        assert!(req.to_ascii_lowercase().contains("ai-model-id: deepgram/aura-2"), "{req}");
        assert_eq!(sent_json(&req), json!({ "text": "hi", "voice": "thalia", "outputFormat": "mp3" }));
    }

    #[tokio::test]
    async fn dashscope_speaks_and_hears() {
        // The audio is at an address in the reply.
        let (file, fetched) = serve_once("RIFFsound").await;
        let reply = format!(r#"{{"output":{{"audio":{{"url":"{file}/a.wav?x=1","data":""}}}}}}"#);
        let (url, req) = serve_once(Box::leak(reply.into_boxed_str())).await;
        let audio = provider(ProviderKind::Dashscope, url).synthesize("qwen3-tts-flash", None, "안녕").await.unwrap();
        assert_eq!(audio.bytes, b"RIFFsound");
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /api/v1/services/aigc/multimodal-generation/generation "), "{req}");
        assert_eq!(
            sent_json(&req),
            json!({ "model": "qwen3-tts-flash", "input": { "text": "안녕", "voice": "Cherry" } })
        );
        assert!(fetched.await.unwrap().starts_with("GET /a.wav?x=1 "));

        let (url, req) = serve_once(
            r#"{"choices":[{"message":{"content":"안녕","annotations":[{"type":"audio_info","language":"ko"}]}}]}"#,
        )
        .await;
        // The SDK's base URL works too.
        let p = provider(ProviderKind::Dashscope, format!("{url}/compatible-mode/v1"));
        let heard = Audio { bytes: b"sound".to_vec(), media_type: "audio/webm;codecs=opus".into() };
        let t = p.transcribe("qwen3-asr-flash", heard, Some("ko-KR")).await.unwrap();
        assert_eq!(t, Transcript { text: "안녕".into(), language: Some("ko".into()) });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /compatible-mode/v1/chat/completions "), "{req}");
        let body = sent_json(&req);
        assert_eq!(body["messages"][0]["content"][0]["input_audio"]["data"], "data:audio/webm;base64,c291bmQ=");
        assert_eq!(body["asr_options"], json!({ "language": "ko" }));
    }

    #[tokio::test]
    async fn cohere_file_request() {
        let (url, req) = serve_once(r#"{"text":" hi "}"#).await;
        let p = provider(ProviderKind::Cohere, url);
        let heard = Audio { bytes: wav(16000, &[0, 0]), media_type: "audio/wav".into() };
        let t = p.transcribe("cohere-transcribe-2.0", heard, None).await.unwrap();
        assert_eq!(t, Transcript { text: "hi".into(), language: None });
        let req = req.await.unwrap();
        assert!(req.starts_with("POST /v2/audio/transcriptions "), "{req}");
        assert!(req.contains("name=\"model\"\r\n\r\ncohere-transcribe-2.0\r\n"), "{req}");
        assert!(req.contains("name=\"language\"\r\n\r\nauto\r\n"), "{req}");
        assert!(req.contains("filename=\"audio.wav\""));
    }

    #[tokio::test]
    async fn echo_speaks_wav() {
        let p = provider(ProviderKind::Echo, String::new());
        let audio = p.synthesize("echo", None, "hello").await.unwrap();
        assert!(audio.bytes.starts_with(b"RIFF") && audio.media_type == "audio/wav");
        assert!(p.synthesize("echo", None, "  ").await.is_err());
        assert!(p.synthesize("echo", None, &"a".repeat(MAX_SPEECH_CHARS + 1)).await.is_err());
    }
}
