//! Alibaba Cloud Model Studio (DashScope): Qwen-TTS through its own endpoint, and
//! Qwen-ASR through the OpenAI-compatible Chat Completions.
use super::*;

/// The international (Singapore) endpoint. Beijing keys and workspace addresses are set
/// as the base URL.
pub(crate) const BASE: &str = "https://dashscope-intl.aliyuncs.com";

/// Qwen-ASR takes 10 MB once encoded.
const MAX_ASR_BYTES: usize = 7 << 20;

/// The languages Qwen-ASR takes as a hint.
const LANGUAGES: &[&str] = &[
    "zh", "yue", "en", "ja", "de", "ko", "ru", "fr", "pt", "ar", "it", "es", "hi", "id", "th", "tr", "uk", "vi", "cs",
    "da", "fil", "fi", "is", "ms", "no", "pl", "sv",
];

fn endpoint(p: &Provider, path: &str) -> Result<Endpoint, LlmError> {
    let key = p.key().ok_or_else(|| LlmError::Config("DashScope API key missing".into()))?;
    let root = p.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(BASE).trim_end_matches('/');
    // People paste the SDK's base URL, which ends in one of these.
    let root = root.trim_end_matches("/compatible-mode/v1").trim_end_matches("/api/v1");
    Ok(Endpoint::new(format!("{root}{path}")).bearer(Some(key)))
}

/// Check the key by listing the models; a region without the list passes.
pub(super) async fn check_key(http: &reqwest::Client, p: &Provider) -> Result<(), LlmError> {
    match send_with_retry(endpoint(p, "/compatible-mode/v1/models")?.get(http)).await {
        Ok(_) | Err(LlmError::Api { status: 404, .. }) => Ok(()),
        Err(e) => Err(e),
    }
}

pub(super) async fn speak(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    voice: Option<&str>,
    text: &str,
) -> Result<Vec<u8>, LlmError> {
    let ep = endpoint(p, "/api/v1/services/aigc/multimodal-generation/generation")?;
    let body = json!({ "model": model, "input": { "text": text, "voice": voice.unwrap_or("Cherry") } });
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    // The audio is a file to fetch, kept for a day. Its address comes as http, though
    // the store serves https too.
    let url = v["output"]["audio"]["url"]
        .as_str()
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .ok_or_else(|| LlmError::Protocol("DashScope sent no audio".into()))?;
    let url = match url.strip_prefix("http://") {
        Some(rest) if rest.split(['/', '?']).next().is_some_and(|h| h.ends_with(".aliyuncs.com")) => {
            format!("https://{rest}")
        }
        _ => url.to_string(),
    };
    tts::bytes(send_with_retry(http.get(url).timeout(FILE_WAIT)).await?).await
}

pub(super) async fn transcribe(
    http: &reqwest::Client,
    p: &Provider,
    model: &str,
    audio: &Audio,
    language: Option<&str>,
) -> Result<Transcript, LlmError> {
    if audio.bytes.len() > MAX_ASR_BYTES {
        return Err(LlmError::Config("Qwen-ASR takes recordings of at most 7 MB and 5 minutes".into()));
    }
    let media_type = audio.media_type.split(';').next().unwrap_or_default().trim();
    let data = format!("data:{media_type};base64,{}", base64::engine::general_purpose::STANDARD.encode(&audio.bytes));
    let mut body = json!({
        "model": model,
        "messages": [{ "role": "user", "content": [{ "type": "input_audio", "input_audio": { "data": data } }] }],
    });
    if let Some(l) = language.map(base_language).filter(|l| LANGUAGES.contains(&l.as_str())) {
        body["asr_options"] = json!({ "language": l });
    }
    let ep = endpoint(p, "/compatible-mode/v1/chat/completions")?;
    let v = json_body(send_with_retry(ep.post(http).timeout(FILE_WAIT).json(&body)).await?).await?;
    let message = &v["choices"][0]["message"];
    let heard = message["annotations"].as_array().into_iter().flatten().find_map(|a| a["language"].as_str());
    Ok(Transcript::new(message["content"].as_str().unwrap_or_default().into(), heard))
}
