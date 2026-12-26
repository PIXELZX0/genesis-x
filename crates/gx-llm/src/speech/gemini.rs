//! Gemini Transcribe: recordings through the Interactions API (AI Studio) or
//! generateContent (Vertex AI), and live audio through the Live API.
use super::live::{Pieces, Protocol};
use super::pcm::Resampler;
use super::*;
use std::time::Duration;

/// The locales Gemini Transcribe takes as hints. Where a language has several, the
/// first is meant by the language alone.
const LOCALES: &[&str] = &[
    "af-ZA",
    "am-ET",
    "ar-EG",
    "as-IN",
    "az-AZ",
    "be-BY",
    "bg-BG",
    "bn-BD",
    "bn-IN",
    "bs-BA",
    "ca-ES",
    "ceb",
    "cmn-Hans-CN",
    "cs-CZ",
    "da-DK",
    "de-DE",
    "el-GR",
    "en-US",
    "en-GB",
    "en-IN",
    "es-419",
    "es-US",
    "et-EE",
    "fa-IR",
    "fi-FI",
    "fil-PH",
    "fr-FR",
    "gl-ES",
    "gu-IN",
    "ha-NG",
    "he-IL",
    "hi-IN",
    "hr-HR",
    "hu-HU",
    "hy-AM",
    "id-ID",
    "is-IS",
    "it-IT",
    "ja-JP",
    "jv-ID",
    "ka-GE",
    "kea-CV",
    "kk-KZ",
    "km-KH",
    "kn-IN",
    "ko-KR",
    "ky-KG",
    "ln-CD",
    "lt-LT",
    "lv-LV",
    "mk-MK",
    "ml-IN",
    "mn-MN",
    "mr-IN",
    "ms-MY",
    "mt-MT",
    "my-MM",
    "nb-NO",
    "ne-NP",
    "nl-NL",
    "or-IN",
    "pa-IN",
    "pa-Guru-IN",
    "pl-PL",
    "pt-BR",
    "pt-PT",
    "ro-RO",
    "ru-RU",
    "rup-BG",
    "sd-Arab-IN",
    "sk-SK",
    "sl-SI",
    "sr-RS",
    "sv-SE",
    "sw-KE",
    "te-IN",
    "tg-TJ",
    "th-TH",
    "tr-TR",
    "uk-UA",
    "uz-UZ",
    "vi-VN",
    "yue-Hant-HK",
];

/// The locale for a language code such as `ko` or `en-gb`; `None`, so that Gemini
/// detects the language, when it has none for it.
pub(super) fn locale(language: &str) -> Option<&'static str> {
    if let Some(l) = LOCALES.iter().find(|l| l.eq_ignore_ascii_case(language)) {
        return Some(l);
    }
    let base = base_language(language);
    let base = match base.as_str() {
        // Its Mandarin is written in simplified characters; Taiwan's is not.
        "zh" if ["zh-tw", "zh-hant", "zh-hk"].contains(&language.to_ascii_lowercase().as_str()) => return None,
        "zh" => "cmn",
        "no" => "nb",
        "tl" => "fil",
        "iw" => "he",
        b => b,
    };
    LOCALES.iter().find(|l| l.split('-').next() == Some(base)).copied()
}

fn locales(language: Option<&str>) -> Option<Value> {
    language.and_then(locale).map(|l| json!([l]))
}

/// The media type as Google names it: no codecs, and `audio/m4a` for the MP4 audio
/// browsers and phones record.
fn media_type(t: &str) -> String {
    let t = t.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match t.as_str() {
        "audio/mp4" | "audio/x-m4a" | "video/mp4" => "audio/m4a".into(),
        "video/webm" => "audio/webm".into(),
        "audio/x-wav" | "audio/wave" => "audio/wav".into(),
        _ => t,
    }
}

fn data(audio: &Audio) -> String {
    base64::engine::general_purpose::STANDARD.encode(&audio.bytes)
}

/// Transcribe a recording with an AI Studio key.
pub(super) async fn transcribe(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    audio: &Audio,
    language: Option<&str>,
) -> Result<Transcript, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
    let ep = Endpoint::new(format!("{}/interactions", crate::gemini::base(p))).header("x-goog-api-key", key);
    // Interactions are kept unless told otherwise.
    let mut body = json!({
        "model": model.trim_start_matches("models/"),
        "store": false,
        "input": [{ "type": "audio", "data": data(audio), "mime_type": media_type(&audio.media_type) }],
    });
    if let Some(l) = locales(language) {
        body["generation_config"] = json!({ "transcription_config": { "language_codes": l } });
    }
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    let parts = v["steps"].as_array().into_iter().flatten().flat_map(|s| s["content"].as_array().into_iter().flatten());
    let text = parts.filter(|c| c["type"] == "text").filter_map(|c| c["text"].as_str()).collect();
    Ok(Transcript::new(text, None))
}

/// The multi-region that transcribes for a Vertex AI region. Gemini Transcribe runs in
/// `us` and `eu` only; audio is not sent to another part of the world than the one set.
fn multi_region(region: &str) -> Result<&'static str, LlmError> {
    match region {
        "global" | "us" => Ok("us"),
        "eu" => Ok("eu"),
        r if r.starts_with("us-") => Ok("us"),
        r if r.starts_with("europe-") => Ok("eu"),
        r => Err(LlmError::Config(format!(
            "Gemini Transcribe runs in Vertex AI's us and eu regions only, and this provider is set to {r}: add one with the region us, eu or global"
        ))),
    }
}

/// Transcribe a recording on Vertex AI.
pub(super) async fn transcribe_vertex(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    audio: &Audio,
    language: Option<&str>,
) -> Result<Transcript, LlmError> {
    let region = multi_region(&vertex::region(p))?;
    let host = match p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        Some(b) => b.trim_end_matches('/').to_string(),
        None => format!("https://aiplatform.{region}.rep.googleapis.com"),
    };
    let ep = match vertex::auth(http, p).await? {
        vertex::Auth::Cloud { token, project } => Endpoint::new(format!(
            "{host}/v1/projects/{project}/locations/{region}/publishers/google/models/{model}:generateContent"
        ))
        .bearer(Some(&token))
        .header("x-goog-user-project", project),
        vertex::Auth::ApiKey(key) => {
            Endpoint::new(format!("{host}/v1/publishers/google/models/{model}:generateContent"))
                .header("x-goog-api-key", key)
        }
    };
    let mut body = json!({ "contents": [{ "role": "user", "parts": [
        { "inlineData": { "mimeType": media_type(&audio.media_type), "data": data(audio) } }
    ] }] });
    if let Some(l) = locales(language) {
        body["generationConfig"] = json!({ "audioTranscriptionConfig": { "languageCodes": l } });
    }
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    let parts = || v["candidates"][0]["content"]["parts"].as_array().into_iter().flatten();
    let mut text: String = parts().filter_map(|p| p["text"].as_str()).collect();
    if text.trim().is_empty() {
        text = parts().filter_map(|p| p["audioTranscription"]["text"].as_str()).collect();
    }
    let language = parts().find_map(|p| p["audioTranscription"]["languageCode"].as_str());
    Ok(Transcript::new(text, language))
}

/// The Live API's socket for an AI Studio key.
pub(super) fn socket(p: &Provider) -> Result<Endpoint, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
    let base = crate::gemini::base(p);
    let root = base.trim_end_matches("/v1beta").trim_end_matches("/v1alpha");
    let method = "google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
    Ok(Endpoint::new(format!("{root}/ws/{method}")).header("x-goog-api-key", key))
}

/// The first message of a live session. It says nothing of response modalities: asking
/// for text keeps the finished segments from arriving.
pub(super) fn setup(model: &str, language: Option<&str>) -> Value {
    let mut transcription = json!({});
    if let Some(l) = locales(language) {
        transcription["languageCodes"] = l;
    }
    let model = model.trim_start_matches("models/");
    json!({ "setup": { "model": format!("models/{model}"), "inputAudioTranscription": transcription } })
}

pub(super) fn ready(v: &Value) -> bool {
    !v["setupComplete"].is_null()
}

pub(super) struct Session {
    rate: u32,
    resampler: Resampler,
    pieces: Pieces,
    /// What is being said, revised as the speaker goes on.
    interim: String,
    /// The finished text of the segment so far; it can arrive in pieces.
    segment: String,
    /// Gemini said it has nothing left to do.
    idle: bool,
}

impl Session {
    pub(super) fn new(sample_rate: u32) -> Self {
        // It takes 8 and 16 kHz.
        let rate = if sample_rate == 8000 { 8000 } else { 16000 };
        Self {
            rate,
            resampler: Resampler::new(sample_rate, rate),
            pieces: Pieces::new(rate),
            interim: String::new(),
            segment: String::new(),
            idle: false,
        }
    }

    fn send(&self, audio: String) -> Value {
        json!({ "realtimeInput": { "audio": { "data": audio, "mimeType": format!("audio/pcm;rate={}", self.rate) } } })
    }

    fn end_segment(&mut self) -> Option<LiveEvent> {
        let interim = std::mem::take(&mut self.interim);
        let text = std::mem::take(&mut self.segment);
        let text = if text.trim().is_empty() { interim } else { text };
        (!text.trim().is_empty()).then(|| LiveEvent::Final { text: text.trim().to_string() })
    }
}

impl Protocol for Session {
    const NAME: &'static str = "Gemini";

    fn audio(&mut self, pcm: &[u8]) -> Vec<Value> {
        let samples = self.resampler.samples(pcm);
        let pcm = self.resampler.resample(&samples);
        self.pieces.add(&pcm).map(|a| self.send(a)).into_iter().collect()
    }

    /// Ending the stream has Gemini transcribe what it holds; more audio reopens it.
    fn commit(&mut self) -> Vec<Value> {
        let mut out: Vec<Value> = self.pieces.rest().map(|a| self.send(a)).into_iter().collect();
        out.push(json!({ "realtimeInput": { "audioStreamEnd": true } }));
        out
    }

    fn finish(&mut self) -> Vec<Value> {
        self.idle = false;
        self.commit()
    }

    fn message(&mut self, v: &Value) -> Vec<LiveEvent> {
        if !v["error"].is_null() {
            return vec![LiveEvent::Error { error: format!("Gemini: {}", api_error_message(&v.to_string())) }];
        }
        let c = &v["serverContent"];
        let mut out = Vec::new();
        if let Some(t) = c["interimInputTranscription"]["text"].as_str().filter(|t| !t.is_empty()) {
            // Finished text with new speech after it: that segment is over.
            if !self.segment.is_empty() {
                out.extend(self.end_segment());
            }
            self.interim = t.into();
            self.idle = false;
            out.push(LiveEvent::Partial { text: t.trim().to_string() });
        }
        let finished = &c["inputTranscription"];
        if let Some(t) = finished["text"].as_str().filter(|t| !t.is_empty()) {
            self.interim.clear();
            self.segment.push_str(t);
            self.idle = false;
        }
        let over = |v: &Value| v.as_bool() == Some(true);
        if over(&finished["finished"]) || over(&c["generationComplete"]) || over(&c["turnComplete"]) {
            out.extend(self.end_segment());
        } else if finished["text"].is_string() && !self.segment.is_empty() {
            out.push(LiveEvent::Partial { text: self.segment.trim().to_string() });
        }
        let status = c["interactionStatus"].as_str();
        self.idle |=
            matches!(status, Some("IDLE" | "REQUIRES_ACTION")) || (over(&c["turnComplete"]) && status.is_none());
        out
    }

    fn patience(&self) -> Duration {
        // Nothing marks the very last message, so silence does.
        Duration::from_millis(match (self.interim.is_empty() && self.segment.is_empty(), self.idle) {
            (true, true) => 300,
            (true, false) => 2000,
            (false, _) => 3000,
        })
    }

    fn unfinished(&mut self) -> Option<String> {
        match self.end_segment()? {
            LiveEvent::Final { text } => Some(text),
            _ => None,
        }
    }
}

/// The audio part of a generateContent or Interactions reply, as a file: raw PCM gets a
/// WAV header.
fn spoken(data: &Value, media_type: &str) -> Result<Vec<u8>, LlmError> {
    let bytes = tts::decode(data)?;
    let t = media_type.to_ascii_lowercase();
    if bytes.starts_with(b"RIFF") || !(t.starts_with("audio/l16") || t.starts_with("audio/pcm")) {
        return Ok(bytes);
    }
    let rate = t.split(';').find_map(|p| p.trim().strip_prefix("rate=")?.parse().ok()).unwrap_or(24000);
    Ok(super::convert::wav(rate, &bytes))
}

/// Speak with an AI Studio key.
pub(super) async fn speak(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    voice: &str,
    text: &str,
) -> Result<Vec<u8>, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("Gemini API key missing".into()))?;
    let ep = Endpoint::new(format!("{}/interactions", crate::gemini::base(p))).header("x-goog-api-key", key);
    let body = json!({
        "model": model.trim_start_matches("models/"),
        "store": false,
        "input": [{ "type": "user_input", "content": [{ "type": "text", "text": text }] }],
        "response_format": { "type": "audio" },
        "generation_config": { "speech_config": [{ "voice": voice }] },
    });
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    let audio = v["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["content"].as_array().into_iter().flatten())
        .find(|c| c["type"] == "audio")
        .ok_or_else(|| LlmError::Protocol("Gemini sent no audio".into()))?;
    spoken(&audio["data"], audio["mime_type"].as_str().unwrap_or_default())
}

/// Speak on Vertex AI. The speech models run in `global`, `us` and `eu`.
pub(super) async fn speak_vertex(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    voice: &str,
    text: &str,
) -> Result<Vec<u8>, LlmError> {
    let region = match vertex::region(p).as_str() {
        r if r == "us" || r.starts_with("us-") => "us",
        r if r == "eu" || r.starts_with("europe-") => "eu",
        _ => "global",
    };
    let host = match p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        Some(b) => b.trim_end_matches('/').to_string(),
        None if region == "global" => "https://aiplatform.googleapis.com".into(),
        None => format!("https://aiplatform.{region}.rep.googleapis.com"),
    };
    let ep = match vertex::auth(http, p).await? {
        vertex::Auth::Cloud { token, project } => Endpoint::new(format!(
            "{host}/v1/projects/{project}/locations/{region}/publishers/google/models/{model}:generateContent"
        ))
        .bearer(Some(&token))
        .header("x-goog-user-project", project),
        vertex::Auth::ApiKey(key) => {
            Endpoint::new(format!("{host}/v1/publishers/google/models/{model}:generateContent"))
                .header("x-goog-api-key", key)
        }
    };
    // The 2.x models name a voice the older way.
    let voice_config = if model.starts_with("gemini-2") {
        json!({ "prebuiltVoiceConfig": { "voiceName": voice } })
    } else {
        json!({ "voice": voice })
    };
    let body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": text }] }],
        "generationConfig": { "responseModalities": ["AUDIO"], "speechConfig": { "voiceConfig": voice_config } },
    });
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    let audio = v["candidates"][0]["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|p| p.get("inlineData"))
        .ok_or_else(|| LlmError::Protocol("Vertex AI sent no audio".into()))?;
    spoken(&audio["data"], audio["mimeType"].as_str().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_become_locales() {
        for (l, want) in [
            ("ko", Some("ko-KR")),
            ("ko-kr", Some("ko-KR")),
            ("en", Some("en-US")),
            ("en-gb", Some("en-GB")),
            ("en-au", Some("en-US")),
            ("es", Some("es-419")),
            ("pt", Some("pt-BR")),
            ("zh", Some("cmn-Hans-CN")),
            ("zh-cn", Some("cmn-Hans-CN")),
            ("zh-tw", None),
            ("no", Some("nb-NO")),
            ("ceb", Some("ceb")),
            ("eo", None),
        ] {
            assert_eq!(locale(l), want, "{l}");
        }
    }

    #[test]
    fn media_types_google_knows() {
        assert_eq!(media_type("audio/webm;codecs=opus"), "audio/webm");
        assert_eq!(media_type("audio/mp4"), "audio/m4a");
        assert_eq!(media_type("Audio/OGG; codecs=opus"), "audio/ogg");
    }

    #[test]
    fn vertex_regions() {
        for (r, want) in [("global", "us"), ("us-central1", "us"), ("eu", "eu"), ("europe-west4", "eu")] {
            assert_eq!(multi_region(r).unwrap(), want);
        }
        assert!(multi_region("asia-northeast3").unwrap_err().to_string().contains("asia-northeast3"));
    }

    #[test]
    fn segments() {
        let mut s = Session::new(48000);
        let interim = |t: &str| json!({ "serverContent": { "interimInputTranscription": { "text": t } } });
        let text = |t: &str| json!({ "serverContent": { "inputTranscription": { "text": t } } });
        let partial = |t: &str| LiveEvent::Partial { text: t.into() };
        let last = |t: &str| LiveEvent::Final { text: t.into() };
        assert_eq!(s.message(&json!({ "setupComplete": {} })), []);
        assert_eq!(s.message(&interim("Hel")), [partial("Hel")]);
        assert_eq!(s.message(&interim("Hello wor")), [partial("Hello wor")]);
        // The finished text comes in pieces and ends with a signal.
        assert_eq!(s.message(&text("Hello, ")), [partial("Hello,")]);
        assert_eq!(s.message(&text("world.")), [partial("Hello, world.")]);
        assert_eq!(s.message(&json!({ "serverContent": { "generationComplete": true } })), [last("Hello, world.")]);
        // One that is marked finished in the same message.
        let v = json!({ "serverContent": { "inputTranscription": { "text": "Again.", "finished": true } } });
        assert_eq!(s.message(&v), [last("Again.")]);
        // No signal at all before the next words.
        s.message(&text("Third."));
        assert_eq!(s.message(&interim("Four")), [last("Third."), partial("Four")]);
        // Only an interim, and the turn is over.
        assert_eq!(s.message(&json!({ "serverContent": { "turnComplete": true } })), [last("Four")]);
        assert_eq!(s.patience(), Duration::from_millis(300));
        s.message(&interim("cut off"));
        assert_eq!(s.patience(), Duration::from_secs(3));
        assert_eq!(s.unfinished().as_deref(), Some("cut off"));
        assert_eq!(
            s.message(&json!({ "error": { "message": "bad" } })),
            [LiveEvent::Error { error: "Gemini: bad".into() }]
        );
    }

    #[test]
    fn audio_is_sent_at_a_rate_gemini_takes() {
        let mut s = Session::new(48000);
        let out = s.audio(&vec![0; 48000]);
        assert_eq!(out[0]["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=16000");
        assert_eq!(s.commit().last().unwrap(), &json!({ "realtimeInput": { "audioStreamEnd": true } }));
        assert_eq!(Session::new(8000).rate, 8000);
        assert_eq!(
            setup("gemini-transcribe-live-1", Some("ko")),
            json!({ "setup": { "model": "models/gemini-transcribe-live-1", "inputAudioTranscription": { "languageCodes": ["ko-KR"] } } })
        );
    }
}
