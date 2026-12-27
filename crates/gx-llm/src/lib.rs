//! Provider-neutral chat types and streaming clients.
//!
//! The agent runtime only sees [`Message`], [`ContentBlock`] and [`StreamEvent`]; each
//! wire-format module (Anthropic Messages, OpenAI Chat Completions, OpenAI Responses,
//! Gemini generateContent, Bedrock Converse) converts to and from its own format, and
//! [`ProviderKind`] picks the format, endpoint and authentication for a provider.

mod anthropic;
mod bedrock;
mod catalog;
pub mod codex;
mod custom;
mod decide;
mod echo;
mod embed;
mod gemini;
mod google_auth;
mod models;
mod openai;
mod quota;
mod responses;
mod speech;
mod types;
mod vertex;

pub use catalog::{Catalog, ModelType};
pub use custom::{CustomApi, CustomEffort, CustomKey, CustomModel, CustomWire};
pub use decide::Question;
pub use embed::{echo_embedding, EmbedTask, ECHO_DIMS};
pub use models::ModelInfo;
pub use quota::{Balance, Quota, QuotaWindow, WindowKind};
pub use speech::{
    speakable, Audio, LiveEvent, LiveInput, LiveOptions, LiveTranscriber, Transcript, Voice, LIVE_SAMPLE_RATES,
    MAX_AUDIO_BYTES, MAX_SPEECH_CHARS,
};
pub use types::*;

use futures::stream::BoxStream;
use std::{
    borrow::Cow,
    sync::{Arc, LazyLock},
};

pub type EventStream = BoxStream<'static, Result<StreamEvent, LlmError>>;

/// Where and how to reach a model.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Anthropic,
    /// Google AI Studio (Gemini API key).
    Gemini,
    /// ChatGPT subscription through the Codex backend (OAuth tokens, not an API key).
    ChatgptCodex,
    /// Google Cloud Vertex AI: Gemini models, and Claude models through Anthropic on Vertex.
    Vertex,
    /// Amazon Bedrock Converse API.
    Bedrock,
    Openrouter,
    OpencodeZen,
    OpencodeGo,
    Openscale,
    Orcarouter,
    Crowllm,
    Experiential,
    /// Venice AI: private, uncensored open models over an OpenAI-compatible API.
    Venice,
    /// OpenAI's own API (an API key); every model goes through the Responses API.
    Openai,
    /// Vercel AI Gateway: every lab's models as `creator/model`.
    Vercel,
    /// SubQ (Subquadratic): long-context Savant models. Its reasoning comes back
    /// encrypted and is sent back unchanged.
    Subq,
    Groq,
    Cerebras,
    /// DeepSeek: with tools, every earlier `reasoning_content` must be sent back.
    Deepseek,
    /// Moonshot AI (Kimi).
    Moonshot,
    /// Z.ai (GLM). The Coding Plan endpoint is a custom base URL.
    Zai,
    /// Canopy Wave: open models as `vendor/model`.
    Canopywave,
    /// Coral Bricks: DeepSeek, Ergo and Qwen in Value, Standard and Fast tiers.
    Coralbricks,
    OpenaiCompat,
    /// Voyage AI: embeddings only.
    Voyage,
    /// ElevenLabs: speech only, Scribe for text and its voices for speech.
    Elevenlabs,
    /// Cohere: speech to text (Transcribe) only.
    Cohere,
    /// Alibaba Cloud Model Studio: Qwen's speech models only.
    Dashscope,
    /// An API a plugin of the organization declares (see [`CustomApi`]).
    Plugin,
    /// TypeSafe: System One models (Jev), which decide and write no text.
    Typesafe,
    /// Offline provider for development and tests: echoes text and turns `run: <cmd>`
    /// into a `bash` tool call. Never talks to the network.
    Echo,
}

/// Words in the ids of OpenAI's and Groq's speech, image, embedding and safety models.
const NOT_CHAT: &[&str] = &[
    "embedding",
    "tts",
    "whisper",
    "transcribe",
    "dall-e",
    "image",
    "moderation",
    "realtime",
    "audio",
    "guard",
    "orpheus",
    "sora",
    "davinci",
    "babbage",
    "search",
];

const KINDS: &[(ProviderKind, &str)] = &[
    (ProviderKind::Anthropic, "anthropic"),
    (ProviderKind::Gemini, "gemini"),
    (ProviderKind::ChatgptCodex, "chatgpt_codex"),
    (ProviderKind::Vertex, "vertex"),
    (ProviderKind::Bedrock, "bedrock"),
    (ProviderKind::Openrouter, "openrouter"),
    (ProviderKind::OpencodeZen, "opencode_zen"),
    (ProviderKind::OpencodeGo, "opencode_go"),
    (ProviderKind::Openscale, "openscale"),
    (ProviderKind::Orcarouter, "orcarouter"),
    (ProviderKind::Crowllm, "crowllm"),
    (ProviderKind::Experiential, "experiential"),
    (ProviderKind::Venice, "venice"),
    (ProviderKind::Openai, "openai"),
    (ProviderKind::Vercel, "vercel"),
    (ProviderKind::Subq, "subq"),
    (ProviderKind::Groq, "groq"),
    (ProviderKind::Cerebras, "cerebras"),
    (ProviderKind::Deepseek, "deepseek"),
    (ProviderKind::Moonshot, "moonshot"),
    (ProviderKind::Zai, "zai"),
    (ProviderKind::Canopywave, "canopywave"),
    (ProviderKind::Coralbricks, "coralbricks"),
    (ProviderKind::OpenaiCompat, "openai_compat"),
    (ProviderKind::Voyage, "voyage"),
    (ProviderKind::Elevenlabs, "elevenlabs"),
    (ProviderKind::Cohere, "cohere"),
    (ProviderKind::Dashscope, "dashscope"),
    (ProviderKind::Plugin, "plugin"),
    (ProviderKind::Typesafe, "typesafe"),
    (ProviderKind::Echo, "echo"),
];

impl ProviderKind {
    pub fn parse(s: &str) -> Option<Self> {
        KINDS.iter().find(|(_, n)| *n == s).map(|(k, _)| *k)
    }
    pub fn as_str(&self) -> &'static str {
        KINDS.iter().find(|(k, _)| k == self).map(|(_, n)| *n).expect("every kind is listed")
    }
    pub fn all() -> impl Iterator<Item = &'static str> {
        KINDS.iter().map(|(_, n)| *n)
    }
    /// Whether creating the provider requires a secret (key, credentials JSON or tokens).
    /// For a plugin's provider its declaration says.
    pub fn needs_secret(&self) -> bool {
        !matches!(self, Self::OpenaiCompat | Self::Plugin | Self::Echo)
    }
    /// Whether the provider has no default endpoint, so a base URL is required.
    pub fn needs_base_url(&self) -> bool {
        matches!(self, Self::OpenaiCompat)
    }
    /// Whether agents can chat with the provider's models. Voyage AI only embeds,
    /// ElevenLabs, Cohere and DashScope are used for speech only, and TypeSafe decides.
    pub fn chats(&self) -> bool {
        !matches!(self, Self::Voyage | Self::Elevenlabs | Self::Cohere | Self::Dashscope | Self::Typesafe)
    }
    /// Whether an id from the provider's model list is one agents can chat with. OpenAI
    /// and Groq list speech, image and safety models without marking them; SubQ's Snap
    /// serves only its Decisions API, and System One models have names that tell.
    pub fn chats_with(&self, model: &str) -> bool {
        let m = model.to_ascii_lowercase();
        match self {
            Self::Openai | Self::Groq => !NOT_CHAT.iter().any(|w| m.contains(w)),
            Self::Subq => !m.starts_with("subq-snap"),
            _ => !decide::named(&m),
        }
    }
    /// The effort an agent's turn is sent with when the agent sets none, for models that
    /// would otherwise not reason at all: Coral Bricks' DeepSeek. Everything else starts
    /// at the model's own default. Short utility calls (summaries, checks) do not use it:
    /// reasoning could use up their few output tokens.
    pub fn default_effort(&self, model: &str) -> Option<&'static str> {
        (*self == Self::Coralbricks && model.to_ascii_lowercase().contains("deepseek")).then_some("high")
    }
    /// Whether the `region` setting means anything for this provider.
    pub fn uses_region(&self) -> bool {
        matches!(self, Self::Vertex | Self::Bedrock)
    }
}

#[derive(Debug, Clone)]
pub struct Provider {
    pub kind: ProviderKind,
    /// Overrides the provider's default endpoint. For gateways this is the root that the
    /// per-format paths hang off (see [`Gateway`]).
    pub base_url: Option<String>,
    /// The secret: an API key, or for Vertex/Bedrock/Codex a credentials string (see each module).
    pub api_key: Option<String>,
    /// Cloud region (Vertex location, AWS region).
    pub region: Option<String>,
    /// What the plugin declares, for [`ProviderKind::Plugin`].
    pub custom: Option<Arc<CustomApi>>,
}

/// Request target: a full URL plus headers (auth and provider-specific).
#[derive(Debug, Clone)]
pub(crate) struct Endpoint {
    pub url: String,
    pub headers: Vec<(Cow<'static, str>, String)>,
}

impl Endpoint {
    pub(crate) fn new(url: impl Into<String>) -> Self {
        Self { url: url.into(), headers: Vec::new() }
    }
    pub(crate) fn header(mut self, name: impl Into<Cow<'static, str>>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
    pub(crate) fn bearer(self, key: Option<&str>) -> Self {
        match key.filter(|k| !k.is_empty()) {
            Some(k) => self.header("authorization", format!("Bearer {k}")),
            None => self,
        }
    }
    pub(crate) fn apply(&self, mut b: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        for (k, v) in &self.headers {
            b = b.header(k.as_ref(), v);
        }
        b
    }
    pub(crate) fn post(&self, http: &reqwest::Client) -> reqwest::RequestBuilder {
        self.apply(http.post(&self.url))
    }
    pub(crate) fn get(&self, http: &reqwest::Client) -> reqwest::RequestBuilder {
        self.apply(http.get(&self.url))
    }
}

/// Which wire format a request uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wire {
    Chat,
    Anthropic,
    Responses,
    Google,
}

/// A multi-format gateway: a root URL and the path under it for each format it serves.
/// Models are routed by id: `claude-*` to Anthropic Messages, `gpt-*` to Responses and
/// `gemini-*` to generateContent when the gateway serves those, everything else to Chat
/// Completions (which every gateway serves).
struct Gateway {
    root: &'static str,
    chat: &'static str,
    anthropic: Option<&'static str>,
    responses: Option<&'static str>,
    google: Option<&'static str>,
    models: &'static str,
}

const fn chat_only(root: &'static str) -> Gateway {
    Gateway { root, chat: "/v1", anthropic: None, responses: None, google: None, models: "/v1/models" }
}

const fn opencode(root: &'static str) -> Gateway {
    Gateway {
        root,
        chat: "/openai/v1",
        anthropic: Some("/anthropic"),
        responses: Some("/openai/v1"),
        google: Some("/google/v1beta"),
        models: "/v1/models",
    }
}

fn gateway(kind: ProviderKind) -> Option<Gateway> {
    Some(match kind {
        ProviderKind::Openrouter => chat_only("https://openrouter.ai/api"),
        ProviderKind::Orcarouter => chat_only("https://api.orcarouter.ai"),
        ProviderKind::Openscale => Gateway { anthropic: Some("/anthropic"), ..chat_only("https://api.openscale.so") },
        ProviderKind::Crowllm => Gateway { anthropic: Some(""), ..chat_only("https://crowllm.com") },
        ProviderKind::Experiential => Gateway { anthropic: Some(""), ..chat_only("https://api.experientiallabs.ai") },
        // Venice serves Chat Completions and its model list under /api/v1.
        ProviderKind::Venice => chat_only("https://api.venice.ai/api"),
        // OpenAI: the Responses API for every model (Chat Completions refuses
        // `max_tokens` on reasoning models).
        ProviderKind::Openai => Gateway { responses: Some("/v1"), ..chat_only("https://api.openai.com") },
        ProviderKind::Vercel => chat_only("https://ai-gateway.vercel.sh"),
        // Nothing to chat with: only its System One endpoint and model list are used.
        ProviderKind::Typesafe => chat_only("https://api.typesafe.ai"),
        ProviderKind::Subq => chat_only("https://api.subq.ai"),
        ProviderKind::Groq => chat_only("https://api.groq.com/openai"),
        ProviderKind::Cerebras => chat_only("https://api.cerebras.ai"),
        ProviderKind::Moonshot => chat_only("https://api.moonshot.ai"),
        ProviderKind::Canopywave => chat_only("https://inference.canopywave.io"),
        ProviderKind::Coralbricks => chat_only("https://inference.coralbricks.ai"),
        // No /v1 on DeepSeek; Z.ai's API (and its Coding Plan's) ends in /v4.
        ProviderKind::Deepseek => Gateway { chat: "", models: "/models", ..chat_only("https://api.deepseek.com") },
        ProviderKind::Zai => Gateway { chat: "", models: "/models", ..chat_only("https://api.z.ai/api/paas/v4") },
        ProviderKind::OpencodeZen => opencode("https://opencode.ai/inference"),
        ProviderKind::OpencodeGo => opencode("https://opencode.ai/inference/go"),
        // A plain OpenAI-compatible server: the base URL already ends in /v1.
        ProviderKind::OpenaiCompat => Gateway { chat: "", models: "/models", ..chat_only("") },
        _ => return None,
    })
}

/// The default endpoint root of a provider, shown as the base URL placeholder.
pub fn default_base_url(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::Anthropic => Some("https://api.anthropic.com"),
        ProviderKind::Gemini => Some(gemini::AI_STUDIO_BASE),
        ProviderKind::ChatgptCodex => Some(codex::BASE),
        ProviderKind::Voyage => Some(embed::VOYAGE_BASE),
        ProviderKind::Elevenlabs => Some(speech::ELEVENLABS_BASE),
        ProviderKind::Cohere => Some(speech::COHERE_BASE),
        ProviderKind::Dashscope => Some(speech::dashscope::BASE),
        _ => gateway(kind).map(|g| g.root).filter(|r| !r.is_empty()),
    }
}

impl Gateway {
    fn wire_for(&self, model: &str) -> Wire {
        // Namespaced ids ("anthropic/claude-…") are the gateway's own routing: use Chat.
        let m = model;
        if m.starts_with("claude-") && self.anthropic.is_some() {
            Wire::Anthropic
        } else if m.starts_with("gpt-") && self.responses.is_some() {
            Wire::Responses
        } else if m.starts_with("gemini-") && self.google.is_some() {
            Wire::Google
        } else {
            Wire::Chat
        }
    }
}

impl Provider {
    /// One client for all calls, so that a call goes over the connection an earlier one
    /// left open. A new connection takes two round trips (TCP, TLS) before the request.
    fn http() -> reqwest::Client {
        static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
            reqwest::Client::builder().connect_timeout(std::time::Duration::from_secs(15)).build().expect("http client")
        });
        HTTP.clone()
    }

    fn key(&self) -> Option<&str> {
        self.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty())
    }

    fn root(&self, g: &Gateway) -> Result<String, LlmError> {
        let root = self.base_url.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or(g.root);
        if root.is_empty() {
            return Err(LlmError::Config("this provider needs a base URL".into()));
        }
        Ok(root.trim_end_matches('/').to_string())
    }

    /// How this gateway's Chat Completions differ from plain OpenAI.
    fn chat_opts(&self, req: &ChatRequest) -> openai::ChatOpts {
        use serde_json::json;
        let effort = req.effort.as_deref();
        // Moonshot's K3, Z.ai's newest GLMs and Coral Bricks take only low, high and max.
        let three = |e: &str| match e {
            "low" => "low",
            "medium" | "high" => "high",
            _ => "max",
        };
        let mut o = openai::ChatOpts { kind: self.kind.as_str().into(), ..Default::default() };
        match self.kind {
            // Venice adds a system prompt of its own unless told not to; the agent has one.
            ProviderKind::Venice => o.extra = json!({ "venice_parameters": { "include_venice_system_prompt": false } }),
            // Savant always reasons and hands back an encrypted `rt1.` string to return.
            ProviderKind::Subq => {
                o.replay = Some("reasoning");
                o.hidden_reasoning = true;
                if let Some(e) = effort {
                    o.extra = json!({ "reasoning_effort": e });
                }
            }
            ProviderKind::Cerebras => o.replay = Some("reasoning"),
            // DeepSeek maps medium and xhigh itself.
            ProviderKind::Deepseek => {
                o.replay = Some("reasoning_content");
                if let Some(e) = effort {
                    o.extra = json!({ "reasoning_effort": e });
                }
            }
            ProviderKind::Moonshot | ProviderKind::Zai => {
                o.replay = Some("reasoning_content");
                if let Some(e) = effort {
                    o.extra = json!({ "reasoning_effort": three(e) });
                }
            }
            // Open models, DeepSeek and Kimi among them, which want their reasoning back.
            // Canopy Wave documents no effort setting, so none is sent.
            ProviderKind::Canopywave => o.replay = Some("reasoning_content"),
            // Its DeepSeek answers without reasoning unless an effort is sent. Ergo
            // is listed (models.dev) with high alone, and the API refuses values it does
            // not know.
            ProviderKind::Coralbricks => {
                o.replay = Some("reasoning_content");
                if let Some(e) = effort {
                    let e = if req.model.contains("ergo") { "high" } else { three(e) };
                    o.extra = json!({ "reasoning_effort": e });
                }
            }
            _ => {}
        }
        o
    }

    /// Headers a gateway wants on every request.
    fn gateway_headers(&self, mut ep: Endpoint, req: Option<&ChatRequest>) -> Endpoint {
        match self.kind {
            ProviderKind::Openrouter => {
                ep = ep.header("x-title", "Genesis X");
            }
            ProviderKind::OpencodeGo => {
                // Go meters usage per conversation and requires a session id on each request.
                let id = req.and_then(|r| r.session_id.clone()).unwrap_or_else(|| "probe".into());
                ep = ep.header("x-opencode-session", format!("ses_{}", id.replace('-', "")));
            }
            _ => {}
        }
        ep
    }

    async fn stream_gateway(
        &self,
        http: &reqwest::Client,
        g: Gateway,
        req: ChatRequest,
    ) -> Result<EventStream, LlmError> {
        let root = self.root(&g)?;
        let key = self.key();
        let wire = if self.kind == ProviderKind::Openai { Wire::Responses } else { g.wire_for(&req.model) };
        match wire {
            Wire::Chat => {
                let ep = Endpoint::new(format!("{root}{}/chat/completions", g.chat)).bearer(key);
                let ep = self.gateway_headers(ep, Some(&req));
                let opts = self.chat_opts(&req);
                openai::stream_with(http, &ep, req, opts).await
            }
            Wire::Anthropic => {
                let key = key.ok_or_else(|| LlmError::Config("API key missing".into()))?;
                let ep = Endpoint::new(format!("{root}{}/v1/messages", g.anthropic.unwrap_or_default()))
                    .header("x-api-key", key)
                    .bearer(Some(key));
                let ep = self.gateway_headers(ep, Some(&req));
                anthropic::stream(http, &ep, anthropic::Flavor::Gateway, req).await
            }
            Wire::Responses => {
                let ep = Endpoint::new(format!("{root}{}/responses", g.responses.unwrap_or_default())).bearer(key);
                let ep = self.gateway_headers(ep, Some(&req));
                let body = responses::request_body(&req, responses::Flavor::Api);
                responses::stream(http, &ep, body).await
            }
            Wire::Google => {
                let url = format!(
                    "{root}{}/models/{}:streamGenerateContent?alt=sse",
                    g.google.unwrap_or_default(),
                    req.model
                );
                let mut ep = Endpoint::new(url).bearer(key);
                if let Some(k) = key {
                    ep = ep.header("x-goog-api-key", k);
                }
                let ep = self.gateway_headers(ep, Some(&req));
                gemini::stream(http, &ep, req).await
            }
        }
    }

    /// Start a streaming completion.
    pub async fn stream(&self, req: ChatRequest) -> Result<EventStream, LlmError> {
        let http = Self::http();
        match self.kind {
            ProviderKind::Anthropic => {
                let key = self.key().ok_or_else(|| LlmError::Config("Anthropic API key missing".into()))?;
                let base = self
                    .base_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .unwrap_or(anthropic::DEFAULT_BASE)
                    .trim_end_matches('/');
                let flavor = if base.contains("api.anthropic.com") {
                    anthropic::Flavor::FirstParty
                } else {
                    anthropic::Flavor::Gateway
                };
                let ep = Endpoint::new(format!("{base}/v1/messages")).header("x-api-key", key);
                anthropic::stream(&http, &ep, flavor, req).await
            }
            ProviderKind::Gemini => {
                let ep = gemini::ai_studio(self, &req.model)?;
                gemini::stream(&http, &ep, req).await
            }
            ProviderKind::Vertex => vertex::stream(&http, self, req).await,
            ProviderKind::Bedrock => bedrock::stream(&http, self, req).await,
            ProviderKind::ChatgptCodex => codex::stream(&http, self, req).await,
            ProviderKind::Echo => Ok(echo::stream(req)),
            ProviderKind::Plugin => self.stream_custom(&http, req).await,
            kind if !kind.chats() => Err(LlmError::Config(format!(
                "{} cannot chat: use it for embeddings, speech or routing",
                kind.as_str()
            ))),
            kind => {
                let g = gateway(kind).expect("remaining kinds are gateways");
                self.stream_gateway(&http, g, req).await
            }
        }
    }

    /// List model ids the endpoint offers (used by "Test connection").
    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(self.model_info().await?.into_iter().map(|m| m.id).collect())
    }

    /// Whether [`Self::model_info`] asks the endpoint, so that an answer shows the key works.
    pub fn lists_models(&self) -> bool {
        self.custom.as_ref().is_none_or(|c| c.lists_models())
    }

    /// The models the endpoint offers, with the context window and output cap where its
    /// model list reports them.
    pub async fn model_info(&self) -> Result<Vec<ModelInfo>, LlmError> {
        let http = Self::http();
        match self.kind {
            ProviderKind::Anthropic => anthropic::list_models(&http, self).await,
            ProviderKind::Gemini => gemini::list_models(&http, self).await,
            ProviderKind::Vertex => vertex::list_models(&http, self).await,
            ProviderKind::Bedrock => bedrock::list_models(&http, self).await,
            ProviderKind::ChatgptCodex => codex::list_models(&http, self).await,
            ProviderKind::Echo => Ok(vec![ModelInfo::bare("echo")]),
            ProviderKind::Plugin => self.custom_models(&http).await,
            ProviderKind::Voyage => embed::voyage_models(&http, self).await,
            ProviderKind::Elevenlabs => speech::elevenlabs_models(&http, self).await,
            ProviderKind::Cohere | ProviderKind::Dashscope => speech::known_models(&http, self).await,
            ProviderKind::Typesafe => decide::typesafe_models(&http, self).await,
            kind => {
                let g = gateway(kind).expect("remaining kinds are gateways");
                let list = catalog::chat_entries(kind, self.gateway_list(&http, &g, "").await?);
                let mut models = models::from_list(&serde_json::Value::Array(list));
                models.retain(|m| self.kind.chats_with(&m.id));
                Ok(models)
            }
        }
    }

    /// Run a request to completion and return the final assistant content.
    pub async fn complete(&self, req: ChatRequest) -> Result<(Vec<ContentBlock>, StopReason, Usage), LlmError> {
        use futures::StreamExt;
        let mut s = self.stream(req).await?;
        while let Some(ev) = s.next().await {
            if let StreamEvent::Done { content, stop_reason, usage } = ev? {
                return Ok((content, stop_reason, usage));
            }
        }
        Err(LlmError::Protocol("stream ended without a final message".into()))
    }
}

/// Check a secret's shape for a provider kind and return it in the form to store.
/// Catches pasting the wrong thing (an API key where credentials JSON is expected) early.
pub fn normalize_secret(kind: ProviderKind, secret: &str) -> Result<String, LlmError> {
    let s = secret.trim();
    match kind {
        ProviderKind::ChatgptCodex => Ok(codex::Tokens::parse(s)?.to_json()),
        ProviderKind::Vertex if s.starts_with('{') => {
            let c = google_auth::Credentials::parse(s)?;
            if c.project().is_none() {
                return Err(LlmError::Config("the credentials JSON has no project_id".into()));
            }
            Ok(s.to_string())
        }
        _ => Ok(s.to_string()),
    }
}

/// A short, non-secret description of a stored secret for display ("…a1b2", an account
/// e-mail, a service-account e-mail or an AWS access key id).
pub fn secret_hint(kind: ProviderKind, secret: &str) -> String {
    let tail = |s: &str| {
        let t: String = s.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        format!("…{t}")
    };
    match kind {
        ProviderKind::ChatgptCodex => {
            codex::Tokens::parse(secret).ok().and_then(|t| t.email()).unwrap_or_else(|| "ChatGPT account".into())
        }
        ProviderKind::Vertex => vertex::hint(secret).unwrap_or_else(|| tail(secret)),
        ProviderKind::Bedrock => bedrock::hint(secret).unwrap_or_else(|| tail(secret)),
        _ => tail(secret),
    }
}

/// Retry transient HTTP failures (429, 5xx, 529) before any bytes are streamed.
async fn send_with_retry(builder: reqwest::RequestBuilder) -> Result<reqwest::Response, LlmError> {
    let mut delay = std::time::Duration::from_millis(800);
    let mut resent = false;
    for attempt in 0..4 {
        let req = builder.try_clone().ok_or_else(|| LlmError::Protocol("request not cloneable".into()))?;
        match req.send().await {
            Ok(resp) if resp.status().is_success() => return Ok(resp),
            Ok(resp) => {
                let status = resp.status().as_u16();
                let retry_after =
                    resp.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
                let body = resp.text().await.unwrap_or_default();
                let transient = status == 429 || status == 529 || status >= 500;
                if transient && attempt < 3 {
                    let wait = retry_after.map(std::time::Duration::from_secs).unwrap_or(delay);
                    tracing::warn!(status, "LLM request failed, retrying in {:?}", wait);
                    tokio::time::sleep(wait.min(std::time::Duration::from_secs(30))).await;
                    delay *= 2;
                    continue;
                }
                return Err(LlmError::Api { status, message: api_error_message(&body) });
            }
            Err(e) if attempt < 3 && (e.is_connect() || e.is_timeout()) => {
                tracing::warn!("LLM connection error, retrying: {e}");
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
            // The server may have been closing the connection an earlier call left open.
            Err(e) if attempt < 3 && e.is_request() && !resent => {
                tracing::debug!("LLM connection closed, sending again: {e}");
                resent = true;
            }
            Err(e) => return Err(LlmError::Http(e.to_string())),
        }
    }
    unreachable!()
}

/// Pull a readable message out of an error body in any of the formats we talk to.
fn api_error_message(body: &str) -> String {
    let v: Option<serde_json::Value> = serde_json::from_str(body).ok();
    let v = v.as_ref().map(|v| if v.is_array() { &v[0] } else { v });
    v.and_then(|v| {
        v["error"]["message"]
            .as_str()
            .or_else(|| v["message"].as_str())
            .or_else(|| v["Message"].as_str())
            .or_else(|| v["detail"].as_str())
            .or_else(|| v["detail"][0]["msg"].as_str())
            .or_else(|| v["error"].as_str())
            .map(str::to_owned)
    })
    .unwrap_or_else(|| body.chars().take(500).collect())
}

/// Read a JSON body or fail with a protocol error.
async fn json_body(resp: reqwest::Response) -> Result<serde_json::Value, LlmError> {
    resp.json().await.map_err(|e| LlmError::Protocol(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_round_trip() {
        for name in ProviderKind::all() {
            assert_eq!(ProviderKind::parse(name).unwrap().as_str(), name);
        }
        assert!(ProviderKind::parse("nope").is_none());
    }

    #[test]
    fn options_reach_every_format() {
        use serde_json::json;
        let schema = json!({ "type": "object", "additionalProperties": false });
        let mut r = ChatRequest {
            model: "m".into(),
            system: "sys".into(),
            messages: vec![Message::user_text("hi")],
            tools: vec![ToolSpec { name: "f".into(), description: String::new(), input_schema: json!({}) }],
            max_tokens: 9,
            effort: None,
            session_id: None,
            long_cache: false,
            options: ChatOptions {
                sampling: Sampling { temperature: Some(0.5), top_p: Some(0.9), seed: Some(7), ..Default::default() },
                stop: vec!["END".into()],
                tool_choice: ToolChoice::Named("f".into()),
                parallel_tool_calls: Some(false),
                format: Some(AnswerFormat::Schema {
                    name: "a".into(),
                    description: None,
                    schema: schema.clone(),
                    strict: Some(true),
                }),
            },
        };
        let b = openai::request_body(&r, &Default::default());
        assert_eq!((&b["temperature"], &b["seed"], &b["stop"]), (&json!(0.5), &json!(7), &json!(["END"])));
        assert_eq!(b["tool_choice"], json!({ "type": "function", "function": { "name": "f" } }));
        assert_eq!(b["parallel_tool_calls"], false);
        assert_eq!(
            b["response_format"],
            json!({ "type": "json_schema", "json_schema": { "name": "a", "schema": schema, "strict": true } })
        );
        let b = responses::request_body(&r, responses::Flavor::Api);
        assert_eq!((&b["temperature"], &b["top_p"]), (&json!(0.5), &json!(0.9)));
        assert_eq!(b["tool_choice"], json!({ "type": "function", "name": "f" }));
        assert_eq!((&b["text"]["format"]["name"], &b["text"]["format"]["schema"]), (&json!("a"), &schema));
        assert!(responses::request_body(&r, responses::Flavor::Codex).get("temperature").is_none());
        let b = anthropic::request_body(&r);
        assert_eq!(b["tool_choice"], json!({ "type": "tool", "name": "f", "disable_parallel_tool_use": true }));
        assert_eq!(b["output_config"]["format"], json!({ "type": "json_schema", "schema": schema }));
        assert_eq!((&b["stop_sequences"], &b["system"][0]["text"]), (&json!(["END"]), &json!("sys")));
        let b = gemini::request_body(&r);
        assert_eq!(b["generationConfig"]["responseJsonSchema"], schema);
        assert_eq!(b["generationConfig"]["stopSequences"], json!(["END"]));
        assert_eq!(b["toolConfig"]["functionCallingConfig"]["allowedFunctionNames"], json!(["f"]));
        let b = bedrock::request_body(&r);
        assert_eq!(b["toolConfig"]["toolChoice"], json!({ "tool": { "name": "f" } }));
        assert!(b["system"][0]["text"].as_str().unwrap().contains("additionalProperties"));

        // An agent's request has none of it.
        r.options = ChatOptions::default();
        let b = openai::request_body(&r, &Default::default());
        for k in ["temperature", "stop", "tool_choice", "parallel_tool_calls", "response_format"] {
            assert!(b.get(k).is_none(), "{k}");
        }
        let b = anthropic::request_body(&r);
        assert!(b.get("tool_choice").is_none() && b.get("output_config").is_none());
        assert!(gemini::request_body(&r).get("toolConfig").is_none());
    }

    #[test]
    fn gateways_route_by_model_family() {
        let zen = gateway(ProviderKind::OpencodeZen).unwrap();
        assert_eq!(zen.wire_for("claude-sonnet-5-5"), Wire::Anthropic);
        assert_eq!(zen.wire_for("gpt-5.5"), Wire::Responses);
        assert_eq!(zen.wire_for("gemini-3.5-flash"), Wire::Google);
        assert_eq!(zen.wire_for("glm-5.3"), Wire::Chat);
        let or = gateway(ProviderKind::Openrouter).unwrap();
        assert_eq!(or.wire_for("claude-sonnet-5-5"), Wire::Chat);
        let crow = gateway(ProviderKind::Crowllm).unwrap();
        assert_eq!(crow.wire_for("claude-opus-5-5"), Wire::Anthropic);
        assert_eq!(crow.wire_for("anthropic/claude-opus-5-5"), Wire::Chat);
    }

    #[test]
    fn error_messages_from_any_format() {
        assert_eq!(api_error_message(r#"{"error":{"message":"bad key"}}"#), "bad key");
        assert_eq!(api_error_message(r#"{"message":"denied"}"#), "denied");
        assert_eq!(api_error_message(r#"[{"error":{"message":"quota"}}]"#), "quota");
        assert_eq!(api_error_message(r#"{"detail":[{"loc":["body"],"msg":"state is missing"}]}"#), "state is missing");
        assert_eq!(api_error_message("plain"), "plain");
    }
}
