//! What a provider's models are for. A model that chats cannot embed, one that embeds
//! cannot transcribe, and one that transcribes live often takes no recordings, so the
//! panel suggests and accepts only models of the right type for each setting.
//!
//! The provider's own model list decides where it states a type. Two keep the types in a
//! second list, which is read along with the first: Coral Bricks lists only what chats at
//! `/v1/models`, and everything in its public catalog; Experiential lists everything at
//! `/v1/models`, and says what goes in and comes out in its OpenRouter-style list. Where no
//! list states a type (OpenAI, Groq, most OpenAI-compatible servers), the model's name
//! does, and a name that says nothing is let through: the request made when a setting is
//! saved settles it.
use crate::*;
use serde_json::Value;

/// What a model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelType {
    Chat,
    Embedding,
    /// Speech to text, from a recording.
    Transcription,
    /// Speech to text, while people speak.
    LiveTranscription,
    /// Text to speech.
    Speech,
    Image,
    Video,
    Rerank,
    /// Answers typed questions with probabilities (System One).
    Decision,
    /// Anything else: voice conversations, moderation, music.
    Other,
}

impl ModelType {
    /// What to say of a model of this type where one of type `want` is needed.
    fn describe(self, want: Self) -> &'static str {
        match self {
            Self::Transcription | Self::LiveTranscription
                if !matches!(want, Self::Transcription | Self::LiveTranscription) =>
            {
                "is a speech-to-text model"
            }
            Self::Chat => "is a chat model",
            Self::Embedding => "is an embedding model",
            Self::Transcription => "transcribes recordings, not live audio",
            Self::LiveTranscription => "transcribes live audio, not recordings",
            Self::Speech => "is a text-to-speech model",
            Self::Image => "is an image model",
            Self::Video => "is a video model",
            Self::Rerank => "is a reranking model",
            Self::Decision => "is a System One (decision) model",
            Self::Other => "is another type of model",
        }
    }
    fn wanted(self) -> &'static str {
        match self {
            Self::Chat => "a chat model",
            Self::Embedding => "an embedding model",
            Self::Transcription => "a speech-to-text model",
            Self::LiveTranscription => "a live speech-to-text model",
            Self::Speech => "a text-to-speech model",
            Self::Decision => "a System One (decision) model",
            _ => "another model",
        }
    }
}

/// A type as model lists write it: OpenCode, Vercel, Venice, LM Studio, Coral Bricks and
/// Canopy Wave (`type`), OpenRouter, OpenScale and Bedrock (output modalities).
fn stated_word(w: &str) -> Option<ModelType> {
    Some(match w.to_ascii_lowercase().as_str() {
        "chat" | "llm" | "vlm" | "vision" | "language" | "text" | "completion" => ModelType::Chat,
        "embedding" | "embeddings" => ModelType::Embedding,
        "transcription" | "transcribe" | "asr" | "stt" | "speech-to-text" | "speech_to_text" => {
            ModelType::Transcription
        }
        "tts" | "speech" | "audio" | "text-to-speech" => ModelType::Speech,
        "image" | "inpaint" | "upscale" => ModelType::Image,
        "video" => ModelType::Video,
        "rerank" | "reranker" | "reranking" => ModelType::Rerank,
        // Vercel's list still has the older name.
        "decision" | "decisions" | "evaluation" => ModelType::Decision,
        "realtime" | "moderation" | "music" | "extraction" => ModelType::Other,
        _ => return None,
    })
}

/// A kind of request a list says a model answers: OrcaRouter's and New API's
/// `supported_endpoint_types`, Google's `supportedGenerationMethods`.
fn endpoint_word(w: &str) -> Option<ModelType> {
    Some(match w {
        "embeddings" | "embedContent" | "batchEmbedContents" | "embedText" => ModelType::Embedding,
        "openai" | "openai-response" | "anthropic" | "gemini" | "generateContent" => ModelType::Chat,
        "image-generation" => ModelType::Image,
        "openai-video" => ModelType::Video,
        _ => return None,
    })
}

fn collect(values: &[&Value], word: fn(&str) -> Option<ModelType>) -> Vec<ModelType> {
    let mut out = Vec::new();
    let mut add = |v: &Value| {
        // OpenScale writes `{"type": "text", …}` for each modality.
        if let Some(t) = v.as_str().or_else(|| v["type"].as_str()).and_then(word) {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    };
    for v in values {
        match v.as_array() {
            Some(a) => a.iter().for_each(&mut add),
            None => add(v),
        }
    }
    out
}

/// What the entry of a model list says the model is; empty when it does not say.
fn stated(m: &Value) -> Vec<ModelType> {
    collect(
        &[
            &m["type"],
            &m["model_type"],
            &m["architecture"]["output_modalities"],
            &m["output_modalities"],
            &m["outputModalities"],
        ],
        stated_word,
    )
}

/// What the modalities of a model on Experiential's list make it. They are plain ones
/// (text, audio, …): text comes out of a model that chats, transcribes, embeds, ranks or
/// decides, and `by_name` tells the last three apart. Empty when the entry has none.
fn by_modalities(id: &str, m: &Value, by_name: &[ModelType]) -> Vec<ModelType> {
    let list = |k: &str| -> Vec<&str> {
        m["architecture"][k].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
    };
    let (input, output) = (list("input_modalities"), list("output_modalities"));
    match (input.as_slice(), output.as_slice()) {
        (_, []) => Vec::new(),
        (["audio"], ["text"]) if live_only(id) => vec![ModelType::LiveTranscription],
        (["audio"], ["text"]) => vec![ModelType::Transcription],
        (_, ["text"]) if !by_name.is_empty() => by_name.to_vec(),
        (["text"], ["audio"]) => vec![ModelType::Speech],
        // Conversations by voice, and music.
        (_, ["audio"]) => vec![ModelType::Other],
        _ => stated(m),
    }
}

/// The entries of a gateway's list that agents may chat with: all but those known to be
/// for something else.
pub(crate) fn chat_entries(kind: ProviderKind, list: Vec<Value>) -> Vec<Value> {
    let names = Catalog::by_name(kind);
    let chats = |m: &Value| {
        let types = names.types_of(m["id"].as_str().unwrap_or_default(), Some(m));
        types.is_empty() || types.contains(&ModelType::Chat)
    };
    list.into_iter().filter(chats).collect()
}

/// A model's id without its maker and without what picks a cheaper or faster lane.
fn plain_id(id: &str) -> &str {
    let id = id.rsplit('/').next().unwrap_or(id);
    id.split(':').next().unwrap_or(id)
}

/// Coral Bricks' models: the chat models as `/v1/models` spells them
/// (`coralbricks/deepseek-v4.1-flash`), and from the public catalog
/// (`{"models": [{"slug": "clef-2", "type": "decision"}, …]}`) those that are not there.
fn with_coral_catalog(mut list: Vec<Value>, mut public: Value) -> Vec<Value> {
    let Value::Array(more) = public["models"].take() else { return list };
    for mut m in more {
        let Some(slug) = m["slug"].as_str().map(String::from) else { continue };
        if !list.iter().any(|l| l["id"].as_str().is_some_and(|id| plain_id(id) == slug)) {
            m["id"] = Value::String(slug);
            list.push(m);
        }
    }
    list
}

/// Experiential's models with what goes in and comes out of each, from its
/// OpenRouter-style list (`{"data": [{"canonical_slug", "architecture"}, …]}`).
fn with_modalities(mut list: Vec<Value>, or_style: &Value) -> Vec<Value> {
    let known: std::collections::HashMap<&str, &Value> = or_style["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| Some((m["canonical_slug"].as_str().or(m["id"].as_str()).map(plain_id)?, &m["architecture"])))
        .collect();
    for m in &mut list {
        if let Some(a) = m["id"].as_str().and_then(|id| known.get(plain_id(id))) {
            m["architecture"] = (*a).clone();
        }
    }
    list
}

/// What a model's name says it is, for the types whose names give them away; empty
/// when it does not tell.
fn named(id: &str) -> Vec<ModelType> {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit('/').next().unwrap_or(&id);
    let has = |w: &[&str]| w.iter().any(|w| name.contains(w));
    let starts = |w: &[&str]| w.iter().any(|w| name.starts_with(w));
    let token = |w: &[&str]| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| w.contains(&t));

    if decide::named(&id) {
        return vec![ModelType::Decision];
    }
    // TypeSafe's router answers with the chat model it picks.
    if starts(&["jev-router"]) {
        return vec![ModelType::Chat];
    }
    if token(&["tts"]) || starts(&["eleven_", "aura-", "orpheus", "kokoro"]) {
        return vec![ModelType::Speech];
    }
    if has(&["transcri", "whisper", "wizper", "scribe", "parakeet", "sensevoice", "paraformer", "moonshine"])
        || starts(&["canary-1b", "canary-qwen"])
        || token(&["asr", "stt"])
        || id.contains("deepgram/")
    {
        return vec![if live_only(name) { ModelType::LiveTranscription } else { ModelType::Transcription }];
    }
    if has(&["rerank"]) {
        return vec![ModelType::Rerank];
    }
    if has(&["embed", "all-minilm", "all-mpnet"]) || starts(&["bge-", "gte-", "e5-", "multilingual-e5", "voyage-"]) {
        return vec![ModelType::Embedding];
    }
    if has(&["dall-e", "gpt-image", "imagen", "stable-diffusion", "sdxl"]) || starts(&["flux"]) {
        return vec![ModelType::Image];
    }
    if starts(&["sora", "veo-"]) {
        return vec![ModelType::Video];
    }
    if has(&["moderation", "realtime"]) || starts(&["gpt-live"]) {
        return vec![ModelType::Other];
    }
    Vec::new()
}

/// Whether a speech-to-text model's name says it only takes live audio.
fn live_only(name: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| matches!(t, "live" | "realtime" | "streaming" | "flux"))
}

/// Whether the name is that of a well-known family of chat models. Only asked after
/// [`named`]: `gemini-embedding-001` is no chat model.
fn chat_family(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit('/').next().unwrap_or(&id);
    // The same families have models that draw, film, speak and decide.
    if ["image", "imagine", "video", "live", "voice", "decision"].iter().any(|w| name.contains(w)) {
        return false;
    }
    [
        "gpt-", "chatgpt-", "o1", "o3", "o4-", "claude-", "gemini-", "gemma", "llama", "qwen", "deepseek", "kimi",
        "glm-", "grok-",
    ]
    .iter()
    .any(|w| name.starts_with(w))
}

/// What a provider says it serves, as far as it says.
#[derive(Debug, Clone)]
pub struct Catalog {
    kind: ProviderKind,
    /// Model ids with their entries in the provider's list, in its order.
    models: Vec<(String, Value)>,
}

impl Catalog {
    fn new(kind: ProviderKind, models: Vec<(String, Value)>) -> Self {
        Self { kind, models }
    }

    /// What names alone tell, without asking the provider for its list.
    pub fn by_name(kind: ProviderKind) -> Self {
        Self::new(kind, Vec::new())
    }

    /// What `model` can be used for; empty when nobody can tell without trying.
    pub fn types(&self, model: &str) -> Vec<ModelType> {
        let model = model.trim();
        let model = if self.kind == ProviderKind::Gemini { model.trim_start_matches("models/") } else { model };
        let entry = self.models.iter().find(|(id, _)| id == model).map(|(_, m)| m);
        self.types_of(model, entry)
    }

    fn types_of(&self, id: &str, entry: Option<&Value>) -> Vec<ModelType> {
        use ModelType::*;
        if self.kind == ProviderKind::Echo {
            return vec![Chat, Embedding, Transcription, LiveTranscription, Speech, Decision];
        }
        let by_name = named(id);
        let said = entry.map(stated).unwrap_or_default();
        // Whatever TypeSafe names its next models: it has no other type.
        if self.kind == ProviderKind::Typesafe {
            return vec![Decision];
        }
        if self.kind == ProviderKind::Experiential {
            let types = entry.map(|m| by_modalities(id, m, &by_name)).unwrap_or_default();
            if !types.is_empty() {
                return types;
            }
        }
        // Vercel calls the models that only take live audio transcription models too;
        // the other lists have the ones that take recordings.
        if self.kind == ProviderKind::Vercel && said.contains(&Transcription) && live_only(id) {
            return vec![LiveTranscription];
        }
        if said.contains(&Transcription) || (said.is_empty() && by_name.contains(&Transcription)) {
            // OpenAI's current model takes recordings and, one turn at a time, live audio.
            if self.kind == ProviderKind::Openai && id.starts_with("gpt-transcribe") {
                return vec![Transcription, LiveTranscription];
            }
            return vec![Transcription];
        }
        if !said.is_empty() {
            return said;
        }
        if !by_name.is_empty() {
            return by_name;
        }
        let answers = entry
            .map(|m| collect(&[&m["supported_endpoint_types"], &m["supportedGenerationMethods"]], endpoint_word))
            .unwrap_or_default();
        if !answers.is_empty() {
            return answers;
        }
        // Self-hosted servers can embed with any model, chat models among them.
        if self.kind != ProviderKind::OpenaiCompat && chat_family(id) {
            return vec![Chat];
        }
        Vec::new()
    }

    /// The models of type `want`, the provider's default first.
    pub fn of_type(&self, want: ModelType) -> Vec<String> {
        let default = match want {
            ModelType::Embedding => self.kind.default_embedding_model(),
            ModelType::Transcription => self.kind.default_transcription_model(),
            ModelType::LiveTranscription => self.kind.default_live_model(),
            ModelType::Speech => self.kind.default_speech_model(),
            ModelType::Decision => self.kind.default_decision_model(),
            _ => None,
        };
        let usable = |id: &str| match self.kind {
            // Its other embedding models want request formats of their own.
            ProviderKind::Bedrock if want == ModelType::Embedding => {
                id.contains("titan-embed") || id.contains("cohere.embed")
            }
            // Answered hours later.
            ProviderKind::Openrouter => !id.ends_with(":batch"),
            _ => true,
        };
        let mut out: Vec<String> = self
            .models
            .iter()
            .filter(|(id, m)| usable(id) && self.types_of(id, Some(m)).contains(&want))
            .map(|(id, _)| id.clone())
            .collect();
        if let Some(d) = default {
            match out.iter().position(|m| m == d) {
                Some(i) => {
                    let d = out.remove(i);
                    out.insert(0, d);
                }
                // Not in a list that has others of its type: the provider dropped it.
                None if out.is_empty() => out.push(d.to_string()),
                None => {}
            }
        }
        out
    }

    /// Refuse a model known to be of another type than `want`, saying what it is and
    /// what to use in its place.
    pub fn check(&self, model: &str, want: ModelType) -> Result<(), String> {
        let types = self.types(model);
        if types.is_empty() || types.contains(&want) {
            return Ok(());
        }
        let like = self.of_type(want).first().map(|m| format!(", such as {m}")).unwrap_or_default();
        Err(format!("{model} {}. This setting needs {}{like}.", types[0].describe(want), want.wanted()))
    }
}

/// Longest the model list may take. Without it, names decide.
const LIST_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

impl Provider {
    /// What the provider says its models are for. A list that fails or takes too long
    /// comes back empty: names still tell most types apart.
    pub async fn catalog(&self) -> Catalog {
        let models = match tokio::time::timeout(LIST_WAIT, self.catalog_entries()).await {
            Ok(Ok(m)) => m,
            Ok(Err(e)) => {
                tracing::debug!(kind = self.kind.as_str(), "could not list models: {e}");
                Vec::new()
            }
            Err(_) => Vec::new(),
        };
        Catalog::new(self.kind, models)
    }

    async fn catalog_entries(&self) -> Result<Vec<(String, Value)>, LlmError> {
        let http = Self::http();
        let known = |ids: &[&str]| ids.iter().map(|m| (m.to_string(), Value::Null)).collect();
        let (list, id, prefix) = match self.kind {
            // Nothing to ask: neither lists its models.
            ProviderKind::Voyage => return Ok(known(embed::VOYAGE_MODELS)),
            ProviderKind::Elevenlabs => return Ok(known(speech::ELEVENLABS_MODELS)),
            ProviderKind::Cohere => return Ok(known(speech::COHERE_MODELS)),
            ProviderKind::Dashscope => return Ok(known(speech::DASHSCOPE_MODELS)),
            ProviderKind::Echo => return Ok(known(&["echo"])),
            ProviderKind::Anthropic | ProviderKind::ChatgptCodex | ProviderKind::Plugin => return Ok(Vec::new()),
            ProviderKind::Gemini => (gemini::model_list(&http, self).await?["models"].take(), "name", "models/"),
            ProviderKind::Vertex => {
                (vertex::model_list(&http, self).await?["publisherModels"].take(), "name", "publishers/google/models/")
            }
            ProviderKind::Typesafe => return decide::typesafe_list(&http, self).await,
            ProviderKind::Bedrock => {
                (bedrock::model_list(&http, self, "").await?["modelSummaries"].take(), "modelId", "")
            }
            kind => {
                let g = gateway(kind).expect("remaining kinds are gateways");
                // These two list only chat models unless asked for the rest.
                let query = match kind {
                    ProviderKind::Openrouter => "?output_modalities=all",
                    ProviderKind::Venice => "?type=all",
                    _ => "",
                };
                let list = self.gateway_list(&http, &g, query).await;
                let list = if kind == ProviderKind::Coralbricks {
                    // What does not chat is only in the catalog, so that alone will do.
                    let public = self.coral_catalog(&http).await.unwrap_or_else(|e| {
                        tracing::debug!("could not read Coral Bricks' catalog: {e}");
                        Value::Null
                    });
                    with_coral_catalog(list.unwrap_or_default(), public)
                } else {
                    list?
                };
                (Value::Array(list), "id", "")
            }
        };
        let Value::Array(list) = list else { return Ok(Vec::new()) };
        Ok(list.into_iter().filter_map(|m| Some((m[id].as_str()?.trim_start_matches(prefix).to_string(), m))).collect())
    }

    /// The entries of a gateway's model list, `query` added to its address.
    pub(crate) async fn gateway_list(
        &self,
        http: &reqwest::Client,
        g: &Gateway,
        query: &str,
    ) -> Result<Vec<Value>, LlmError> {
        let root = self.root(g)?;
        let read = |path: String| {
            let ep = self.gateway_headers(Endpoint::new(format!("{root}{path}")).bearer(self.key()), None);
            let http = http.clone();
            async move { json_body(send_with_retry(ep.get(&http)).await?).await }
        };
        let entries = |mut v: Value| match if v.is_array() { v } else { v["data"].take() } {
            Value::Array(l) => l,
            _ => Vec::new(),
        };
        let list = read(format!("{}{query}", g.models));
        if self.kind != ProviderKind::Experiential {
            return Ok(entries(list.await?));
        }
        let (list, or_style) = tokio::join!(list, read("/api/v1/models".into()));
        // Without it names still tell most types apart.
        let or_style = or_style.unwrap_or_else(|e| {
            tracing::debug!("could not read Experiential's modalities: {e}");
            Value::Null
        });
        Ok(with_modalities(entries(list?), &or_style))
    }

    /// Everything Coral Bricks serves. It is public and on their website, so no key goes
    /// there; a provider with an address of its own is asked at that address.
    async fn coral_catalog(&self, http: &reqwest::Client) -> Result<Value, LlmError> {
        let own = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty());
        let root = own.unwrap_or("https://www.coralbricks.ai").trim_end_matches('/');
        json_body(send_with_retry(Endpoint::new(format!("{root}/api/public/models")).get(http)).await?).await
    }
}

#[cfg(test)]
mod tests {
    use super::ModelType::*;
    use super::*;
    use serde_json::json;

    fn catalog(kind: ProviderKind, list: Value) -> Catalog {
        let id = |m: &Value| m["id"].as_str().unwrap().to_string();
        Catalog::new(kind, list.as_array().unwrap().iter().map(|m| (id(m), m.clone())).collect())
    }

    #[test]
    fn names_tell_types_apart() {
        for (id, t) in [
            ("text-embedding-3-small", Embedding),
            ("gemini-embedding-001", Embedding),
            ("BAAI/bge-m3", Embedding),
            ("intfloat/multilingual-e5-large", Embedding),
            ("amazon.titan-embed-text-v2:0", Embedding),
            ("voyage-4", Embedding),
            ("BAAI/bge-reranker-v2-m3", Rerank),
            ("whisper-large-v3-turbo", Transcription),
            ("nvidia/parakeet-tdt-0.6b-v3", Transcription),
            ("gpt-4o-transcribe-diarize", Transcription),
            ("mistral/voxtral-mini-transcribe-3", Transcription),
            ("qwen3-asr-flash", Transcription),
            ("inworld/inworld-stt-1", Transcription),
            ("deepgram/nova-3", Transcription),
            ("deepgram/aura-2", Speech),
            ("deepgram/flux-tts", Speech),
            ("deepgram/flux-general-en", LiveTranscription),
            ("scribe_v2", Transcription),
            ("scribe_v2_realtime", LiveTranscription),
            ("scribe_v3_live", LiveTranscription),
            ("gpt-live-transcribe", LiveTranscription),
            ("gpt-realtime-whisper", LiveTranscription),
            ("gemini-transcribe-live-1", LiveTranscription),
            ("microsoft/mai-transcribe-2-streaming", LiveTranscription),
            ("gpt-4o-mini-tts", Speech),
            ("gpt-image-1", Image),
            ("gpt-realtime-2", Other),
            ("typesafe/jev-1.13", Decision),
            ("~typesafe/jev-latest", Decision),
            ("nimble:latest", Decision),
            ("clef:cloud", Decision),
            ("Microsoft-Decision-1", Decision),
            ("typesafe/jev-router", Chat),
            ("typesafe-ai/jev", Decision),
            ("clef-2", Decision),
            ("cloudflare/clef-omni", Decision),
            ("clef-api", Decision),
            ("perplexity/pplx-decider-flash-v1.3", Decision),
            ("qwen3-tts-value", Speech),
            ("qwen3-asr-1.7b-fast", Transcription),
        ] {
            assert_eq!(named(id), vec![t], "{id}");
        }
        // Chat models, and names nobody knows.
        for id in [
            "gpt-6.2-sol",
            "amazon.nova-pro-v1:0",
            "claude-opus-5-5",
            "gemini-3.5-flash",
            "my-finetune",
            "voxtral-small-latest",
        ] {
            assert_eq!(named(id), vec![], "{id}");
        }
    }

    #[test]
    fn a_stated_type_wins_over_the_name() {
        // OpenCode Zen and Go, Vercel, Venice.
        let zen = catalog(
            ProviderKind::OpencodeZen,
            json!([
                { "id": "glm-5.3", "type": "chat" },
                { "id": "qwen3-embedding-8b", "type": "embedding" },
                { "id": "gpt-transcribe", "type": "transcription" },
                { "id": "whisper-chat", "type": "chat" },
            ]),
        );
        assert_eq!(zen.of_type(Embedding), ["qwen3-embedding-8b"]);
        assert_eq!(zen.of_type(Transcription), ["gpt-transcribe"]);
        assert_eq!(zen.types("whisper-chat"), [Chat]);
        assert!(zen.check("gpt-transcribe", Transcription).is_ok());
        assert_eq!(
            zen.check("glm-5.3", Embedding).unwrap_err(),
            "glm-5.3 is a chat model. This setting needs an embedding model, such as qwen3-embedding-8b."
        );

        // Vercel lists live models too, under the same type.
        let vercel = catalog(
            ProviderKind::Vercel,
            json!([
                { "id": "deepgram/flux-general-en", "type": "transcription" },
                { "id": "assemblyai/universal-3.6-pro-realtime", "type": "transcription" },
                { "id": "deepgram/nova-3", "type": "transcription" },
                { "id": "openai/gpt-transcribe", "type": "transcription" },
            ]),
        );
        assert_eq!(vercel.of_type(Transcription), ["openai/gpt-transcribe", "deepgram/nova-3"]);
        let e = vercel.check("deepgram/flux-general-en", Transcription).unwrap_err();
        assert!(e.contains("transcribes live audio, not recordings"), "{e}");

        let or = catalog(
            ProviderKind::Openrouter,
            json!([
                { "id": "openai/gpt-audio", "architecture": { "output_modalities": ["text", "audio"] } },
                { "id": "qwen/qwen3-embedding-8b", "architecture": { "output_modalities": ["embeddings"] } },
                { "id": "qwen/qwen3-embedding-8b:batch", "architecture": { "output_modalities": ["embeddings"] } },
                { "id": "nvidia/nemotron-asr-streaming", "architecture": { "output_modalities": ["transcription"] } },
                { "id": "openai/gpt-transcribe", "architecture": { "output_modalities": ["transcription"] } },
            ]),
        );
        assert_eq!(or.types("openai/gpt-audio"), [Chat, Speech]);
        assert_eq!(or.of_type(Embedding), ["qwen/qwen3-embedding-8b"]);
        // OpenRouter takes recordings for a model that could also stream.
        assert_eq!(or.of_type(Transcription), ["openai/gpt-transcribe", "nvidia/nemotron-asr-streaming"]);
        assert!(or.check("openai/gpt-audio", Transcription).is_err());
    }

    #[test]
    fn decision_models_are_told_from_the_ones_that_chat() {
        let or = catalog(
            ProviderKind::Openrouter,
            json!([
                { "id": "acme/judge", "architecture": { "output_modalities": ["decisions"] } },
                { "id": "typesafe/jev-1.13", "architecture": { "output_modalities": ["decisions"] } },
                { "id": "typesafe/jev-router", "architecture": { "output_modalities": ["text"] } },
            ]),
        );
        assert_eq!(or.of_type(Decision), ["typesafe/jev-1.13", "acme/judge"]);
        assert_eq!(
            or.check("typesafe/jev-router", Decision).unwrap_err(),
            "typesafe/jev-router is a chat model. This setting needs a System One (decision) model, such as typesafe/jev-1.13."
        );
        let names = Catalog::by_name(ProviderKind::Openrouter);
        assert!(names.check("anthropic/claude-opus-5.5", Decision).is_err());
        assert!(names.check("acme/judge", Decision).is_ok());
        // Ollama serves both kinds in one untyped list.
        assert!(!ProviderKind::OpenaiCompat.chats_with("nimble:latest"));
        assert!(ProviderKind::Orcarouter.chats_with("typesafe/jev-router"));
        assert!(Catalog::by_name(ProviderKind::OpenaiCompat).check("d1-omni:600m", Decision).is_ok());
    }

    #[test]
    fn coral_bricks_types_come_from_its_public_catalog() {
        let chat = json!([{ "id": "coralbricks/deepseek-v4.1-flash", "type": "chat" }]);
        let public = json!({ "models": [
            { "slug": "deepseek-v4.1-flash", "type": "chat" },
            { "slug": "qwen3-tts-value", "type": "speech" },
            { "slug": "qwen3-tts", "type": "speech" },
            { "slug": "whisper-large-v3-turbo", "type": "transcription" },
            { "slug": "qwen3-asr-1.7b", "type": "transcription" },
            { "slug": "clef-2", "type": "decision" },
        ] });
        let list = with_coral_catalog(chat.as_array().unwrap().clone(), public);
        let c = catalog(ProviderKind::Coralbricks, Value::Array(list));
        assert_eq!(c.of_type(Chat), ["coralbricks/deepseek-v4.1-flash"]);
        assert_eq!(c.of_type(Speech), ["qwen3-tts", "qwen3-tts-value"]);
        assert_eq!(c.of_type(Transcription), ["whisper-large-v3-turbo", "qwen3-asr-1.7b"]);
        assert_eq!(c.of_type(Decision), ["clef-2"]);
        assert!(c.check("qwen3-tts", Decision).unwrap_err().ends_with("such as clef-2."));
        // Without the catalog the defaults are still offered.
        let c = catalog(ProviderKind::Coralbricks, Value::Array(with_coral_catalog(vec![], Value::Null)));
        assert_eq!((c.of_type(Speech), c.of_type(Decision)), (vec!["qwen3-tts".into()], vec!["clef-2".into()]));
    }

    #[test]
    fn experiential_types_come_from_its_modalities() {
        let m = |id: &str, input: &[&str], output: &[&str]| {
            json!({ "id": format!("maker/{id}"), "canonical_slug": id,
                    "architecture": { "input_modalities": input, "output_modalities": output } })
        };
        let or_style = json!({ "data": [
            m("claude-opus-5.5", &["text", "image", "pdf"], &["text"]),
            m("gpt-audio", &["text", "audio"], &["text", "audio"]),
            m("gpt-transcribe", &["audio"], &["text"]),
            m("gpt-live-transcribe", &["audio"], &["text"]),
            m("deepgram-nova-3", &["audio"], &["text"]),
            m("eleven_flash_v2_5", &["text"], &["audio"]),
            m("gpt-realtime-2", &["text", "audio"], &["audio"]),
            m("lyria-3-pro-preview", &["text", "image"], &["audio"]),
            m("aoai-sora", &["text", "image"], &["video"]),
            m("embed-v-4-0", &["text"], &["text"]),
            m("mistral-embed", &["text"], &["embedding"]),
            m("clef", &["text"], &["text"]),
            m("stable-outpaint", &["text", "image"], &["image"]),
        ] });
        let ids = or_style["data"].as_array().unwrap().iter().map(|m| json!({ "id": m["canonical_slug"] }));
        let ids: Vec<Value> = ids.chain([json!({ "id": "claude-opus-5.5:free" })]).collect();
        let list = with_modalities(ids.clone(), &or_style);
        let c = catalog(ProviderKind::Experiential, Value::Array(list.clone()));
        assert_eq!(c.of_type(Chat), ["claude-opus-5.5", "gpt-audio", "claude-opus-5.5:free"]);
        assert_eq!(c.of_type(Transcription), ["gpt-transcribe", "deepgram-nova-3"]);
        assert_eq!(c.types("gpt-live-transcribe"), [LiveTranscription]);
        assert_eq!(c.of_type(Speech), ["eleven_flash_v2_5", "gpt-audio"]);
        assert_eq!(c.of_type(Embedding), ["embed-v-4-0", "mistral-embed"]);
        assert_eq!(c.of_type(Decision), ["clef"]);
        assert_eq!(c.types("aoai-sora"), [Video]);
        // The menu of models to chat with leaves the rest out.
        assert_eq!(chat_entries(ProviderKind::Experiential, list).len(), 3);
        // Without the second list, names tell.
        let c = catalog(ProviderKind::Experiential, Value::Array(with_modalities(ids, &Value::Null)));
        assert_eq!(c.of_type(Decision), ["clef"]);
        assert!(c.types("claude-opus-5.5").contains(&Chat) && c.types("gpt-transcribe") == [Transcription]);
    }

    #[test]
    fn untyped_lists_go_by_name_and_endpoints() {
        let ids = [
            "gpt-6.2-sol",
            "text-embedding-3-large",
            "text-embedding-3-small",
            "gpt-transcribe",
            "gpt-live-transcribe",
            "tts-1",
        ];
        let openai =
            catalog(ProviderKind::Openai, ids.iter().map(|id| json!({ "id": id, "object": "model" })).collect());
        assert_eq!(openai.of_type(Embedding), ["text-embedding-3-small", "text-embedding-3-large"]);
        assert_eq!(openai.of_type(Transcription), ["gpt-transcribe"]);
        assert_eq!(openai.of_type(LiveTranscription), ["gpt-live-transcribe", "gpt-transcribe"]);
        assert!(openai.check("gpt-6.2-sol", Embedding).is_err());
        assert!(openai.check("gpt-live-transcribe", Transcription).is_err());
        assert!(openai.check("whisper-1", Embedding).unwrap_err().starts_with("whisper-1 is a speech-to-text model. "));
        assert!(openai.check("tts-1", Transcription).is_err());
        assert!(openai.check("something-new", Transcription).is_ok());

        let orca = catalog(
            ProviderKind::Orcarouter,
            json!([
                { "id": "openai/text-embedding-3-small", "supported_endpoint_types": ["embeddings"] },
                { "id": "acme/vectors", "supported_endpoint_types": ["embeddings"] },
                { "id": "acme/talks", "supported_endpoint_types": ["openai", "anthropic"] },
            ]),
        );
        assert_eq!(orca.of_type(Embedding), ["openai/text-embedding-3-small", "acme/vectors"]);
        assert!(orca.check("acme/talks", Embedding).is_err());

        // Google lists its transcription models with the method chat models use.
        let gemini = catalog(
            ProviderKind::Gemini,
            json!([
                { "id": "gemini-3.5-flash", "supportedGenerationMethods": ["generateContent"] },
                { "id": "gemini-embedding-001", "supportedGenerationMethods": ["embedContent"] },
                { "id": "gemini-transcribe-1", "supportedGenerationMethods": ["generateContent"] },
            ]),
        );
        assert_eq!(gemini.of_type(Transcription), ["gemini-transcribe-1"]);
        assert_eq!(gemini.of_type(LiveTranscription), ["gemini-transcribe-live-1"]);
        assert!(gemini.check("models/gemini-embedding-001", Embedding).is_ok());
        assert!(gemini.check("gemini-3.5-flash", Embedding).is_err());
    }

    #[test]
    fn without_a_list_names_decide() {
        let c = |kind| Catalog::new(kind, Vec::new());
        assert_eq!(c(ProviderKind::Groq).of_type(Transcription), ["whisper-large-v3-turbo"]);
        assert!(c(ProviderKind::Groq).check("llama-4-scout", Transcription).is_err());
        assert!(c(ProviderKind::OpenaiCompat).check("text-embedding-3-small", Transcription).is_err());
        // Ollama and vLLM embed with chat models.
        assert!(c(ProviderKind::OpenaiCompat).check("llama3.2", Embedding).is_ok());
        assert!(c(ProviderKind::Echo).check("anything", LiveTranscription).is_ok());
    }

    #[tokio::test]
    async fn asks_openrouter_and_venice_for_every_model() {
        for (kind, path) in [
            (ProviderKind::Openrouter, "GET /v1/models?output_modalities=all "),
            (ProviderKind::Venice, "GET /v1/models?type=all "),
            (ProviderKind::Groq, "GET /v1/models "),
        ] {
            let (url, req) =
                embed::tests::serve_once(r#"{"data":[{"id":"openai/whisper-large-v3","type":"asr"}]}"#).await;
            let p = Provider { kind, base_url: Some(url), api_key: Some("k".into()), region: None, custom: None };
            assert_eq!(p.catalog().await.of_type(Transcription), ["openai/whisper-large-v3"]);
            let req = req.await.unwrap();
            assert!(req.starts_with(path), "{req}");
        }
        // Nobody answers: the defaults are still suggested.
        let p =
            Provider { kind: ProviderKind::OpenaiCompat, base_url: None, api_key: None, region: None, custom: None };
        assert_eq!(p.catalog().await.of_type(Embedding), ["text-embedding-3-small"]);
    }
}
