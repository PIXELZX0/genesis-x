//! Speech, both ways, with the organization's models (Providers › Speech). Recordings
//! go to `transcribe` and live dictation over a WebSocket that relays audio to the
//! provider; `synthesize` reads text aloud, and agents do the same with their `speak`
//! tool. The providers' keys never leave the server.
use crate::{
    audit::{self, By},
    auth::Actor,
    error::{bad, ApiResult, AppError},
    rbac::org_access,
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::HeaderMap,
    response::{IntoResponse, Response},
    Json,
};
use gx_llm::{Audio, LiveEvent, LiveInput, LiveOptions, ModelType, Provider, ProviderKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

/// The organization's speech-to-text setting.
struct Config {
    credential: Uuid,
    kind: ProviderKind,
    model: String,
    live_model: Option<String>,
    language: Option<String>,
}

type ConfigRow = (Option<Uuid>, Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);

async fn load(st: &AppState, org: Uuid) -> ApiResult<(ConfigRow, Option<Config>)> {
    let row: ConfigRow = sqlx::query_as(
        "SELECT o.speech_credential_id, o.speech_model, o.speech_live_model, o.speech_language, p.name, p.kind
         FROM organizations o LEFT JOIN provider_credentials p ON p.id = o.speech_credential_id WHERE o.id = $1",
    )
    .bind(org)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("organization".into()))?;
    let cfg = match (&row.0, &row.1, row.5.as_deref().and_then(ProviderKind::parse)) {
        (Some(c), Some(m), Some(kind)) => Some(Config {
            credential: *c,
            kind,
            model: m.clone(),
            live_model: row.2.clone().filter(|_| kind.transcribes_live()),
            language: row.3.clone(),
        }),
        _ => None,
    };
    Ok((row, cfg))
}

/// The organization's text-to-speech setting.
struct VoiceConfig {
    credential: Uuid,
    model: String,
    voice: Option<String>,
}

type VoiceRow = (Option<Uuid>, Option<String>, Option<String>, Option<String>, Option<String>);

async fn load_voice(st: &AppState, org: Uuid) -> ApiResult<(VoiceRow, Option<VoiceConfig>)> {
    let row: VoiceRow = sqlx::query_as(
        "SELECT o.voice_credential_id, o.voice_model, o.voice_name, p.name, p.kind
         FROM organizations o LEFT JOIN provider_credentials p ON p.id = o.voice_credential_id WHERE o.id = $1",
    )
    .bind(org)
    .fetch_optional(&st.db)
    .await?
    .ok_or_else(|| AppError::NotFound("organization".into()))?;
    let cfg = match (row.0, &row.1) {
        (Some(credential), Some(model)) => Some(VoiceConfig { credential, model: model.clone(), voice: row.2.clone() }),
        _ => None,
    };
    Ok((row, cfg))
}

/// Whether the organization has a text-to-speech model, so its agents can speak.
pub async fn has_voice(st: &AppState, org: Uuid) -> bool {
    matches!(load_voice(st, org).await, Ok((_, Some(_))))
}

/// What every member may know: whether dictation works, live or not, and whether
/// replies can be read aloud. Admins also see the providers and models.
pub async fn get_config(State(st): State<AppState>, actor: Actor, Path(org): Path<Uuid>) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?;
    let ((cred, model, live_model, language, name, kind), cfg) = load(&st, org).await?;
    let defaults: serde_json::Map<String, Value> = ProviderKind::all()
        .filter_map(ProviderKind::parse)
        .filter(|k| k.transcribes())
        .map(|k| {
            let v = json!({ "model": k.default_transcription_model(), "live_model": k.default_live_model() });
            (k.as_str().to_string(), v)
        })
        .collect();
    let ((voice_cred, voice_model, voice_name, voice_provider, voice_kind), voice) = load_voice(&st, org).await?;
    let voice_defaults: serde_json::Map<String, Value> = ProviderKind::all()
        .filter_map(ProviderKind::parse)
        .filter(|k| k.speaks())
        .map(|k| (k.as_str().to_string(), json!({ "model": k.default_speech_model() })))
        .collect();
    Ok(Json(json!({
        "voice": {
            "enabled": voice.is_some(),
            "credential_id": voice_cred,
            "model": voice_model,
            "voice": voice_name,
            "provider": voice_cred.map(|id| json!({ "id": id, "name": voice_provider, "kind": voice_kind })),
            "defaults": voice_defaults,
            "max_chars": gx_llm::MAX_SPEECH_CHARS,
        },
        "enabled": cfg.is_some(),
        "live": cfg.as_ref().is_some_and(|c| c.live_model.is_some()),
        "credential_id": cred,
        "model": model,
        "live_model": live_model,
        "language": language,
        "provider": cred.map(|id| json!({ "id": id, "name": name, "kind": kind })),
        "defaults": defaults,
        "sample_rates": gx_llm::LIVE_SAMPLE_RATES,
    })))
}

#[derive(Deserialize)]
pub struct ConfigBody {
    /// The provider to transcribe with; null turns speech to text off.
    credential_id: Option<Uuid>,
    model: Option<String>,
    live_model: Option<String>,
    language: Option<String>,
}

fn trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

pub async fn set_config(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<ConfigBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let Some(cred) = b.credential_id else {
        sqlx::query(
            "UPDATE organizations SET speech_credential_id = NULL, speech_model = NULL, speech_live_model = NULL,
                speech_language = NULL WHERE id = $1",
        )
        .bind(org)
        .execute(&st.db)
        .await?;
        audit::record(&st.db, Some(org), By::User(&actor), "org.speech.off", "").await;
        return Ok(Json(json!({ "ok": true })));
    };
    let (name, kind) = owned(&st, org, cred).await?;
    if !kind.transcribes() {
        return Err(bad(format!("{name} ({}) does not offer speech to text", kind.as_str())));
    }
    let model = trimmed(b.model.as_deref())
        .or_else(|| kind.default_transcription_model().map(String::from))
        .ok_or_else(|| bad("enter a speech-to-text model id"))?;
    let asked_live = trimmed(b.live_model.as_deref()).filter(|_| kind.transcribes_live());
    let mut live_model = asked_live.clone().or_else(|| kind.default_live_model().map(String::from));
    let language = trimmed(b.language.as_deref()).map(|l| l.to_lowercase());
    if language.as_deref().is_some_and(|l| l.len() > 8 || !l.chars().all(|c| c.is_ascii_alphabetic() || c == '-')) {
        return Err(bad("language must be an ISO-639 code such as ko or en"));
    }
    // Check the models' types, then the key and the model with a moment of silence, so a
    // mistake shows here.
    let provider = crate::runtime::provider_for(&st, Some(cred)).await.map_err(|e| bad(e.to_string()))?;
    let catalog = provider.catalog().await;
    catalog.check(&model, ModelType::Transcription).map_err(bad)?;
    if let Some(m) = &live_model {
        catalog.check(m, ModelType::LiveTranscription).map_err(bad)?;
    }
    tokio::time::timeout(Duration::from_secs(60), provider.transcribe(&model, silence(), language.as_deref()))
        .await
        .map_err(|_| bad("the speech-to-text request timed out"))?
        .map_err(|e| bad(format!("{model}: {e}")))?;
    // Live dictation needs a session of its own to open. Without one people still
    // dictate by recording, so only a live model the admin asked for has to work.
    let mut live_error = None;
    if let Some(m) = &live_model {
        if let Err(e) = try_live(&provider, m, language.clone()).await {
            if asked_live.is_some() {
                return Err(bad(format!("{m}: {e}")));
            }
            live_error = Some(format!("{m}: {e}"));
            live_model = None;
        }
    }
    sqlx::query(
        "UPDATE organizations SET speech_credential_id = $2, speech_model = $3, speech_live_model = $4,
            speech_language = $5 WHERE id = $1",
    )
    .bind(org)
    .bind(cred)
    .bind(&model)
    .bind(&live_model)
    .bind(&language)
    .execute(&st.db)
    .await?;
    audit::record(&st.db, Some(org), By::User(&actor), "org.speech.set", &format!("{name} · {model}")).await;
    Ok(Json(json!({ "ok": true, "model": model, "live_model": live_model, "live_error": live_error })))
}

#[derive(Deserialize)]
pub struct VoiceBody {
    /// The provider to speak with; null turns text to speech off.
    credential_id: Option<Uuid>,
    model: Option<String>,
    voice: Option<String>,
}

pub async fn set_voice(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<VoiceBody>,
) -> ApiResult<Json<Value>> {
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let save = |cred: Option<Uuid>, model: Option<String>, voice: Option<String>| {
        sqlx::query(
            "UPDATE organizations SET voice_credential_id = $2, voice_model = $3, voice_name = $4 WHERE id = $1",
        )
        .bind(org)
        .bind(cred)
        .bind(model)
        .bind(voice)
        .execute(&st.db)
    };
    let Some(cred) = b.credential_id else {
        save(None, None, None).await?;
        audit::record(&st.db, Some(org), By::User(&actor), "org.voice.off", "").await;
        return Ok(Json(json!({ "ok": true })));
    };
    let (name, kind) = owned(&st, org, cred).await?;
    if !kind.speaks() {
        return Err(bad(format!("{name} ({}) does not offer text to speech", kind.as_str())));
    }
    let model = trimmed(b.model.as_deref())
        .or_else(|| kind.default_speech_model().map(String::from))
        .ok_or_else(|| bad("enter a text-to-speech model id"))?;
    let voice = trimmed(b.voice.as_deref());
    // Check the model's type, then say a word, so a mistake shows here.
    let provider = crate::runtime::provider_for(&st, Some(cred)).await.map_err(|e| bad(e.to_string()))?;
    provider.catalog().await.check(&model, ModelType::Speech).map_err(bad)?;
    tokio::time::timeout(Duration::from_secs(60), provider.synthesize(&model, voice.as_deref(), "Hello."))
        .await
        .map_err(|_| bad("the text-to-speech request timed out"))?
        .map_err(|e| bad(format!("{model}: {e}")))?;
    save(Some(cred), Some(model.clone()), voice.clone()).await?;
    audit::record(&st.db, Some(org), By::User(&actor), "org.voice.set", &format!("{name} · {model}")).await;
    Ok(Json(json!({ "ok": true, "model": model, "voice": voice })))
}

/// The name and kind of a provider of this organization.
async fn owned(st: &AppState, org: Uuid, cred: Uuid) -> ApiResult<(String, ProviderKind)> {
    let (owner, name, kind): (Uuid, String, String) =
        sqlx::query_as("SELECT org_id, name, kind FROM provider_credentials WHERE id = $1")
            .bind(cred)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::NotFound("provider".into()))?;
    if owner != org {
        return Err(AppError::NotFound("provider".into()));
    }
    Ok((name, ProviderKind::parse(&kind).ok_or_else(|| bad("unknown provider kind"))?))
}

/// Say `text` in the organization's voice.
async fn say(st: &AppState, org: Uuid, text: &str) -> ApiResult<Audio> {
    let (_, cfg) = load_voice(st, org).await?;
    let cfg = cfg.ok_or_else(|| bad("text to speech is off: an admin picks a model in Providers › Text to speech"))?;
    let p = crate::runtime::provider_for(st, Some(cfg.credential)).await.map_err(|e| bad(e.to_string()))?;
    tokio::time::timeout(Duration::from_secs(600), p.synthesize(&cfg.model, cfg.voice.as_deref(), text))
        .await
        .map_err(|_| bad("the text-to-speech request timed out"))?
        .map_err(|e| bad(format!("text to speech failed: {e}")))
}

/// Say `text` for an agent's `speak` tool.
pub async fn speak_for_agent(st: &AppState, org: Uuid, text: &str) -> Result<Audio, String> {
    say(st, org, &gx_llm::speakable(text)).await.map_err(|e| e.to_string())
}

#[derive(Deserialize)]
pub struct SynthesizeBody {
    /// Markdown is read as its words.
    text: String,
}

/// Read text aloud: the reply is the audio. Text past the limit is left unread.
pub async fn synthesize(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Json(b): Json<SynthesizeBody>,
) -> ApiResult<Response> {
    org_access(&st.db, &actor, org).await?;
    let mut text = gx_llm::speakable(&b.text);
    if let Some((end, _)) = text.char_indices().nth(gx_llm::MAX_SPEECH_CHARS) {
        text.truncate(end);
    }
    if text.is_empty() {
        return Err(bad("there is nothing to read aloud"));
    }
    let audio = say(&st, org, &text).await?;
    Ok(([(axum::http::header::CONTENT_TYPE, audio.media_type)], audio.bytes).into_response())
}

/// Open a live session and end it at once.
async fn try_live(p: &Provider, model: &str, language: Option<String>) -> Result<(), String> {
    let opts = LiveOptions { model: model.into(), sample_rate: 16000, language };
    match tokio::time::timeout(Duration::from_secs(30), p.transcribe_live(opts)).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("the provider did not answer".into()),
    }
}

/// Half a second of silence as a WAV file: 16 kHz, 16-bit mono.
fn silence() -> Audio {
    let samples = 8000u32;
    let data = samples * 2;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&16000u32.to_le_bytes());
    b.extend_from_slice(&32000u32.to_le_bytes()); // bytes per second
    b.extend_from_slice(&2u16.to_le_bytes()); // block align
    b.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    b.resize(44 + data as usize, 0);
    Audio { bytes: b, media_type: "audio/wav".into() }
}

/// The organization's provider, or why dictation is unavailable.
async fn provider(st: &AppState, actor: &Actor, org: Uuid) -> ApiResult<(Config, Provider)> {
    org_access(&st.db, actor, org).await?;
    let (_, cfg) = load(st, org).await?;
    let cfg = cfg.ok_or_else(|| bad("speech to text is off: an admin picks a model in Providers › Speech to text"))?;
    let p = crate::runtime::provider_for(st, Some(cfg.credential)).await.map_err(|e| bad(e.to_string()))?;
    debug_assert_eq!(p.kind, cfg.kind);
    Ok((cfg, p))
}

#[derive(Deserialize)]
pub struct TranscribeQuery {
    /// Overrides the organization's language for this recording.
    language: Option<String>,
}

/// Transcribe a recording sent as the request body (its type in `Content-Type`).
pub async fn transcribe(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<TranscribeQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    let (cfg, p) = provider(&st, &actor, org).await?;
    if body.is_empty() {
        return Err(bad("send the recording as the request body"));
    }
    let media_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let language = trimmed(q.language.as_deref()).or(cfg.language);
    let audio = Audio { bytes: body.to_vec(), media_type };
    let t = tokio::time::timeout(Duration::from_secs(180), p.transcribe(&cfg.model, audio, language.as_deref()))
        .await
        .map_err(|_| bad("the speech-to-text request timed out"))?
        .map_err(|e| bad(format!("speech to text failed: {e}")))?;
    Ok(Json(json!(t)))
}

#[derive(Deserialize)]
pub struct LiveQuery {
    /// Hz of the PCM the client sends (default 16000).
    sample_rate: Option<u32>,
    language: Option<String>,
}

/// Live dictation. The client sends binary messages of 16-bit little-endian mono PCM at
/// `sample_rate`, and text messages `{"type":"commit"}` (end the segment now) or
/// `{"type":"stop"}` (finish). The server sends `{"type":"ready"}`, then `partial`
/// and `final` messages with `text`, and `error` with `error`; it closes after the
/// last final once the client stopped.
pub async fn live(
    State(st): State<AppState>,
    actor: Actor,
    Path(org): Path<Uuid>,
    Query(q): Query<LiveQuery>,
    ws: WebSocketUpgrade,
) -> ApiResult<Response> {
    let (cfg, p) = provider(&st, &actor, org).await?;
    let model =
        cfg.live_model.clone().ok_or_else(|| bad("this provider does not transcribe live; send a recording"))?;
    let sample_rate = q.sample_rate.unwrap_or(16000);
    if !gx_llm::LIVE_SAMPLE_RATES.contains(&sample_rate) {
        return Err(bad(format!("sample_rate must be one of {:?}", gx_llm::LIVE_SAMPLE_RATES)));
    }
    let opts = LiveOptions { model, sample_rate, language: trimmed(q.language.as_deref()).or(cfg.language) };
    Ok(ws.protocols([crate::auth::WS_PROTOCOL]).on_upgrade(move |socket| relay(socket, p, opts)))
}

/// Longest one live dictation may run.
const MAX_LIVE: Duration = Duration::from_secs(15 * 60);

async fn relay(mut ws: WebSocket, p: Provider, opts: LiveOptions) {
    let send = |v: Value| Message::Text(v.to_string().into());
    let live = match p.transcribe_live(opts).await {
        Ok(l) => l,
        Err(e) => {
            let _ = ws.send(send(json!({ "type": "error", "error": e.to_string() }))).await;
            close(ws, 1011).await;
            return;
        }
    };
    if ws.send(send(json!({ "type": "ready" }))).await.is_err() {
        return;
    }
    let mut input = Some(live.input);
    let mut events = live.events;
    let deadline = tokio::time::sleep(MAX_LIVE);
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            ev = events.recv() => match ev {
                Some(ev) => {
                    let failed = matches!(ev, LiveEvent::Error { .. });
                    if ws.send(send(json!(ev))).await.is_err() || failed { break; }
                }
                // The provider is done: after a stop, or it went away.
                None => break,
            },
            msg = ws.recv(), if input.is_some() => match msg {
                Some(Ok(Message::Binary(b))) => {
                    if let Some(tx) = &input {
                        if tx.send(LiveInput::Audio(b.to_vec())).await.is_err() { input = None; }
                    }
                }
                Some(Ok(Message::Text(t))) => {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                    match v["type"].as_str() {
                        Some("commit") => {
                            if let Some(tx) = &input { let _ = tx.send(LiveInput::Commit).await; }
                        }
                        Some("stop") => input = None,
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                    // Gone: nobody will read the rest.
                    return;
                }
                Some(Ok(_)) => {}
            },
            _ = &mut deadline => {
                let _ = ws.send(send(json!({ "type": "error", "error": "live dictation is limited to 15 minutes" }))).await;
                break;
            }
        }
    }
    close(ws, 1000).await;
}

/// Closes with a status code (Foundation on Linux reports a close without one as a
/// lost connection), then waits a little for the client's reply: dropping the
/// connection at once can reset it before the client read the last messages.
/// Foundation on Linux also drops messages it has not handed out yet when a close
/// frame arrives with them, so the close follows the last message after a pause.
async fn close(mut ws: WebSocket, code: u16) {
    tokio::time::sleep(Duration::from_millis(250)).await;
    if ws.send(Message::Close(Some(axum::extract::ws::CloseFrame { code, reason: "".into() }))).await.is_err() {
        return;
    }
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(m)) = ws.recv().await {
            if matches!(m, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

/// Transcribe a recording an agent received (a voice note in a channel) with its
/// organization's model; `None` when speech to text is off there.
pub async fn transcribe_for_agent(st: &AppState, agent: Uuid, audio: Audio) -> anyhow::Result<Option<String>> {
    let (org,): (Uuid,) =
        sqlx::query_as("SELECT org_id FROM agents WHERE id = $1").bind(agent).fetch_one(&st.db).await?;
    let (_, Some(cfg)) = load(st, org).await.map_err(|e| anyhow::anyhow!("{e}"))? else { return Ok(None) };
    let p = crate::runtime::provider_for(st, Some(cfg.credential)).await.map_err(|e| anyhow::anyhow!("{e}"))?;
    let t = tokio::time::timeout(Duration::from_secs(180), p.transcribe(&cfg.model, audio, cfg.language.as_deref()))
        .await
        .map_err(|_| anyhow::anyhow!("timed out"))??;
    Ok(Some(t.text))
}

#[derive(Deserialize)]
pub struct ModelsQuery {
    /// `embedding` (default), `speech` (speech to text), `voice` (text to speech) or
    /// `decision` (System One, for the routers of model rules).
    r#for: Option<String>,
    /// For `voice`: the model whose voices are wanted.
    model: Option<String>,
}

/// Model ids a provider offers for embeddings, speech to text (recordings in `models`,
/// live in `live_models`), text to speech (with the `voices` of a model) or decisions, as
/// suggestions for the model fields. Only models of the type the field needs, and the
/// provider's default where it does not list any.
pub async fn provider_models(
    State(st): State<AppState>,
    actor: Actor,
    Path(id): Path<Uuid>,
    Query(q): Query<ModelsQuery>,
) -> ApiResult<Json<Value>> {
    let (org,): (Uuid,) = sqlx::query_as("SELECT org_id FROM provider_credentials WHERE id = $1")
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::NotFound("provider".into()))?;
    org_access(&st.db, &actor, org).await?.require_admin()?;
    let p = crate::runtime::provider_for(&st, Some(id)).await.map_err(|e| bad(e.to_string()))?;
    if q.r#for.as_deref() == Some("speech") {
        if !p.kind.transcribes() {
            return Ok(Json(json!({ "models": [], "live_models": [] })));
        }
        let c = p.catalog().await;
        let live = if p.kind.transcribes_live() { c.of_type(ModelType::LiveTranscription) } else { vec![] };
        return Ok(Json(json!({ "models": c.of_type(ModelType::Transcription), "live_models": live })));
    }
    if q.r#for.as_deref() == Some("voice") {
        if !p.kind.speaks() {
            return Ok(Json(json!({ "models": [], "voices": [] })));
        }
        let models = p.catalog().await.of_type(ModelType::Speech);
        let model =
            trimmed(q.model.as_deref()).or_else(|| p.kind.default_speech_model().map(String::from)).unwrap_or_default();
        return Ok(Json(json!({ "models": models, "voices": p.voices(&model).await })));
    }
    if q.r#for.as_deref() == Some("decision") {
        let models = if p.kind.decides() { p.catalog().await.of_type(ModelType::Decision) } else { vec![] };
        return Ok(Json(json!({ "models": models })));
    }
    let models = if p.kind.embeds() { p.catalog().await.of_type(ModelType::Embedding) } else { vec![] };
    Ok(Json(json!({ "models": models })))
}

#[cfg(test)]
mod tests {
    #[test]
    fn silence_is_a_wav_file() {
        let a = super::silence();
        assert_eq!(a.bytes.len(), 44 + 16000);
        assert_eq!(&a.bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(a.bytes[4..8].try_into().unwrap()) as usize, a.bytes.len() - 8);
    }
}
